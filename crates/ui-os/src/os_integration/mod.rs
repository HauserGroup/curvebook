//! Native OS clipboard multi-flavor bundles (`PDF`, `SVG`, `HTML`, `PNG`, `EMF`) and host
//! pasteboard / print-spooler integration (`docs/architecture.md`).

mod clipboard;
mod launcher;
mod printing;
#[cfg(test)]
mod tests;

#[cfg(test)]
use self::clipboard::{read_os_pasteboard_with, write_os_clipboard_bundle_with, write_os_pasteboard_with};
#[cfg(test)]
use self::launcher::build_windows_url_opener_candidate;
#[cfg(all(test, unix, not(target_os = "macos")))]
use self::printing::{XdgPrintPortalAdapter, launch_xdg_print_portal_async_with, try_open_xdg_print_portal_with};
#[cfg(test)]
use self::printing::{
    build_windows_preview_candidate, os_print_candidates, parse_lpstat_printers, parse_windows_printers, sanitize_print_title,
    submit_os_print_bytes_with,
};

#[cfg(any(test, feature = "test-support"))]
pub use self::clipboard::StubPlatformClipboardAdapter;
pub use self::clipboard::{
    ClipboardBundle, ClipboardFlavors, FIGURE_CLIPBOARD_DPI, PlatformClipboardAdapter, SystemPlatformClipboardAdapter, build_cf_html_payload,
    read_os_clipboard_image_bytes, read_os_clipboard_pdf_bytes, read_os_clipboard_text, read_os_pasteboard, write_os_clipboard_bundle,
    write_os_pasteboard,
};
#[cfg(any(test, feature = "test-support"))]
pub use self::launcher::StubPlatformUrlOpener;
#[cfg(test)]
pub(crate) use self::launcher::validate_external_url_with_doi;
pub use self::launcher::{
    GITHUB_FEEDBACK_URL, GITHUB_ISSUES_URL, HELP_MAILTO_URL, MANUAL_BASE_URL, MANUAL_TOPIC_URLS, MANUAL_WEBSITE_URL, ManualTopic, ManualTopicSpec,
    PlatformUrlOpener, RELEASES_WEBSITE_URL, SystemPlatformUrlOpener, WINDOWS_DEFAULT_APPS_URL, open_allowlisted_external_url, open_github_issue_url,
    validate_external_url, validate_github_issue_url,
};
pub use self::printing::{
    PrintSpoolOutput, discover_os_printers, open_os_print_preview_dialog, open_os_print_preview_dialog_titled,
    open_os_print_preview_dialog_titled_with_launch, open_os_system_print_dialog_titled, submit_os_print_job, submit_os_print_job_with_copies,
    submit_os_print_pdf_bytes, submit_os_print_pdf_bytes_with_copies,
};

use std::time::Duration;

use curvebook_math::SafeClamp;
use curvebook_platform::PlatformError;
use curvebook_platform::process::{DEFAULT_IDLE_TIMEOUT, DEFAULT_MAX_OUTPUT_BYTES, DEFAULT_WALL_TIMEOUT, ProcessCommand, ProcessOutput};
use serde::{Deserialize, Serialize};

/// Execution / availability state returned by native OS pasteboard and print spool adapters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OsAdapterAvailability {
    Submitted,
    Read,
    Cancelled,
    Unavailable,
}

/// Structured status returned by OS pasteboard and print spool integration helpers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsAdapterStatus {
    pub available: bool,
    pub availability: OsAdapterAvailability,
    pub backend: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
}

