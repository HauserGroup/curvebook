//! Bounded next-launch unread crash-log reader, atomic cursor, and panic-payload redactor.
//!
//! When an unexpected panic occurs, [`crate::startup_log::install_panic_hook`] appends a redacted
//! entry to `<data_dir>/logs/crash-<day>.log` (where `<day>` is `unix_secs / 86_400`, using
//! `SystemTime::UNIX_EPOCH` with zero calendar-crate dependencies). On the next interactive launch,
//! [`find_unread`] scans at most [`MAX_FILES`] recent day logs past the persisted atomic cursor in
//! `<data_dir>/logs/crash-cursor.json`, surfaces a quiet [`StatusNotice`], and advances the cursor
//! via [`mark_reported`].

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use curvebook_platform::ConfinedDir;
use curvebook_platform::fs::AtomicWriteGuard;
use curvebook_ui_egui::{NoticeKey, NoticeSeverity, StatusNotice};
use serde::{Deserialize, Serialize};

/// Current persisted schema version for `crash-cursor.json`.
pub const CURSOR_VERSION: u32 = 1;

/// Subdirectory under `<data_dir>` holding daily crash logs and `crash-cursor.json`.
pub const LOGS_SUBDIR: &str = "logs";

/// Atomic cursor filename stored inside `<data_dir>/logs/`.
pub const CURSOR_FILE: &str = "crash-cursor.json";

/// Maximum number of recent daily crash-log files inspected on launch.
pub const MAX_FILES: usize = 7;

/// Maximum unread tail bytes read from any single daily crash-log file (`32 KiB`).
pub const MAX_TAIL_BYTES: usize = 32 * 1024;

/// Maximum combined UTF-8 text bytes returned in [`UnreadCrashReport::text`] (`16 KiB`).
pub const MAX_TEXT_BYTES: usize = 16 * 1024;

/// Maximum persisted size of `crash-cursor.json` (`4 KiB`).
const MAX_CURSOR_BYTES: usize = 4 * 1024;

/// Hard upper bound on a single daily crash-log file when appending (`256 KiB`).
const MAX_CRASH_LOG_FILE_BYTES: u64 = 256 * 1024;

/// Hard upper bound on a single sanitized panic line appended to a daily crash log (`16 KiB`),
/// preventing a single oversized panic payload from blowing past [`MAX_CRASH_LOG_FILE_BYTES`].
const MAX_CRASH_ENTRY_BYTES: usize = MAX_TEXT_BYTES;

const TRUNCATED_ENTRY_SUFFIX: &str = " [truncated]";

/// Hard upper bound on a single daily crash-log file read into memory before tail-slicing (`512 KiB`).
const MAX_READ_FILE_BYTES: usize = 512 * 1024;

const SECS_PER_DAY: u64 = 86_400;
const CRASH_LOG_PREFIX: &str = "crash-";
const CRASH_LOG_SUFFIX: &str = ".log";

/// Persisted cursor tracking the newest reported crash-log day and byte offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashCursor {
    /// Persisted schema version (`1`).
    pub version: u32,
    /// UTC day index (`unix_secs / 86_400`).
    pub day: u64,
    /// Byte offset already reported within `crash-<day>.log`.
    pub byte_offset: u64,
}

/// Bounded unread crash-log summary ready for logging and next-launch notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadCrashReport {
    /// Cursor position covering all bytes inspected by [`find_unread`].
    pub cursor: CrashCursor,
    /// Number of daily crash-log files that contributed unread entries.
    pub file_count: usize,
    /// `true` when any file tail or combined text was trimmed to stay within budget.
    pub truncated: bool,
    /// Bounded UTF-8 unread crash-log text (up to [`MAX_TEXT_BYTES`]).
    pub text: String,
    /// Path to `<data_dir>/logs` for diagnostic messaging.
    pub logs_dir: PathBuf,
}

enum CursorLoadOutcome {
    Missing,
    Corrupt,
    NewerVersion,
    Loaded(CrashCursor),
}

/// Current Unix timestamp in whole seconds since `UNIX_EPOCH` (`0` if clock precedes epoch).
#[must_use]
pub fn unix_secs_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Convert Unix epoch seconds into a zero-based UTC day index (`secs / 86_400`).
#[must_use]
pub const fn unix_day_from_secs(secs: u64) -> u64 {
    secs / SECS_PER_DAY
}

