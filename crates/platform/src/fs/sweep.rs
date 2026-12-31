use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

use crate::PlatformError;
use crate::sync::Mutex;

use super::hardening::{remove_file_resilient, set_readonly_best_effort};
use super::locks::target_write_lock_key;
use super::{AUTO_SWEEP_COOLDOWN, AUTO_SWEEP_MAX_TRACKED_DIRS, STALE_TEMP_HARD_MAX_AGE, io_err};

const SWEEPABLE_TEMP_TAGS: &[&str] = &["tmp", "stage", "cbbak", "cbexp"];

pub(crate) fn should_run_auto_sweep(dir: &Path) -> bool {
    should_run_auto_sweep_at(dir, Instant::now())
}

pub(super) fn should_run_auto_sweep_at(dir: &Path, now: Instant) -> bool {
    static LAST_SWEEP: OnceLock<Mutex<HashMap<[u8; 32], Instant>>> = OnceLock::new();
    let table = LAST_SWEEP.get_or_init(|| Mutex::named("platform.fs.auto_sweep_cooldown", HashMap::new()));
    let key = target_write_lock_key(dir);
    let Ok(mut guard) = table.lock() else {
        return false;
    };
    if let Some(&last) = guard.get(&key)
        && now.saturating_duration_since(last) < AUTO_SWEEP_COOLDOWN
    {
        return false;
    }
    if guard.len() >= AUTO_SWEEP_MAX_TRACKED_DIRS {
        guard.retain(|_, &mut ts| now.saturating_duration_since(ts) < AUTO_SWEEP_COOLDOWN);
        if guard.len() >= AUTO_SWEEP_MAX_TRACKED_DIRS {
            guard.clear();
        }
    }
    guard.insert(key, now);
    true
}

/// Remove orphaned `.{stem}.tmp.{pid}.{seq}` staging files in `dir` that were left behind by a
/// hard crash (`SIGKILL` / power loss) between temp creation and atomic rename.
///
/// Safety guarantees against racing active writers:
/// - Only regular files (never symlinks or directories, verified via `symlink_metadata`) matching
///   the exact `.{stem}.tmp.{pid}.{seq}` naming pattern are considered.
/// - Files owned by the current process (`pid == std::process::id()`) are never removed.
/// - A candidate is removed only when its PID is *proven* absent. If liveness cannot be determined
///   (non-Unix targets, no `kill` binary, probe spawn failure/timeout) or the PID is alive (or
///   `EPERM`), the file is skipped.
/// - Exception: files older than [`STALE_TEMP_HARD_MAX_AGE`] (7 days) are removed regardless of
///   PID liveness, since a PID recorded before a reboot is typically reused by an unrelated process.
/// - Every candidate must have a modification timestamp at least `max_age` in the past.
///
/// Returns the number of stale temp files removed.
///
/// # Errors
/// Returns [`PlatformError::InvalidPath`] if `dir` is empty or not a directory, or
/// [`PlatformError::Io`] if reading `dir` fails.
pub fn sweep_stale_temp_files(dir: &Path, max_age: Duration) -> Result<usize, PlatformError> {
    if dir.as_os_str().is_empty() {
        return Err(PlatformError::InvalidPath { reason: String::from("directory path must not be empty") });
    }
    let meta = std::fs::metadata(dir).map_err(|err| io_err(&format!("inspect directory `{}`", dir.display()), &err))?;
    if !meta.is_dir() {
        return Err(PlatformError::InvalidPath { reason: format!("path `{}` must be a directory", dir.display()) });
    }
    sweep_stale_temp_files_inner(dir, None, max_age, usize::MAX)
}

pub(crate) fn parse_sibling_temp_name(file_name: &str) -> Option<(&str, &str, u32, u64)> {
    let rest = file_name.strip_prefix('.')?;
    let (before_seq, seq_str) = rest.rsplit_once('.')?;
    let (before_pid, pid_str) = before_seq.rsplit_once('.')?;
    let (stem, tag) = before_pid.rsplit_once('.')?;
    if stem.is_empty() || stem == "." || stem == ".." || tag.is_empty() {
        return None;
    }
    if !pid_str.bytes().all(|b| b.is_ascii_digit()) || !seq_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pid: u32 = pid_str.parse().ok()?;
    let seq: u64 = seq_str.parse().ok()?;
    if pid == 0 || seq == 0 {
        return None;
    }
    Some((stem, tag, pid, seq))
}

fn parse_export_backup_temp_name(file_name: &str) -> Option<(u32, u64)> {
    let rest = file_name.strip_prefix(".cb-export-bak.")?.strip_suffix(".tmp")?;
    let (pid_str, seq_str) = rest.split_once('.')?;
    if pid_str.is_empty() || seq_str.is_empty() || !pid_str.bytes().all(|b| b.is_ascii_digit()) || !seq_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pid: u32 = pid_str.parse().ok()?;
    let seq: u64 = seq_str.parse().ok()?;
    if pid == 0 || seq == 0 {
        return None;
    }
    Some((pid, seq))
}

