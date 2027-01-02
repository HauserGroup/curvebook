//! Crash-safe desktop GPU startup sentinel and automatic safe-mode fallback ladder.
//!
//! Native GPU drivers (for example buggy Windows vendor Vulkan ICDs such as Intel `igvk64.dll`,
//! or broken hardware DX12 drivers) can crash the process with a native access violation before
//! Rust error handling or panic hooks run. This module persists a small versioned JSON state file
//! (`gpu-startup-state.json`) alongside `startup.log` using atomic writes:
//!
//! 1. Before `eframe::run_native`, CurveBook arms `in_progress = true` for the active backend rung.
//! 2. Once two frames have rendered (`frame_seq >= 2`, proving at least one full `egui` + `wgpu`
//!    submit/present cycle survived) or `eframe::run_native` returns `Ok(())`, CurveBook disarms
//!    `in_progress = false` and records `last_good_rung`.
//! 3. If the previous launch left `in_progress = true`, the next launch automatically steps down
//!    the platform fallback ladder (`Dx12Hardware -> Dx12Warp -> Gl -> Vulkan` on Windows;
//!    `PlatformDefault -> MacOsGlow` on macOS; `PlatformDefault -> Gl -> SoftwareGl` on Linux/FreeBSD) without
//!    requiring manual environment variables.
//! 4. Upgrading CurveBook (`app_version` change) resets the ladder back to the platform default.
//!    Explicit non-empty `WGPU_BACKEND` overrides bypass the sentinel without modifying disk state.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use curvebook_platform::{AtomicWriteGuard, ConfinedDir};
use eframe::egui_wgpu::wgpu::Backends;
use serde::{Deserialize, Serialize};

/// Current persisted schema version for `gpu-startup-state.json`.
pub(super) const CURRENT_GPU_STARTUP_STATE_VERSION: u32 = 1;

/// Filename stored alongside `startup.log` inside CurveBook's `<data_dir>`.
pub(super) const GPU_STARTUP_STATE_FILE: &str = "gpu-startup-state.json";

/// Advisory lockfile held while an instance is in its GPU startup window (`CB-631`).
const GPU_STARTUP_LOCK_FILE: &str = "gpu-startup-state.lock";

/// Upper bound on `gpu-startup-state.json` size read from disk (`16 KiB`).
const MAX_GPU_STARTUP_STATE_BYTES: usize = 16 * 1024;
/// Default first-frame hang timeout in milliseconds (`20 s`).
pub(super) const FIRST_FRAME_TIMEOUT_MS: u64 = 20_000;
/// Maximum `/sys/class/drm` directory entries inspected during Linux adapter ranking.
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
const MAX_DRM_SYSFS_ENTRIES: usize = 128;
/// Maximum bytes read from a single Linux sysfs attribute file (`64 KiB`; sysfs reports `PAGE_SIZE`, up to 64 KiB on ARM64).
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
const MAX_DRM_SYSFS_FILE_BYTES: usize = 64 * 1024;

/// Ordered graphics backend rungs tried across launches if startup crashes or fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum GpuFallbackRung {
    /// Windows default: DirectX 12 with hardware GPUs ranked ahead of WARP.
    Dx12Hardware,
    /// Windows software fallback: DirectX 12 with Microsoft Basic Render Driver (WARP / CPU) ranked first.
    Dx12Warp,
    /// OpenGL backend fallback.
    Gl,
    /// Linux/FreeBSD final software OpenGL fallback (`LIBGL_ALWAYS_SOFTWARE=1`).
    SoftwareGl,
    /// Vulkan backend fallback.
    Vulkan,
    /// Non-Windows platform default (`egui-wgpu` default backends).
    PlatformDefault,
    /// macOS OpenGL (`eframe::Renderer::Glow`) fallback for non-Metal or broken-Metal Macs.
    MacOsGlow,
}

impl GpuFallbackRung {
    /// Human-readable label for `startup.log` and compatibility-mode notices.
    #[must_use]
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Dx12Hardware => "DirectX 12",
            Self::Dx12Warp => "DirectX 12 software compatibility (WARP)",
            Self::Gl => "OpenGL compatibility",
            Self::SoftwareGl => "OpenGL software compatibility",
            Self::Vulkan => "Vulkan compatibility",
            Self::PlatformDefault => "default",
            Self::MacOsGlow => "macOS OpenGL compatibility",
        }
    }

    /// Whether this rung switches `eframe` from `wgpu` to `Renderer::Glow` (macOS OpenGL fallback).
    #[cfg(any(target_os = "macos", test))]
    #[must_use]
    pub(super) const fn uses_glow_renderer(self) -> bool {
        matches!(self, Self::MacOsGlow)
    }

    /// Whether Windows adapter ranking should prefer `DeviceType::Cpu` (WARP) over hardware GPUs.
    #[must_use]
    #[cfg(any(target_os = "windows", test))]
    pub(super) const fn prefers_cpu_adapter(self) -> bool {
        matches!(self, Self::Dx12Warp)
    }

    /// Whether Linux/FreeBSD should run in software OpenGL mode (`LIBGL_ALWAYS_SOFTWARE=1`).
    #[must_use]
    #[cfg(any(target_os = "linux", target_os = "freebsd", test))]
    pub(super) const fn prefers_software_gl(self) -> bool {
        matches!(self, Self::SoftwareGl)
    }

    /// Explicit `wgpu::Backends` bitmask required for this rung, or `None` to keep `egui-wgpu`'s default.
    #[must_use]
    pub(super) const fn wgpu_backends_override(self) -> Option<Backends> {
        match self {
            Self::Dx12Hardware | Self::Dx12Warp => Some(Backends::DX12),
            Self::Gl | Self::SoftwareGl => Some(Backends::GL),
            Self::Vulkan => Some(Backends::VULKAN),
            Self::PlatformDefault | Self::MacOsGlow => None,
        }
    }
}