/// Canonical filename for a given UTC day index (`crash-<day>.log`).
#[must_use]
pub fn crash_log_filename(day: u64) -> String {
    format!("{CRASH_LOG_PREFIX}{day}{CRASH_LOG_SUFFIX}")
}

fn parse_crash_log_day(name: &str) -> Option<u64> {
    let inner = name.strip_prefix(CRASH_LOG_PREFIX)?.strip_suffix(CRASH_LOG_SUFFIX)?;
    if inner.is_empty() || !inner.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    inner.parse::<u64>().ok()
}

/// Strip double-quoted substrings from panic payloads so user file paths or cell contents never
/// leak into persisted crash logs.
///
/// Escaped quotes (`\"`) inside a quoted span remain redacted, and an unclosed opening quote
/// redacts through the end of the string. Calling this function twice is idempotent.
#[must_use]
pub fn redact_quoted_text(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut in_quotes = false;
    let mut escaped = false;

    for ch in msg.chars() {
        if in_quotes {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            }
        } else if ch == '"' {
            in_quotes = true;
            escaped = false;
            out.push_str("<redacted>");
        } else {
            out.push(ch);
        }
    }

    out
}

fn truncate_utf8_prefix_to_max_bytes(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    text.get(..end).unwrap_or("")
}

fn sanitize_crash_line(input: &str) -> String {
    let redacted = redact_quoted_text(input);
    let mut out = String::with_capacity(redacted.len().min(MAX_CRASH_ENTRY_BYTES));
    let mut prev_space = false;
    let mut truncated = false;
    for ch in redacted.chars() {
        let mapped = if ch == '\r' || ch == '\n' || ch == '\t' {
            if prev_space {
                continue;
            }
            prev_space = true;
            ' '
        } else if !ch.is_control() {
            prev_space = false;
            ch
        } else {
            continue;
        };
        if out.len().saturating_add(mapped.len_utf8()) > MAX_CRASH_ENTRY_BYTES {
            truncated = true;
            break;
        }
        out.push(mapped);
    }
    let trimmed = out.trim();
    if truncated {
        let body_budget = MAX_CRASH_ENTRY_BYTES.saturating_sub(TRUNCATED_ENTRY_SUFFIX.len());
        let prefix = truncate_utf8_prefix_to_max_bytes(trimmed, body_budget).trim_end();
        let mut bounded = String::with_capacity(prefix.len().saturating_add(TRUNCATED_ENTRY_SUFFIX.len()));
        bounded.push_str(prefix);
        bounded.push_str(TRUNCATED_ENTRY_SUFFIX);
        bounded
    } else {
        trimmed.to_owned()
    }
}

fn create_dir_all_private_best_effort(path: &Path) -> Option<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(path).ok()
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path).ok()
    }
}

fn open_safe_data_dir(data_dir: &Path, create_if_missing: bool) -> Option<ConfinedDir> {
    if data_dir.as_os_str().is_empty() {
        return None;
    }
    match std::fs::symlink_metadata(data_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return None;
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound && create_if_missing => {
            create_dir_all_private_best_effort(data_dir)?;
            let created = std::fs::symlink_metadata(data_dir).ok()?;
            if created.file_type().is_symlink() || !created.file_type().is_dir() {
                return None;
            }
        }
        Err(_) => return None,
    }
    ConfinedDir::open_ambient(data_dir).ok()
}

fn open_safe_logs_dir(data_dir: &Path, create_if_missing: bool) -> Option<ConfinedDir> {
    let root = open_safe_data_dir(data_dir, create_if_missing)?;
    let logs_rel = Path::new(LOGS_SUBDIR);
    match root.symlink_metadata_if_exists(logs_rel).ok()? {
        Some(meta) => {
            if meta.is_symlink || !meta.is_dir {
                return None;
            }
            root.open_dir(logs_rel).ok()
        }
        None if create_if_missing => {
            root.create_dir(logs_rel).ok()?;
            let created = root.symlink_metadata_if_exists(logs_rel).ok()??;
            if created.is_symlink || !created.is_dir {
                return None;
            }
            root.open_dir(logs_rel).ok()
        }
        None => None,
    }
}