impl OsAdapterStatus {
    /// Construct an [`OsAdapterStatus`] representing a missing tool or headless environment.
    #[must_use]
    pub fn unavailable(backend: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            available: false,
            availability: OsAdapterAvailability::Unavailable,
            backend: backend.into(),
            detail: detail.into(),
            text: None,
            job_id: None,
        }
    }

    fn submitted(backend: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            available: true,
            availability: OsAdapterAvailability::Submitted,
            backend: backend.into(),
            detail: detail.into(),
            text: None,
            job_id: None,
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn cancelled(backend: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            available: true,
            availability: OsAdapterAvailability::Cancelled,
            backend: backend.into(),
            detail: detail.into(),
            text: None,
            job_id: None,
        }
    }

    fn with_text(mut self, text: Option<String>) -> Self {
        self.text = text;
        self
    }

    fn with_job_id(mut self, job_id: Option<String>) -> Self {
        self.job_id = job_id;
        self
    }

    fn read_ok(backend: impl Into<String>, detail: impl Into<String>, text: Option<String>) -> Self {
        Self { available: true, availability: OsAdapterAvailability::Read, backend: backend.into(), detail: detail.into(), text, job_id: None }
    }
}

/// OS file-dialog modality requested by native menu, toolbar, or welcome file actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeFileDialogKind {
    OpenFile,
    PickFolder,
    SaveFile,
}

/// Canonical dialog request descriptor sent to a [`PlatformFileDialogAdapter`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeFileDialogRequest {
    pub command_id: String,
    pub kind: NativeFileDialogKind,
    pub filter_label: String,
    pub extensions: Vec<String>,
    pub default_file_name: Option<String>,
    /// Optional starting directory for the native file picker (`PR118-03`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_directory: Option<String>,
}

/// Injectable OS file-dialog backend used by the desktop host and human-path tests (`R10.30`).
pub trait PlatformFileDialogAdapter: std::fmt::Debug + Send + Sync {
    /// Prompt the user with `request`, returning `Ok(None)` when cancelled.
    ///
    /// # Errors
    /// Returns an error string if presenting the native OS dialog fails unexpectedly.
    fn pick(&self, request: &NativeFileDialogRequest) -> Result<Option<std::path::PathBuf>, String>;
}

#[derive(Debug, Default)]
struct StubPlatformFileDialogInner {
    requests: Vec<NativeFileDialogRequest>,
    keyed_responses: std::collections::BTreeMap<String, std::collections::VecDeque<Option<std::path::PathBuf>>>,
    queued_responses: std::collections::VecDeque<Option<std::path::PathBuf>>,
}

/// Deterministic in-memory [`PlatformFileDialogAdapter`] stub recording every prompt and returning
/// scripted paths from per-command or FIFO queues.
#[derive(Debug, Clone)]
pub struct StubPlatformFileDialogAdapter {
    inner: std::sync::Arc<curvebook_platform::sync::RwLock<StubPlatformFileDialogInner>>,
}

impl Default for StubPlatformFileDialogAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl StubPlatformFileDialogAdapter {
    /// Construct an empty stub file-dialog adapter.
    #[must_use]
    pub fn new() -> Self {
        Self { inner: std::sync::Arc::new(curvebook_platform::sync::RwLock::named("ui.stub_file_dialog", StubPlatformFileDialogInner::default())) }
    }

    /// Enqueue a response for a specific `command_id` (`"project.open"`, `"file.save_as"`, `"export.svg"`, ...).
    pub fn push_response(&self, command_id: impl Into<String>, path: Option<std::path::PathBuf>) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.keyed_responses.entry(command_id.into()).or_default().push_back(path);
        }
    }

    /// Builder helper queueing a response for `command_id`.
    #[must_use]
    pub fn with_response(self, command_id: impl Into<String>, path: Option<std::path::PathBuf>) -> Self {
        self.push_response(command_id, path);
        self
    }

    /// Enqueue a FIFO response consumed when no command-specific response is queued.
    pub fn push_next(&self, path: Option<std::path::PathBuf>) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.queued_responses.push_back(path);
        }
    }

    /// Builder helper queueing a FIFO response consumed when no command-specific response is queued.
    #[must_use]
    pub fn with_next(self, path: Option<std::path::PathBuf>) -> Self {
        self.push_next(path);
        self
    }

    /// Return a snapshot of every [`NativeFileDialogRequest`] received by this adapter.
    #[must_use]
    pub fn requests(&self) -> Vec<NativeFileDialogRequest> {
        self.inner.read_or_recover().map(|guard| guard.requests.clone()).unwrap_or_default()
    }

    /// Clear all recorded requests and queued responses.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.requests.clear();
            guard.keyed_responses.clear();
            guard.queued_responses.clear();
        }
    }
}