/// Persisted JSON payload for `<data_dir>/gpu-startup-state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct GpuStartupState {
    pub(super) format_version: u32,
    pub(super) app_version: String,
    pub(super) in_progress: bool,
    pub(super) active_rung: GpuFallbackRung,
    pub(super) last_good_rung: Option<GpuFallbackRung>,
    pub(super) consecutive_failures: u32,
}

/// Outcome of loading `<data_dir>/gpu-startup-state.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum GpuStartupLoadOutcome {
    Missing,
    Corrupt(String),
    NewerVersion { version: u32 },
    Loaded(GpuStartupState),
}

/// Pure startup decision computed before constructing `WgpuConfiguration`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GpuStartupPlan {
    pub(super) active_rung: GpuFallbackRung,
    pub(super) last_good_rung: Option<GpuFallbackRung>,
    pub(super) consecutive_failures: u32,
    pub(super) stepped_down: bool,
    pub(super) can_persist: bool,
}

/// Platform-ordered backend fallback ladder.
#[must_use]
pub(super) fn platform_fallback_ladder(target_os: &str) -> &'static [GpuFallbackRung] {
    match target_os {
        "windows" => &[GpuFallbackRung::Dx12Hardware, GpuFallbackRung::Dx12Warp, GpuFallbackRung::Gl, GpuFallbackRung::Vulkan],
        "macos" => &[GpuFallbackRung::PlatformDefault, GpuFallbackRung::MacOsGlow],
        "linux" | "freebsd" => &[GpuFallbackRung::PlatformDefault, GpuFallbackRung::Gl, GpuFallbackRung::SoftwareGl],
        _ => &[GpuFallbackRung::PlatformDefault],
    }
}

/// Resolve the effective `wgpu::Backends` override for any platform.
///
/// Returns `(backends_override, ignored_empty_env)` where `ignored_empty_env` is `true` when
/// `WGPU_BACKEND` was set in the environment but parsed to `Backends::empty()` (empty string or
/// unrecognized backend name), in which case CurveBook falls back to `rung` rather than
/// enumerating zero adapters.
#[must_use]
pub(super) fn resolve_wgpu_backends(env_override: Option<Backends>, rung: GpuFallbackRung) -> (Option<Backends>, bool) {
    match env_override {
        Some(backends) if !backends.is_empty() => (Some(backends), false),
        Some(_) => (rung.wgpu_backends_override(), true),
        None => (rung.wgpu_backends_override(), false),
    }
}

/// Resolve the concrete Windows `wgpu::Backends` bitmask for `rung` and optional `WGPU_BACKEND`.
#[cfg(any(target_os = "windows", test))]
#[must_use]
pub(super) fn resolve_windows_wgpu_backends(env_override: Option<Backends>, rung: GpuFallbackRung) -> (Backends, bool) {
    let (resolved, ignored_empty_env) = resolve_wgpu_backends(env_override, rung);
    (resolved.unwrap_or(Backends::DX12), ignored_empty_env)
}

fn open_safe_state_parent(path: &Path, create_if_missing: bool) -> Result<Option<(ConfinedDir, &OsStr)>, String> {
    let file_name = path.file_name().ok_or_else(|| format!("GPU startup state path `{}` has no file name", path.display()))?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| format!("GPU startup state path `{}` has no parent directory", path.display()))?;
    match std::fs::symlink_metadata(parent) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(format!("refusing symlink or non-directory parent `{}`", parent.display()));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if !create_if_missing {
                return Ok(None);
            }
            std::fs::create_dir_all(parent).map_err(|err| format!("failed to create directory `{}`: {err}", parent.display()))?;
            let created =
                std::fs::symlink_metadata(parent).map_err(|err| format!("failed to inspect created directory `{}`: {err}", parent.display()))?;
            if created.file_type().is_symlink() || !created.file_type().is_dir() {
                return Err(format!("refusing symlink or non-directory parent `{}`", parent.display()));
            }
        }
        Err(err) => {
            return Err(format!("failed to inspect directory `{}`: {err}", parent.display()));
        }
    }
    let dir = ConfinedDir::open_ambient(parent).map_err(|err| err.to_string())?;
    Ok(Some((dir, file_name)))
}

/// Load `gpu-startup-state.json` using bounded confined regular-file I/O, distinguishing
/// forward-incompatible newer schema versions from corrupt payloads so newer files are never
/// overwritten.
#[must_use]
pub(super) fn load_gpu_startup_state(path: &Path) -> GpuStartupLoadOutcome {
    let (dir, file_name) = match open_safe_state_parent(path, false) {
        Ok(Some(pair)) => pair,
        Ok(None) => return GpuStartupLoadOutcome::Missing,
        Err(err) => return GpuStartupLoadOutcome::Corrupt(err),
    };
    let rel = Path::new(file_name);
    match dir.symlink_metadata_if_exists(rel) {
        Ok(None) => return GpuStartupLoadOutcome::Missing,
        Ok(Some(meta)) if meta.is_symlink || !meta.is_file => {
            return GpuStartupLoadOutcome::Corrupt(format!("refusing symlink or non-regular `{}`", path.display()));
        }
        Ok(Some(_)) => {}
        Err(err) => return GpuStartupLoadOutcome::Corrupt(err.to_string()),
    }
    let bytes = match dir.read_regular_file_bytes_if_exists(rel, MAX_GPU_STARTUP_STATE_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return GpuStartupLoadOutcome::Missing,
        Err(err) => return GpuStartupLoadOutcome::Corrupt(err.to_string()),
    };

    let raw: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(val) => val,
        Err(err) => return GpuStartupLoadOutcome::Corrupt(err.to_string()),
    };

    let Some(version_u64) = raw.get("format_version").and_then(serde_json::Value::as_u64) else {
        return GpuStartupLoadOutcome::Corrupt(String::from("missing or non-integer format_version"));
    };
    let Ok(version) = u32::try_from(version_u64) else {
        return GpuStartupLoadOutcome::NewerVersion { version: u32::MAX };
    };
    if version > CURRENT_GPU_STARTUP_STATE_VERSION {
        return GpuStartupLoadOutcome::NewerVersion { version };
    }
    if version == 0 {
        return GpuStartupLoadOutcome::Corrupt(String::from("invalid format_version 0"));
    }

    match serde_json::from_value::<GpuStartupState>(raw) {
        Ok(state) => GpuStartupLoadOutcome::Loaded(state),
        Err(err) => GpuStartupLoadOutcome::Corrupt(err.to_string()),
    }
}