fn load_cursor(logs_dir: &ConfinedDir) -> CursorLoadOutcome {
    let rel = Path::new(CURSOR_FILE);
    match logs_dir.symlink_metadata_if_exists(rel) {
        Ok(Some(meta)) => {
            if meta.is_symlink || !meta.is_file {
                return CursorLoadOutcome::Corrupt;
            }
        }
        Ok(None) => return CursorLoadOutcome::Missing,
        Err(_) => return CursorLoadOutcome::Corrupt,
    }
    let bytes = match logs_dir.read_regular_file_bytes(rel, MAX_CURSOR_BYTES) {
        Ok(bytes) => bytes,
        Err(_) => return CursorLoadOutcome::Corrupt,
    };
    let raw: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(val) => val,
        Err(_) => return CursorLoadOutcome::Corrupt,
    };
    let Some(ver_u64) = raw.get("version").and_then(serde_json::Value::as_u64) else {
        return CursorLoadOutcome::Corrupt;
    };
    let Ok(version) = u32::try_from(ver_u64) else {
        return CursorLoadOutcome::NewerVersion;
    };
    if version > CURSOR_VERSION {
        return CursorLoadOutcome::NewerVersion;
    }
    if version == 0 {
        return CursorLoadOutcome::Corrupt;
    }
    match serde_json::from_value::<CrashCursor>(raw) {
        Ok(cursor) => CursorLoadOutcome::Loaded(cursor),
        Err(_) => CursorLoadOutcome::Corrupt,
    }
}

/// Append a structured, redacted panic entry to `<data_dir>/logs/crash-<day>.log`.
///
/// Best-effort: refuses symlinks and non-regular files, enforces `MAX_CRASH_LOG_FILE_BYTES`,
/// ignores I/O failures, and never panics.
pub fn append_crash_entry(data_dir: &Path, app_version: &str, unix_secs: u64, panic_message: &str) {
    let Some(logs_dir) = open_safe_logs_dir(data_dir, true) else {
        return;
    };
    let day = unix_day_from_secs(unix_secs);
    let file_name = crash_log_filename(day);
    let file_rel = Path::new(&file_name);

    let current_len = match logs_dir.symlink_metadata_if_exists(file_rel) {
        Ok(Some(meta)) => {
            if meta.is_symlink || !meta.is_file || meta.len >= MAX_CRASH_LOG_FILE_BYTES {
                return;
            }
            meta.len
        }
        Ok(None) => 0,
        Err(_) => return,
    };

    let header = format!("=== CurveBook {app_version} (unix {unix_secs})\n");
    let remaining_u64 = MAX_CRASH_LOG_FILE_BYTES.saturating_sub(current_len);
    let header_and_newline_u64 = u64::try_from(header.len().saturating_add(1)).unwrap_or(u64::MAX);
    if remaining_u64 <= header_and_newline_u64 {
        return;
    }
    let body_budget = usize::try_from(remaining_u64.saturating_sub(header_and_newline_u64)).unwrap_or(MAX_CRASH_ENTRY_BYTES);
    let clean_msg = sanitize_crash_line(panic_message);
    let bounded_msg = truncate_utf8_prefix_to_max_bytes(&clean_msg, body_budget);
    if let Ok(mut file) = logs_dir.open_regular_file_append(file_rel) {
        let _ = file.write_all(header.as_bytes());
        let _ = writeln!(file, "{bounded_msg}");
    }
}

/// Remove old regular non-symlink `logs/crash-<day>.log` files beyond the [`MAX_FILES`] newest
/// daily logs.
///
/// Best-effort: refuses symlinks/non-regular entries and leaves all files untouched if
/// `crash-cursor.json` belongs to a newer schema version. Returns the number of pruned files.
#[must_use]
pub fn prune_old_crash_logs(data_dir: &Path) -> usize {
    let Some(logs_dir) = open_safe_logs_dir(data_dir, false) else {
        return 0;
    };
    if matches!(load_cursor(&logs_dir), CursorLoadOutcome::NewerVersion) {
        return 0;
    }
    let Ok(entry_names) = logs_dir.list_entry_names() else {
        return 0;
    };
    let mut regular_day_files: Vec<(u64, String)> = entry_names
        .into_iter()
        .filter_map(|os_name| {
            let name = os_name.into_string().ok()?;
            let day = parse_crash_log_day(&name)?;
            let meta = logs_dir.symlink_metadata_if_exists(Path::new(&name)).ok()??;
            (!meta.is_symlink && meta.is_file).then_some((day, name))
        })
        .collect();
    if regular_day_files.len() <= MAX_FILES {
        return 0;
    }
    regular_day_files.sort_by_key(|(day, _)| *day);
    let excess = regular_day_files.len().saturating_sub(MAX_FILES);
    let mut removed = 0usize;
    for (_day, name) in regular_day_files.into_iter().take(excess) {
        if logs_dir.remove_file(Path::new(&name)).is_ok() {
            removed = removed.saturating_add(1);
        }
    }
    removed
}

