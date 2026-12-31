#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

//! Lock-free UI hang watchdog, privacy-clean stall reporting, and troubleshooting diagnostics.
//!
//! Tracks active UI frame phases via atomics (monotonic [`Instant`] offsets) alongside bounded
//! ring buffers of recent command IDs (last 8) and frame durations (last 16). A low-cost
//! background thread polls every 500 ms and writes an atomic, privacy-clean `hang-report-<pid>.txt`
//! under `<data_dir>/logs/` if an unpaused frame exceeds 3,000 ms, removing it upon recovery.
//! Active hang reports are guarded by a per-PID advisory lock (`hang-report-<pid>.lock`) so
//! live peer instances are never mistaken for force-killed sessions during startup rotation.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use curvebook_platform::ConfinedDir;
use curvebook_platform::fs::AtomicWriteGuard;
use curvebook_platform::sync::Mutex;

/// Default watchdog background poll interval (`500 ms`).
pub const DEFAULT_POLL_INTERVAL_MS: u64 = 500;
/// Default unpaused frame phase stall threshold (`3,000 ms`).
pub const DEFAULT_STALL_THRESHOLD_MS: u64 = 3_000;
/// Maximum recent sanitized command IDs retained in the ring buffer.
pub const MAX_RECENT_COMMANDS: usize = 8;
/// Maximum recent frame durations (in milliseconds) retained in the ring buffer.
pub const MAX_RECENT_FRAME_MS: usize = 16;
/// Maximum number of rotated prior hang reports kept on disk (`hang-report.1.txt`..`.3.txt`).
pub const MAX_ROTATED_HANG_REPORTS: usize = 3;
/// Maximum bytes read from a prior hang report on startup (`16 KiB`).
const MAX_HANG_REPORT_READ_BYTES: usize = 16 * 1024;
/// Maximum sanitized length of a single command ID stored in the ring buffer.
const MAX_COMMAND_ID_LEN: usize = 64;

const HANG_REPORT_PREFIX: &str = "hang-report-";
const HANG_REPORT_SUFFIX: &str = ".txt";
const HANG_REPORT_LOCK_SUFFIX: &str = ".lock";

/// Coarse UI execution phase tracked lock-free on [`HangBeacon`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum HangPhase {
    Idle = 0,
    Logic = 1,
    Ui = 2,
    FileDialog = 3,
    Exit = 4,
}

impl HangPhase {
    /// Convert a raw atomic tag back into a [`HangPhase`].
    #[must_use]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Logic,
            2 => Self::Ui,
            3 => Self::FileDialog,
            4 => Self::Exit,
            _ => Self::Idle,
        }
    }

    /// Stable, privacy-clean phase label for logs and hang reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Logic => "logic",
            Self::Ui => "ui",
            Self::FileDialog => "file_dialog",
            Self::Exit => "exit",
        }
    }
}

/// Current UNIX epoch timestamp in milliseconds via [`SystemTime::UNIX_EPOCH`].
#[must_use]
pub fn now_epoch_ms() -> u64 {
    let millis = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0u128, |d| d.as_millis());
    u64::try_from(millis).unwrap_or(u64::MAX)
}