/// Compute the startup rung and persistence policy from previously saved state.
#[must_use]
pub(super) fn plan_gpu_startup(loaded: GpuStartupLoadOutcome, target_os: &str, app_version: &str, has_valid_env_override: bool) -> GpuStartupPlan {
    let ladder = platform_fallback_ladder(target_os);
    let default_rung = ladder.first().copied().unwrap_or(GpuFallbackRung::PlatformDefault);

    if has_valid_env_override {
        return GpuStartupPlan { active_rung: default_rung, last_good_rung: None, consecutive_failures: 0, stepped_down: false, can_persist: false };
    }

    match loaded {
        GpuStartupLoadOutcome::NewerVersion { .. } => {
            GpuStartupPlan { active_rung: default_rung, last_good_rung: None, consecutive_failures: 0, stepped_down: false, can_persist: false }
        }
        GpuStartupLoadOutcome::Missing | GpuStartupLoadOutcome::Corrupt(_) => {
            GpuStartupPlan { active_rung: default_rung, last_good_rung: None, consecutive_failures: 0, stepped_down: false, can_persist: true }
        }
        GpuStartupLoadOutcome::Loaded(state) => {
            if state.app_version != app_version {
                return GpuStartupPlan {
                    active_rung: default_rung,
                    last_good_rung: None,
                    consecutive_failures: 0,
                    stepped_down: false,
                    can_persist: true,
                };
            }
            if state.in_progress {
                let current_idx = ladder.iter().position(|&r| r == state.active_rung).unwrap_or(0);
                let next_idx = current_idx.saturating_add(1).min(ladder.len().saturating_sub(1));
                let next_rung = ladder.get(next_idx).copied().unwrap_or(default_rung);
                GpuStartupPlan {
                    active_rung: next_rung,
                    last_good_rung: state.last_good_rung.filter(|r| ladder.contains(r)),
                    consecutive_failures: state.consecutive_failures.saturating_add(1),
                    stepped_down: next_rung != default_rung,
                    can_persist: true,
                }
            } else {
                let chosen = state.last_good_rung.filter(|r| ladder.contains(r)).unwrap_or(default_rung);
                GpuStartupPlan {
                    active_rung: chosen,
                    last_good_rung: state.last_good_rung.filter(|r| ladder.contains(r)),
                    consecutive_failures: 0,
                    stepped_down: chosen != default_rung,
                    can_persist: true,
                }
            }
        }
    }
}

/// Outcome of attempting to acquire the non-blocking GPU startup advisory lock (`CB-631`).
enum StartupLockAttempt {
    Acquired(std::fs::File),
    HeldByPeer,
    Unavailable(String),
}

fn try_acquire_startup_lock(state_path: &Path) -> StartupLockAttempt {
    let lock_path = state_path.with_file_name(GPU_STARTUP_LOCK_FILE);
    let (dir, file_name) = match open_safe_state_parent(&lock_path, true) {
        Ok(Some(pair)) => pair,
        Ok(None) => return StartupLockAttempt::Unavailable(String::from("startup lock parent directory is unavailable")),
        Err(err) => return StartupLockAttempt::Unavailable(err),
    };
    let file = match dir.open_regular_file_lock(Path::new(file_name)) {
        Ok(f) => f,
        Err(err) => return StartupLockAttempt::Unavailable(err.to_string()),
    };
    match file.try_lock() {
        Ok(()) => StartupLockAttempt::Acquired(file),
        Err(std::fs::TryLockError::WouldBlock) => StartupLockAttempt::HeldByPeer,
        Err(std::fs::TryLockError::Error(err)) => StartupLockAttempt::Unavailable(err.to_string()),
    }
}

/// Runtime guard that arms `gpu-startup-state.json` before `eframe::run_native` and disarms it
/// once two frames have rendered (or on clean exit).
pub(super) struct GpuStartupSentinel {
    path: Option<PathBuf>,
    app_version: String,
    plan: GpuStartupPlan,
    armed: AtomicBool,
    disarmed: AtomicBool,
    first_frame_timed_out: AtomicBool,
    /// Advisory OS lock held from sentinel initialization until disarm or process exit (`CB-631`).
    lock_file: curvebook_platform::sync::Mutex<Option<std::fs::File>>,
}

impl GpuStartupSentinel {
    /// Create a sentinel using `startup_log::log_dir()` (disabled when `startup_log` is uninitialized).
    #[must_use]
    pub(super) fn from_startup_log_dir(target_os: &str, app_version: &str, has_valid_env_override: bool) -> Self {
        let path = crate::startup_log::log_dir().map(|dir| dir.join(GPU_STARTUP_STATE_FILE));
        Self::from_state_path(path, target_os, app_version, has_valid_env_override)
    }