impl PlatformFileDialogAdapter for StubPlatformFileDialogAdapter {
    fn pick(&self, request: &NativeFileDialogRequest) -> Result<Option<std::path::PathBuf>, String> {
        let mut guard = self.inner.write_or_recover().map_err(|err| format!("stub file dialog lock error: {err}"))?;
        guard.requests.push(request.clone());
        if let Some(queue) = guard.keyed_responses.get_mut(&request.command_id)
            && let Some(resp) = queue.pop_front()
        {
            return Ok(resp);
        }
        if let Some(resp) = guard.queued_responses.pop_front() {
            return Ok(resp);
        }
        Ok(None)
    }
}

#[derive(Debug, Clone)]
struct OsCommandCandidate {
    program: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
    env_remove: Vec<String>,
}

impl OsCommandCandidate {
    fn new(program: impl Into<String>, args: &[&str]) -> Self {
        Self::from_args(program, args.iter().map(|&s| s.to_owned()).collect())
    }

    fn from_args(program: impl Into<String>, args: Vec<String>) -> Self {
        Self { program: program.into(), args, env: Vec::new(), env_remove: Vec::new() }
    }

    #[cfg(any(target_os = "macos", test))]
    fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    #[cfg(any(target_os = "macos", test))]
    fn without_env(mut self, key: impl Into<String>) -> Self {
        self.env_remove.push(key.into());
        self
    }
}

static STAGE_DIR_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

const MAX_STAGE_DIR_CREATE_ATTEMPTS: usize = 32;

const STALE_PREVIEW_MAX_AGE_SECS: u64 = 3600;

const STALE_SHORT_LIVED_STAGE_MAX_AGE_SECS: u64 = 600;

const PRINT_STAGE_PREFIXES: &[&str] = &["print-preview", "print-dialog"];

const SHORT_LIVED_STAGE_PREFIXES: &[&str] = &["pb-write", "pb-read-pdf", "pb-read-img", "pb-win", "open-url"];

fn stage_dir_nonce(seq: u64) -> u64 {
    let time_ns =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0_u64, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
    let stack_probe = (&seq as *const u64) as usize as u64;
    let pid = u64::from(std::process::id());
    let mut x = time_ns ^ stack_probe.rotate_left(17) ^ pid.rotate_left(33) ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn parse_stage_dir_pid(name: &str, prefix: &str) -> Option<u32> {
    let rest = name.strip_prefix("curvebook-")?.strip_prefix(prefix)?.strip_prefix('-')?;
    let (pid_str, nonce_str) = rest.split_once('-')?;
    if nonce_str.is_empty() || !nonce_str.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let pid = pid_str.parse::<u32>().ok()?;
    (pid > 0).then_some(pid)
}

fn match_stage_dir_prefix(name: &str) -> Option<(&'static str, bool)> {
    let rest = name.strip_prefix("curvebook-")?;
    for &prefix in PRINT_STAGE_PREFIXES {
        if rest.strip_prefix(prefix).is_some_and(|after| after.starts_with('-')) {
            return Some((prefix, true));
        }
    }
    for &prefix in SHORT_LIVED_STAGE_PREFIXES {
        if rest.strip_prefix(prefix).is_some_and(|after| after.starts_with('-')) {
            return Some((prefix, false));
        }
    }
    None
}

fn should_remove_stage_dir(
    name: &str,
    prefix: &str,
    is_print: bool,
    modified: Option<std::time::SystemTime>,
    now: std::time::SystemTime,
    current_pid: u32,
    pid_alive: &impl Fn(u32) -> Option<bool>,
) -> bool {
    let age_secs = modified.and_then(|m| now.duration_since(m).ok()).map(|d| d.as_secs());
    if is_print {
        return age_secs.is_some_and(|secs| secs >= STALE_PREVIEW_MAX_AGE_SECS);
    }
    if let Some(pid) = parse_stage_dir_pid(name, prefix) {
        if pid == current_pid {
            return false;
        }
        if pid_alive(pid) == Some(false) {
            return true;
        }
    }
    age_secs.is_some_and(|secs| secs >= STALE_SHORT_LIVED_STAGE_MAX_AGE_SECS)
}

fn cleanup_all_stale_stage_dirs_in_with(
    base: &std::path::Path,
    now: std::time::SystemTime,
    current_pid: u32,
    pid_alive: &impl Fn(u32) -> Option<bool>,
) -> usize {
    let Ok(entries) = std::fs::read_dir(base) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let Some((prefix, is_print)) = match_stage_dir_prefix(name_str) else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if should_remove_stage_dir(name_str, prefix, is_print, meta.modified().ok(), now, current_pid, pid_alive)
            && curvebook_platform::fs::remove_dir_all_if_not_symlink(&path).is_ok()
        {
            removed = removed.saturating_add(1);
        }
    }
    removed
}