/// Sanitize a command ID so only safe ASCII identifier characters are retained (no params or paths).
#[must_use]
pub fn sanitize_command_id(raw: &str) -> Option<String> {
    let base = raw.split(':').next().unwrap_or(raw).trim();
    if base.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(base.len().min(MAX_COMMAND_ID_LEN));
    for ch in base.chars() {
        if out.len() >= MAX_COMMAND_ID_LEN {
            break;
        }
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn sanitize_single_line(input: &str, max_len: usize) -> String {
    let mut out = String::with_capacity(input.len().min(max_len));
    let mut prev_space = false;
    for ch in input.chars() {
        if out.len() >= max_len {
            break;
        }
        if ch == '\r' || ch == '\n' || ch == '\t' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else if !ch.is_control() {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_owned()
}

/// Lock-free UI liveness beacon paired with bounded diagnostic ring buffers.
pub struct HangBeacon {
    origin: Instant,
    frame_start_mono_ms: AtomicU64,
    phase: AtomicU8,
    paused: AtomicBool,
    pause_depth: AtomicU32,
    stall_count: AtomicU64,
    max_stall_ms: AtomicU64,
    recent_commands: Mutex<VecDeque<String>>,
    recent_frame_ms: Mutex<VecDeque<u32>>,
    gpu_summary: Mutex<Option<String>>,
    prior_hang_summary: Mutex<Option<String>>,
}

impl Default for HangBeacon {
    fn default() -> Self {
        Self::new()
    }
}

impl HangBeacon {
    /// Construct a fresh idle [`HangBeacon`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
            frame_start_mono_ms: AtomicU64::new(0),
            phase: AtomicU8::new(HangPhase::Idle as u8),
            paused: AtomicBool::new(false),
            pause_depth: AtomicU32::new(0),
            stall_count: AtomicU64::new(0),
            max_stall_ms: AtomicU64::new(0),
            recent_commands: Mutex::named("hang_watch.recent_commands", VecDeque::with_capacity(MAX_RECENT_COMMANDS)),
            recent_frame_ms: Mutex::named("hang_watch.recent_frame_ms", VecDeque::with_capacity(MAX_RECENT_FRAME_MS)),
            gpu_summary: Mutex::named("hang_watch.gpu_summary", None),
            prior_hang_summary: Mutex::named("hang_watch.prior_hang_summary", None),
        }
    }

    /// Monotonic millisecond offset (>= 1) relative to this beacon's creation [`Instant`].
    #[must_use]
    pub fn monotonic_ms(&self) -> u64 {
        let elapsed = u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX);
        elapsed.saturating_add(1)
    }

    /// Begin or advance a UI frame phase using this beacon's monotonic clock (`CB-1308`).
    pub fn enter_phase(&self, phase: HangPhase) {
        self.enter_phase_at(phase, self.monotonic_ms());
    }

    /// Begin or advance a UI frame phase at an explicit monotonic millisecond offset (`>= 1`).
    pub fn enter_phase_at(&self, phase: HangPhase, mono_ms: u64) {
        self.phase.store(phase as u8, Ordering::Release);
        if phase == HangPhase::Idle {
            self.frame_start_mono_ms.store(0, Ordering::Release);
        } else if self.frame_start_mono_ms.load(Ordering::Acquire) == 0 {
            self.frame_start_mono_ms.store(mono_ms.max(1), Ordering::Release);
        }
    }

    /// Mark the active UI frame finished, recording its elapsed monotonic duration in the ring buffer.
    pub fn end_frame(&self) {
        self.end_frame_at(self.monotonic_ms());
    }

    /// Mark the active UI frame finished at an explicit monotonic millisecond offset.
    pub fn end_frame_at(&self, mono_ms: u64) {
        let start = self.frame_start_mono_ms.swap(0, Ordering::AcqRel);
        self.phase.store(HangPhase::Idle as u8, Ordering::Release);
        if start > 0 {
            let elapsed = mono_ms.saturating_sub(start);
            let elapsed_u32 = u32::try_from(elapsed).unwrap_or(u32::MAX);
            self.record_frame_duration_ms(elapsed_u32);
        }
    }

    fn refresh_active_frame_start(&self, now_mono_ms: u64) {
        let now = now_mono_ms.max(1);
        let _ = self.frame_start_mono_ms.try_update(Ordering::AcqRel, Ordering::Acquire, |start| (start > 0 && now > start).then_some(now));
    }

    /// Explicitly pause or resume hang detection (for minimized/occluded/idle windows).
    pub fn set_paused(&self, paused: bool) {
        self.set_paused_at(paused, self.monotonic_ms());
    }

    /// Explicitly pause or resume hang detection at an explicit monotonic millisecond offset.
    pub fn set_paused_at(&self, paused: bool, mono_ms: u64) {
        if !paused && self.paused.load(Ordering::Acquire) {
            // Refresh before unpausing so the watchdog never sees unpaused + stale pre-pause start.
            self.refresh_active_frame_start(mono_ms);
        }
        self.paused.store(paused, Ordering::Release);
    }

    /// Return `true` when hang detection is paused explicitly or via an active [`HangPauseGuard`].
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire) || self.pause_depth.load(Ordering::Acquire) > 0
    }

    /// Acquire an RAII pause guard (e.g. around blocking native OS file dialogs).
    #[must_use]
    pub fn pause_guard(self: &Arc<Self>) -> HangPauseGuard {
        self.pause_depth.fetch_add(1, Ordering::AcqRel);
        HangPauseGuard { beacon: Arc::clone(self) }
    }

    /// Current coarse phase.
    #[must_use]
    pub fn current_phase(&self) -> HangPhase {
        HangPhase::from_u8(self.phase.load(Ordering::Acquire))
    }

    /// Compute the active unpaused stall duration in milliseconds using monotonic offsets, or
    /// `None` when idle or paused.
    #[must_use]
    pub fn elapsed_stall_ms(&self, now_mono_ms: u64) -> Option<(HangPhase, u64)> {
        if self.is_paused() {
            return None;
        }
        let start = self.frame_start_mono_ms.load(Ordering::Acquire);
        if start == 0 {
            return None;
        }
        let phase = self.current_phase();
        if phase == HangPhase::Idle {
            return None;
        }
        Some((phase, now_mono_ms.saturating_sub(start)))
    }

    /// Record a sanitized command ID into the bounded ring buffer (last 8 commands).
    pub fn record_command_id(&self, command_id: &str) {
        let Some(clean) = sanitize_command_id(command_id) else {
            return;
        };
        if let Ok(mut guard) = self.recent_commands.lock() {
            if guard.len() >= MAX_RECENT_COMMANDS {
                let _ = guard.pop_front();
            }
            guard.push_back(clean);
        }
    }

    /// Record a completed frame duration in milliseconds into the bounded ring buffer (last 16).
    pub fn record_frame_duration_ms(&self, duration_ms: u32) {
        if let Ok(mut guard) = self.recent_frame_ms.lock() {
            if guard.len() >= MAX_RECENT_FRAME_MS {
                let _ = guard.pop_front();
            }
            guard.push_back(duration_ms);
        }
    }

    /// Record a recovered stall duration into the session summary counters.
    pub fn record_stall_recovery(&self, stall_ms: u64) {
        self.stall_count.fetch_add(1, Ordering::AcqRel);
        let _ = self.max_stall_ms.fetch_max(stall_ms, Ordering::AcqRel);
    }

    /// Store a privacy-clean GPU adapter / backend summary for diagnostics.
    pub fn set_gpu_summary(&self, summary: &str) {
        let clean = sanitize_single_line(summary, 256);
        if let Ok(mut guard) = self.gpu_summary.lock() {
            *guard = (!clean.is_empty()).then_some(clean);
        }
    }

    /// Store a startup prior-hang summary for inclusion in troubleshooting info.
    pub fn set_prior_hang_summary(&self, summary: &str) {
        let clean = sanitize_single_line(summary, 256);
        if let Ok(mut guard) = self.prior_hang_summary.lock() {
            *guard = (!clean.is_empty()).then_some(clean);
        }
    }

    /// Snapshot recent sanitized command IDs (oldest first).
    #[must_use]
    pub fn recent_commands_snapshot(&self) -> Vec<String> {
        self.recent_commands.lock().map(|g| g.iter().cloned().collect()).unwrap_or_default()
    }

    /// Snapshot recent frame durations in milliseconds (oldest first).
    #[must_use]
    pub fn recent_frame_ms_snapshot(&self) -> Vec<u32> {
        self.recent_frame_ms.lock().map(|g| g.iter().copied().collect()).unwrap_or_default()
    }

    /// Snapshot GPU summary string if recorded.
    #[must_use]
    pub fn gpu_summary_snapshot(&self) -> Option<String> {
        self.gpu_summary.lock().ok().and_then(|g| g.clone())
    }

    /// Snapshot prior-hang summary if recorded at startup.
    #[must_use]
    pub fn prior_hang_summary_snapshot(&self) -> Option<String> {
        self.prior_hang_summary.lock().ok().and_then(|g| g.clone())
    }

    /// Total recovered UI stalls observed in this session and maximum observed stall duration.
    #[must_use]
    pub fn stall_stats(&self) -> (u64, u64) {
        (self.stall_count.load(Ordering::Acquire), self.max_stall_ms.load(Ordering::Acquire))
    }

    /// Format a privacy-clean hang report (NO document content, NO file paths, NO command params).
    #[must_use]
    pub fn format_hang_report(&self, stall_ms: u64, phase: HangPhase, pid: u32, now_ms: u64) -> String {
        let commands = self.recent_commands_snapshot();
        let frames = self.recent_frame_ms_snapshot();
        let gpu = self.gpu_summary_snapshot().unwrap_or_else(|| String::from("unknown"));
        let cmd_list = if commands.is_empty() { String::from("none") } else { commands.join(", ") };
        let frame_list = if frames.is_empty() { String::from("none") } else { frames.iter().map(u32::to_string).collect::<Vec<_>>().join(", ") };
        format!(
            "CurveBook UI Hang Report (privacy-clean)\n\
             version: {}\n\
             os: {}\n\
             arch: {}\n\
             pid: {pid}\n\
             timestamp_epoch_ms: {now_ms}\n\
             phase: {}\n\
             stall_ms: {stall_ms}\n\
             gpu: {gpu}\n\
             recent_commands: {cmd_list}\n\
             recent_frame_ms: {frame_list}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            phase.label(),
        )
    }

    /// Format a privacy-clean diagnostic summary for `Help › Copy Troubleshooting Info`.
    #[must_use]
    pub fn format_troubleshooting_info(&self) -> String {
        let commands = self.recent_commands_snapshot();
        let frames = self.recent_frame_ms_snapshot();
        let gpu = self.gpu_summary_snapshot().unwrap_or_else(|| String::from("unknown"));
        let prior_hang = self.prior_hang_summary_snapshot().unwrap_or_else(|| String::from("none"));
        let (stalls, max_stall_ms) = self.stall_stats();
        let cmd_list = if commands.is_empty() { String::from("none") } else { commands.join(", ") };
        let frame_summary = if frames.is_empty() {
            String::from("none")
        } else {
            let sum: u64 = frames.iter().map(|&v| u64::from(v)).sum();
            let count = u64::try_from(frames.len()).unwrap_or(1);
            let avg = sum / count;
            let max_ms = frames.iter().copied().max().unwrap_or(0);
            let values = frames.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
            format!("avg={avg}ms max={max_ms}ms recent=[{values}]")
        };
        format!(
            "CurveBook Troubleshooting Info (privacy-clean)\n\
             version: {}\n\
             os: {}\n\
             arch: {}\n\
             gpu: {gpu}\n\
             recent_commands: {cmd_list}\n\
             frame_times: {frame_summary}\n\
             session_stalls: count={stalls} max_stall_ms={max_stall_ms}\n\
             prior_hang: {prior_hang}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
    }
}