    /// Create a sentinel backed by an explicit state file path (or `None` to run in-memory only).
    #[must_use]
    pub(super) fn from_state_path(path: Option<PathBuf>, target_os: &str, app_version: &str, has_valid_env_override: bool) -> Self {
        let mut held_lock: Option<std::fs::File> = None;
        let mut peer_startup_active = false;
        if let Some(p) = path.as_deref()
            && !has_valid_env_override
        {
            match try_acquire_startup_lock(p) {
                StartupLockAttempt::Acquired(file) => held_lock = Some(file),
                StartupLockAttempt::HeldByPeer => {
                    peer_startup_active = true;
                    crate::startup_log::log_line(
                        "wgpu.sentinel",
                        "peer GPU startup lock is held; skipping crash step-down and state persistence for this launch",
                    );
                }
                StartupLockAttempt::Unavailable(err) => {
                    crate::startup_log::log_line("wgpu.sentinel", &format!("unable to acquire gpu-startup-state.lock: {err}"));
                }
            }
        }

        let loaded = match path.as_deref() {
            Some(p) if !has_valid_env_override => {
                let outcome = load_gpu_startup_state(p);
                match &outcome {
                    GpuStartupLoadOutcome::Corrupt(err) => {
                        crate::startup_log::log_line("wgpu.sentinel", &format!("ignoring corrupt gpu-startup-state.json: {err}"));
                    }
                    GpuStartupLoadOutcome::NewerVersion { version } => {
                        crate::startup_log::log_line(
                            "wgpu.sentinel",
                            &format!(
                                "gpu-startup-state.json has newer format_version={version} (max supported={CURRENT_GPU_STARTUP_STATE_VERSION}); leaving file untouched"
                            ),
                        );
                    }
                    GpuStartupLoadOutcome::Missing | GpuStartupLoadOutcome::Loaded(_) => {}
                }
                outcome
            }
            _ => GpuStartupLoadOutcome::Missing,
        };

        let plan = if peer_startup_active {
            // Another live CurveBook instance is currently in its GPU startup window (`CB-631`).
            // Do not misclassify its `in_progress = true` as a crash, and do not overwrite its state.
            let sanitized = match loaded {
                GpuStartupLoadOutcome::Loaded(mut state) => {
                    state.in_progress = false;
                    GpuStartupLoadOutcome::Loaded(state)
                }
                other => other,
            };
            let mut peer_plan = plan_gpu_startup(sanitized, target_os, app_version, false);
            peer_plan.can_persist = false;
            peer_plan
        } else {
            plan_gpu_startup(loaded, target_os, app_version, has_valid_env_override)
        };
        if !plan.can_persist {
            held_lock = None;
        }
        if plan.stepped_down {
            crate::startup_log::log_line(
                "wgpu.sentinel",
                &format!(
                    "using fallback graphics rung={:?} ({}) consecutive_failures={}",
                    plan.active_rung,
                    plan.active_rung.label(),
                    plan.consecutive_failures
                ),
            );
        }

        Self {
            path,
            app_version: app_version.to_owned(),
            plan,
            armed: AtomicBool::new(false),
            disarmed: AtomicBool::new(false),
            first_frame_timed_out: AtomicBool::new(false),
            lock_file: curvebook_platform::sync::Mutex::named("gpu_startup.lock_file", held_lock),
        }
    }

    /// Active graphics rung chosen for this launch.
    #[must_use]
    pub(super) fn active_rung(&self) -> GpuFallbackRung {
        self.plan.active_rung
    }

    /// Optional dismissible warning message when CurveBook launched in a fallback graphics mode.
    #[must_use]
    pub(super) fn compatibility_notice(&self) -> Option<String> {
        if !self.plan.stepped_down {
            return None;
        }
        Some(format!(
            "CurveBook started in {} mode after a previous graphics startup failure. \
             See docs/reference/troubleshooting.md#gpu-graphics or set WGPU_BACKEND to override.",
            self.plan.active_rung.label()
        ))
    }

    /// Whether the sentinel is currently armed and waiting for frame 2 (or clean exit) to disarm.
    #[must_use]
    pub(super) fn is_armed(&self) -> bool {
        self.armed.load(Ordering::Acquire) && !self.disarmed.load(Ordering::Acquire)
    }

    /// Persist `in_progress = true` atomically before `eframe::run_native`.
    pub(super) fn arm(&self) {
        if !self.plan.can_persist {
            return;
        }
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let state = GpuStartupState {
            format_version: CURRENT_GPU_STARTUP_STATE_VERSION,
            app_version: self.app_version.clone(),
            in_progress: true,
            active_rung: self.plan.active_rung,
            last_good_rung: self.plan.last_good_rung,
            consecutive_failures: self.plan.consecutive_failures,
        };
        if let Err(err) = write_state_atomic(path, &state) {
            crate::startup_log::log_line("wgpu.sentinel", &format!("failed to arm gpu-startup-state.json: {err}"));
            return;
        }
        self.armed.store(true, Ordering::Release);
    }

    /// Mark that the first-frame hang guard fired so `gpu-startup-state.json` stays armed
    /// across clean exit and the next launch steps down a fallback rung.
    pub(super) fn mark_first_frame_timed_out(&self) {
        self.first_frame_timed_out.store(true, Ordering::Release);
    }

    /// Whether the 20 s first-frame hang guard fired during this launch.
    #[must_use]
    pub(super) fn has_first_frame_timed_out(&self) -> bool {
        self.first_frame_timed_out.load(Ordering::Acquire)
    }

    /// Disarm the sentinel after a rendered frame has survived swapchain presentation.
    pub(super) fn mark_frame_survived(&self) {
        self.first_frame_timed_out.store(false, Ordering::Release);
        self.disarm_with_reason("disarmed after rendered frame");
    }

    /// Disarm the sentinel when `eframe::run_native` exits cleanly (`Ok(())`) before frame 2,
    /// unless the first-frame hang guard already fired.
    pub(super) fn disarm_on_clean_exit(&self) {
        if self.has_first_frame_timed_out() {
            crate::startup_log::log_line(
                "wgpu.sentinel",
                &format!("keeping gpu-startup-state.json armed after first-frame timeout (rung={:?})", self.plan.active_rung),
            );
            return;
        }
        self.disarm_with_reason("disarmed on clean exit");
    }