fn trim_utf8_tail_to_max_bytes(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_owned(), false);
    }
    let mut start = text.len().saturating_sub(max_bytes);
    while start < text.len() && !text.is_char_boundary(start) {
        start = start.saturating_add(1);
    }
    (text.get(start..).unwrap_or("").to_owned(), true)
}

/// Scan `<data_dir>/logs/crash-<day>.log` for unread crash entries newer than the persisted
/// `crash-cursor.json`, bounded by [`MAX_FILES`], [`MAX_TAIL_BYTES`], and [`MAX_TEXT_BYTES`].
///
/// Returns `None` when no unread entries exist, when the logs directory is absent or unsafe
/// (symlink/non-directory), or when `crash-cursor.json` belongs to a newer schema version.
#[must_use]
pub fn find_unread(data_dir: &Path) -> Option<UnreadCrashReport> {
    let logs_dir = open_safe_logs_dir(data_dir, false)?;
    let cursor = match load_cursor(&logs_dir) {
        CursorLoadOutcome::Loaded(c) => Some(c),
        CursorLoadOutcome::Missing | CursorLoadOutcome::Corrupt => None,
        CursorLoadOutcome::NewerVersion => return None,
    };

    let Ok(entry_names) = logs_dir.list_entry_names() else {
        return None;
    };
    let mut day_files: Vec<(u64, String)> = entry_names
        .into_iter()
        .filter_map(|os_name| {
            let name = os_name.into_string().ok()?;
            let day = parse_crash_log_day(&name)?;
            Some((day, name))
        })
        .collect();
    day_files.sort_by_key(|(day, _)| *day);

    if day_files.len() > MAX_FILES {
        let keep_from = day_files.len().saturating_sub(MAX_FILES);
        day_files = day_files.split_off(keep_from);
    }

    let mut combined = String::new();
    let mut file_count = 0usize;
    let mut truncated = false;
    let mut latest_day = cursor.map_or(0, |c| c.day);
    let mut latest_offset = cursor.map_or(0, |c| c.byte_offset);
    let mut found_unread = false;

    for (day, name) in day_files {
        if let Some(prev) = cursor
            && day < prev.day
        {
            continue;
        }
        let rel = Path::new(&name);
        let Ok(Some(meta)) = logs_dir.symlink_metadata_if_exists(rel) else {
            continue;
        };
        if meta.is_symlink || !meta.is_file {
            continue;
        }

        let start_offset = match cursor {
            Some(prev) if day == prev.day => {
                if meta.len == prev.byte_offset {
                    continue;
                }
                if prev.byte_offset < meta.len { prev.byte_offset } else { 0 }
            }
            _ => 0,
        };

        let Ok(bytes) = logs_dir.read_regular_file_bytes(rel, MAX_READ_FILE_BYTES) else {
            // File exceeds MAX_READ_FILE_BYTES or became unreadable; advance cursor past it and note truncation.
            if meta.len > u64::try_from(MAX_READ_FILE_BYTES).unwrap_or(u64::MAX) {
                truncated = true;
                found_unread = true;
                file_count = file_count.saturating_add(1);
                latest_day = day;
                latest_offset = meta.len;
            }
            continue;
        };

        let file_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let start_usize = usize::try_from(start_offset).unwrap_or(bytes.len()).min(bytes.len());
        let unread_slice = bytes.get(start_usize..).unwrap_or(&[]);
        if unread_slice.is_empty() {
            continue;
        }

        let tail_slice = if unread_slice.len() > MAX_TAIL_BYTES {
            truncated = true;
            let tail_start = unread_slice.len().saturating_sub(MAX_TAIL_BYTES);
            unread_slice.get(tail_start..).unwrap_or(unread_slice)
        } else {
            unread_slice
        };

        let chunk = String::from_utf8_lossy(tail_slice);
        if !combined.is_empty() && !combined.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(&chunk);
        file_count = file_count.saturating_add(1);
        latest_day = day;
        latest_offset = file_len;
        found_unread = true;
    }

    if !found_unread {
        return None;
    }

    let (bounded_text, text_trimmed) = trim_utf8_tail_to_max_bytes(&combined, MAX_TEXT_BYTES);
    truncated |= text_trimmed;

    Some(UnreadCrashReport {
        cursor: CrashCursor { version: CURSOR_VERSION, day: latest_day, byte_offset: latest_offset },
        file_count,
        truncated,
        text: bounded_text,
        logs_dir: data_dir.join(LOGS_SUBDIR),
    })
}