pub(super) fn cleanup_all_stale_stage_dirs_in(base: &std::path::Path, now: std::time::SystemTime) -> usize {
    cleanup_all_stale_stage_dirs_in_with(base, now, std::process::id(), &curvebook_platform::fs::is_pid_alive)
}

/// Sweep all stale CurveBook temporary staging directories (`print-preview`, `print-dialog`,
/// `pb-write`, `pb-read-pdf`, `pb-read-img`, `pb-win`, `open-url`) in the system temp directory.
///
/// Print staging directories (`print-preview`, `print-dialog`) are removed once older than one
/// hour so detached OS viewers keep reading freshly launched PDFs. Short-lived non-print staging
/// directories are removed when their creating PID is no longer alive or once older than 10
/// minutes, never removing live directories owned by the current process.
///
/// Returns the number of stale staging directories removed (best-effort, infallible).
pub fn cleanup_all_stale_stage_dirs() -> usize {
    cleanup_all_stale_stage_dirs_in(&std::env::temp_dir(), std::time::SystemTime::now())
}

/// Shut down background OS integration workers cleanly on application exit.
///
/// Closes the `"cb-clipboard"` worker channel and waits briefly for any in-flight subprocess and
/// staging-directory guard to drop, and cancels active Linux XDG Print Portal response watchers so
/// their staged PDF directories are removed before process exit.
pub fn shutdown_os_integration_workers() {
    clipboard::shutdown_clipboard_worker();
    #[cfg(all(unix, not(target_os = "macos")))]
    printing::shutdown_xdg_print_portal_watchers();
}

fn cleanup_stale_stage_dirs(base: &std::path::Path, prefix: &str) {
    let full_prefix = format!("curvebook-{prefix}-");
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with(&full_prefix) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if let Ok(modified) = meta.modified()
            && let Ok(age) = now.duration_since(modified)
            && age.as_secs() >= STALE_PREVIEW_MAX_AGE_SECS
        {
            let _ = curvebook_platform::fs::remove_dir_all_if_not_symlink(&path);
        }
    }
}

struct StageDirGuard {
    path: std::path::PathBuf,
    disarmed: bool,
}

impl StageDirGuard {
    fn create(prefix: &str) -> Result<Self, String> {
        let base = std::env::temp_dir();
        if prefix == "print-preview" || prefix == "print-dialog" {
            cleanup_stale_stage_dirs(&base, "print-preview");
            cleanup_stale_stage_dirs(&base, "print-dialog");
        }
        Self::create_in(&base, prefix)
    }