    fn disarm_with_reason(&self, reason: &str) {
        if !self.armed.load(Ordering::Acquire) || self.disarmed.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let state = GpuStartupState {
            format_version: CURRENT_GPU_STARTUP_STATE_VERSION,
            app_version: self.app_version.clone(),
            in_progress: false,
            active_rung: self.plan.active_rung,
            last_good_rung: Some(self.plan.active_rung),
            consecutive_failures: 0,
        };
        match write_state_atomic(path, &state) {
            Ok(()) => crate::startup_log::log_line("wgpu.sentinel", &format!("{reason} (rung={:?})", self.plan.active_rung)),
            Err(err) => crate::startup_log::log_line("wgpu.sentinel", &format!("failed to disarm gpu-startup-state.json: {err}")),
        }
        if let Ok(mut guard) = self.lock_file.lock() {
            *guard = None;
        }
    }
}

fn write_state_atomic(path: &Path, state: &GpuStartupState) -> Result<(), String> {
    let (confined, file_name) =
        open_safe_state_parent(path, true)?.ok_or_else(|| format!("GPU startup state parent directory for `{}` is unavailable", path.display()))?;
    let rel = Path::new(file_name);
    if let Some(meta) = confined.symlink_metadata_if_exists(rel).map_err(|err| err.to_string())?
        && (meta.is_symlink || !meta.is_file)
    {
        return Err(format!("refusing symlink or non-regular GPU startup state `{}`", path.display()));
    }
    let bytes = serde_json::to_vec_pretty(state).map_err(|err| err.to_string())?;
    confined.write_atomic_guarded(rel, &bytes, &AtomicWriteGuard::default()).map_err(|err| err.to_string())?;
    Ok(())
}

/// Connected Linux DRM display device discovered via `/sys/class/drm/cardN-*/status`
/// and `/sys/class/drm/cardN/device/{vendor,device}`.
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LinuxDrmDisplayDevice {
    pub(super) vendor_id: u32,
    pub(super) device_id: u32,
    pub(super) is_builtin_panel: bool,
}

#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
fn is_builtin_drm_connector(connector_suffix: &str) -> bool {
    let lower = connector_suffix.to_ascii_lowercase();
    lower.starts_with("edp") || lower.starts_with("lvds") || lower.starts_with("dsi")
}

#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
fn parse_drm_connector(entry_name: &str) -> Option<(&str, &str)> {
    let rest = entry_name.strip_prefix("card")?;
    let (card_digits, suffix) = rest.split_once('-')?;
    if card_digits.is_empty() || !card_digits.bytes().all(|b| b.is_ascii_digit()) || suffix.is_empty() {
        return None;
    }
    Some((card_digits, suffix))
}