/// RAII guard that pauses hang detection while held (e.g. during blocking native file dialogs).
pub struct HangPauseGuard {
    beacon: Arc<HangBeacon>,
}

impl Drop for HangPauseGuard {
    fn drop(&mut self) {
        // Refresh active `frame_start_mono_ms` when transitioning `pause_depth` 1 -> 0 so paused
        // OS file-dialog time is never charged as an active UI hang.
        if self.beacon.pause_depth.load(Ordering::Acquire) == 1 {
            self.beacon.refresh_active_frame_start(self.beacon.monotonic_ms());
        }
        let prev = self.beacon.pause_depth.try_update(Ordering::AcqRel, Ordering::Acquire, |v| Some(v.saturating_sub(1)));
        if prev == Ok(1) {
            self.beacon.refresh_active_frame_start(self.beacon.monotonic_ms());
        }
    }
}

static GLOBAL_HANG_BEACON: OnceLock<Arc<HangBeacon>> = OnceLock::new();

/// Access the process-wide [`HangBeacon`] shared across the desktop window loop, file dialogs,
/// and `Help › Copy Troubleshooting Info`.
#[must_use]
pub fn global_hang_beacon() -> Arc<HangBeacon> {
    Arc::clone(GLOBAL_HANG_BEACON.get_or_init(|| Arc::new(HangBeacon::new())))
}