    fn create_in(base: &std::path::Path, prefix: &str) -> Result<Self, String> {
        let pid = std::process::id();
        let mut last_err = String::new();
        for _ in 0..MAX_STAGE_DIR_CREATE_ATTEMPTS {
            let seq = STAGE_DIR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let nonce = stage_dir_nonce(seq);
            let path = base.join(format!("curvebook-{prefix}-{pid}-{nonce:016x}"));
            let builder = {
                #[cfg(unix)]
                let mut builder = std::fs::DirBuilder::new();
                #[cfg(not(unix))]
                let builder = std::fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                builder
            };
            match builder.create(&path) {
                Ok(()) => {
                    let meta =
                        std::fs::symlink_metadata(&path).map_err(|err| format!("failed to inspect staging dir '{}': {err}", path.display()))?;
                    if meta.file_type().is_symlink() || !meta.is_dir() {
                        return Err(format!("staging path '{}' is not a regular directory", path.display()));
                    }
                    return Ok(Self { path, disarmed: false });
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    last_err = err.to_string();
                }
                Err(err) => {
                    return Err(format!("failed to create staging dir '{}': {err}", path.display()));
                }
            }
        }
        Err(format!("failed to allocate unique staging dir after {MAX_STAGE_DIR_CREATE_ATTEMPTS} attempts: {last_err}"))
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }

    fn disarm(&mut self) {
        self.disarmed = true;
    }
}

impl Drop for StageDirGuard {
    fn drop(&mut self) {
        if !self.disarmed {
            let _ = curvebook_platform::fs::remove_dir_all_if_not_symlink(&self.path);
        }
    }
}

const WINDOWS_RESERVED_STEMS: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT0", "LPT1", "LPT2", "LPT3",
    "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn is_windows_reserved_stem(stem: &str) -> bool {
    WINDOWS_RESERVED_STEMS.iter().any(|&res| stem.eq_ignore_ascii_case(res))
}

const fn is_forbidden_filename_char(ch: char) -> bool {
    ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0')
}