/// Atomically persist `cursor` to `<data_dir>/logs/crash-cursor.json`.
///
/// Refuses symlink/non-regular targets and refuses to overwrite a cursor file written by a newer
/// CurveBook schema version.
///
/// # Errors
/// Returns a descriptive error string if the directory or cursor file is unsafe, uses a newer
/// schema version, or cannot be written atomically.
pub fn mark_reported(data_dir: &Path, cursor: CrashCursor) -> Result<(), String> {
    let logs_dir = open_safe_logs_dir(data_dir, true).ok_or_else(|| String::from("crash logs directory is unavailable or unsafe"))?;
    let rel = Path::new(CURSOR_FILE);
    if let Some(meta) = logs_dir.symlink_metadata_if_exists(rel).map_err(|err| err.to_string())?
        && (meta.is_symlink || !meta.is_file)
    {
        return Err(String::from("refusing symlink or non-regular crash-cursor.json"));
    }
    if matches!(load_cursor(&logs_dir), CursorLoadOutcome::NewerVersion) {
        return Err(String::from("refusing to overwrite crash-cursor.json from a newer CurveBook version"));
    }
    let normalized = CrashCursor { version: CURSOR_VERSION, ..cursor };
    let payload = serde_json::to_vec_pretty(&normalized).map_err(|err| format!("failed to serialize crash cursor: {err}"))?;
    logs_dir.write_atomic_guarded(rel, &payload, &AtomicWriteGuard::default()).map_err(|err| format!("failed to write crash-cursor.json: {err}"))?;
    Ok(())
}

/// Build a bounded, human-readable excerpt from an [`UnreadCrashReport`] suitable for logs or
/// troubleshooting notices.
#[must_use]
pub fn troubleshooting_excerpt(report: &UnreadCrashReport, max_chars: usize) -> String {
    let trimmed = report.text.trim();
    if trimmed.is_empty() || max_chars == 0 {
        return String::new();
    }
    let total_chars = trimmed.chars().count();
    if total_chars <= max_chars {
        return trimmed.to_owned();
    }
    let prefix = "... ";
    let prefix_len = prefix.chars().count();
    if max_chars <= prefix_len {
        return trimmed.chars().skip(total_chars.saturating_sub(max_chars)).collect();
    }
    let keep = max_chars.saturating_sub(prefix_len);
    let tail: String = trimmed.chars().skip(total_chars.saturating_sub(keep)).collect();
    format!("{prefix}{tail}")
}

/// Check `<data_dir>/logs` for unread crash entries, log a summary to `startup.log`, advance the
/// cursor via [`mark_reported`], and return a quiet [`StatusNotice`] for the desktop host.
#[must_use]
pub fn check_and_consume_unread_notice(data_dir: &Path) -> Option<StatusNotice> {
    let report = find_unread(data_dir);
    let pruned = prune_old_crash_logs(data_dir);
    if pruned > 0 {
        crate::startup_log::log_line("crash_notice", &format!("pruned {pruned} old daily crash log(s) beyond retention cap {MAX_FILES}"));
    }
    let report = report?;
    let excerpt = troubleshooting_excerpt(&report, 240);
    crate::startup_log::log_line(
        "crash_notice",
        &format!(
            "unread_files={} latest_day={} offset={} truncated={} excerpt={}",
            report.file_count, report.cursor.day, report.cursor.byte_offset, report.truncated, excerpt
        ),
    );
    if let Err(err) = mark_reported(data_dir, report.cursor) {
        crate::startup_log::log_line("crash_notice", &format!("failed to advance crash cursor: {err}"));
    }
    let message = String::from("CurveBook recorded an unexpected error in a previous session.");
    let remediation = if excerpt.is_empty() {
        format!("Diagnostic crash logs are saved in {}. {}", report.logs_dir.display(), curvebook_engine::INTERNAL_BUG_REPORT_REMEDIATION)
    } else {
        format!("Diagnostic crash logs are saved in {} ({excerpt}). {}", report.logs_dir.display(), curvebook_engine::INTERNAL_BUG_REPORT_REMEDIATION)
    };
    Some(StatusNotice::new(NoticeSeverity::Warning, message, Some(remediation), Some(NoticeKey::Operation(String::from("crash.unread_log")))))
}

