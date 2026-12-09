//! Best-effort startup diagnostic log and native panic hook for detached-console hosts.
//!
//! Under `#![windows_subsystem = "windows"]` (and GUI app bundles), `stderr` is detached, so
//! startup errors, GPU backend failures, and unexpected panics would otherwise vanish silently.
//! This module appends timestamped single-line records to `<data_dir>/startup.log` with a
//! bounded size cap (`256 KiB`, rotating to `startup.log.1`) and installs a panic hook that
//! logs to both the file and `stderr` and optionally surfaces a one-shot native error dialog.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use curvebook_platform::sync::Mutex;

/// Maximum log file size in bytes before rotating to `<path>.1` (`256 KiB`).
const MAX_LOG_BYTES: u64 = 256 * 1024;

static LOG_PATH: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
static PANIC_DIALOG_SHOWN: AtomicBool = AtomicBool::new(false);

fn log_state() -> &'static Mutex<Option<PathBuf>> {
    LOG_PATH.get_or_init(|| Mutex::named("startup_log", None))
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

fn rotated_log_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".1");
    PathBuf::from(os)
}

fn ensure_parent_dir_best_effort(path: &Path) {
    let Some(parent) = path.parent() else {
        return;
    };
    if parent.as_os_str().is_empty() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        let _ = builder.create(parent);
    }
    #[cfg(not(unix))]
    {
        let _ = std::fs::create_dir_all(parent);
    }
}

fn append_line_best_effort(path: &Path, category: &str, message: &str) {
    ensure_parent_dir_best_effort(path);

    if let Ok(meta) = std::fs::metadata(path)
        && meta.len() > MAX_LOG_BYTES
    {
        let rotated = rotated_log_path(path);
        let _ = std::fs::remove_file(&rotated);
        if std::fs::rename(path, &rotated).is_err() {
            let _ = std::fs::remove_file(path);
        }
    }

    let ts = now_epoch_ms();
    let cat = sanitize_single_line(category);
    let msg = sanitize_single_line(message);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{ts}] [{cat}] {msg}");
    }
}

/// Configure the process-wide startup diagnostic log path, creating its parent directory
/// best-effort and writing a startup header line with CurveBook version, OS, and architecture.
pub fn init_startup_log(path: PathBuf) {
    ensure_parent_dir_best_effort(&path);

    let header = format!("CurveBook {} starting (os={}, arch={})", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);

    if let Ok(mut guard) = log_state().lock_or_recover() {
        append_line_best_effort(&path, "startup", &header);
        *guard = Some(path);
    }
}

/// Return the parent directory of the configured startup log, or `None` when
/// [`init_startup_log`] has not been called (for example under `CURVEBOOK_NO_PREFS=1`,
/// `--headless-once`, or unit tests).
#[must_use]
pub fn log_dir() -> Option<PathBuf> {
    let guard = log_state().lock_or_recover().ok()?;
    let parent = guard.as_deref()?.parent()?;
    (!parent.as_os_str().is_empty()).then(|| parent.to_path_buf())
}

/// Append a single timestamped diagnostic line `[<epoch_ms>] [<category>] <message>` to the
/// configured startup log.
///
/// Best-effort: rotates to `<path>.1` when the current file exceeds 256 KiB, ignores I/O or lock
/// errors, never panics, and is a no-op when [`init_startup_log`] has not been called.
pub fn log_line(category: &str, message: &str) {
    let Ok(guard) = log_state().lock_or_recover() else {
        return;
    };
    let Some(path) = guard.as_deref() else {
        return;
    };
    append_line_best_effort(path, category, message);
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

/// Install a process-wide panic hook that records the formatted panic to the startup log and
/// `stderr`, and optionally shows a one-shot native error dialog when `show_dialog` is `true`.
pub fn install_panic_hook(show_dialog: bool) {
    std::panic::set_hook(Box::new(move |info| {
        let msg = format_panic_message(info);
        log_line("panic", &msg);
        eprintln!("curvebook panic: {msg}");
        if show_dialog && !PANIC_DIALOG_SHOWN.swap(true, Ordering::AcqRel) {
            let _ = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("CurveBook Unexpected Error")
                .set_description(format!("CurveBook encountered an unexpected error and must close:\n\n{msg}"))
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
        }
    }));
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
            *guard = None;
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
}
