//! Best-effort startup diagnostic log and native panic hook for detached-console hosts.
//!
//! Under `#![windows_subsystem = "windows"]` (and GUI app bundles), `stderr` is detached, so
//! startup errors, GPU backend failures, and unexpected panics would otherwise vanish silently.
//! This module appends timestamped single-line records to `<data_dir>/startup.log` with a
//! bounded size cap (`256 KiB`, rotating to `startup.log.1`) via a confined directory handle
//! that refuses symlink/non-regular targets, and installs a panic hook that logs to both the file
//! and `stderr` while reserving native error dialogs strictly for uncaught main-thread panics.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use curvebook_platform::ConfinedDir;
use curvebook_platform::sync::Mutex;

/// Maximum log file size in bytes before rotating to `<path>.1` (`256 KiB`).
const MAX_LOG_BYTES: u64 = 256 * 1024;

/// Maximum number of pre-initialization `log::` records buffered before [`init_startup_log`].
const EARLY_BUFFER_CAPACITY: usize = 64;

/// Maximum number of target directives parsed from `RUST_LOG`.
const MAX_FILTER_DIRECTIVES: usize = 64;

/// Maximum byte length of a single formatted `log::` bridge message before truncation (`4 KiB`).
const MAX_BRIDGE_MESSAGE_BYTES: usize = 4 * 1024;

const TRUNCATED_SUFFIX: &str = " [truncated]";

#[derive(Debug, Clone)]
struct BufferedEntry {
    ts_ms: u128,
    category: &'static str,
    message: String,
}

#[derive(Debug)]
enum LogSinkState {
    Buffering { entries: VecDeque<BufferedEntry>, dropped: usize },
    Initialized(PathBuf),
    Disabled,
}

impl LogSinkState {
    const fn buffering() -> Self {
        Self::Buffering { entries: VecDeque::new(), dropped: 0 }
    }
}

static LOG_STATE: OnceLock<Mutex<LogSinkState>> = OnceLock::new();
static GLOBAL_LOG_FILTER: OnceLock<LogFilter> = OnceLock::new();
static GLOBAL_LOG_BRIDGE: GlobalLogBridge = GlobalLogBridge;
static PANIC_DIALOG_SHOWN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static LAST_THREAD_PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
    static IN_LOG_BRIDGE: Cell<bool> = const { Cell::new(false) };
}

fn log_state() -> &'static Mutex<LogSinkState> {
    LOG_STATE.get_or_init(|| Mutex::named("startup_log", LogSinkState::buffering()))
}

fn now_epoch_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

fn sanitize_single_line(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_was_space = false;
    for ch in input.chars() {
        if ch == '\r' || ch == '\n' || ch == '\t' {
            if !prev_was_space {
                out.push(' ');
                prev_was_space = true;
            }
        } else if !ch.is_control() {
            out.push(ch);
            prev_was_space = false;
        }
    }
    out.trim().to_owned()
}

fn create_dir_all_private_best_effort(parent: &Path) -> Option<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(parent).ok()
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(parent).ok()
    }
}

/// Open `parent` as a [`ConfinedDir`] after ensuring `parent` itself is not a symlink or
/// non-directory, without rewriting shared system ACLs (such as `%LOCALAPPDATA%` on Windows;
/// `CB-311`).
fn open_safe_log_dir(parent: &Path) -> Option<ConfinedDir> {
    if parent.as_os_str().is_empty() {
        return None;
    }
    match std::fs::symlink_metadata(parent) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return None;
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut cursor = parent;
            while let Some(anc) = cursor.parent() {
                if anc.as_os_str().is_empty() {
                    break;
                }
                match std::fs::symlink_metadata(anc) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            // Allow valid OS root/system symlinks (such as `/var` -> `/private/var`),
                            // while refusing broken symlink ancestors.
                            if std::fs::metadata(anc).is_err() {
                                return None;
                            }
                        } else if !meta.file_type().is_dir() {
                            return None;
                        }
                        break;
                    }
                    Err(anc_err) if anc_err.kind() == std::io::ErrorKind::NotFound => {
                        cursor = anc;
                    }
                    Err(_) => return None,
                }
            }
            create_dir_all_private_best_effort(parent)?;
            let created_meta = std::fs::symlink_metadata(parent).ok()?;
            if created_meta.file_type().is_symlink() || !created_meta.file_type().is_dir() {
                return None;
            }
        }
        Err(_) => return None,
    }
    ConfinedDir::open_ambient(parent).ok()
}

fn append_line_best_effort(path: &Path, category: &str, message: &str) {
    append_line_with_ts_best_effort(path, now_epoch_ms(), category, message);
}

