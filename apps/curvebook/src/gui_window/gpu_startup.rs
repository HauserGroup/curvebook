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
//!    `PlatformDefault -> Gl` on Linux/FreeBSD) without requiring manual environment variables.
//! 4. Upgrading CurveBook (`app_version` change) resets the ladder back to the platform default.
//!    Explicit non-empty `WGPU_BACKEND` overrides bypass the sentinel without modifying disk state.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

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
    /// Vulkan backend fallback.
    Vulkan,
    /// Non-Windows platform default (`egui-wgpu` default backends).
    PlatformDefault,
}

impl GpuFallbackRung {
    /// Human-readable label for `startup.log` and compatibility-mode notices.
    #[must_use]
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Dx12Hardware => "DirectX 12",
            Self::Dx12Warp => "DirectX 12 software compatibility (WARP)",
            Self::Gl => "OpenGL compatibility",
            Self::Vulkan => "Vulkan compatibility",
            Self::PlatformDefault => "default",
        }
    }

    /// Whether Windows adapter ranking should prefer `DeviceType::Cpu` (WARP) over hardware GPUs.
    #[must_use]
    #[cfg(any(target_os = "windows", test))]
    pub(super) const fn prefers_cpu_adapter(self) -> bool {
        matches!(self, Self::Dx12Warp)
    }

    /// Explicit `wgpu::Backends` bitmask required for this rung, or `None` to keep `egui-wgpu`'s default.
    #[must_use]
    pub(super) const fn wgpu_backends_override(self) -> Option<Backends> {
        match self {
            Self::Dx12Hardware | Self::Dx12Warp => Some(Backends::DX12),
            Self::Gl => Some(Backends::GL),
            Self::Vulkan => Some(Backends::VULKAN),
            Self::PlatformDefault => None,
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
        "linux" | "freebsd" => &[GpuFallbackRung::PlatformDefault, GpuFallbackRung::Gl],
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

/// Load `gpu-startup-state.json` using bounded regular-file I/O, distinguishing forward-incompatible
/// newer schema versions from corrupt payloads so newer files are never overwritten.
#[must_use]
pub(super) fn load_gpu_startup_state(path: &Path) -> GpuStartupLoadOutcome {
    let bytes = match curvebook_platform::fs::read_regular_file_bytes_if_exists(path, MAX_GPU_STARTUP_STATE_BYTES) {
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
    let Some(parent) = lock_path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return StartupLockAttempt::Unavailable(String::from("startup lock path has no parent directory"));
    };
    if let Err(err) = std::fs::create_dir_all(parent) {
        return StartupLockAttempt::Unavailable(err.to_string());
    }
    let dir = match curvebook_platform::ConfinedDir::open_ambient(parent) {
        Ok(dir) => dir,
        Err(err) => return StartupLockAttempt::Unavailable(err.to_string()),
    };
    let file = match dir.open_regular_file_append(Path::new(GPU_STARTUP_LOCK_FILE)) {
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

    /// Disarm the sentinel after a rendered frame has survived swapchain presentation.
    pub(super) fn mark_frame_survived(&self) {
        self.disarm_with_reason("disarmed after rendered frame");
    }

    /// Disarm the sentinel when `eframe::run_native` exits cleanly (`Ok(())`) before frame 2.
    pub(super) fn disarm_on_clean_exit(&self) {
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
    let bytes = serde_json::to_vec_pretty(state).map_err(|err| err.to_string())?;
    curvebook_platform::fs::write_atomic(path, &bytes).map_err(|err| err.to_string())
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
}