/// Sanitize an arbitrary sheet or project title into a cross-platform filename stem,
/// preserving Unicode letters/digits (`char::is_alphanumeric()`) plus `-` and `_`,
/// stripping path separators and control characters, guarding Windows reserved device names,
/// and capping length cleanly on UTF-8 character boundaries.
#[must_use]
pub fn sanitize_filename_stem(raw: &str, separator: char, max_chars: usize, fallback: &str) -> String {
    let sep = if matches!(separator, '-' | '_') { separator } else { '_' };
    let char_cap = max_chars.clamp_or_lo(1, 128);
    let byte_cap = char_cap.saturating_mul(2).clamp_or_lo(16, 120);
    let mut out = String::with_capacity(raw.len().min(byte_cap));
    let mut count = 0usize;

    for ch in raw.trim().chars() {
        if count >= char_cap {
            break;
        }
        if is_forbidden_filename_char(ch) {
            if !out.is_empty() && !out.ends_with(sep) && out.len() + sep.len_utf8() <= byte_cap {
                out.push(sep);
                count += 1;
            }
            continue;
        }
        if ch.is_alphanumeric() || matches!(ch, '-' | '_') {
            if out.len() + ch.len_utf8() > byte_cap {
                break;
            }
            out.push(ch);
            count += 1;
        } else if (ch.is_whitespace() || ch == '.') && !out.is_empty() && !out.ends_with(sep) {
            if out.len() + sep.len_utf8() > byte_cap {
                break;
            }
            out.push(sep);
            count += 1;
        }
    }

    let trimmed = out.trim_matches(['-', '_', '.']);
    if trimmed.is_empty() {
        String::from(fallback)
    } else if is_windows_reserved_stem(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

fn run_first_available_candidate(
    candidates: &[OsCommandCandidate],
    stdin_bytes: Option<&[u8]>,
    capture_output: bool,
    missing_detail: &str,
    on_completed: impl FnOnce(&OsCommandCandidate, ProcessOutput) -> Result<OsAdapterStatus, String>,
) -> Result<OsAdapterStatus, String> {
    run_first_available_candidate_with_bounds(candidates, stdin_bytes, ProcessBounds::default(), capture_output, missing_detail, on_completed)
}

fn run_first_available_candidate_with_bounds(
    candidates: &[OsCommandCandidate],
    stdin_bytes: Option<&[u8]>,
    bounds: ProcessBounds,
    capture_output: bool,
    missing_detail: &str,
    on_completed: impl FnOnce(&OsCommandCandidate, ProcessOutput) -> Result<OsAdapterStatus, String>,
) -> Result<OsAdapterStatus, String> {
    let mut missing = Vec::new();
    for candidate in candidates {
        match run_candidate_with_stdio(candidate, stdin_bytes, bounds, capture_output)? {
            CandidateOutcome::Completed(output) => return on_completed(candidate, output),
            CandidateOutcome::NotFound => missing.push(candidate.program.as_str()),
        }
    }
    Ok(OsAdapterStatus::unavailable(missing.join("/"), missing_detail))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProcessBounds {
    wall_timeout: Duration,
    idle_timeout: Duration,
    max_output_bytes: usize,
}

impl Default for ProcessBounds {
    fn default() -> Self {
        Self { wall_timeout: DEFAULT_WALL_TIMEOUT, idle_timeout: DEFAULT_IDLE_TIMEOUT, max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CandidateOutcome {
    NotFound,
    Completed(ProcessOutput),
}

fn run_candidate(candidate: &OsCommandCandidate, stdin_bytes: Option<&[u8]>, bounds: ProcessBounds) -> Result<CandidateOutcome, String> {
    run_candidate_with_stdio(candidate, stdin_bytes, bounds, true)
}

fn run_candidate_with_stdio(
    candidate: &OsCommandCandidate,
    stdin_bytes: Option<&[u8]>,
    bounds: ProcessBounds,
    capture_output: bool,
) -> Result<CandidateOutcome, String> {
    let mut cmd = ProcessCommand::new(&candidate.program)
        .args(&candidate.args)
        .wall_timeout(bounds.wall_timeout)
        .idle_timeout(bounds.idle_timeout)
        .max_output_bytes(bounds.max_output_bytes);
    for key in &candidate.env_remove {
        cmd = cmd.env_remove(key);
    }
    for (key, value) in &candidate.env {
        cmd = cmd.env(key, value);
    }
    if !capture_output {
        cmd = cmd.discard_output();
    }
    if let Some(bytes) = stdin_bytes {
        cmd = cmd.stdin_bytes(bytes);
    }

    let output = match cmd.run() {
        Ok(output) => output,
        Err(PlatformError::ProgramNotFound { .. }) => return Ok(CandidateOutcome::NotFound),
        Err(PlatformError::TimedOut { program, kind, limit_ms }) => {
            return Err(format!("`{program}` timed out after {limit_ms}ms ({kind} deadline exceeded)"));
        }
        Err(PlatformError::OutputLimitExceeded { program, stream, limit_bytes }) => {
            return Err(format!("`{program}` exceeded {stream} output cap of {limit_bytes} bytes"));
        }
        Err(err) => return Err(format!("failed to run `{}`: {err}", candidate.program)),
    };

    if !output.success {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let detail = if stderr.is_empty() { String::from("no stderr output") } else { stderr };
        let status = match output.status_code {
            Some(code) => format!("exit code {code}"),
            None => String::from("signal termination"),
        };
        return Err(format!("`{}` exited with {status}: {detail}", candidate.program));
    }
    Ok(CandidateOutcome::Completed(output))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn has_nonempty_env(key: &str) -> bool {
    std::env::var_os(key).is_some_and(|v| !v.is_empty())
}