#[cfg(test)]
mod tests {
    use curvebook_testkit::harness::TempDirGuard;

    use super::*;

    #[test]
    fn redact_quoted_text_strips_quoted_spans_escaped_quotes_and_unclosed_quotes() {
        assert_eq!(redact_quoted_text("plain panic without quotes"), "plain panic without quotes");
        assert_eq!(
            redact_quoted_text("failed to open \"/data/study/secret.curvebook\": permission denied"),
            "failed to open <redacted>: permission denied"
        );
        assert_eq!(redact_quoted_text("value \"a\\\"b\" and \"c\" failed"), "value <redacted> and <redacted> failed");
        assert_eq!(redact_quoted_text("unclosed \"secret trailing data"), "unclosed <redacted>");
        let once = redact_quoted_text("path \"/tmp/data.csv\"");
        assert_eq!(redact_quoted_text(&once), once, "redaction must be idempotent");
    }

    #[test]
    fn append_find_and_mark_reported_advance_cursor_across_day_files() -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDirGuard::new("crash-notice-cursor-days")?;
        let day100 = 100 * SECS_PER_DAY + 42;
        let day101 = 101 * SECS_PER_DAY + 99;

        assert_eq!(find_unread(dir.path()), None);

        append_crash_entry(dir.path(), "0.1.0", day100, "panic reading \"/secret/file.csv\"");
        let first = find_unread(dir.path()).ok_or("expected unread report for day 100")?;
        assert_eq!(first.cursor.day, 100);
        assert_eq!(first.file_count, 1);
        assert!(!first.truncated);
        assert!(first.text.contains("=== CurveBook 0.1.0 (unix 8640042)"));
        assert!(first.text.contains("panic reading <redacted>"));
        assert!(!first.text.contains("/secret/file.csv"));

        mark_reported(dir.path(), first.cursor)?;
        assert_eq!(find_unread(dir.path()), None, "cursor should suppress already-reported bytes");

        // Appending a second entry on the same day should surface only the new bytes.
        append_crash_entry(dir.path(), "0.1.0", day100 + 10, "second same-day panic");
        let second = find_unread(dir.path()).ok_or("expected unread report for second same-day entry")?;
        assert_eq!(second.cursor.day, 100);
        assert!(second.cursor.byte_offset > first.cursor.byte_offset);
        assert!(second.text.contains("second same-day panic"));
        assert!(!second.text.contains("panic reading <redacted>"));
        mark_reported(dir.path(), second.cursor)?;

        // Appending on a newer day advances the cursor day.
        append_crash_entry(dir.path(), "0.1.0", day101, "next-day panic");
        let third = find_unread(dir.path()).ok_or("expected unread report for day 101")?;
        assert_eq!(third.cursor.day, 101);
        assert_eq!(third.file_count, 1);
        assert!(third.text.contains("next-day panic"));
        mark_reported(dir.path(), third.cursor)?;
        assert_eq!(find_unread(dir.path()), None);