/// Compute the active hang report file name for `pid`.
#[must_use]
pub fn hang_report_filename(pid: u32) -> String {
    format!("{HANG_REPORT_PREFIX}{pid}{HANG_REPORT_SUFFIX}")
}

fn hang_report_lock_filename(pid: u32) -> String {
    format!("{HANG_REPORT_PREFIX}{pid}{HANG_REPORT_LOCK_SUFFIX}")
}

fn rotated_hang_report_filename(index: usize) -> String {
    format!("hang-report.{index}.txt")
}

fn parse_pid_between(file_name: &str, prefix: &str, suffix: &str) -> Option<u32> {
    let middle = file_name.strip_prefix(prefix)?.strip_suffix(suffix)?;
    if middle.is_empty() || !middle.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    middle.parse::<u32>().ok()
}

fn parse_active_hang_report_pid(file_name: &str) -> Option<u32> {
    parse_pid_between(file_name, HANG_REPORT_PREFIX, HANG_REPORT_SUFFIX)
}

fn parse_hang_report_lock_pid(file_name: &str) -> Option<u32> {
    parse_pid_between(file_name, HANG_REPORT_PREFIX, HANG_REPORT_LOCK_SUFFIX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeerLockStatus {
    Unlocked,
    LockedByLivePeer,
    Unavailable,
}

fn try_acquire_hang_report_lock(logs_dir: &Path, lock_file_name: &str) -> Option<std::fs::File> {
    let dir = ConfinedDir::create_ambient_dir_all_and_open(logs_dir).ok()?;
    let file = dir.open_regular_file_lock(Path::new(lock_file_name)).ok()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(_) => None,
    }
}

fn check_peer_hang_report_lock(dir: &ConfinedDir, pid: u32) -> PeerLockStatus {
    let lock_name = hang_report_lock_filename(pid);
    let lock_rel = Path::new(&lock_name);
    match dir.symlink_metadata_if_exists(lock_rel) {
        Ok(None) => PeerLockStatus::Unlocked,
        Ok(Some(meta)) if !meta.is_symlink && meta.is_file => {
            let Ok(file) = dir.open_regular_file_lock(lock_rel) else {
                return PeerLockStatus::Unavailable;
            };
            match file.try_lock() {
                Ok(()) => {
                    drop(file);
                    let _ = dir.remove_file(lock_rel);
                    PeerLockStatus::Unlocked
                }
                Err(std::fs::TryLockError::WouldBlock) => PeerLockStatus::LockedByLivePeer,
                Err(std::fs::TryLockError::Error(_)) => PeerLockStatus::Unavailable,
            }
        }
        Ok(Some(_)) | Err(_) => PeerLockStatus::Unavailable,
    }
}

fn write_hang_report_atomic(logs_dir: &Path, file_name: &str, content: &str) -> Result<(), String> {
    let dir = ConfinedDir::create_ambient_dir_all_and_open(logs_dir).map_err(|err| err.to_string())?;
    let _ = dir.write_atomic_guarded(Path::new(file_name), content.as_bytes(), &AtomicWriteGuard::default()).map_err(|err| err.to_string())?;
    Ok(())
}

fn remove_hang_report_best_effort(logs_dir: &Path, file_name: &str) {
    if let Ok(dir) = ConfinedDir::open_ambient(logs_dir) {
        let _ = dir.remove_file(Path::new(file_name));
    }
}

fn rotate_existing_hang_history(dir: &ConfinedDir) {
    for idx in (1..=MAX_ROTATED_HANG_REPORTS).rev() {
        let name = rotated_hang_report_filename(idx);
        let rel = Path::new(&name);
        if idx == MAX_ROTATED_HANG_REPORTS {
            let _ = dir.remove_file(rel);
        } else {
            let next_name = rotated_hang_report_filename(idx + 1);
            if matches!(dir.symlink_metadata_if_exists(rel), Ok(Some(meta)) if !meta.is_symlink && meta.is_file) {
                let _ = dir.rename_entry(rel, Path::new(&next_name));
            }
        }
    }
}

fn extract_prior_hang_summary(content: &str, pid: u32) -> String {
    let mut phase = "unknown";
    let mut stall_ms = "unknown";
    for line in content.lines() {
        if let Some(val) = line.strip_prefix("phase:") {
            phase = val.trim();
        } else if let Some(val) = line.strip_prefix("stall_ms:") {
            stall_ms = val.trim();
        }
    }
    format!("pid={pid} phase={} stall_ms={}", sanitize_single_line(phase, 32), sanitize_single_line(stall_ms, 32))
}

/// Inspect `<data_dir>/logs/` on startup for stale `hang-report-<pid>.txt` files left by prior
/// force-killed sessions, rotate them into bounded `hang-report.1.txt`..`.3.txt` history, log a
/// privacy-clean summary to `startup.log`, and return a user-facing notice if any were found.
#[must_use]
pub fn inspect_and_rotate_stale_hang_reports(logs_dir: &Path, current_pid: u32) -> Option<String> {
    let dir = ConfinedDir::open_ambient(logs_dir).ok()?;
    let entries = dir.list_entry_names().ok()?;
    let mut stale: Vec<(u32, String)> = Vec::new();
    let mut lock_pids: Vec<u32> = Vec::new();
    for entry in entries {
        let Some(name) = entry.to_str() else {
            continue;
        };
        if let Some(lock_pid) = parse_hang_report_lock_pid(name) {
            if lock_pid != current_pid {
                lock_pids.push(lock_pid);
            }
            continue;
        }
        let Some(pid) = parse_active_hang_report_pid(name) else {
            continue;
        };
        if pid == current_pid {
            continue;
        }
        if matches!(dir.symlink_metadata_if_exists(Path::new(name)), Ok(Some(meta)) if !meta.is_symlink && meta.is_file)
            && check_peer_hang_report_lock(&dir, pid) == PeerLockStatus::Unlocked
        {
            stale.push((pid, name.to_owned()));
        }
    }
    for lock_pid in lock_pids {
        if !stale.iter().any(|(pid, _)| *pid == lock_pid) {
            let _ = check_peer_hang_report_lock(&dir, lock_pid);
        }
    }
    if stale.is_empty() {
        return None;
    }
    stale.sort_by_key(|(pid, _)| *pid);

    let mut summaries = Vec::new();
    for (pid, name) in stale {
        let summary = match dir.read_regular_file_utf8(Path::new(&name), MAX_HANG_REPORT_READ_BYTES) {
            Ok(content) => extract_prior_hang_summary(&content, pid),
            Err(_) => format!("pid={pid} (unreadable report)"),
        };
        rotate_existing_hang_history(&dir);
        let target_name = rotated_hang_report_filename(1);
        if dir.rename_entry(Path::new(&name), Path::new(&target_name)).is_err() {
            let _ = dir.remove_file(Path::new(&name));
        }
        summaries.push(summary);
    }

    let combined = summaries.join("; ");
    crate::startup_log::log_line("hang_watch.prior_hang", &format!("detected prior force-killed hang report(s): {combined}"));
    global_hang_beacon().set_prior_hang_summary(&combined);
    Some(format!(
        "CurveBook detected an unresponsive UI hang from a previous session ({combined}). \
         Use Help › Copy Troubleshooting Info if you want to include diagnostics in a bug report."
    ))
}

/// Background UI hang watchdog thread handle; stops cleanly on [`Drop`].
pub struct HangWatchdog {
    stop_tx: Option<mpsc::Sender<()>>,
    join: Option<JoinHandle<()>>,
    logs_dir: PathBuf,
    report_file_name: String,
    lock_file_name: String,
    lock_file: Option<std::fs::File>,
}

impl HangWatchdog {
    /// Spawn the background hang watchdog with the default 500 ms poll interval and 3,000 ms stall threshold.
    #[must_use]
    pub fn spawn(beacon: Arc<HangBeacon>, logs_dir: PathBuf) -> Option<Self> {
        Self::spawn_with_config(beacon, logs_dir, Duration::from_millis(DEFAULT_POLL_INTERVAL_MS), DEFAULT_STALL_THRESHOLD_MS, std::process::id())
    }

    /// Spawn the background hang watchdog with an optional low-overhead periodic tick callback
    /// (for example renewing live recovery journal leases while the desktop window is completely
    /// idle, without touching `egui` or requesting repaints).
    #[must_use]
    pub fn spawn_with_periodic_tick<F>(beacon: Arc<HangBeacon>, logs_dir: PathBuf, tick_interval: Duration, on_tick: F) -> Option<Self>
    where
        F: FnMut() + Send + 'static,
    {
        Self::spawn_with_config_and_tick(
            beacon,
            logs_dir,
            Duration::from_millis(DEFAULT_POLL_INTERVAL_MS),
            DEFAULT_STALL_THRESHOLD_MS,
            std::process::id(),
            Some((tick_interval, Box::new(on_tick))),
        )
    }

    /// Spawn the background hang watchdog with explicit timing and PID (used by deterministic tests).
    #[must_use]
    pub fn spawn_with_config(beacon: Arc<HangBeacon>, logs_dir: PathBuf, poll_interval: Duration, threshold_ms: u64, pid: u32) -> Option<Self> {
        Self::spawn_with_config_and_tick(beacon, logs_dir, poll_interval, threshold_ms, pid, None)
    }

    /// Spawn the background hang watchdog with explicit timing, PID, and optional periodic tick callback.
    #[must_use]
    pub fn spawn_with_config_and_tick(
        beacon: Arc<HangBeacon>,
        logs_dir: PathBuf,
        poll_interval: Duration,
        threshold_ms: u64,
        pid: u32,
        periodic_tick: Option<(Duration, Box<dyn FnMut() + Send + 'static>)>,
    ) -> Option<Self> {
        Self::spawn_with_spawner(beacon, logs_dir, poll_interval, threshold_ms, pid, periodic_tick, |task| {
            std::thread::Builder::new().name(String::from("curvebook-hang-watch")).spawn(task)
        })
    }

    fn spawn_with_spawner(
        beacon: Arc<HangBeacon>,
        logs_dir: PathBuf,
        poll_interval: Duration,
        threshold_ms: u64,
        pid: u32,
        mut periodic_tick: Option<(Duration, Box<dyn FnMut() + Send + 'static>)>,
        spawner: impl FnOnce(Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<JoinHandle<()>>,
    ) -> Option<Self> {
        let (stop_tx, stop_rx) = mpsc::channel();
        let report_file_name = hang_report_filename(pid);
        let lock_file_name = hang_report_lock_filename(pid);
        let lock_file = try_acquire_hang_report_lock(&logs_dir, &lock_file_name);
        let thread_logs_dir = logs_dir.clone();
        let thread_file_name = report_file_name.clone();

        let join = match spawner(Box::new(move || {
            let mut stall_active = false;
            let mut report_written = false;
            let mut last_stall_ms = 0u64;
            let mut last_phase = HangPhase::Idle;
            let mut last_periodic_tick = Instant::now();
            loop {
                match stop_rx.recv_timeout(poll_interval) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                if let Some((interval, ref mut on_tick)) = periodic_tick
                    && last_periodic_tick.elapsed() >= interval
                {
                    last_periodic_tick = Instant::now();
                    on_tick();
                }
                if let Some((phase, elapsed_ms)) = beacon.elapsed_stall_ms(beacon.monotonic_ms())
                    && elapsed_ms >= threshold_ms
                {
                    last_stall_ms = elapsed_ms;
                    last_phase = phase;
                    if !stall_active {
                        stall_active = true;
                        let report = beacon.format_hang_report(elapsed_ms, phase, pid, now_epoch_ms());
                        match write_hang_report_atomic(&thread_logs_dir, &thread_file_name, &report) {
                            Ok(()) => report_written = true,
                            Err(err) => {
                                crate::startup_log::log_line(
                                    "hang_watch.report_error",
                                    &format!("failed to write hang report `{thread_file_name}`: {err}"),
                                );
                            }
                        }
                        crate::startup_log::log_line(
                            "hang_watch.stall",
                            &format!("UI phase={} stalled for {}ms (report={})", phase.label(), elapsed_ms, thread_file_name),
                        );
                    }
                } else if stall_active {
                    beacon.record_stall_recovery(last_stall_ms);
                    if report_written {
                        remove_hang_report_best_effort(&thread_logs_dir, &thread_file_name);
                        report_written = false;
                    }
                    crate::startup_log::log_line(
                        "hang_watch.recovered",
                        &format!("UI recovered after {}ms stall in phase={}", last_stall_ms, last_phase.label()),
                    );
                    stall_active = false;
                    last_stall_ms = 0;
                }
            }
            if report_written {
                remove_hang_report_best_effort(&thread_logs_dir, &thread_file_name);
            }
        })) {
            Ok(handle) => handle,
            Err(_) => {
                drop(lock_file);
                remove_hang_report_best_effort(&logs_dir, &lock_file_name);
                return None;
            }
        };

        Some(Self { stop_tx: Some(stop_tx), join: Some(join), logs_dir, report_file_name, lock_file_name, lock_file })
    }
}

impl Drop for HangWatchdog {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
        drop(self.lock_file.take());
        remove_hang_report_best_effort(&self.logs_dir, &self.report_file_name);
        remove_hang_report_best_effort(&self.logs_dir, &self.lock_file_name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cb_hang_watch_{tag}_{}_{}", std::process::id(), now_epoch_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn hang_beacon_ring_buffers_enforce_bounds_and_privacy_sanitization() {
        let beacon = HangBeacon::new();
        for idx in 0..12 {
            beacon.record_command_id(&format!("edit.cmd{idx}:/secret/path/file.curvebook?param=1"));
        }
        let cmds = beacon.recent_commands_snapshot();
        assert_eq!(cmds.len(), MAX_RECENT_COMMANDS);
        assert_eq!(cmds.first().map(String::as_str), Some("edit.cmd4"));
        assert_eq!(cmds.last().map(String::as_str), Some("edit.cmd11"));
        assert!(cmds.iter().all(|c| !c.contains('/') && !c.contains("secret")));

        for ms in 1u32..=20 {
            beacon.record_frame_duration_ms(ms);
        }
        let frames = beacon.recent_frame_ms_snapshot();
        assert_eq!(frames.len(), MAX_RECENT_FRAME_MS);
        assert_eq!(frames.first().copied(), Some(5));
        assert_eq!(frames.last().copied(), Some(20));

        beacon.set_gpu_summary("rung=PlatformDefault backend=Vulkan\nname=TestGPU");
        let info = beacon.format_troubleshooting_info();
        assert!(info.contains("CurveBook Troubleshooting Info (privacy-clean)"));
        assert!(info.contains("gpu: rung=PlatformDefault backend=Vulkan name=TestGPU"));
        assert!(info.contains("edit.cmd11"));
        assert!(info.contains("max=20ms"));
    }

    #[test]
    fn hang_beacon_phase_pause_and_elapsed_stall_semantics() {
        let beacon = Arc::new(HangBeacon::new());
        assert_eq!(beacon.elapsed_stall_ms(10_000), None);

        beacon.enter_phase_at(HangPhase::Logic, 1_000);
        assert_eq!(beacon.elapsed_stall_ms(4_500), Some((HangPhase::Logic, 3_500)));

        // Advancing into UI keeps the original frame start timestamp.
        beacon.enter_phase_at(HangPhase::Ui, 2_000);
        assert_eq!(beacon.elapsed_stall_ms(4_500), Some((HangPhase::Ui, 3_500)));

        // Pausing suppresses stall detection.
        beacon.set_paused(true);
        assert_eq!(beacon.elapsed_stall_ms(9_000), None);
        beacon.set_paused(false);

        // RAII pause guard also suppresses stall detection.
        {
            let _guard = beacon.pause_guard();
            assert!(beacon.is_paused());
            assert_eq!(beacon.elapsed_stall_ms(9_000), None);
        }
        assert!(!beacon.is_paused());
        assert_eq!(beacon.elapsed_stall_ms(4_500), Some((HangPhase::Ui, 3_500)));

        beacon.end_frame_at(1_042);
        assert_eq!(beacon.elapsed_stall_ms(5_000), None);
        assert_eq!(beacon.recent_frame_ms_snapshot(), vec![42]);
    }

    #[test]
    fn hang_watchdog_writes_report_on_stall_and_removes_on_recovery() {
        let logs_dir = fresh_temp_dir("watchdog");
        let beacon = Arc::new(HangBeacon::new());
        beacon.record_command_id("graph.create");
        let test_pid = 424_242;
        let report_path = logs_dir.join(hang_report_filename(test_pid));

        let watchdog =
            HangWatchdog::spawn_with_config(Arc::clone(&beacon), logs_dir.clone(), Duration::from_millis(15), 40, test_pid).expect("spawn watchdog");

        // Enter an unpaused phase and wait past threshold.
        beacon.enter_phase(HangPhase::Ui);
        let mut wrote = false;
        for _ in 0..40 {
            if report_path.is_file() {
                wrote = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(wrote, "watchdog must write active hang-report-<pid>.txt on stall");
        let content = std::fs::read_to_string(&report_path).expect("read hang report");
        assert!(content.contains("phase: ui"));
        assert!(content.contains("recent_commands: graph.create"));

        // Finish frame and verify watchdog removes active report and records recovery.
        beacon.end_frame();
        let mut removed = false;
        for _ in 0..40 {
            if !report_path.exists() {
                removed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(removed, "watchdog must remove active hang report on recovery");
        let (stalls, max_ms) = beacon.stall_stats();
        assert_eq!(stalls, 1);
        assert!(max_ms >= 40);

        drop(watchdog);
        let _ = std::fs::remove_dir_all(&logs_dir);
    }

    #[test]
    fn startup_stale_hang_report_detection_rotates_bounded_history() {
        let logs_dir = fresh_temp_dir("rotate");
        // Seed existing rotated history up to MAX_ROTATED_HANG_REPORTS.
        std::fs::write(logs_dir.join("hang-report.1.txt"), "old-1").expect("write .1");
        std::fs::write(logs_dir.join("hang-report.2.txt"), "old-2").expect("write .2");
        std::fs::write(logs_dir.join("hang-report.3.txt"), "old-3").expect("write .3");
        let stale_path = logs_dir.join("hang-report-99999.txt");
        std::fs::write(&stale_path, "CurveBook UI Hang Report\nphase: ui\nstall_ms: 4200\n").expect("write stale");

        let notice = inspect_and_rotate_stale_hang_reports(&logs_dir, std::process::id()).expect("should detect stale report");
        assert!(notice.contains("pid=99999"));
        assert!(notice.contains("phase=ui"));
        assert!(notice.contains("stall_ms=4200"));
        assert!(!stale_path.exists(), "stale active report should be rotated away");
        assert!(std::fs::read_to_string(logs_dir.join("hang-report.1.txt")).expect("read .1").contains("stall_ms: 4200"));
        assert_eq!(std::fs::read_to_string(logs_dir.join("hang-report.2.txt")).expect("read .2"), "old-1");
        assert_eq!(std::fs::read_to_string(logs_dir.join("hang-report.3.txt")).expect("read .3"), "old-2");
        assert!(!logs_dir.join("hang-report.4.txt").exists(), "rotated history must stay bounded");

        let _ = std::fs::remove_dir_all(&logs_dir);
    }

    #[test]
    fn cb_1307_watchdog_tracks_stall_and_recovery_when_report_write_fails() {
        let base_dir = fresh_temp_dir("cb1307_unwritable");
        let blocking_file = base_dir.join("not_a_dir");
        std::fs::write(&blocking_file, b"blocker").expect("create regular file");
        let unwritable_logs = blocking_file.join("logs");

        let beacon = Arc::new(HangBeacon::new());
        let watchdog =
            HangWatchdog::spawn_with_config(Arc::clone(&beacon), unwritable_logs, Duration::from_millis(10), 25, 777_777).expect("spawn watchdog");

        beacon.enter_phase(HangPhase::Ui);
        std::thread::sleep(Duration::from_millis(80));
        beacon.end_frame();

        let mut recovered = false;
        for _ in 0..40 {
            let (stalls, max_ms) = beacon.stall_stats();
            if stalls == 1 && max_ms >= 25 {
                recovered = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(recovered, "CB-1307: stall_active and recovery metrics must still work when report write fails");

        drop(watchdog);
        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn cb_1308_hang_beacon_uses_monotonic_clock_for_live_durations() {
        let beacon = HangBeacon::new();
        let t0 = beacon.monotonic_ms();
        beacon.enter_phase(HangPhase::Logic);
        std::thread::sleep(Duration::from_millis(15));
        let (phase, elapsed) = beacon.elapsed_stall_ms(beacon.monotonic_ms()).expect("active stall");
        assert_eq!(phase, HangPhase::Logic);
        assert!((10..5_000).contains(&elapsed), "CB-1308: elapsed must come from monotonic Instant, got {elapsed}ms");

        beacon.end_frame();
        assert_eq!(beacon.elapsed_stall_ms(beacon.monotonic_ms()), None);
        let frames = beacon.recent_frame_ms_snapshot();
        assert_eq!(frames.len(), 1);
        assert!(frames.first().copied().is_some_and(|ms| (10..5_000).contains(&ms)));
        assert!(beacon.monotonic_ms() >= t0);
    }

    #[test]
    fn cb_1266_live_peer_advisory_lock_prevents_rotation_until_peer_dies() {
        let logs_dir = fresh_temp_dir("cb1266_peer_lock");
        let beacon = Arc::new(HangBeacon::new());
        let peer_pid = 888_888;
        let report_path = logs_dir.join(hang_report_filename(peer_pid));
        let lock_path = logs_dir.join(hang_report_lock_filename(peer_pid));

        let peer_watchdog =
            HangWatchdog::spawn_with_config(Arc::clone(&beacon), logs_dir.clone(), Duration::from_millis(15), 30, peer_pid).expect("spawn peer");
        assert!(lock_path.is_file(), "watchdog must hold peer advisory lockfile");

        beacon.enter_phase(HangPhase::Ui);
        let mut wrote = false;
        for _ in 0..40 {
            if report_path.is_file() {
                wrote = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(wrote, "peer watchdog must write active hang report");

        // While peer_watchdog is alive and holding its lock, another instance must NOT steal/rotate its report.
        assert_eq!(inspect_and_rotate_stale_hang_reports(&logs_dir, std::process::id()), None);
        assert!(report_path.is_file(), "CB-1266: live peer hang report must remain untouched");
        assert!(!logs_dir.join("hang-report.1.txt").exists());

        // Simulate a force-killed peer: write an unlocked stale report + stale lockfile (no open lock holder).
        drop(peer_watchdog);
        std::fs::write(&report_path, "CurveBook UI Hang Report\nphase: logic\nstall_ms: 5100\n").expect("write crashed report");
        std::fs::write(&lock_path, b"").expect("write unlocked stale lockfile");

        let notice = inspect_and_rotate_stale_hang_reports(&logs_dir, std::process::id()).expect("unlocked crashed report must rotate");
        assert!(notice.contains("pid=888888"));
        assert!(!report_path.exists());
        assert!(!lock_path.exists(), "stale unlocked lockfile should be cleaned up");
        assert!(logs_dir.join("hang-report.1.txt").is_file());

        let _ = std::fs::remove_dir_all(&logs_dir);
    }

    #[test]
    fn pause_guard_drop_and_unpause_refresh_active_frame_start_without_charging_dialog_time() {
        let beacon = Arc::new(HangBeacon::new());
        // Simulate a frame that started long before a blocking OS file dialog closed.
        beacon.enter_phase_at(HangPhase::Ui, 1);
        std::thread::sleep(Duration::from_millis(25));
        let guard = beacon.pause_guard();
        assert!(beacon.is_paused());
        assert_eq!(beacon.elapsed_stall_ms(beacon.monotonic_ms()), None);
        drop(guard);

        let now = beacon.monotonic_ms();
        let (phase, stall_ms) = beacon.elapsed_stall_ms(now).expect("active frame after pause guard drop");
        assert_eq!(phase, HangPhase::Ui);
        assert!(stall_ms < 20, "paused dialog duration must not count as active stall (got {stall_ms}ms)");

        // Explicit set_paused(true) -> set_paused_at(false, t) refreshes active frame start to `t`.
        beacon.enter_phase_at(HangPhase::Logic, 100);
        beacon.set_paused(true);
        beacon.set_paused_at(false, 5_000);
        assert_eq!(beacon.elapsed_stall_ms(5_050), Some((HangPhase::Logic, 50)));

        // When idle (`frame_start_mono_ms == 0`), unpausing must NOT fabricate an active frame.
        beacon.end_frame_at(5_100);
        beacon.set_paused(true);
        beacon.set_paused_at(false, 9_000);
        assert_eq!(beacon.elapsed_stall_ms(9_500), None);
    }

    #[test]
    fn hang_watchdog_cleans_up_lock_file_when_thread_spawn_fails() {
        let logs_dir = fresh_temp_dir("spawn_fail_cleanup");
        let beacon = Arc::new(HangBeacon::new());
        let test_pid = 515_151;
        let lock_path = logs_dir.join(hang_report_lock_filename(test_pid));

        let res = HangWatchdog::spawn_with_spawner(beacon, logs_dir.clone(), Duration::from_millis(10), 50, test_pid, None, |_task| {
            Err(std::io::Error::new(std::io::ErrorKind::ResourceBusy, "simulated thread spawn failure"))
        });
        assert!(res.is_none());
        assert!(!lock_path.exists(), "failed watchdog thread spawn must remove empty hang-report-<pid>.lock");

        let _ = std::fs::remove_dir_all(&logs_dir);
    }

    #[test]
    fn hang_watchdog_periodic_tick_fires_while_idle() {
        let logs_dir = fresh_temp_dir("periodic_tick");
        let beacon = Arc::new(HangBeacon::new());
        let ticks = Arc::new(AtomicU32::new(0));
        let ticks_bg = Arc::clone(&ticks);
        let watchdog = HangWatchdog::spawn_with_config_and_tick(
            beacon,
            logs_dir.clone(),
            Duration::from_millis(10),
            5_000,
            616_161,
            Some((
                Duration::from_millis(20),
                Box::new(move || {
                    ticks_bg.fetch_add(1, Ordering::AcqRel);
                }),
            )),
        )
        .expect("spawn watchdog with periodic tick");

        let deadline = Instant::now() + Duration::from_secs(2);
        while ticks.load(Ordering::Acquire) < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ticks.load(Ordering::Acquire) >= 2, "periodic tick must fire while UI beacon stays idle");

        drop(watchdog);
        let _ = std::fs::remove_dir_all(&logs_dir);
    }
}