fn append_line_with_ts_best_effort(path: &Path, ts: u128, category: &str, message: &str) {
    let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return;
    };
    let Some(file_name) = path.file_name().filter(|n| !n.is_empty()) else {
        return;
    };
    let Some(dir) = open_safe_log_dir(parent) else {
        return;
    };
    let file_rel = Path::new(file_name);
    let mut rotated_os = OsString::from(file_name);
    rotated_os.push(".1");
    let rotated_rel = PathBuf::from(rotated_os);

    match dir.symlink_metadata_if_exists(file_rel) {
        Ok(Some(meta)) => {
            if meta.is_symlink || !meta.is_file {
                return;
            }
            if meta.len > MAX_LOG_BYTES {
                match dir.symlink_metadata_if_exists(&rotated_rel) {
                    Ok(Some(rot_meta)) => {
                        if rot_meta.is_symlink || !rot_meta.is_file {
                            return;
                        }
                        let _ = dir.remove_file(&rotated_rel);
                    }
                    Ok(None) => {}
                    Err(_) => return,
                }
                if dir.rename_entry(file_rel, &rotated_rel).is_err() {
                    let _ = dir.remove_file(file_rel);
                }
            }
        }
        Ok(None) => {}
        Err(_) => return,
    }

    let cat = sanitize_single_line(category);
    let msg = sanitize_single_line(message);
    if let Ok(mut file) = dir.open_regular_file_append(file_rel) {
        let _ = writeln!(file, "[{ts}] [{cat}] {msg}");
    }
}

/// Configure the process-wide startup diagnostic log path, creating its parent directory
/// best-effort, writing a startup header line with CurveBook version, OS, and architecture,
/// and flushing any early `log::` records buffered prior to initialization.
pub fn init_startup_log(path: PathBuf) {
    let header = format!("CurveBook {} starting (os={}, arch={})", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);

    if let Ok(mut guard) = log_state().lock_or_recover() {
        append_line_best_effort(&path, "startup", &header);
        let prev = std::mem::replace(&mut *guard, LogSinkState::Initialized(path));
        if let LogSinkState::Initialized(ref active_path) = *guard
            && let LogSinkState::Buffering { entries, dropped } = prev
        {
            if dropped > 0 {
                let notice = format!("dropped {dropped} early log record(s) before startup.log initialized");
                append_line_best_effort(active_path, "log.bridge", &notice);
            }
            for entry in entries {
                append_line_with_ts_best_effort(active_path, entry.ts_ms, entry.category, &entry.message);
            }
        }
    }
}

/// Discard any buffered pre-initialization `log::` records and disable further early buffering
/// when `startup.log` will not be initialized (for example under `CURVEBOOK_NO_PREFS=1` or
/// `--headless-once`).
pub fn disable_early_buffering() {
    if let Ok(mut guard) = log_state().lock_or_recover()
        && matches!(*guard, LogSinkState::Buffering { .. })
    {
        *guard = LogSinkState::Disabled;
    }
}

/// Return the parent directory of the configured startup log, or `None` when
/// [`init_startup_log`] has not been called (for example under `CURVEBOOK_NO_PREFS=1`,
/// `--headless-once`, or unit tests).
#[must_use]
pub fn log_dir() -> Option<PathBuf> {
    let guard = log_state().lock_or_recover().ok()?;
    let LogSinkState::Initialized(ref path) = *guard else {
        return None;
    };
    let parent = path.parent()?;
    (!parent.as_os_str().is_empty()).then(|| parent.to_path_buf())
}

/// Append a single timestamped diagnostic line `[<epoch_ms>] [<category>] <message>` to the
/// configured startup log.
///
/// Best-effort: rotates to `<path>.1` when the current file exceeds 256 KiB, refuses symlinks and
/// non-regular targets, ignores I/O or lock errors, never panics, and is a no-op when
/// [`init_startup_log`] has not been called.
pub fn log_line(category: &str, message: &str) {
    let Ok(guard) = log_state().lock_or_recover() else {
        return;
    };
    let LogSinkState::Initialized(ref path) = *guard else {
        return;
    };
    append_line_best_effort(path, category, message);
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TargetDirective {
    prefix: String,
    wildcard_suffix: bool,
    level: log::LevelFilter,
}

impl TargetDirective {
    fn matches(&self, target: &str) -> bool {
        if self.wildcard_suffix {
            target.starts_with(&self.prefix)
        } else {
            target == self.prefix || target.strip_prefix(&self.prefix).is_some_and(|rest| rest.starts_with("::"))
        }
    }

    fn specificity(&self) -> usize {
        self.prefix.len()
    }
}

/// Lightweight `RUST_LOG`-compatible level and target-prefix filter for the `log::` bridge.
///
/// Defaults all targets (including chatty graphics/windowing crates such as `wgpu`, `naga`,
/// `eframe`, `egui`, `winit`, and `muda`) to [`log::LevelFilter::Warn`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFilter {
    default_level: log::LevelFilter,
    directives: Vec<TargetDirective>,
}

impl Default for LogFilter {
    fn default() -> Self {
        Self { default_level: log::LevelFilter::Warn, directives: Vec::new() }
    }
}

fn parse_level_filter(raw: &str) -> Option<log::LevelFilter> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("off") {
        Some(log::LevelFilter::Off)
    } else if trimmed.eq_ignore_ascii_case("error") {
        Some(log::LevelFilter::Error)
    } else if trimmed.eq_ignore_ascii_case("warn") {
        Some(log::LevelFilter::Warn)
    } else if trimmed.eq_ignore_ascii_case("info") {
        Some(log::LevelFilter::Info)
    } else if trimmed.eq_ignore_ascii_case("debug") {
        Some(log::LevelFilter::Debug)
    } else if trimmed.eq_ignore_ascii_case("trace") {
        Some(log::LevelFilter::Trace)
    } else {
        None
    }
}