#[cfg(unix)]
pub(super) fn is_pid_alive_with_probes(
    pid: u32,
    current_pid: u32,
    proc_visible: impl FnOnce(u32) -> bool,
    kill_probe: impl FnOnce(u32) -> Option<bool>,
) -> Option<bool> {
    if pid == current_pid {
        return Some(true);
    }
    // Positive `/proc/<pid>` visibility proves the process is alive. Absence does NOT prove death
    // because Linux `/proc` mounted with `hidepid=1`/`hidepid=2` hides live processes owned by
    // other users; fall through to `kill -0` which distinguishes `EPERM` (alive) from `ESRCH`.
    if proc_visible(pid) {
        return Some(true);
    }
    kill_probe(pid)
}

#[cfg(unix)]
fn probe_pid_via_kill(pid: u32) -> Option<bool> {
    let pid_str = pid.to_string();
    for bin in crate::process::UNIX_KILL_BINS {
        if !Path::new(bin).exists() {
            continue;
        }
        // Bounded, cleaned-environment probe via the crate's process helper.
        let result = crate::process::ProcessCommand::new(bin)
            .args(["-0", "--", &pid_str])
            .env("LC_ALL", "C")
            .env("LANG", "C")
            // Generous bound: a heavily loaded host can take seconds to spawn `kill`, and a timeout
            // only makes the sweep keep the file (fail safe), never delete it.
            .wall_timeout(Duration::from_secs(10))
            .idle_timeout(Duration::from_secs(10))
            .run();
        match result {
            Ok(out) => {
                if out.success {
                    return Some(true);
                }
                let stderr = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
                // Distinguish definite ESRCH ("no such process") from EPERM (another user's live PID).
                if stderr.contains("no such process") {
                    return Some(false);
                }
                return Some(true);
            }
            Err(PlatformError::ProgramNotFound { .. }) => continue,
            Err(_) => return None,
        }
    }
    None
}

/// Probe whether a process with `pid` is currently alive on this host.
///
/// Returns `Some(true)` if the process exists (or is owned by another user), `Some(false)` if it
/// is definitively absent, or `None` if liveness could not be determined.
#[cfg(unix)]
#[must_use]
pub fn is_pid_alive(pid: u32) -> Option<bool> {
    is_pid_alive_with_probes(
        pid,
        std::process::id(),
        |target| Path::new("/proc/self").is_dir() && Path::new(&format!("/proc/{target}")).exists(),
        probe_pid_via_kill,
    )
}

/// Probe whether a process with `pid` is currently alive on this host.
///
/// On non-Unix platforms, returns `Some(true)` for the current process and `None` otherwise.
#[cfg(not(unix))]
#[must_use]
pub fn is_pid_alive(pid: u32) -> Option<bool> {
    if pid == std::process::id() { Some(true) } else { None }
}

pub(crate) fn stale_temp_candidate_pid(name: &str, stem_filter: Option<&str>, current_pid: u32) -> Option<u32> {
    if let Some((stem, tag, pid, _seq)) = parse_sibling_temp_name(name) {
        if !SWEEPABLE_TEMP_TAGS.contains(&tag) || pid == current_pid {
            return None;
        }
        if let Some(expected_stem) = stem_filter
            && stem != expected_stem
        {
            return None;
        }
        return Some(pid);
    }
    if let Some((pid, _seq)) = parse_export_backup_temp_name(name) {
        if pid == current_pid {
            return None;
        }
        if let Some(expected_stem) = stem_filter
            && expected_stem != "cb-export-bak"
        {
            return None;
        }
        return Some(pid);
    }
    None
}

pub(crate) fn should_remove_stale_temp(
    now: SystemTime,
    modified: SystemTime,
    max_age: Duration,
    pid: u32,
    pid_alive: &dyn Fn(u32) -> Option<bool>,
) -> bool {
    let Ok(elapsed) = now.duration_since(modified) else {
        return false;
    };
    if elapsed < max_age {
        return false;
    }
    // Delete only when the owner is proven dead, unless the file is past the hard age limit.
    elapsed >= STALE_TEMP_HARD_MAX_AGE || pid_alive(pid) == Some(false)
}

pub(crate) fn sweep_stale_temp_files_inner(
    dir: &Path,
    stem_filter: Option<&str>,
    max_age: Duration,
    max_entries: usize,
) -> Result<usize, PlatformError> {
    sweep_stale_temp_files_with(dir, stem_filter, max_age, max_entries, &is_pid_alive)
}

/// Sweep implementation with an injectable PID-liveness probe (test seam).
pub(super) fn sweep_stale_temp_files_with(
    dir: &Path,
    stem_filter: Option<&str>,
    max_age: Duration,
    max_entries: usize,
    pid_alive: &dyn Fn(u32) -> Option<bool>,
) -> Result<usize, PlatformError> {
    let entries = std::fs::read_dir(dir).map_err(|err| io_err(&format!("read directory `{}`", dir.display()), &err))?;
    let now = SystemTime::now();
    let current_pid = std::process::id();
    let mut removed = 0usize;

    for (scanned, entry_res) in entries.enumerate() {
        if scanned >= max_entries {
            break;
        }
        let Ok(entry) = entry_res else {
            continue;
        };
        let os_name = entry.file_name();
        let Some(name) = os_name.to_str() else {
            continue;
        };
        let Some(pid) = stale_temp_candidate_pid(name, stem_filter, current_pid) else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if !should_remove_stale_temp(now, modified, max_age, pid, pid_alive) {
            continue;
        }
        if remove_file_resilient(|| std::fs::remove_file(&path), || set_readonly_best_effort(&path, false)).is_ok() {
            removed = removed.saturating_add(1);
        }
    }
    Ok(removed)
}