        Ok(())
    }

    #[test]
    fn find_unread_bounds_file_count_tail_and_text_bytes() -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDirGuard::new("crash-notice-bounds")?;
        let logs = dir.path().join(LOGS_SUBDIR);
        std::fs::create_dir_all(&logs)?;

        // Write 9 daily logs (days 1..=9); only the 7 most recent (days 3..=9) should be scanned.
        for day in 1_u64..=9_u64 {
            std::fs::write(logs.join(crash_log_filename(day)), format!("day-{day}-marker\n"))?;
        }
        let report = find_unread(dir.path()).ok_or("expected report across recent files")?;
        assert_eq!(report.file_count, MAX_FILES);
        assert!(!report.text.contains("day-1-marker"));
        assert!(!report.text.contains("day-2-marker"));
        assert!(report.text.contains("day-3-marker"));
        assert!(report.text.contains("day-9-marker"));

        // Write an oversized single file (> MAX_TAIL_BYTES) to verify truncation and MAX_TEXT_BYTES cap.
        let dir2 = TempDirGuard::new("crash-notice-truncate")?;
        let logs2 = dir2.path().join(LOGS_SUBDIR);
        std::fs::create_dir_all(&logs2)?;
        let mut big = "A".repeat(MAX_TAIL_BYTES + 4096);
        big.push_str("\nTAIL_SENTINEL\n");
        std::fs::write(logs2.join(crash_log_filename(200)), big.as_bytes())?;

        let trunc = find_unread(dir2.path()).ok_or("expected truncated report")?;
        assert!(trunc.truncated);
        assert!(trunc.text.len() <= MAX_TEXT_BYTES);
        assert!(trunc.text.contains("TAIL_SENTINEL"));

        let excerpt = troubleshooting_excerpt(&trunc, 32);
        assert!(excerpt.chars().count() <= 32);
        assert!(excerpt.starts_with("... "));
        assert!(excerpt.contains("TAIL_SENTINEL"));

        Ok(())
    }

    #[test]
    fn corrupt_and_newer_version_cursors_are_handled_safely() -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDirGuard::new("crash-notice-cursor-versions")?;
        let logs = dir.path().join(LOGS_SUBDIR);
        std::fs::create_dir_all(&logs)?;
        std::fs::write(logs.join(crash_log_filename(50)), b"entry-50\n")?;

        // Corrupt JSON cursor is ignored so unread entries are still surfaced and can be repaired.
        std::fs::write(logs.join(CURSOR_FILE), b"{not valid json")?;
        let recovered = find_unread(dir.path()).ok_or("corrupt cursor should fall back to unread scan")?;
        assert!(recovered.text.contains("entry-50"));
        mark_reported(dir.path(), recovered.cursor)?;
        assert_eq!(find_unread(dir.path()), None);

        // Newer schema version cursor is never overwritten and suppresses older-client reads.
        std::fs::write(logs.join(CURSOR_FILE), br#"{"version": 99, "day": 1, "byte_offset": 0}"#)?;
        assert_eq!(find_unread(dir.path()), None);
        assert!(mark_reported(dir.path(), recovered.cursor).is_err());

        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_and_non_regular_entries_are_refused() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::symlink;

        let dir = TempDirGuard::new("crash-notice-symlinks")?;
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&outside)?;
        let victim = outside.join("victim.txt");
        std::fs::write(&victim, b"ORIGINAL_VICTIM")?;

        // 1. Symlink at <data_dir>/logs must be refused for both append and read.
        let data1 = dir.path().join("data1");
        std::fs::create_dir_all(&data1)?;
        symlink(&outside, data1.join(LOGS_SUBDIR))?;
        append_crash_entry(&data1, "0.1.0", 500 * SECS_PER_DAY, "should not write through logs symlink");
        assert!(!outside.join(crash_log_filename(500)).exists());
        assert_eq!(find_unread(&data1), None);

        // 2. Symlink at crash-<day>.log must be refused for append and ignored on read.
        let data2 = dir.path().join("data2");
        let logs2 = data2.join(LOGS_SUBDIR);
        std::fs::create_dir_all(&logs2)?;
        symlink(&victim, logs2.join(crash_log_filename(501)))?;
        append_crash_entry(&data2, "0.1.0", 501 * SECS_PER_DAY, "should not follow crash file symlink");
        assert_eq!(std::fs::read(&victim)?, b"ORIGINAL_VICTIM");
        assert_eq!(find_unread(&data2), None);

        // 3. Symlink at crash-cursor.json must be refused on mark_reported.
        let data3 = dir.path().join("data3");
        let logs3 = data3.join(LOGS_SUBDIR);
        std::fs::create_dir_all(&logs3)?;
        symlink(&victim, logs3.join(CURSOR_FILE))?;
        let res = mark_reported(&data3, CrashCursor { version: CURSOR_VERSION, day: 1, byte_offset: 10 });
        assert!(res.is_err(), "mark_reported must refuse symlink crash-cursor.json");
        assert_eq!(std::fs::read(&victim)?, b"ORIGINAL_VICTIM");

        Ok(())
    }

    #[test]
    fn huge_panic_line_is_capped_and_file_never_exceeds_max_bytes() -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDirGuard::new("crash-notice-entry-cap")?;
        let day = 300 * SECS_PER_DAY;
        // Multi-byte UTF-8 panic far larger than MAX_CRASH_LOG_FILE_BYTES (256 KiB).
        let huge = "λ".repeat(200_000);
        let sanitized = sanitize_crash_line(&huge);
        assert!(sanitized.len() <= MAX_CRASH_ENTRY_BYTES, "sanitized line exceeded cap: {}", sanitized.len());
        assert!(sanitized.ends_with(TRUNCATED_ENTRY_SUFFIX));

        append_crash_entry(dir.path(), "0.1.0", day, &huge);
        let log_path = dir.path().join(LOGS_SUBDIR).join(crash_log_filename(300));
        let first_len = std::fs::metadata(&log_path)?.len();
        assert!(first_len <= MAX_CRASH_LOG_FILE_BYTES, "single huge panic exceeded file cap: {first_len}");

        // Fill near the file cap and append again; total length must never exceed MAX_CRASH_LOG_FILE_BYTES.
        let near_cap = vec![b'x'; usize::try_from(MAX_CRASH_LOG_FILE_BYTES - 128).unwrap_or(0)];
        std::fs::write(&log_path, &near_cap)?;
        append_crash_entry(dir.path(), "0.1.0", day + 1, &"Z".repeat(4096));
        let final_len = std::fs::metadata(&log_path)?.len();
        assert!(final_len <= MAX_CRASH_LOG_FILE_BYTES, "near-cap append exceeded file cap: {final_len}");

        Ok(())
    }

    #[test]
    fn check_and_consume_prunes_old_daily_crash_logs_beyond_max_files() -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDirGuard::new("crash-notice-prune")?;
        let logs = dir.path().join(LOGS_SUBDIR);
        std::fs::create_dir_all(&logs)?;

        for day in 1_u64..=10_u64 {
            std::fs::write(logs.join(crash_log_filename(day)), format!("day-{day}-entry\n"))?;
        }
        // Non-crash files must remain untouched.
        std::fs::write(logs.join("unrelated.log"), b"keep-me")?;

        let notice = check_and_consume_unread_notice(dir.path());
        assert!(notice.is_some(), "expected unread notice for recent crash logs");
        for day in 1_u64..=3_u64 {
            assert!(!logs.join(crash_log_filename(day)).exists(), "day {day} should have been pruned");
        }
        for day in 4_u64..=10_u64 {
            assert!(logs.join(crash_log_filename(day)).is_file(), "day {day} should be retained");
        }
        assert!(logs.join("unrelated.log").is_file());

        // Even when there are no unread crashes, adding older stale logs still prunes on startup check.
        std::fs::write(logs.join(crash_log_filename(2)), b"old-stale\n")?;
        assert!(check_and_consume_unread_notice(dir.path()).is_none());
        assert!(!logs.join(crash_log_filename(2)).exists(), "stale log beyond MAX_FILES must be pruned even when cursor has no unread entries");

        // Newer-version cursor prevents pruning.
        std::fs::write(logs.join(CURSOR_FILE), br#"{"version": 99, "day": 10, "byte_offset": 0}"#)?;
        std::fs::write(logs.join(crash_log_filename(1)), b"newer-cursor-old-log\n")?;
        assert_eq!(prune_old_crash_logs(dir.path()), 0);
        assert!(logs.join(crash_log_filename(1)).is_file(), "newer cursor version must block pruning");

        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn prune_old_crash_logs_never_deletes_symlinks_or_counts_them_against_cap() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::symlink;

        let dir = TempDirGuard::new("crash-notice-prune-symlink")?;
        let logs = dir.path().join(LOGS_SUBDIR);
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&logs)?;
        std::fs::create_dir_all(&outside)?;
        let victim = outside.join("victim.log");
        std::fs::write(&victim, b"DO_NOT_DELETE")?;

        for day in 10_u64..=16_u64 {
            std::fs::write(logs.join(crash_log_filename(day)), format!("day-{day}\n"))?;
        }
        symlink(&victim, logs.join(crash_log_filename(1)))?;
        symlink(&victim, logs.join(crash_log_filename(99)))?;

        assert_eq!(prune_old_crash_logs(dir.path()), 0, "symlinks must not be pruned or push regular files out of MAX_FILES");
        assert!(logs.join(crash_log_filename(1)).symlink_metadata()?.file_type().is_symlink());
        assert!(logs.join(crash_log_filename(99)).symlink_metadata()?.file_type().is_symlink());
        assert!(logs.join(crash_log_filename(10)).is_file());
        assert_eq!(std::fs::read(&victim)?, b"DO_NOT_DELETE");

        Ok(())
    }
}