impl LogFilter {
    /// Parse a `RUST_LOG` specification into a [`LogFilter`].
    ///
    /// Supports bare global levels (`off`, `error`, `warn`, `info`, `debug`, `trace`) and
    /// comma-separated `target=level` prefix filters (including trailing `*` wildcards such as
    /// `wgpu*=debug`). Unrecognized or malformed directives are ignored safely so invalid
    /// `RUST_LOG` values never panic and fall back to [`log::LevelFilter::Warn`].
    #[must_use]
    pub fn from_rust_log(spec: Option<&str>) -> Self {
        let mut filter = Self::default();
        let Some(raw) = spec else {
            return filter;
        };
        for part in raw.split(',') {
            let token = part.trim();
            if token.is_empty() {
                continue;
            }
            if let Some((target_raw, level_raw)) = token.split_once('=') {
                let target = target_raw.trim();
                let Some(level) = parse_level_filter(level_raw) else {
                    continue;
                };
                if target.is_empty() {
                    continue;
                }
                if target == "*" {
                    filter.default_level = level;
                    continue;
                }
                let (prefix, wildcard_suffix) = match target.strip_suffix('*') {
                    Some(stripped) => (stripped, true),
                    None => (target, false),
                };
                if prefix.is_empty() {
                    continue;
                }
                if let Some(existing) = filter.directives.iter_mut().find(|d| d.prefix == prefix && d.wildcard_suffix == wildcard_suffix) {
                    existing.level = level;
                } else if filter.directives.len() < MAX_FILTER_DIRECTIVES {
                    filter.directives.push(TargetDirective { prefix: prefix.to_owned(), wildcard_suffix, level });
                }
            } else if let Some(level) = parse_level_filter(token) {
                filter.default_level = level;
            }
        }
        filter
    }

    /// Return the highest [`log::LevelFilter`] that can pass any directive in this filter.
    #[must_use]
    pub fn max_level(&self) -> log::LevelFilter {
        self.directives.iter().fold(self.default_level, |acc, directive| acc.max(directive.level))
    }

    /// Return `true` if a record with `target` and `level` should be forwarded to `startup.log`.
    #[must_use]
    pub fn enabled(&self, target: &str, level: log::Level) -> bool {
        let mut best: Option<(usize, log::LevelFilter)> = None;
        for directive in &self.directives {
            if directive.matches(target) {
                let spec = directive.specificity();
                if best.is_none_or(|(best_spec, _)| spec >= best_spec) {
                    best = Some((spec, directive.level));
                }
            }
        }
        let effective = best.map_or(self.default_level, |(_, lvl)| lvl);
        level <= effective
    }
}

struct ReentrancyGuard;

impl ReentrancyGuard {
    fn try_enter() -> Option<Self> {
        IN_LOG_BRIDGE.with(|flag| {
            if flag.get() {
                None
            } else {
                flag.set(true);
                Some(Self)
            }
        })
    }
}

impl Drop for ReentrancyGuard {
    fn drop(&mut self) {
        IN_LOG_BRIDGE.with(|flag| flag.set(false));
    }
}

const fn category_for_level(level: log::Level) -> &'static str {
    match level {
        log::Level::Error => "log.error",
        log::Level::Warn => "log.warn",
        log::Level::Info => "log.info",
        log::Level::Debug => "log.debug",
        log::Level::Trace => "log.trace",
    }
}

fn truncate_bridge_message(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let body_budget = max_bytes.saturating_sub(TRUNCATED_SUFFIX.len());
    let mut end = body_budget.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let prefix = text.get(..end).unwrap_or("").trim_end();
    let mut out = String::with_capacity(prefix.len().saturating_add(TRUNCATED_SUFFIX.len()));
    out.push_str(prefix);
    out.push_str(TRUNCATED_SUFFIX);
    out
}

fn format_bridge_message(target: &str, raw_args: &str) -> String {
    let clean_target = sanitize_single_line(&crate::crash_notice::redact_quoted_text(target));
    let clean_msg = sanitize_single_line(&crate::crash_notice::redact_quoted_text(raw_args));
    let combined = if clean_target.is_empty() { clean_msg } else { format!("{clean_target}: {clean_msg}") };
    truncate_bridge_message(&combined, MAX_BRIDGE_MESSAGE_BYTES)
}

fn emit_bridge_record(category: &'static str, message: String) {
    let Ok(mut guard) = log_state().lock_or_recover() else {
        return;
    };
    match *guard {
        LogSinkState::Initialized(ref path) => {
            append_line_best_effort(path, category, &message);
        }
        LogSinkState::Buffering { ref mut entries, ref mut dropped } => {
            if entries.len() >= EARLY_BUFFER_CAPACITY {
                let _ = entries.pop_front();
                *dropped = dropped.saturating_add(1);
            }
            entries.push_back(BufferedEntry { ts_ms: now_epoch_ms(), category, message });
        }
        LogSinkState::Disabled => {}
    }
}

fn log_record_with_filter(filter: &LogFilter, record: &log::Record<'_>) {
    if !filter.enabled(record.target(), record.level()) {
        return;
    }
    let Some(_reentrancy) = ReentrancyGuard::try_enter() else {
        return;
    };
    let raw = format!("{}", record.args());
    let formatted = format_bridge_message(record.target(), &raw);
    emit_bridge_record(category_for_level(record.level()), formatted);
}

struct GlobalLogBridge;