#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
fn parse_hex_u32(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")).unwrap_or(trimmed);
    if hex.is_empty() {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// Safely scan a Linux `/sys/class/drm` directory (or mock directory in tests) for connected
/// display connectors and return deduplicated `(vendor_id, device_id, is_builtin_panel)` records.
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
#[must_use]
pub(super) fn read_linux_drm_connected_devices(drm_root: &Path) -> Vec<LinuxDrmDisplayDevice> {
    let Ok(entries) = std::fs::read_dir(drm_root) else {
        return Vec::new();
    };
    let mut devices: Vec<LinuxDrmDisplayDevice> = Vec::new();
    for entry in entries.take(MAX_DRM_SYSFS_ENTRIES).flatten() {
        let name_os = entry.file_name();
        let Some(name) = name_os.to_str() else {
            continue;
        };
        let Some((card_digits, connector_suffix)) = parse_drm_connector(name) else {
            continue;
        };
        let entry_path = entry.path();
        let Ok(status) = curvebook_platform::fs::read_regular_file_utf8(&entry_path.join("status"), MAX_DRM_SYSFS_FILE_BYTES) else {
            continue;
        };
        if status.trim() != "connected" {
            continue;
        }
        // On real Linux sysfs, `cardN-CONN/device` points to `cardN` (the DRM card), whereas PCI
        // `vendor`/`device` attributes live at `cardN/device/{vendor,device}` (`CB-1304`).
        let device_dir = drm_root.join(format!("card{card_digits}")).join("device");
        let Ok(vendor_raw) = curvebook_platform::fs::read_regular_file_utf8(&device_dir.join("vendor"), MAX_DRM_SYSFS_FILE_BYTES) else {
            continue;
        };
        let Ok(device_raw) = curvebook_platform::fs::read_regular_file_utf8(&device_dir.join("device"), MAX_DRM_SYSFS_FILE_BYTES) else {
            continue;
        };
        let (Some(vendor_id), Some(device_id)) = (parse_hex_u32(&vendor_raw), parse_hex_u32(&device_raw)) else {
            continue;
        };
        let is_builtin_panel = is_builtin_drm_connector(connector_suffix);
        if let Some(existing) = devices.iter_mut().find(|d| d.vendor_id == vendor_id && d.device_id == device_id) {
            existing.is_builtin_panel |= is_builtin_panel;
        } else {
            devices.push(LinuxDrmDisplayDevice { vendor_id, device_id, is_builtin_panel });
        }
    }
    devices
}

/// Return `true` when Linux/FreeBSD `SoftwareGl` rung should re-exec the current binary with
/// `LIBGL_ALWAYS_SOFTWARE=1` (avoiding `unsafe` in-process `set_var` under Rust 2024).
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
#[must_use]
pub(super) fn should_reexec_for_software_gl(rung: GpuFallbackRung, env_get: &(impl Fn(&str) -> Option<std::ffi::OsString> + ?Sized)) -> bool {
    if !rung.prefers_software_gl() {
        return false;
    }
    let already_software = env_get("LIBGL_ALWAYS_SOFTWARE").and_then(|v| v.into_string().ok()).is_some_and(|s| s.trim() == "1");
    let already_reexeced = env_get("CURVEBOOK_SOFTWARE_GL_REEXEC").and_then(|v| v.into_string().ok()).is_some_and(|s| s.trim() == "1");
    !already_software && !already_reexeced
}

/// Evaluate whether `SoftwareGl` re-exec is needed from `state_path` without leaving the
/// advisory startup lock held (`CB-1317`).
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
#[must_use]
pub fn should_reexec_software_gl_at_path(
    state_path: Option<PathBuf>,
    target_os: &str,
    app_version: &str,
    has_valid_env_override: bool,
    env_get: &(impl Fn(&str) -> Option<std::ffi::OsString> + ?Sized),
) -> bool {
    let sentinel = GpuStartupSentinel::from_state_path(state_path, target_os, app_version, has_valid_env_override);
    should_reexec_for_software_gl(sentinel.active_rung(), env_get)
}

/// Re-exec with `LIBGL_ALWAYS_SOFTWARE=1` before starting `PrimaryInstanceGuard` or control-server
/// guards on Linux/FreeBSD when the `SoftwareGl` fallback rung is active (`CB-1317`).
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn maybe_reexec_for_software_gl_before_guards(
    data_dir: Option<&Path>,
    env_get: &(impl Fn(&str) -> Option<std::ffi::OsString> + ?Sized),
) -> Result<(), super::NativeDesktopLaunchError> {
    let env_backends_override = eframe::egui_wgpu::wgpu::Backends::from_env();
    let has_valid_env_override = env_backends_override.is_some_and(|b| !b.is_empty());
    let state_path = data_dir.map(|dir| dir.join(GPU_STARTUP_STATE_FILE));
    if should_reexec_software_gl_at_path(state_path, std::env::consts::OS, env!("CARGO_PKG_VERSION"), has_valid_env_override, env_get) {
        crate::startup_log::log_line(
            "wgpu.sentinel",
            "re-execing with LIBGL_ALWAYS_SOFTWARE=1 before starting host guards for SoftwareGl fallback rung",
        );
        let Err(err) = curvebook_platform::reexec_current_exe_with_env(&[("LIBGL_ALWAYS_SOFTWARE", "1"), ("CURVEBOOK_SOFTWARE_GL_REEXEC", "1")]);
        return Err(super::NativeDesktopLaunchError {
            message: format!("failed to re-exec CurveBook with LIBGL_ALWAYS_SOFTWARE=1: {err}"),
            dialog_shown: false,
        });
    }
    Ok(())
}

/// Background guard that detects if `frame_seq` stays at `0` for longer than `timeout` while the
/// window is not minimized, logging `wgpu.first_frame_timeout` and keeping `gpu-startup-state.json`
/// armed so the next launch steps down a fallback rung.
pub(super) struct FirstFrameHangGuard {
    stop_tx: Option<mpsc::Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl FirstFrameHangGuard {
    /// Spawn the first-frame hang guard using the default 20 s timeout and 500 ms poll interval.
    #[must_use]
    pub(super) fn spawn(sentinel: Arc<GpuStartupSentinel>, frame_seq: Arc<AtomicU64>, minimized: Arc<AtomicBool>) -> Option<Self> {
        Self::spawn_with_config(sentinel, frame_seq, minimized, Duration::from_millis(500), Duration::from_millis(FIRST_FRAME_TIMEOUT_MS))
    }

    /// Spawn the first-frame hang guard with explicit poll interval and timeout (used by tests).
    #[must_use]
    pub(super) fn spawn_with_config(
        sentinel: Arc<GpuStartupSentinel>,
        frame_seq: Arc<AtomicU64>,
        minimized: Arc<AtomicBool>,
        poll_interval: Duration,
        timeout: Duration,
    ) -> Option<Self> {
        let (stop_tx, stop_rx) = mpsc::channel();
        let join = std::thread::Builder::new()
            .name(String::from("curvebook-first-frame-guard"))
            .spawn(move || {
                let mut visible_elapsed = Duration::ZERO;
                let mut last_tick = Instant::now();
                loop {
                    match stop_rx.recv_timeout(poll_interval) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    if frame_seq.load(Ordering::Acquire) > 0 {
                        break;
                    }
                    let now = Instant::now();
                    let delta = now.saturating_duration_since(last_tick);
                    last_tick = now;
                    if !minimized.load(Ordering::Acquire) {
                        visible_elapsed = visible_elapsed.saturating_add(delta);
                        if visible_elapsed >= timeout {
                            sentinel.mark_first_frame_timed_out();
                            crate::startup_log::log_line(
                                "wgpu.first_frame_timeout",
                                &format!(
                                    "no rendered frame within {}ms while window was visible (rung={:?}); keeping gpu-startup-state.json armed",
                                    timeout.as_millis(),
                                    sentinel.active_rung(),
                                ),
                            );
                            break;
                        }
                    }
                }
            })
            .ok()?;
        Some(Self { stop_tx: Some(stop_tx), join: Some(join) })
    }
}

impl Drop for FirstFrameHangGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(all(test, unix))]
mod lock_hardening_tests {
    use super::*;

    #[test]
    fn startup_lock_refuses_symlink_cb817() {
        let dir = std::env::temp_dir().join(format!("cb_gpu_lock_symlink_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let target = dir.join("decoy.txt");
        std::fs::write(&target, b"decoy").expect("write decoy");
        let lock = dir.join(GPU_STARTUP_LOCK_FILE);
        std::os::unix::fs::symlink(&target, &lock).expect("symlink");

        let attempt = try_acquire_startup_lock(&dir.join(GPU_STARTUP_STATE_FILE));
        assert!(matches!(attempt, StartupLockAttempt::Unavailable(_)), "CB-817: lockfile symlink must be refused");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_read_and_write_refuse_symlinked_target_and_parent() {
        let dir = std::env::temp_dir().join(format!("cb_gpu_state_symlink_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let outside = dir.join("outside");
        let data = dir.join("data");
        std::fs::create_dir_all(&outside).expect("mkdir outside");
        std::fs::create_dir_all(&data).expect("mkdir data");

        let victim = outside.join("victim.json");
        let victim_json = br#"{"format_version":1,"app_version":"0.1.0","in_progress":true,"active_rung":"platform_default","last_good_rung":null,"consecutive_failures":1}"#;
        std::fs::write(&victim, victim_json).expect("write victim");

        let state = GpuStartupState {
            format_version: CURRENT_GPU_STARTUP_STATE_VERSION,
            app_version: String::from("0.1.0"),
            in_progress: false,
            active_rung: GpuFallbackRung::PlatformDefault,
            last_good_rung: Some(GpuFallbackRung::PlatformDefault),
            consecutive_failures: 0,
        };

        // 1. Symlinked target file must be refused on both read and write without clobbering victim.
        let link_file = data.join(GPU_STARTUP_STATE_FILE);
        std::os::unix::fs::symlink(&victim, &link_file).expect("symlink state file");
        assert!(matches!(load_gpu_startup_state(&link_file), GpuStartupLoadOutcome::Corrupt(_)), "symlinked state file must be refused on load");
        assert!(write_state_atomic(&link_file, &state).is_err(), "symlinked state file must be refused on write");
        assert_eq!(std::fs::read(&victim).expect("read victim"), victim_json);

        // 2. Symlinked parent directory must be refused on both read and write without writing into outside.
        let link_parent = dir.join("linked_data");
        std::os::unix::fs::symlink(&outside, &link_parent).expect("symlink parent dir");
        let linked_state_path = link_parent.join(GPU_STARTUP_STATE_FILE);
        assert!(
            matches!(load_gpu_startup_state(&linked_state_path), GpuStartupLoadOutcome::Corrupt(_)),
            "symlinked parent dir must be refused on load"
        );
        assert!(write_state_atomic(&linked_state_path, &state).is_err(), "symlinked parent dir must be refused on write");
        assert!(!outside.join(GPU_STARTUP_STATE_FILE).exists(), "write must not follow symlinked parent dir");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod phase3_gpu_tests {
    use super::*;

    fn fresh_temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cb_gpu_p3_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn linux_drm_sysfs_parser_ranks_builtin_and_connected_devices() {
        let drm = fresh_temp_dir("drm");
        // Real Linux sysfs layout (`CB-1304`):
        // - `cardN/device/{vendor,device}` holds the PCI vendor/device IDs.
        // - `cardN-CONN/status` holds `connected` / `disconnected`, while `cardN-CONN/device`
        //   points to `cardN` (which does NOT directly contain `vendor` / `device`).
        let card0_dev = drm.join("card0").join("device");
        std::fs::create_dir_all(&card0_dev).expect("mkdir card0/device");
        std::fs::write(card0_dev.join("vendor"), "0x8086\n").expect("write vendor");
        std::fs::write(card0_dev.join("device"), "0x9a49\n").expect("write device");
        let edp = drm.join("card0-eDP-1");
        std::fs::create_dir_all(&edp).expect("mkdir edp");
        std::fs::write(edp.join("status"), "connected\n").expect("write status");
        #[cfg(unix)]
        std::os::unix::fs::symlink(drm.join("card0"), edp.join("device")).expect("symlink card0-eDP-1/device");

        // Connected external HDMI monitor on AMD dGPU (0x1002:0x73df)
        let card1_dev = drm.join("card1").join("device");
        std::fs::create_dir_all(&card1_dev).expect("mkdir card1/device");
        std::fs::write(card1_dev.join("vendor"), "0x1002\n").expect("write vendor");
        std::fs::write(card1_dev.join("device"), "0x73df\n").expect("write device");
        let hdmi = drm.join("card1-HDMI-A-1");
        std::fs::create_dir_all(&hdmi).expect("mkdir hdmi");
        std::fs::write(hdmi.join("status"), "connected\n").expect("write status");
        #[cfg(unix)]
        std::os::unix::fs::symlink(drm.join("card1"), hdmi.join("device")).expect("symlink card1-HDMI-A-1/device");

        // Disconnected DP port on NVIDIA GPU (must be ignored)
        let card2_dev = drm.join("card2").join("device");
        std::fs::create_dir_all(&card2_dev).expect("mkdir card2/device");
        std::fs::write(card2_dev.join("vendor"), "0x10de\n").expect("write vendor");
        std::fs::write(card2_dev.join("device"), "0x2484\n").expect("write device");
        let dp = drm.join("card2-DP-1");
        std::fs::create_dir_all(&dp).expect("mkdir dp");
        std::fs::write(dp.join("status"), "disconnected\n").expect("write status");

        // Unrelated directory entry (must be ignored)
        std::fs::create_dir_all(drm.join("renderD128")).expect("mkdir renderD128");

        let devices = read_linux_drm_connected_devices(&drm);
        assert_eq!(devices.len(), 2);
        assert!(devices.contains(&LinuxDrmDisplayDevice { vendor_id: 0x8086, device_id: 0x9a49, is_builtin_panel: true }));
        assert!(devices.contains(&LinuxDrmDisplayDevice { vendor_id: 0x1002, device_id: 0x73df, is_builtin_panel: false }));

        let _ = std::fs::remove_dir_all(&drm);
    }

    #[test]
    fn linux_fallback_ladder_ends_with_software_gl_and_reexec_policy() {
        assert_eq!(platform_fallback_ladder("linux"), &[GpuFallbackRung::PlatformDefault, GpuFallbackRung::Gl, GpuFallbackRung::SoftwareGl]);
        assert_eq!(platform_fallback_ladder("freebsd"), &[GpuFallbackRung::PlatformDefault, GpuFallbackRung::Gl, GpuFallbackRung::SoftwareGl]);
        assert_eq!(GpuFallbackRung::SoftwareGl.wgpu_backends_override(), Some(Backends::GL));
        assert!(GpuFallbackRung::SoftwareGl.prefers_software_gl());
        assert!(!GpuFallbackRung::Gl.prefers_software_gl());

        // Re-exec triggers only on SoftwareGl when neither LIBGL_ALWAYS_SOFTWARE nor guard is set.
        assert!(should_reexec_for_software_gl(GpuFallbackRung::SoftwareGl, &|_| None));
        assert!(!should_reexec_for_software_gl(GpuFallbackRung::Gl, &|_| None));
        assert!(!should_reexec_for_software_gl(GpuFallbackRung::SoftwareGl, &|k| {
            (k == "LIBGL_ALWAYS_SOFTWARE").then(|| std::ffi::OsString::from("1"))
        }));
        assert!(!should_reexec_for_software_gl(GpuFallbackRung::SoftwareGl, &|k| {
            (k == "CURVEBOOK_SOFTWARE_GL_REEXEC").then(|| std::ffi::OsString::from("1"))
        }));

        // Stepping down from Gl crash selects SoftwareGl.
        let crashed_gl = GpuStartupLoadOutcome::Loaded(GpuStartupState {
            format_version: CURRENT_GPU_STARTUP_STATE_VERSION,
            app_version: String::from("0.1.0"),
            in_progress: true,
            active_rung: GpuFallbackRung::Gl,
            last_good_rung: None,
            consecutive_failures: 1,
        });
        let plan = plan_gpu_startup(crashed_gl, "linux", "0.1.0", false);
        assert_eq!(plan.active_rung, GpuFallbackRung::SoftwareGl);
        assert!(plan.stepped_down);
    }

    #[test]
    fn first_frame_hang_guard_keeps_sentinel_armed_on_timeout_and_respects_minimized() {
        let dir = fresh_temp_dir("first_frame");
        let state_path = dir.join(GPU_STARTUP_STATE_FILE);
        let sentinel = Arc::new(GpuStartupSentinel::from_state_path(Some(state_path.clone()), "linux", "0.1.0", false));
        sentinel.arm();
        assert!(sentinel.is_armed());

        let frame_seq = Arc::new(AtomicU64::new(0));
        let minimized = Arc::new(AtomicBool::new(true));
        let guard = FirstFrameHangGuard::spawn_with_config(
            Arc::clone(&sentinel),
            Arc::clone(&frame_seq),
            Arc::clone(&minimized),
            Duration::from_millis(10),
            Duration::from_millis(40),
        )
        .expect("spawn first-frame guard");

        // While minimized, timeout must not fire.
        std::thread::sleep(Duration::from_millis(70));
        assert!(!sentinel.has_first_frame_timed_out(), "minimized window must not trip first-frame timeout");

        // Once unminimized with frame_seq == 0, timeout fires and keeps sentinel armed on clean exit.
        minimized.store(false, Ordering::Release);
        for _ in 0..30 {
            if sentinel.has_first_frame_timed_out() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(sentinel.has_first_frame_timed_out(), "visible frame_seq==0 window must trip timeout");
        drop(guard);

        sentinel.disarm_on_clean_exit();
        let loaded = load_gpu_startup_state(&state_path);
        match loaded {
            GpuStartupLoadOutcome::Loaded(state) => assert!(state.in_progress, "sentinel must stay armed after first-frame timeout"),
            other => panic!("unexpected state after timeout: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod macos_fallback_tests {
    use super::*;

    #[test]
    fn macos_ladder_steps_down_to_glow_and_surfaces_notice() {
        assert_eq!(platform_fallback_ladder("macos"), &[GpuFallbackRung::PlatformDefault, GpuFallbackRung::MacOsGlow]);
        assert!(!GpuFallbackRung::PlatformDefault.uses_glow_renderer());
        assert!(GpuFallbackRung::MacOsGlow.uses_glow_renderer());
        assert_eq!(GpuFallbackRung::MacOsGlow.wgpu_backends_override(), None);

        let crashed = GpuStartupLoadOutcome::Loaded(GpuStartupState {
            format_version: CURRENT_GPU_STARTUP_STATE_VERSION,
            app_version: String::from("0.1.0-beta.4"),
            in_progress: true,
            active_rung: GpuFallbackRung::PlatformDefault,
            last_good_rung: None,
            consecutive_failures: 0,
        });
        let plan = plan_gpu_startup(crashed.clone(), "macos", "0.1.0-beta.4", false);
        assert_eq!(plan.active_rung, GpuFallbackRung::MacOsGlow);
        assert!(plan.stepped_down);
        assert_eq!(plan.consecutive_failures, 1);

        // Explicit WGPU_BACKEND bypasses the macOS Glow fallback without persisting.
        let bypass = plan_gpu_startup(crashed, "macos", "0.1.0-beta.4", true);
        assert_eq!(bypass.active_rung, GpuFallbackRung::PlatformDefault);
        assert!(!bypass.stepped_down);
        assert!(!bypass.can_persist);
    }

    #[test]
    fn macos_glow_rung_roundtrips_json_and_emits_compatibility_notice() -> Result<(), Box<dyn std::error::Error>> {
        let json = serde_json::to_string(&GpuFallbackRung::MacOsGlow)?;
        assert_eq!(json, "\"mac_os_glow\"");
        let parsed: GpuFallbackRung = serde_json::from_str(&json)?;
        assert_eq!(parsed, GpuFallbackRung::MacOsGlow);

        let dir = std::env::temp_dir().join(format!(
            "cb-macos-glow-sentinel-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir)?;
        let state_path = dir.join(GPU_STARTUP_STATE_FILE);

        let s1 = GpuStartupSentinel::from_state_path(Some(state_path.clone()), "macos", "0.1.0-beta.4", false);
        assert_eq!(s1.active_rung(), GpuFallbackRung::PlatformDefault);
        assert!(s1.compatibility_notice().is_none());
        s1.arm();
        drop(s1);

        let s2 = GpuStartupSentinel::from_state_path(Some(state_path), "macos", "0.1.0-beta.4", false);
        assert_eq!(s2.active_rung(), GpuFallbackRung::MacOsGlow);
        assert!(s2.compatibility_notice().is_some_and(|n| n.contains("OpenGL")));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