impl log::Log for GlobalLogBridge {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        let filter = GLOBAL_LOG_FILTER.get_or_init(LogFilter::default);
        filter.enabled(metadata.target(), metadata.level())
    }

    fn log(&self, record: &log::Record<'_>) {
        let filter = GLOBAL_LOG_FILTER.get_or_init(LogFilter::default);
        log_record_with_filter(filter, record);
    }

    fn flush(&self) {}
}

/// Install the process-wide `log::Log` bridge forwarding third-party `log::warn!` / `log::error!`
/// diagnostics (and any `RUST_LOG` overrides) into `startup.log`.
///
/// Safe to call before [`init_startup_log`]: early records are buffered in a bounded ring and
/// flushed once `startup.log` initializes (or discarded if [`disable_early_buffering`] is called).
/// If another global logger was already installed, this call is a no-op.
pub fn install_log_bridge() {
    let filter = GLOBAL_LOG_FILTER.get_or_init(|| {
        let env_spec = std::env::var("RUST_LOG").ok();
        LogFilter::from_rust_log(env_spec.as_deref())
    });
    if log::set_logger(&GLOBAL_LOG_BRIDGE).is_ok() {
        log::set_max_level(filter.max_level());
    }
}

/// Format a [`std::panic::PanicHookInfo`] payload and source location into a single-line message
/// without panicking.
#[must_use]
pub fn format_panic_message(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
        *s
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.as_str()
    } else {
        "non-string panic payload"
    };
    let clean_payload = sanitize_single_line(payload);
    match info.location() {
        Some(loc) => format!("{clean_payload} (at {}:{}:{})", loc.file(), loc.line(), loc.column()),
        None => format!("{clean_payload} (at unknown location)"),
    }
}

/// Format a caught `std::panic::catch_unwind` payload when the panic hook did not record a
/// location-bearing message on the current thread.
#[must_use]
pub fn format_caught_panic_payload(payload: &(dyn std::any::Any + Send)) -> String {
    let raw = if let Some(s) = payload.downcast_ref::<&str>() {
        *s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.as_str()
    } else {
        "non-string panic payload"
    };
    format!("{} (at unknown location)", sanitize_single_line(raw))
}

/// Take the most recent formatted panic message captured on the current thread by
/// [`install_panic_hook`].
#[must_use]
pub fn take_last_thread_panic_message() -> Option<String> {
    LAST_THREAD_PANIC.with(|slot| slot.try_borrow_mut().ok().and_then(|mut guard| guard.take()))
}

/// Redact quoted spans (user file paths, cell contents) before writing a panic line to `startup.log`.
fn format_panic_log_line(raw_msg: &str) -> String {
    crate::crash_notice::redact_quoted_text(raw_msg)
}

/// Install a process-wide panic hook that records formatted panics to the startup log, `stderr`,
/// and a thread-local slot without opening UI dialogs from background threads or caught unwinds
/// (`CB-291`).
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format_panic_message(info);
        let redacted = format_panic_log_line(&msg);
        log_line("panic", &redacted);
        if let Some(data_dir) = log_dir() {
            crate::crash_notice::append_crash_entry(&data_dir, env!("CARGO_PKG_VERSION"), crate::crash_notice::unix_secs_now(), &msg);
        }
        eprintln!("curvebook panic: {msg}");
        LAST_THREAD_PANIC.with(|slot| {
            if let Ok(mut guard) = slot.try_borrow_mut() {
                *guard = Some(msg);
            }
        });
    }));
}

/// Execute `run` inside `catch_unwind` on the main thread and invoke `present_dialog` at most once
/// if an uncaught panic escapes `run` while `show_dialog` is `true` (`CB-291`).
///
/// Panics caught inside `run` (such as guarded engine execution) and panics on background threads
/// are logged by [`install_panic_hook`] without invoking `present_dialog`.
///
/// # Errors
/// Returns the formatted panic message if an uncaught panic escaped `run`.
pub fn run_main_guarded_with_dialog<T>(show_dialog: bool, run: impl FnOnce() -> T, present_dialog: impl FnOnce(&str)) -> Result<T, String> {
    let _ = take_last_thread_panic_message();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(value) => {
            let _ = take_last_thread_panic_message();
            Ok(value)
        }
        Err(payload) => {
            let msg = take_last_thread_panic_message().unwrap_or_else(|| format_caught_panic_payload(payload.as_ref()));
            if show_dialog && !PANIC_DIALOG_SHOWN.swap(true, Ordering::AcqRel) {
                present_dialog(&msg);
            }
            Err(msg)
        }
    }
}

/// Show the native fatal-error dialog on the main thread for an uncaught panic (`CB-291`).
pub fn show_native_panic_dialog(msg: &str) {
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("CurveBook Unexpected Error")
        .set_description(format!("CurveBook encountered an unexpected error and must close:\n\n{msg}"))
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;

    use super::*;

    static TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    static DIR_SEQ: AtomicU64 = AtomicU64::new(1);

    fn lock_test() -> curvebook_platform::sync::MutexGuard<'static, ()> {
        TEST_LOCK.get_or_init(|| Mutex::named("startup_log_tests", ())).lock_or_recover().expect("test lock")
    }

    fn clear_startup_log() {
        if let Ok(mut guard) = log_state().lock_or_recover() {
            *guard = LogSinkState::buffering();
        }
    }

    struct TempTestDir(PathBuf);

    impl TempTestDir {
        fn new(tag: &str) -> Self {
            let seq = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            let path = std::env::temp_dir().join(format!("cb-startup-log-{tag}-{}-{seq}-{nanos}", std::process::id()));
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempTestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn log_line_is_noop_when_uninitialized() {
        let _guard = lock_test();
        clear_startup_log();

        // Must not panic or create any files.
        assert_eq!(log_dir(), None);
        log_line("startup", "should be ignored when uninitialized");
    }

    #[test]
    fn init_and_log_line_create_parent_dirs_and_format_single_lines() -> Result<(), Box<dyn std::error::Error>> {
        let _guard = lock_test();
        clear_startup_log();

        let dir = TempTestDir::new("basic");
        let log_path = dir.path().join("nested").join("data").join("startup.log");
        assert!(!log_path.exists());

        init_startup_log(log_path.clone());
        assert_eq!(log_dir(), log_path.parent().map(Path::to_path_buf));
        log_line("gpu", "line one\nline two\r\n\tline three");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let parent_mode = std::fs::metadata(log_path.parent().expect("parent dir"))?.permissions().mode() & 0o777;
            assert_eq!(parent_mode & 0o077, 0, "parent dir should be private (0o700), got {parent_mode:04o}");
        }

        let contents = std::fs::read_to_string(&log_path)?;
        let lines: Vec<&str> = contents.lines().collect();
        assert_eq!(lines.len(), 2, "expected startup header + 1 log line, got:\n{contents}");

        let header = lines.first().copied().unwrap_or("");
        assert!(header.contains("[startup]"), "header missing [startup]: {header}");
        assert!(header.contains(env!("CARGO_PKG_VERSION")), "header missing version: {header}");
        assert!(header.contains(std::env::consts::OS), "header missing OS: {header}");
        assert!(header.contains(std::env::consts::ARCH), "header missing arch: {header}");

        let second = lines.get(1).copied().unwrap_or("");
        assert!(second.starts_with('['), "line should start with timestamp bracket: {second}");
        assert!(second.contains("] [gpu] line one line two line three"), "unexpected sanitized line: {second}");

        clear_startup_log();
        Ok(())
    }

    #[test]
    fn log_line_rotates_when_file_exceeds_256_kib() -> Result<(), Box<dyn std::error::Error>> {
        let _guard = lock_test();
        clear_startup_log();

        let dir = TempTestDir::new("rotate");
        let log_path = dir.path().join("startup.log");
        let rotated_path = dir.path().join("startup.log.1");

        init_startup_log(log_path.clone());

        // Grow startup.log past MAX_LOG_BYTES (256 KiB).
        let oversized = vec![b'x'; usize::try_from(MAX_LOG_BYTES)? + 1024];
        std::fs::write(&log_path, &oversized)?;
        assert!(std::fs::metadata(&log_path)?.len() > MAX_LOG_BYTES);

        log_line("after_rotate", "fresh entry");

        assert!(rotated_path.exists(), "expected rotated startup.log.1 to exist");
        assert_eq!(std::fs::metadata(&rotated_path)?.len(), u64::try_from(oversized.len())?);

        let fresh = std::fs::read_to_string(&log_path)?;
        assert!(fresh.contains("[after_rotate] fresh entry"), "fresh log missing post-rotation line: {fresh}");
        assert!(fresh.len() < 512, "fresh log should be small after rotation, got {} bytes", fresh.len());

        clear_startup_log();
        Ok(())
    }

    #[test]
    fn format_panic_message_extracts_str_string_and_location() {
        let _guard = lock_test();
        let captured = std::sync::Arc::new(Mutex::named("panic_capture", Vec::<String>::new()));

        let prev_hook = std::panic::take_hook();
        let cap_clone = std::sync::Arc::clone(&captured);
        std::panic::set_hook(Box::new(move |info| {
            let formatted = format_panic_message(info);
            if let Ok(mut list) = cap_clone.lock_or_recover() {
                list.push(formatted);
            }
        }));

        let _ = std::panic::catch_unwind(|| {
            panic!("static str panic\nwith newline");
        });
        let _ = std::panic::catch_unwind(|| {
            panic!("owned string panic {}", 42);
        });
        let _ = std::panic::catch_unwind(|| {
            std::panic::panic_any(12345_u32);
        });

        std::panic::set_hook(prev_hook);

        let messages = captured.lock_or_recover().expect("captured lock").clone();
        assert_eq!(messages.len(), 3);
        assert!(messages.first().is_some_and(|m| m.contains("static str panic with newline") && m.contains("startup_log.rs:")));
        assert!(messages.get(1).is_some_and(|m| m.contains("owned string panic 42") && m.contains("startup_log.rs:")));
        assert!(messages.get(2).is_some_and(|m| m.contains("non-string panic payload") && m.contains("startup_log.rs:")));
    }

    #[test]
    fn startup_log_refuses_symlinks_and_writes_private_log_mode() -> Result<(), Box<dyn std::error::Error>> {
        let _guard = lock_test();
        clear_startup_log();

        let dir = TempTestDir::new("symlinks");
        let safe_dir = dir.path().join("safe");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&safe_dir)?;
        std::fs::create_dir_all(&outside)?;
        let victim = outside.join("victim.txt");
        std::fs::write(&victim, b"ORIGINAL_VICTIM")?;

        // 1. Fresh log file gets private 0o600 permissions on Unix.
        let regular_log = safe_dir.join("startup.log");
        init_startup_log(regular_log.clone());
        log_line("check", "regular write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::symlink_metadata(&regular_log)?.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "startup.log must be 0o600, got {mode:04o}");
        }

        // 2. Symlink at startup.log, startup.log.1, and parent directory must all be refused.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            // 2a. Pre-created symlink at startup.log must not write to victim.
            let sym_log_dir = dir.path().join("sym-log");
            std::fs::create_dir_all(&sym_log_dir)?;
            let sym_log = sym_log_dir.join("startup.log");
            symlink(&victim, &sym_log)?;
            init_startup_log(sym_log);
            log_line("attack", "should not follow startup.log symlink");
            assert_eq!(std::fs::read(&victim)?, b"ORIGINAL_VICTIM");

            // 2b. Oversized startup.log with symlink at startup.log.1 must refuse rotation without
            // unlinking or overwriting the symlink target.
            let sym_rot_dir = dir.path().join("sym-rot");
            std::fs::create_dir_all(&sym_rot_dir)?;
            let oversized_log = sym_rot_dir.join("startup.log");
            let oversized = vec![b'y'; usize::try_from(MAX_LOG_BYTES)? + 512];
            std::fs::write(&oversized_log, &oversized)?;
            let sym_rot = sym_rot_dir.join("startup.log.1");
            symlink(&victim, &sym_rot)?;
            init_startup_log(oversized_log.clone());
            log_line("attack", "should not rotate onto startup.log.1 symlink");
            assert!(std::fs::symlink_metadata(&sym_rot)?.file_type().is_symlink(), "startup.log.1 symlink must remain untouched");
            assert_eq!(std::fs::read(&victim)?, b"ORIGINAL_VICTIM");
            assert_eq!(std::fs::metadata(&oversized_log)?.len(), u64::try_from(oversized.len())?);

            // 2c. Symlink parent directory must be refused.
            let sym_parent = dir.path().join("sym-parent");
            symlink(&outside, &sym_parent)?;
            let through_sym_parent = sym_parent.join("startup.log");
            init_startup_log(through_sym_parent);
            log_line("attack", "should not traverse symlink parent dir");
            assert!(!outside.join("startup.log").exists());
        }

        clear_startup_log();
        Ok(())
    }

    #[test]
    fn panic_hook_and_main_guard_skip_dialog_for_caught_and_background_panics() -> Result<(), Box<dyn std::error::Error>> {
        let _guard = lock_test();
        clear_startup_log();
        PANIC_DIALOG_SHOWN.store(false, Ordering::Release);

        let dir = TempTestDir::new("panic-guard");
        let log_path = dir.path().join("startup.log");
        init_startup_log(log_path.clone());

        let prev_hook = std::panic::take_hook();
        install_panic_hook();

        let dialog_calls = std::sync::atomic::AtomicUsize::new(0);

        // 1. Caught panic inside `run` (like engine::guard::run_guarded) must log but never fire dialog.
        let caught_res = run_main_guarded_with_dialog(
            true,
            || {
                let inner = std::panic::catch_unwind(|| {
                    panic!("guarded inner panic");
                });
                assert!(inner.is_err());
                42_u32
            },
            |_| {
                dialog_calls.fetch_add(1, Ordering::AcqRel);
            },
        );
        assert_eq!(caught_res, Ok(42));
        assert_eq!(dialog_calls.load(Ordering::Acquire), 0, "caught panic must never show dialog");

        // 2. Background thread panic must log without firing any dialog on the background thread.
        let bg = std::thread::spawn(|| {
            panic!("background worker panic");
        });
        assert!(bg.join().is_err());
        assert_eq!(dialog_calls.load(Ordering::Acquire), 0, "background thread panic must never show dialog");

        // 3. Uncaught main-thread panic with show_dialog=false does not fire dialog.
        let headless_err = run_main_guarded_with_dialog(
            false,
            || -> () {
                panic!("headless main panic");
            },
            |_| {
                dialog_calls.fetch_add(1, Ordering::AcqRel);
            },
        )
        .expect_err("uncaught panic must return Err");
        assert!(headless_err.contains("headless main panic") && headless_err.contains("startup_log.rs:"));
        assert_eq!(dialog_calls.load(Ordering::Acquire), 0);

        // 4. Uncaught main-thread panic with show_dialog=true invokes dialog strictly once.
        let mut shown_msg = String::new();
        let shown_err = run_main_guarded_with_dialog(
            true,
            || -> () {
                panic!("uncaught main boom");
            },
            |msg| {
                dialog_calls.fetch_add(1, Ordering::AcqRel);
                shown_msg = msg.to_owned();
            },
        )
        .expect_err("uncaught panic must return Err");
        assert!(shown_err.contains("uncaught main boom") && shown_err.contains("startup_log.rs:"));
        assert_eq!(shown_msg, shown_err);
        assert_eq!(dialog_calls.load(Ordering::Acquire), 1);

        // 5. One-shot guard suppresses any second dialog invocation.
        let _ = run_main_guarded_with_dialog(
            true,
            || -> () {
                panic!("second main boom");
            },
            |_| {
                dialog_calls.fetch_add(1, Ordering::AcqRel);
            },
        );
        assert_eq!(dialog_calls.load(Ordering::Acquire), 1);

        std::panic::set_hook(prev_hook);
        PANIC_DIALOG_SHOWN.store(false, Ordering::Release);

        let contents = std::fs::read_to_string(&log_path)?;
        assert!(contents.contains("guarded inner panic"), "caught panic should still be logged");
        assert!(contents.contains("background worker panic"), "background panic should still be logged");
        assert!(contents.contains("uncaught main boom"), "uncaught main panic should be logged");

        let unread = crate::crash_notice::find_unread(dir.path()).ok_or("expected unread crash log from panic hook")?;
        assert!(unread.text.contains("=== CurveBook "), "crash log should include structured header");
        assert!(unread.text.contains("uncaught main boom"), "crash log should include panic payload");

        clear_startup_log();
        Ok(())
    }

    #[test]
    fn format_panic_log_line_redacts_quoted_paths_and_data() {
        let raw = r#"failed opening "/srv/lab/secret_patient_study.curvebook" with cell "Patient-42""#;
        let redacted = format_panic_log_line(raw);
        assert!(!redacted.contains("secret_patient_study"), "double-quoted path must be redacted: {redacted}");
        assert!(!redacted.contains("Patient-42"), "double-quoted cell data must be redacted: {redacted}");
        assert_eq!(redacted, "failed opening <redacted> with cell <redacted>");
    }

    fn emit_test_record(filter: &LogFilter, level: log::Level, target: &str, args: std::fmt::Arguments<'_>) {
        let record = log::Record::builder().level(level).target(target).args(args).build();
        log_record_with_filter(filter, &record);
    }

    #[test]
    fn log_filter_defaults_third_party_crates_to_warn() {
        let filter = LogFilter::from_rust_log(None);
        assert_eq!(filter.max_level(), log::LevelFilter::Warn);
        for target in ["wgpu", "wgpu_core::instance", "naga::front", "eframe::native", "egui::context", "winit::platform", "muda"] {
            assert!(filter.enabled(target, log::Level::Error), "{target} error should be enabled");
            assert!(filter.enabled(target, log::Level::Warn), "{target} warn should be enabled");
            assert!(!filter.enabled(target, log::Level::Info), "{target} info should be dropped by default");
            assert!(!filter.enabled(target, log::Level::Debug), "{target} debug should be dropped by default");
            assert!(!filter.enabled(target, log::Level::Trace), "{target} trace should be dropped by default");
        }
    }

    #[test]
    fn log_filter_honors_rust_log_overrides_specificity_wildcards_and_invalid_directives() {
        let filter = LogFilter::from_rust_log(Some("warn,wgpu=error,wgpu::hal=debug,naga*=info,curvebook=trace,bogus,bad=notalevel,=info,"));
        assert_eq!(filter.max_level(), log::LevelFilter::Trace);

        // `wgpu=error` drops warn for `wgpu::backend`, but more specific `wgpu::hal=debug` wins for `wgpu::hal::vulkan`.
        assert!(filter.enabled("wgpu::backend", log::Level::Error));
        assert!(!filter.enabled("wgpu::backend", log::Level::Warn));
        assert!(filter.enabled("wgpu::hal::vulkan", log::Level::Debug));
        assert!(!filter.enabled("wgpu::hal::vulkan", log::Level::Trace));
        // `::` boundary prevents `wgpu` from accidentally matching `wgpu_core`.
        assert!(filter.enabled("wgpu_core::device", log::Level::Warn));
        assert!(!filter.enabled("wgpu_core::device", log::Level::Info));
        // Trailing `*` wildcard matches sibling prefixes (`naga` and `naga_oil`).
        assert!(filter.enabled("naga::front", log::Level::Info));
        assert!(filter.enabled("naga_oil::compose", log::Level::Info));
        assert!(!filter.enabled("naga_oil::compose", log::Level::Debug));
        // `curvebook=trace` enables all levels for curvebook modules.
        assert!(filter.enabled("curvebook::gui_window", log::Level::Trace));

        // Completely invalid RUST_LOG falls back cleanly to Warn without panicking.
        let invalid = LogFilter::from_rust_log(Some("not_a_level,foo=bar,=warn,,"));
        assert_eq!(invalid.max_level(), log::LevelFilter::Warn);
        assert!(invalid.enabled("wgpu", log::Level::Warn));
        assert!(!invalid.enabled("wgpu", log::Level::Info));

        // `off` suppresses everything.
        let off = LogFilter::from_rust_log(Some("off"));
        assert_eq!(off.max_level(), log::LevelFilter::Off);
        assert!(!off.enabled("wgpu", log::Level::Error));
    }

    #[test]
    fn early_log_records_buffer_evict_oldest_and_flush_on_init() -> Result<(), Box<dyn std::error::Error>> {
        let _guard = lock_test();
        clear_startup_log();

        let filter = LogFilter::from_rust_log(None);
        // Emit more than EARLY_BUFFER_CAPACITY records before init_startup_log.
        let total = EARLY_BUFFER_CAPACITY + 10;
        for idx in 0..total {
            emit_test_record(&filter, log::Level::Warn, "wgpu_core::instance", format_args!("early-entry-{idx}"));
        }
        // Info record is filtered out and does not consume buffer capacity.
        emit_test_record(&filter, log::Level::Info, "wgpu_core::instance", format_args!("dropped-info"));

        let dir = TempTestDir::new("early-buffer");
        let log_path = dir.path().join("startup.log");
        init_startup_log(log_path.clone());

        // Subsequent record writes directly after initialization.
        emit_test_record(&filter, log::Level::Error, "eframe::native", format_args!("post-init-error"));

        let contents = std::fs::read_to_string(&log_path)?;
        assert!(contents.contains("[log.bridge] dropped 10 early log record(s) before startup.log initialized"), "missing drop notice:\n{contents}");
        assert!(!contents.contains("early-entry-0"), "oldest entry should have been evicted");
        assert!(!contents.contains("early-entry-9"), "10th oldest entry should have been evicted");
        assert!(contents.contains("[log.warn] wgpu_core::instance: early-entry-10"), "first retained entry missing");
        assert!(contents.contains(&format!("[log.warn] wgpu_core::instance: early-entry-{}", total - 1)), "newest retained early entry missing");
        assert!(!contents.contains("dropped-info"), "default filter must drop info records");
        assert!(contents.contains("[log.error] eframe::native: post-init-error"), "post-init record missing");

        clear_startup_log();
        Ok(())
    }

    #[test]
    fn disable_early_buffering_discards_buffered_records_and_stops_buffering() -> Result<(), Box<dyn std::error::Error>> {
        let _guard = lock_test();
        clear_startup_log();

        let filter = LogFilter::from_rust_log(None);
        emit_test_record(&filter, log::Level::Warn, "winit::window", format_args!("before-disable"));
        disable_early_buffering();
        emit_test_record(&filter, log::Level::Error, "winit::window", format_args!("after-disable"));

        let dir = TempTestDir::new("disable-buffer");
        let log_path = dir.path().join("startup.log");
        init_startup_log(log_path.clone());

        // Calling disable_early_buffering after init must not disable an active log.
        disable_early_buffering();
        emit_test_record(&filter, log::Level::Warn, "winit::window", format_args!("after-init-still-active"));

        let contents = std::fs::read_to_string(&log_path)?;
        assert!(!contents.contains("before-disable"), "records buffered before disable should be discarded");
        assert!(!contents.contains("after-disable"), "records emitted while disabled should be dropped");
        assert!(contents.contains("[log.warn] winit::window: after-init-still-active"), "active log must stay enabled");

        clear_startup_log();
        Ok(())
    }

    #[test]
    fn log_bridge_redacts_quoted_text_and_sanitizes_newlines() -> Result<(), Box<dyn std::error::Error>> {
        let _guard = lock_test();
        clear_startup_log();

        let dir = TempTestDir::new("redact-bridge");
        let log_path = dir.path().join("startup.log");
        init_startup_log(log_path.clone());

        let filter = LogFilter::from_rust_log(None);
        emit_test_record(
            &filter,
            log::Level::Warn,
            "wgpu::device",
            format_args!("shader failed at \"/srv/lab/secret.wgsl\"\nwith detail \"Patient-7\""),
        );

        let contents = std::fs::read_to_string(&log_path)?;
        let lines: Vec<&str> = contents.lines().collect();
        assert_eq!(lines.len(), 2, "expected header + 1 sanitized single-line record:\n{contents}");
        let entry = lines.get(1).copied().unwrap_or("");
        assert!(!entry.contains("secret.wgsl"), "quoted path must be redacted: {entry}");
        assert!(!entry.contains("Patient-7"), "quoted data must be redacted: {entry}");
        assert!(entry.contains("[log.warn] wgpu::device: shader failed at <redacted> with detail <redacted>"), "unexpected formatted line: {entry}");

        clear_startup_log();
        Ok(())
    }

    #[test]
    fn log_bridge_reentrancy_guard_blocks_recursive_logging_without_deadlock() -> Result<(), Box<dyn std::error::Error>> {
        struct RecursivePayload<'a>(&'a LogFilter);

        impl std::fmt::Display for RecursivePayload<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                emit_test_record(self.0, log::Level::Error, "wgpu::recursive", format_args!("nested-recursive-entry"));
                f.write_str("outer-entry")
            }
        }

        let _guard = lock_test();
        clear_startup_log();

        let dir = TempTestDir::new("reentrancy");
        let log_path = dir.path().join("startup.log");
        init_startup_log(log_path.clone());

        let filter = LogFilter::from_rust_log(None);
        let payload = RecursivePayload(&filter);
        emit_test_record(&filter, log::Level::Warn, "wgpu::outer", format_args!("{payload}"));
        emit_test_record(&filter, log::Level::Warn, "wgpu::after", format_args!("subsequent-entry"));

        let contents = std::fs::read_to_string(&log_path)?;
        assert!(contents.contains("[log.warn] wgpu::outer: outer-entry"), "outer entry should be logged:\n{contents}");
        assert!(!contents.contains("nested-recursive-entry"), "nested re-entrant entry must be suppressed:\n{contents}");
        assert!(contents.contains("[log.warn] wgpu::after: subsequent-entry"), "re-entrancy flag must reset after return:\n{contents}");

        clear_startup_log();
        Ok(())
    }
}
