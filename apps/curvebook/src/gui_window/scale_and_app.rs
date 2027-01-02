#![forbid(unsafe_code)]

//! Font installation, UI scale adjustment, `eframe::App` trait implementation, wgpu diagnostics,
//! and native desktop launch entrypoints.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use curvebook_text::TrueTypeFont;
use eframe::egui;

use super::lifecycle::NativeDesktopGuards;
use super::window_geometry::{WindowGeometryPreferences, WindowGeometryTracker};
use super::{CleanupHook, CurveBookNativeApp};
use crate::desktop_host::{DesktopHostRuntime, DesktopWindowId};
use crate::live_control::LiveControlChannel;

fn build_cli_ttf_override(extra_ttf: Option<&[u8]>) -> Option<(String, Arc<egui::FontData>)> {
    let bytes = extra_ttf?;
    TrueTypeFont::parse(bytes)?;
    let key = String::from("cli-ttf-override");
    let mut font_data = egui::FontData::from_owned(bytes.to_vec());
    font_data.tweak = curvebook_ui_egui::egui_shell::fonts::primary_face_tweaks(bytes, 0).0;
    Some((key, Arc::new(font_data)))
}

/// Build `egui` font definitions using `curvebook_ui_egui::egui_shell::fonts`, optionally prepending an extra CLI TTF override.
#[must_use]
pub fn build_egui_font_definitions(extra_ttf: Option<&[u8]>) -> egui::FontDefinitions {
    let mut defs = curvebook_ui_egui::egui_shell::fonts::default_egui_font_definitions_cached();
    if let Some((key, font_data)) = build_cli_ttf_override(extra_ttf) {
        defs.font_data.insert(key.clone(), font_data);
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            defs.families.entry(family).or_default().insert(0, key.clone());
        }
    }
    defs
}

/// Build and install CurveBook's desktop font definitions (including `BOLD_FONT_FAMILY` and
/// `ALIGNED_NUMERAL_FONT_FAMILY` metadata) into `ctx` for the active startup `locale` (`CB-1577`).
pub fn install_desktop_font_definitions_for_locale(ctx: &egui::Context, extra_ttf: Option<&[u8]>, locale: &str) {
    let ttf_override = build_cli_ttf_override(extra_ttf);
    curvebook_ui_egui::egui_shell::fonts::install_font_definitions_for_locale_with_ttf_override(ctx, locale, ttf_override);
    ctx.all_styles_mut(|style| {
        style.visuals.text_options.font_hinting = curvebook_ui_egui::egui_shell::Tokens::platform_font_hinting_for(cfg!(target_os = "macos"));
    });
}

/// Build and install CurveBook's desktop font definitions (including `BOLD_FONT_FAMILY` and
/// `ALIGNED_NUMERAL_FONT_FAMILY` metadata) into `ctx`.
pub fn install_desktop_font_definitions(ctx: &egui::Context, extra_ttf: Option<&[u8]>) {
    install_desktop_font_definitions_for_locale(ctx, extra_ttf, "en");
}

impl eframe::App for CurveBookNativeApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.drain_synthetic_events_into(raw_input);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let _hidden = self.sync_window_hidden_state(ctx);
        let beacon = crate::hang_watch::global_hang_beacon();
        beacon.enter_phase(crate::hang_watch::HangPhase::Logic);
        self.step_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let beacon = crate::hang_watch::global_hang_beacon();
        beacon.enter_phase(crate::hang_watch::HangPhase::Ui);
        #[cfg(target_os = "macos")]
        {
            let win_id = self.active_window_id();
            let in_window_menus = self.runtime.window(win_id).is_ok_and(|w| w.in_window_menus());
            if !in_window_menus {
                let top_strip_h = curvebook_ui_egui::egui_shell::LayoutMetrics::CANONICAL.top_strip_h;
                frame.set_traffic_lights_position(ui.ctx(), egui::Rangef::new(0.0, top_strip_h), 14.0);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = frame;
        self.step_ui(ui);
        if let Some(seq) = &self.graphics.first_frame_seq {
            seq.store(self.frame.frame_seq, Ordering::Release);
        }
        if let Some(sentinel) = &self.graphics.gpu_startup_sentinel
            && sentinel.is_armed()
        {
            if self.frame.frame_seq >= 2 {
                sentinel.mark_frame_survived();
            } else {
                ui.ctx().request_repaint();
            }
        }
        beacon.end_frame();
    }

    #[cfg(target_os = "macos")]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.run_exit_hook();
    }

    #[cfg(not(target_os = "macos"))]
    fn on_exit(&mut self) {
        self.run_exit_hook();
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum UiScaleAdjust {
    In,
    Out,
    Reset,
}

impl CurveBookNativeApp {
    /// Detect whether the root viewport is minimized or occluded, update `window_hidden`, and pause
    /// `global_hang_beacon()` whenever the window is hidden (`minimized || occluded`).
    pub(super) fn sync_window_hidden_state(&self, ctx: &egui::Context) -> bool {
        let hidden = ctx.input(|i| {
            let v = i.viewport();
            v.minimized == Some(true) || v.occluded == Some(true)
        });
        if let Some(flag) = &self.graphics.window_hidden {
            flag.store(hidden, Ordering::Release);
        }
        crate::hang_watch::global_hang_beacon().set_paused(hidden);
        hidden
    }

    fn run_exit_hook(&mut self) {
        let beacon = crate::hang_watch::global_hang_beacon();
        beacon.enter_phase(crate::hang_watch::HangPhase::Exit);
        self.finish_exit();
        beacon.end_frame();
    }
    pub(super) fn apply_ui_scale_adjustment(&mut self, ctx: &egui::Context, window_id: DesktopWindowId, adjust: UiScaleAdjust) {
        let mut applied_scale = None;
        let changed = if let Ok(win) = self.runtime.window_mut(window_id) {
            let prev = win.app().ui_scale();
            let next = match adjust {
                UiScaleAdjust::In => win.app_mut().zoom_ui_scale_in(),
                UiScaleAdjust::Out => win.app_mut().zoom_ui_scale_out(),
                UiScaleAdjust::Reset => win.app_mut().reset_ui_scale(),
            };
            applied_scale = Some(next);
            (next - prev).abs() > 0.001
        } else {
            false
        };
        if let Some(next_scale) = applied_scale {
            ctx.set_zoom_factor(next_scale);
        }
        if changed {
            self.runtime.notify_preferences_changed(window_id);
        }
        ctx.request_repaint();
    }
}

/// Error returned when launching the native desktop window fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeDesktopLaunchError {
    /// Human-readable diagnostic suitable for logging or error dialogs.
    pub message: String,
    /// `true` when the graphics layer already presented a native error dialog to the user.
    pub dialog_shown: bool,
}

impl std::fmt::Display for NativeDesktopLaunchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NativeDesktopLaunchError {}

/// Launch the interactive native desktop window for a prepared [`DesktopHostRuntime`].
///
/// # Errors
/// Returns an error if no open window is present or `eframe` window startup fails.
pub fn run_native_desktop(runtime: DesktopHostRuntime, extra_ttf: Option<Vec<u8>>, on_exit_cleanup: CleanupHook) -> Result<(), String> {
    run_native_desktop_with_control(runtime, extra_ttf, on_exit_cleanup, None).map_err(|err| err.message)
}

/// Runtime window, macOS Dock, taskbar, and app-switcher icon (`assets/app-icon/`, see its README).
///
/// macOS uses `curvebook-macos-512.png` (which carries Apple's icon-grid inset); other platforms
/// use the full-bleed 256 px hicolor PNG.
pub(super) fn app_icon() -> egui::IconData {
    #[cfg(target_os = "macos")]
    let png: &[u8] = include_bytes!("../../../../assets/app-icon/curvebook-macos-512.png");
    #[cfg(not(target_os = "macos"))]
    let png: &[u8] = include_bytes!("../../../../assets/app-icon/hicolor/256x256/apps/org.curvebook.CurveBook.png");
    eframe::icon_data::from_png_bytes(png).unwrap_or_default()
}

/// Detect whether `exe_path` is running from inside a packaged macOS `.app` bundle whose
/// `Contents/Resources/curvebook.icns` is already active via `CFBundleIconFile`.
#[cfg(any(target_os = "macos", test))]
pub(super) fn is_macos_app_bundle_exe(exe_path: &std::path::Path) -> bool {
    let Some(macos_dir) = exe_path.parent() else {
        return false;
    };
    if macos_dir.file_name().and_then(std::ffi::OsStr::to_str) != Some("MacOS") {
        return false;
    }
    let Some(contents_dir) = macos_dir.parent() else {
        return false;
    };
    if contents_dir.file_name().and_then(std::ffi::OsStr::to_str) != Some("Contents") {
        return false;
    }
    let Some(bundle_dir) = contents_dir.parent() else {
        return false;
    };
    bundle_dir.extension().and_then(std::ffi::OsStr::to_str) == Some("app") && contents_dir.join("Resources").join("curvebook.icns").is_file()
}

/// Select the `ViewportBuilder::with_icon` payload for native desktop launch.
///
/// Inside a packaged macOS `.app` bundle, passing [`egui::IconData::default`] instructs `eframe`
/// not to override the bundle's native `curvebook.icns` (whereas omitting `.with_icon` would fall
/// back to egui's default icon). Unbundled launches (`cargo run` / bare binary) and non-macOS
/// platforms use [`app_icon`].
pub(super) fn viewport_icon_for_launch() -> egui::IconData {
    #[cfg(target_os = "macos")]
    if std::env::current_exe().ok().is_some_and(|exe| is_macos_app_bundle_exe(&exe)) {
        return egui::IconData::default();
    }
    app_icon()
}

const GRAPHICS_TROUBLESHOOTING_HINT: &str =
    "See docs/reference/troubleshooting.md#gpu-graphics for GPU/Metal driver compatibility and fallback guidance.";

pub(super) fn format_graphics_init_diagnostic_for_platform(is_macos: bool, stage: &str, detail: &str) -> String {
    let backend_step = if is_macos {
        "- On macOS, CurveBook compiles wgpu with Metal only (`WGPU_BACKEND=metal`; OpenGL is unavailable on macOS builds). Try `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1` if a legacy or virtualized GPU adapter is rejected."
    } else {
        "- Try launching with an explicit backend override: WGPU_BACKEND=vulkan, WGPU_BACKEND=dx12 (Windows), or WGPU_BACKEND=gl (Linux/Windows), or WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1."
    };
    format!(
        "CurveBook could not initialize GPU graphics ({stage}): {detail}\n\
         Cause: Your system's GPU or graphics driver (such as older macOS / non-native Metal, virtualized GPUs, or incomplete Vulkan/DirectX 12 drivers) may not support the required wgpu features.\n\
         Next steps:\n\
         - Update your OS and GPU drivers (on macOS, ensure native Metal GPU support is available).\n\
         {backend_step}\n\
         - For CPU-only statistical analysis and SVG/PDF/PNG/TIFF figure export without a GPU, use `curvebook-cli` or `curvebook-cli mcp` (`curvebook --headless-once` renders a single discarded 800x520 smoke frame and exits).\n\
         {GRAPHICS_TROUBLESHOOTING_HINT}"
    )
}

fn format_graphics_init_diagnostic(stage: &str, detail: &str) -> String {
    format_graphics_init_diagnostic_for_platform(cfg!(target_os = "macos"), stage, detail)
}

pub(super) fn format_graphics_runtime_diagnostic_for_platform(is_macos: bool, event: &str, detail: &str) -> String {
    let recovery_step = if is_macos {
        "If the window becomes unresponsive, relaunch with WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1 (macOS builds use Metal only), or use `curvebook-cli` for CPU-only analysis and export."
    } else {
        "If the window becomes unresponsive, relaunch with WGPU_BACKEND=vulkan/dx12/gl or WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1, or use `curvebook-cli` for CPU-only analysis and export."
    };
    format!(
        "CurveBook graphics runtime warning ({event}): {detail}\n\
         This can occur on older macOS / non-native Metal GPUs, virtualized displays, or after a GPU driver reset.\n\
         {recovery_step}\n\
         {GRAPHICS_TROUBLESHOOTING_HINT}"
    )
}

pub(super) fn format_graphics_runtime_diagnostic(event: &str, detail: &str) -> String {
    format_graphics_runtime_diagnostic_for_platform(cfg!(target_os = "macos"), event, detail)
}

pub(super) fn format_graphics_init_error(err: &eframe::Error) -> String {
    match err {
        eframe::Error::Wgpu(wgpu_err) => {
            let stage = match wgpu_err {
                eframe::egui_wgpu::WgpuError::RequestAdapterError(_) => "GPU adapter selection failed",
                eframe::egui_wgpu::WgpuError::CustomNativeAdapterSelectionError(_) => "custom GPU adapter selection failed",
                eframe::egui_wgpu::WgpuError::NoSurfaceFormatsAvailable => "no compatible GPU surface format found",
                eframe::egui_wgpu::WgpuError::RequestDeviceError(_) => "GPU device creation failed",
                eframe::egui_wgpu::WgpuError::CreateSurfaceError(_) => "GPU surface creation failed",
                eframe::egui_wgpu::WgpuError::HandleError(_) => "native window handle unavailable for GPU surface",
            };
            format_graphics_init_diagnostic(stage, &wgpu_err.to_string())
        }
        eframe::Error::Winit(os_err) => format_graphics_init_diagnostic("native window creation failed", &os_err.to_string()),
        eframe::Error::WinitEventLoop(loop_err) => format_graphics_init_diagnostic("window event loop initialization failed", &loop_err.to_string()),
        #[cfg(target_os = "macos")]
        eframe::Error::Glutin(glutin_err) => format_graphics_init_diagnostic("OpenGL context creation failed", &glutin_err.to_string()),
        #[cfg(target_os = "macos")]
        eframe::Error::NoGlutinConfigs(_template, err) => {
            format_graphics_init_diagnostic("no compatible OpenGL configuration found", &err.to_string())
        }
        #[cfg(target_os = "macos")]
        eframe::Error::OpenGL(gl_err) => format_graphics_init_diagnostic("OpenGL renderer initialization failed", &gl_err.to_string()),
        eframe::Error::AppCreation(app_err) => format!("failed to start CurveBook desktop session: {app_err}"),
    }
}

pub(super) fn classify_wgpu_surface_status(
    status: &eframe::egui_wgpu::wgpu::CurrentSurfaceTexture,
) -> (eframe::egui_wgpu::SurfaceErrorAction, Option<&'static str>) {
    use eframe::egui_wgpu::{SurfaceErrorAction, wgpu::CurrentSurfaceTexture};
    match status {
        CurrentSurfaceTexture::Outdated => (SurfaceErrorAction::Reconfigure, None),
        CurrentSurfaceTexture::Occluded => (SurfaceErrorAction::SkipFrame, None),
        CurrentSurfaceTexture::Lost => (SurfaceErrorAction::RecreateSurface, Some("GPU surface lost; attempting to recreate rendering surface")),
        CurrentSurfaceTexture::Timeout => (SurfaceErrorAction::SkipFrame, Some("GPU surface frame acquisition timed out")),
        CurrentSurfaceTexture::Validation => (SurfaceErrorAction::SkipFrame, Some("GPU surface validation error while acquiring frame")),
        CurrentSurfaceTexture::Success(_) | CurrentSurfaceTexture::Suboptimal(_) => (SurfaceErrorAction::SkipFrame, None),
    }
}

#[cfg(any(target_os = "windows", target_os = "linux", test))]
fn device_type_rank(
    device_type: eframe::egui_wgpu::wgpu::DeviceType,
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
) -> u8 {
    use eframe::egui_wgpu::wgpu::{DeviceType, PowerPreference};

    if prefer_cpu {
        match device_type {
            DeviceType::Cpu => 0,
            DeviceType::IntegratedGpu => 1,
            DeviceType::DiscreteGpu => 2,
            DeviceType::VirtualGpu => 3,
            DeviceType::Other => 4,
        }
    } else {
        match power_preference {
            PowerPreference::HighPerformance => match device_type {
                DeviceType::DiscreteGpu => 0,
                DeviceType::IntegratedGpu => 1,
                DeviceType::VirtualGpu => 2,
                DeviceType::Other => 3,
                DeviceType::Cpu => 4,
            },
            PowerPreference::LowPower | PowerPreference::None => match device_type {
                DeviceType::IntegratedGpu => 0,
                DeviceType::DiscreteGpu => 1,
                DeviceType::VirtualGpu => 2,
                DeviceType::Other => 3,
                DeviceType::Cpu => 4,
            },
        }
    }
}

#[cfg(any(target_os = "windows", target_os = "linux", test))]
fn rank_adapter_indices_by<T>(candidates: &[T], mut rank_key: impl FnMut(&T) -> (u8, u8, u8)) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..candidates.len()).collect();
    indices.sort_by_key(|&idx| {
        let (display_rank, device_rank, backend_rank) = candidates.get(idx).map_or((u8::MAX, u8::MAX, u8::MAX), &mut rank_key);
        (display_rank, device_rank, backend_rank, idx)
    });
    indices
}

#[cfg(any(target_os = "windows", target_os = "linux", test))]
pub(super) fn select_ranked_adapter_index<T>(
    candidates: &mut [T],
    rank_key: impl FnMut(&T) -> (u8, u8, u8),
    mut set_surface_supported: impl FnMut(&mut T, bool),
    mut probe_surface: impl FnMut(usize) -> bool,
) -> Option<usize> {
    for idx in rank_adapter_indices_by(candidates, rank_key) {
        let supported = probe_surface(idx);
        if let Some(candidate) = candidates.get_mut(idx) {
            set_surface_supported(candidate, supported);
        }
        if supported {
            return Some(idx);
        }
    }
    None
}

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AdapterCandidate<'a> {
    pub(super) backend: eframe::egui_wgpu::wgpu::Backend,
    pub(super) device_type: eframe::egui_wgpu::wgpu::DeviceType,
    pub(super) vendor: u32,
    pub(super) device: u32,
    pub(super) display_rank: super::windows_display_gpu::DisplayGpuRank,
    pub(super) surface_supported: bool,
    pub(super) name: &'a str,
}

#[cfg(any(target_os = "windows", test))]
fn windows_adapter_rank_key(
    candidate: &AdapterCandidate<'_>,
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
    power_pref_forced: bool,
) -> (u8, u8, u8) {
    use super::windows_display_gpu::DisplayGpuRank;
    use eframe::egui_wgpu::wgpu::Backend;

    let display_rank = if prefer_cpu || power_pref_forced {
        0
    } else {
        match candidate.display_rank {
            DisplayGpuRank::Primary => 0,
            DisplayGpuRank::Secondary => 1,
            DisplayGpuRank::None => 2,
        }
    };

    let device_rank = device_type_rank(candidate.device_type, power_preference, prefer_cpu);

    let backend_rank = match candidate.backend {
        Backend::Dx12 => 0,
        Backend::Vulkan => 1,
        Backend::Gl => 2,
        Backend::Metal | Backend::BrowserWebGpu | Backend::Noop => 3,
    };

    (display_rank, device_rank, backend_rank)
}

#[cfg(test)]
pub(super) fn rank_windows_adapter_indices(
    candidates: &[AdapterCandidate<'_>],
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
    power_pref_forced: bool,
) -> Vec<usize> {
    rank_adapter_indices_by(candidates, |c| windows_adapter_rank_key(c, power_preference, prefer_cpu, power_pref_forced))
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn select_windows_adapter_index_with(
    candidates: &mut [AdapterCandidate<'_>],
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
    power_pref_forced: bool,
    probe_surface: impl FnMut(usize) -> bool,
) -> Option<usize> {
    select_ranked_adapter_index(
        candidates,
        |c| windows_adapter_rank_key(c, power_preference, prefer_cpu, power_pref_forced),
        |c, supported| c.surface_supported = supported,
        probe_surface,
    )
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn format_no_compatible_windows_adapter_error(candidates: &[AdapterCandidate<'_>]) -> String {
    if candidates.is_empty() {
        return String::from("no wgpu adapters were enumerated on Windows");
    }
    let summary = candidates
        .iter()
        .map(|c| {
            format!(
                "{:?} ({:?}/{:?}, pci={:04x}:{:04x}, display={:?}, surface_supported={})",
                c.name, c.backend, c.device_type, c.vendor, c.device, c.display_rank, c.surface_supported
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("no surface-compatible wgpu adapter found on Windows; enumerated adapters: {summary}")
}

#[cfg(target_os = "windows")]
fn build_windows_adapter_selector(
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
    power_pref_forced: bool,
) -> eframe::egui_wgpu::NativeAdapterSelectorMethod {
    let display_gpus = super::windows_display_gpu::connected_display_gpus();
    crate::startup_log::log_line("wgpu.display_gpus", &display_gpus.format_summary());
    Arc::new(move |adapters, surface| {
        let infos: Vec<eframe::egui_wgpu::wgpu::AdapterInfo> = adapters.iter().map(eframe::egui_wgpu::wgpu::Adapter::get_info).collect();
        let mut candidates: Vec<AdapterCandidate<'_>> = infos
            .iter()
            .map(|info| AdapterCandidate {
                backend: info.backend,
                device_type: info.device_type,
                vendor: info.vendor,
                device: info.device,
                display_rank: display_gpus.rank_for(info.vendor, info.device),
                surface_supported: false,
                name: info.name.as_str(),
            })
            .collect();
        if let Some(idx) = select_windows_adapter_index_with(&mut candidates, power_preference, prefer_cpu, power_pref_forced, |idx| {
            adapters.get(idx).is_some_and(|adapter| surface.is_none_or(|s| adapter.is_surface_supported(s)))
        }) && let Some(adapter) = adapters.get(idx)
        {
            if let Some(info) = infos.get(idx) {
                let rank = display_gpus.rank_for(info.vendor, info.device);
                crate::startup_log::log_line(
                    "wgpu.adapter_selected",
                    &format!(
                        "index={idx} backend={:?} device_type={:?} pci={:04x}:{:04x} display_rank={rank:?} name={:?} prefer_cpu={prefer_cpu}",
                        info.backend, info.device_type, info.vendor, info.device, info.name
                    ),
                );
            }
            return Ok(adapter.clone());
        }
        let err = format_no_compatible_windows_adapter_error(&candidates);
        crate::startup_log::log_line("wgpu.adapter_selector", &err);
        Err(err)
    })
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LinuxAdapterCandidate<'a> {
    pub(super) backend: eframe::egui_wgpu::wgpu::Backend,
    pub(super) device_type: eframe::egui_wgpu::wgpu::DeviceType,
    pub(super) vendor: u32,
    pub(super) device: u32,
    pub(super) surface_supported: bool,
    pub(super) name: &'a str,
}

#[cfg(any(target_os = "linux", test))]
fn linux_adapter_rank_key(
    candidate: &LinuxAdapterCandidate<'_>,
    compositor_gpu: Option<super::compositor_gpu::PciIds>,
    connected_drm: &[super::gpu_startup::LinuxDrmDisplayDevice],
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
) -> (u8, u8, u8) {
    use eframe::egui_wgpu::wgpu::Backend;

    let display_rank = if prefer_cpu || compositor_gpu.is_some_and(|cg| cg.vendor == candidate.vendor && cg.device == candidate.device) {
        0
    } else if connected_drm.iter().any(|d| d.is_builtin_panel && d.vendor_id == candidate.vendor && d.device_id == candidate.device) {
        1
    } else if connected_drm.iter().any(|d| d.vendor_id == candidate.vendor && d.device_id == candidate.device) {
        2
    } else {
        3
    };

    let device_rank = device_type_rank(candidate.device_type, power_preference, prefer_cpu);

    let backend_rank = match candidate.backend {
        Backend::Vulkan => 0,
        Backend::Gl => 1,
        Backend::Dx12 | Backend::Metal | Backend::BrowserWebGpu | Backend::Noop => 2,
    };

    (display_rank, device_rank, backend_rank)
}

#[cfg(test)]
pub(super) fn rank_linux_adapter_indices(
    candidates: &[LinuxAdapterCandidate<'_>],
    compositor_gpu: Option<super::compositor_gpu::PciIds>,
    connected_drm: &[super::gpu_startup::LinuxDrmDisplayDevice],
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
) -> Vec<usize> {
    rank_adapter_indices_by(candidates, |c| linux_adapter_rank_key(c, compositor_gpu, connected_drm, power_preference, prefer_cpu))
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn select_linux_adapter_index_with(
    candidates: &mut [LinuxAdapterCandidate<'_>],
    compositor_gpu: Option<super::compositor_gpu::PciIds>,
    connected_drm: &[super::gpu_startup::LinuxDrmDisplayDevice],
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
    probe_surface: impl FnMut(usize) -> bool,
) -> Option<usize> {
    select_ranked_adapter_index(
        candidates,
        |c| linux_adapter_rank_key(c, compositor_gpu, connected_drm, power_preference, prefer_cpu),
        |c, supported| c.surface_supported = supported,
        probe_surface,
    )
}

#[cfg(target_os = "linux")]
fn build_linux_adapter_selector(
    compositor_gpu: Option<super::compositor_gpu::PciIds>,
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
) -> eframe::egui_wgpu::NativeAdapterSelectorMethod {
    Arc::new(move |adapters, surface| {
        let connected_drm = super::gpu_startup::read_linux_drm_connected_devices(std::path::Path::new("/sys/class/drm"));
        let infos: Vec<eframe::egui_wgpu::wgpu::AdapterInfo> = adapters.iter().map(eframe::egui_wgpu::wgpu::Adapter::get_info).collect();
        let mut candidates: Vec<LinuxAdapterCandidate<'_>> = infos
            .iter()
            .map(|info| LinuxAdapterCandidate {
                backend: info.backend,
                device_type: info.device_type,
                vendor: info.vendor,
                device: info.device,
                surface_supported: false,
                name: info.name.as_str(),
            })
            .collect();
        if let Some(idx) = select_linux_adapter_index_with(&mut candidates, compositor_gpu, &connected_drm, power_preference, prefer_cpu, |idx| {
            adapters.get(idx).is_some_and(|adapter| surface.is_none_or(|s| adapter.is_surface_supported(s)))
        }) && let Some(adapter) = adapters.get(idx)
        {
            if let Some(info) = infos.get(idx) {
                let compositor_match = compositor_gpu.is_some_and(|cg| info.vendor == cg.vendor && info.device == cg.device);
                crate::startup_log::log_line(
                    "wgpu.adapter_selected",
                    &format!(
                        "index={idx} backend={:?} device_type={:?} vendor=0x{:04x} device=0x{:04x} name={:?} prefer_cpu={prefer_cpu} compositor_match={compositor_match} drm_connected={}",
                        info.backend,
                        info.device_type,
                        info.vendor,
                        info.device,
                        info.name,
                        connected_drm.len(),
                    ),
                );
            }
            return Ok(adapter.clone());
        }
        let summary = candidates
            .iter()
            .map(|c| {
                format!(
                    "{:?} ({:?}/{:?}, 0x{:04x}:0x{:04x}, surface_supported={})",
                    c.name, c.backend, c.device_type, c.vendor, c.device, c.surface_supported
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let err = format!("no surface-compatible wgpu adapter found on Linux; enumerated adapters: {summary}");
        crate::startup_log::log_line("wgpu.adapter_selector", &err);
        Err(err)
    })
}

const MAX_SURFACE_SKIP_REPAINTS: u32 = 8;

/// Resolve the DX12 shader compiler, honoring `WGPU_DX12_COMPILER` when set and otherwise
/// defaulting to [`eframe::egui_wgpu::wgpu::Dx12Compiler::Fxc`].
///
/// `wgpu`'s default DXC probe loads whichever `dxcompiler.dll` appears on the search path, and a
/// stray `dxcompiler.dll` without its matching `dxil.dll` fails every shader and loses the device
/// before frame 1.
#[must_use]
pub(super) fn resolve_dx12_shader_compiler(env_override: Option<eframe::egui_wgpu::wgpu::Dx12Compiler>) -> eframe::egui_wgpu::wgpu::Dx12Compiler {
    env_override.unwrap_or(eframe::egui_wgpu::wgpu::Dx12Compiler::Fxc)
}

/// Compute device limits from `eframe`'s `asked` limits and the selected `adapter`'s limits:
/// clamp every limit down to what `adapter` offers via `or_worse_values_from` so constrained GPUs
/// do not fail `RequestDeviceError`, and raise `max_texture_dimension_2d` to
/// `adapter.max_texture_dimension_2d` so wide HiDPI or multi-monitor windows do not fail past
/// `eframe`'s 8,192 px default cap.
#[must_use]
pub(super) fn device_limits(asked: eframe::egui_wgpu::wgpu::Limits, adapter: &eframe::egui_wgpu::wgpu::Limits) -> eframe::egui_wgpu::wgpu::Limits {
    let mut limits = asked.or_worse_values_from(adapter);
    limits.max_texture_dimension_2d = adapter.max_texture_dimension_2d;
    limits
}

pub(super) fn build_wgpu_configuration(
    surface_repaint_ctx: Arc<curvebook_platform::sync::Mutex<Option<egui::Context>>>,
    rung: super::gpu_startup::GpuFallbackRung,
    env_backends_override: Option<eframe::egui_wgpu::wgpu::Backends>,
    presentation: crate::presentation::PresentationConfig,
) -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{SurfaceErrorAction, WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew, wgpu};

    let mut create_new = WgpuSetupCreateNew::without_display_handle();
    create_new.instance_descriptor.backend_options.dx12.shader_compiler = resolve_dx12_shader_compiler(wgpu::Dx12Compiler::from_env());
    let base_device_descriptor = Arc::clone(&create_new.device_descriptor);
    create_new.device_descriptor = Arc::new(move |adapter: &wgpu::Adapter| {
        let mut descriptor = base_device_descriptor(adapter);
        descriptor.required_limits = device_limits(descriptor.required_limits, &adapter.limits());
        descriptor
    });
    #[cfg(target_os = "windows")]
    {
        let env_power_preference = wgpu::PowerPreference::from_env();
        let power_pref_forced = env_power_preference.is_some();
        let power_preference = env_power_preference.unwrap_or(wgpu::PowerPreference::LowPower);
        let (backends, ignored_empty_env) = super::gpu_startup::resolve_windows_wgpu_backends(env_backends_override, rung);
        if ignored_empty_env {
            crate::startup_log::log_line("wgpu.config", "ignoring empty or unrecognized WGPU_BACKEND value; falling back to Windows default rung");
        }
        let prefer_cpu = rung.prefers_cpu_adapter();
        create_new.power_preference = power_preference;
        create_new.instance_descriptor.backends = backends;
        create_new.native_adapter_selector = Some(build_windows_adapter_selector(power_preference, prefer_cpu, power_pref_forced));
        crate::startup_log::log_line(
            "wgpu.config",
            &format!(
                "rung={rung:?} backends={backends:?} power_preference={power_preference:?} power_pref_forced={power_pref_forced} prefer_cpu={prefer_cpu}"
            ),
        );
    }
    #[cfg(not(target_os = "windows"))]
    {
        let (backends_override, ignored_empty_env) = super::gpu_startup::resolve_wgpu_backends(env_backends_override, rung);
        if ignored_empty_env {
            crate::startup_log::log_line("wgpu.config", "ignoring empty or unrecognized WGPU_BACKEND value; falling back to platform rung");
        }
        if let Some(backends) = backends_override {
            create_new.instance_descriptor.backends = backends;
        }
        #[cfg(target_os = "linux")]
        {
            let power_preference = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
            let prefer_cpu = rung.prefers_software_gl();
            let compositor_gpu = super::compositor_gpu::compositor_gpu();
            if let Some(target) = compositor_gpu {
                crate::startup_log::log_line("wgpu.compositor_gpu", &format!("vendor={:#06x} device={:#06x}", target.vendor, target.device));
            } else {
                crate::startup_log::log_line("wgpu.compositor_gpu", "none");
            }
            create_new.power_preference = power_preference;
            create_new.native_adapter_selector = Some(build_linux_adapter_selector(compositor_gpu, power_preference, prefer_cpu));
        }
        crate::startup_log::log_line("wgpu.config", &format!("rung={rung:?} backends={:?}", create_new.instance_descriptor.backends));
    }

    let surface = crate::presentation::to_surface_config(&presentation);
    crate::startup_log::log_line(
        "wgpu.presentation",
        &format!(
            "present_mode={:?} desired_maximum_frame_latency={:?} source={}",
            surface.present_mode, surface.desired_maximum_frame_latency, presentation.source
        ),
    );

    let logged_surface_diagnostic = Arc::new(AtomicBool::new(false));
    let skipped_frame_repaints = Arc::new(AtomicU32::new(0));
    WgpuConfiguration {
        surface,
        wgpu_setup: WgpuSetup::CreateNew(create_new),
        on_surface_status: Arc::new(move |status| {
            let (action, detail) = classify_wgpu_surface_status(status);
            if let Some(reason) = detail {
                crate::startup_log::log_line("wgpu.surface", reason);
                if !logged_surface_diagnostic.swap(true, Ordering::AcqRel) {
                    eprintln!("{}", format_graphics_runtime_diagnostic("surface error", reason));
                } else {
                    eprintln!("curvebook graphics warning: {reason}");
                }
            } else if matches!(status, wgpu::CurrentSurfaceTexture::Occluded) && skipped_frame_repaints.load(Ordering::Relaxed) == 0 {
                crate::startup_log::log_line("wgpu.surface", "GPU surface occluded; skipping frame and requesting recovery repaint");
            }
            if matches!(action, SurfaceErrorAction::SkipFrame)
                && matches!(
                    status,
                    wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded | wgpu::CurrentSurfaceTexture::Validation
                )
                && skipped_frame_repaints.fetch_add(1, Ordering::AcqRel) < MAX_SURFACE_SKIP_REPAINTS
                && let Ok(guard) = surface_repaint_ctx.lock()
                && let Some(ctx) = guard.as_ref()
            {
                ctx.request_repaint();
            }
            action
        }),
    }
}

fn should_show_native_error_dialog() -> bool {
    crate::should_show_native_dialog_for_env(&|key| std::env::var_os(key))
}

pub(super) fn show_native_graphics_error_dialog(title: &str, message: &str) {
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(title)
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

pub(super) fn queue_runtime_graphics_error(
    reported: &AtomicBool,
    pending_slot: &curvebook_platform::sync::Mutex<Option<String>>,
    egui_ctx: &egui::Context,
    log_category: &str,
    event: &str,
    detail: &str,
) {
    crate::startup_log::log_line(log_category, detail);
    if !reported.swap(true, Ordering::AcqRel) {
        let diagnostic = format_graphics_runtime_diagnostic(event, detail);
        eprintln!("{diagnostic}");
        // Never invoke AppKit/OS dialogs from a background wgpu callback thread; queue onto the main UI thread instead.
        if let Ok(mut slot) = pending_slot.lock()
            && slot.is_none()
        {
            *slot = Some(diagnostic);
        }
        egui_ctx.request_repaint();
    } else {
        eprintln!("curvebook graphics warning ({event}): {detail}");
    }
}

fn install_wgpu_device_error_handlers(
    render_state: &eframe::egui_wgpu::RenderState,
    egui_ctx: egui::Context,
    pending_device_lost: Arc<curvebook_platform::sync::Mutex<Option<String>>>,
    pending_uncaptured_error: Arc<curvebook_platform::sync::Mutex<Option<String>>>,
) {
    let device_lost_reported = Arc::new(AtomicBool::new(false));
    let pending_for_device_lost = Arc::clone(&pending_device_lost);
    let egui_ctx_for_device_lost = egui_ctx.clone();
    render_state.device.set_device_lost_callback(move |reason, message| {
        if reason == eframe::egui_wgpu::wgpu::DeviceLostReason::Destroyed {
            return;
        }
        let detail = if message.trim().is_empty() { format!("{reason:?}") } else { format!("{reason:?}: {message}") };
        queue_runtime_graphics_error(
            &device_lost_reported,
            &pending_for_device_lost,
            &egui_ctx_for_device_lost,
            "wgpu.device_lost",
            "GPU device lost",
            &detail,
        );
    });

    let uncaptured_error_reported = Arc::new(AtomicBool::new(false));
    render_state.device.on_uncaptured_error(Arc::new(move |err| {
        let detail = err.to_string();
        queue_runtime_graphics_error(
            &uncaptured_error_reported,
            &pending_uncaptured_error,
            &egui_ctx,
            "wgpu.uncaptured_error",
            "uncaptured GPU error",
            &detail,
        );
    }));
}

impl super::CurveBookNativeApp {
    pub(super) fn poll_pending_graphics_errors(&mut self) {
        let uncaptured = self.graphics.pending_uncaptured_gpu_error.as_ref().and_then(|slot| slot.lock().ok().and_then(|mut guard| guard.take()));
        if let Some(msg) = uncaptured {
            // Non-fatal uncaptured GPU errors surface a notice but never arm device-loss close bypass (`CB-1256`).
            self.graphics.graphics_device_notice = Some(curvebook_ui_egui::StatusNotice::new(
                curvebook_ui_egui::NoticeSeverity::Error,
                msg,
                None,
                Some(curvebook_ui_egui::NoticeKey::Operation(String::from("graphics.uncaptured_error"))),
            ));
        }

        let diagnostic = self.graphics.pending_device_lost.as_ref().and_then(|slot| slot.lock().ok().and_then(|mut guard| guard.take()));
        if let Some(msg) = diagnostic {
            let mut flushed = 0usize;
            let mut failed = 0usize;
            let mut unrecovered_dirty = 0usize;
            for win_id in self.runtime.window_ids() {
                if self.flush_open_edits(None, win_id).is_err() {
                    failed += 1;
                }
                if let Ok(win) = self.runtime.window_mut(win_id)
                    && win.has_unsaved_changes()
                {
                    match win.checkpoint_recovery_journal() {
                        Ok(true) => flushed += 1,
                        Ok(false) => {
                            unrecovered_dirty += 1;
                            crate::startup_log::log_line(
                                "wgpu.device_lost_unrecovered",
                                &format!("window {}: dirty window has no recovery journal", win_id.0),
                            );
                        }
                        Err(err) => {
                            failed += 1;
                            crate::startup_log::log_line("wgpu.device_lost_recovery_error", &format!("window {}: {err}", win_id.0));
                        }
                    }
                }
            }
            crate::startup_log::log_line(
                "wgpu.device_lost_recovery_flushed",
                &format!("flushed={flushed} failed={failed} unrecovered_dirty={unrecovered_dirty}"),
            );
            if failed == 0 && unrecovered_dirty == 0 {
                self.graphics.device_lost_recovered = true;
                if let Some(flag) = self.graphics.device_lost_recovered_flag.as_ref() {
                    flag.store(true, Ordering::Release);
                }
            }
            self.graphics.graphics_device_notice = Some(curvebook_ui_egui::StatusNotice::new(
                curvebook_ui_egui::NoticeSeverity::Error,
                msg.clone(),
                None,
                Some(curvebook_ui_egui::NoticeKey::Operation(String::from("graphics.device_lost"))),
            ));
            if self.graphics.interactive_graphics_dialogs {
                show_native_graphics_error_dialog("CurveBook Graphics Device Lost", &msg);
            }
        }
    }
}

/// Launch the interactive native desktop window while optionally attaching a [`LiveControlChannel`]
/// so external `--control` automation and human window input share the same live `UiApp` session.
///
/// # Errors
/// Returns an error if no open window is present or `eframe` window startup fails.
pub fn run_native_desktop_with_control(
    runtime: DesktopHostRuntime,
    extra_ttf: Option<Vec<u8>>,
    on_exit_cleanup: CleanupHook,
    control: Option<LiveControlChannel>,
) -> Result<(), NativeDesktopLaunchError> {
    run_native_desktop_with_control_and_presentation(runtime, extra_ttf, on_exit_cleanup, control, crate::presentation::PresentationConfig::default())
}

/// Launch the interactive native desktop window with an optional [`LiveControlChannel`] and
/// explicit [`crate::presentation::PresentationConfig`] swap-chain overrides.
///
/// # Errors
/// Returns an error if no open window is present or `eframe` window startup fails.
pub fn run_native_desktop_with_control_and_presentation(
    runtime: DesktopHostRuntime,
    extra_ttf: Option<Vec<u8>>,
    on_exit_cleanup: CleanupHook,
    control: Option<LiveControlChannel>,
    presentation: crate::presentation::PresentationConfig,
) -> Result<(), NativeDesktopLaunchError> {
    run_native_desktop_with_guards(runtime, extra_ttf, on_exit_cleanup, control, presentation, NativeDesktopGuards::default())
}

/// Ordered guard bundle held inside the `eframe` app creator closure until moved into
/// [`CurveBookNativeApp`]. Field declaration order guarantees `single_instance` drops FIRST if
/// `eframe::run_native` fails before constructing the app (before any blocking error dialog).
struct PendingLaunchGuards {
    single_instance: Option<crate::single_instance::PrimaryInstanceGuard>,
    macos_apple_events: Option<crate::macos_apple_events::MacOsAppleEventBridge>,
    first_frame_guard: Option<super::gpu_startup::FirstFrameHangGuard>,
    live_control_server: Option<Box<dyn std::any::Any + Send>>,
}

/// Launch the interactive native desktop window while taking ownership of pre-launch host guards
/// (`single_instance`, `live_control_server`) so macOS Dock › Quit (`eframe::App::on_exit`) and
/// pre-window graphics initialization failures tear them down in strict order.
///
/// # Errors
/// Returns an error if no open window is present or `eframe` window startup fails.
pub fn run_native_desktop_with_guards(
    runtime: DesktopHostRuntime,
    extra_ttf: Option<Vec<u8>>,
    on_exit_cleanup: CleanupHook,
    control: Option<LiveControlChannel>,
    presentation: crate::presentation::PresentationConfig,
    guards: NativeDesktopGuards,
) -> Result<(), NativeDesktopLaunchError> {
    let tracker = WindowGeometryTracker::new(WindowGeometryPreferences::default());
    run_native_desktop_with_guards_and_geometry(runtime, extra_ttf, on_exit_cleanup, control, presentation, guards, tracker)
}

/// Launch the interactive native desktop window with pre-launch guards and restored/tracked
/// window geometry.
///
/// # Errors
/// Returns an error if no open window is present or `eframe` window startup fails.
pub fn run_native_desktop_with_guards_and_geometry(
    mut runtime: DesktopHostRuntime,
    extra_ttf: Option<Vec<u8>>,
    on_exit_cleanup: CleanupHook,
    control: Option<LiveControlChannel>,
    presentation: crate::presentation::PresentationConfig,
    guards: NativeDesktopGuards,
    geometry_tracker: WindowGeometryTracker,
) -> Result<(), NativeDesktopLaunchError> {
    let interactive_dialogs = control.is_none() && should_show_native_error_dialog();
    if control.is_none() {
        runtime.set_url_opener(std::sync::Arc::new(curvebook_ui_egui::SystemPlatformUrlOpener::live()));
        runtime.set_live_os_print_dialog(true);
    }
    let pending_runtime = std::mem::DropGuard::new(runtime, |mut rt| {
        let _ = rt.close_clean_windows_force();
    });
    let primary_window_id = pending_runtime.focused_window_id().or_else(|| pending_runtime.window_ids().into_iter().next()).ok_or_else(|| {
        NativeDesktopLaunchError { message: String::from("no open window available for interactive desktop launch"), dialog_shown: false }
    })?;
    let initial_title = pending_runtime
        .window(primary_window_id)
        .ok()
        .map(crate::desktop_host::DesktopWindowSession::window_title)
        .unwrap_or_else(|| String::from("CurveBook"));
    let in_window_menus = pending_runtime.window(primary_window_id).is_ok_and(crate::desktop_host::DesktopWindowSession::in_window_menus);

    let env_backends_override = eframe::egui_wgpu::wgpu::Backends::from_env();
    let has_valid_env_override = env_backends_override.is_some_and(|b| !b.is_empty());
    let gpu_sentinel = Arc::new(super::gpu_startup::GpuStartupSentinel::from_startup_log_dir(
        std::env::consts::OS,
        env!("CARGO_PKG_VERSION"),
        has_valid_env_override,
    ));
    let active_rung = gpu_sentinel.active_rung();

    // Early `SoftwareGl` re-exec already ran in `main` before instance/control guards were created;
    // never `execve` here while live guards exist (which would skip Drop and leave stale files; `CB-1372`).
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if super::gpu_startup::should_reexec_for_software_gl(active_rung, &|key| std::env::var_os(key)) {
        crate::startup_log::log_line("wgpu.sentinel", "SoftwareGl rung observed after instance guards became live; skipping late re-exec");
    }

    let surface_repaint_ctx = Arc::new(curvebook_platform::sync::Mutex::new(None));
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut native_options = eframe::NativeOptions {
        viewport: super::window_geometry::configure_native_viewport_builder_with_geometry(
            egui::ViewportBuilder::default(),
            initial_title,
            cfg!(target_os = "macos"),
            in_window_menus,
            geometry_tracker.current(),
        ),
        wgpu_options: build_wgpu_configuration(Arc::clone(&surface_repaint_ctx), active_rung, env_backends_override, presentation),
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    if active_rung.uses_glow_renderer() && !has_valid_env_override {
        native_options.renderer = eframe::Renderer::Glow;
        crate::startup_log::log_line("wgpu.config", "macos fallback active: switching eframe renderer to Glow (OpenGL)");
    }

    let lease_keepalive = pending_runtime.lease_keepalive_registry();
    let keepalive_for_watchdog = Arc::clone(&lease_keepalive);
    let (hang_watchdog, prior_hang_notice) = if let Some(data_dir) = crate::startup_log::log_dir() {
        let logs_dir = data_dir.join("logs");
        let prior = crate::hang_watch::inspect_and_rotate_stale_hang_reports(&logs_dir, std::process::id());
        let watchdog = crate::hang_watch::HangWatchdog::spawn_with_periodic_tick(
            crate::hang_watch::global_hang_beacon(),
            logs_dir,
            crate::desktop_host::DEFAULT_IDLE_LEASE_RENEW_INTERVAL,
            move || {
                let _ = keepalive_for_watchdog.renew_all(crate::desktop_host::current_epoch_ms());
            },
        );
        (watchdog, prior)
    } else {
        (None, None)
    };
    let (idle_lease_stop_tx, idle_lease_handle) = if hang_watchdog.is_none() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
        let interval = crate::desktop_host::DEFAULT_IDLE_LEASE_RENEW_INTERVAL;
        let handle = std::thread::Builder::new()
            .name(String::from("curvebook-lease-keepalive"))
            .spawn(move || {
                loop {
                    match rx.recv_timeout(interval) {
                        Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            let _ = lease_keepalive.renew_all(crate::desktop_host::current_epoch_ms());
                        }
                    }
                }
            })
            .ok();
        (Some(tx), handle)
    } else {
        (None, None)
    };
    let _idle_lease_guard = std::mem::DropGuard::new((idle_lease_stop_tx, idle_lease_handle), |(tx, handle)| {
        if let Some(tx) = tx {
            let _ = tx.try_send(());
        }
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    });

    gpu_sentinel.arm();
    let first_frame_seq = Arc::new(AtomicU64::new(0));
    let window_hidden = Arc::new(AtomicBool::new(false));
    let first_frame_guard =
        super::gpu_startup::FirstFrameHangGuard::spawn(Arc::clone(&gpu_sentinel), Arc::clone(&first_frame_seq), Arc::clone(&window_hidden));
    let macos_apple_events = crate::macos_apple_events::MacOsAppleEventBridge::install();
    let pending_guards = PendingLaunchGuards {
        single_instance: guards.single_instance,
        macos_apple_events,
        first_frame_guard,
        live_control_server: guards.live_control_server,
    };
    let device_lost_recovered_flag = Arc::new(AtomicBool::new(false));
    let app_device_lost_flag = Arc::clone(&device_lost_recovered_flag);
    let app_sentinel = Arc::clone(&gpu_sentinel);
    let app_first_frame_seq = Arc::clone(&first_frame_seq);
    let app_window_hidden = Arc::clone(&window_hidden);
    let font_bytes = extra_ttf;
    let run_result = eframe::run_native(
        "CurveBook",
        native_options,
        Box::new(move |cc| {
            let PendingLaunchGuards { single_instance, macos_apple_events, first_frame_guard, live_control_server } = pending_guards;
            if let Ok(mut guard) = surface_repaint_ctx.lock() {
                *guard = Some(cc.egui_ctx.clone());
            }
            let pending_device_lost = Arc::new(curvebook_platform::sync::Mutex::new(None));
            let pending_uncaptured_error = Arc::new(curvebook_platform::sync::Mutex::new(None));
            if let Some(ref render_state) = cc.wgpu_render_state {
                let info = render_state.adapter.get_info();
                let summary = format!(
                    "rung={active_rung:?} backend={:?} device_type={:?} name={:?} driver={:?} driver_info={:?}",
                    info.backend, info.device_type, info.name, info.driver, info.driver_info
                );
                crate::startup_log::log_line("wgpu.adapter", &summary);
                crate::hang_watch::global_hang_beacon().set_gpu_summary(&summary);
                install_wgpu_device_error_handlers(
                    render_state,
                    cc.egui_ctx.clone(),
                    Arc::clone(&pending_device_lost),
                    Arc::clone(&pending_uncaptured_error),
                );
            }
            let runtime = std::mem::DropGuard::dismiss(pending_runtime);
            let initial_locale = runtime.window(primary_window_id).ok().map(|w| w.app().locale.clone());
            install_desktop_font_definitions_for_locale(&cc.egui_ctx, font_bytes.as_deref(), initial_locale.as_deref().unwrap_or("en"));
            let mut app = CurveBookNativeApp::new(runtime, primary_window_id, Some(on_exit_cleanup))
                .with_device_lost_slot(pending_device_lost, interactive_dialogs)
                .with_uncaptured_gpu_error_slot(pending_uncaptured_error)
                .with_device_lost_recovered_flag(app_device_lost_flag)
                .with_gpu_startup_sentinel(app_sentinel)
                .with_first_frame_trackers(app_first_frame_seq, app_window_hidden)
                .with_single_instance_guard(single_instance)
                .with_macos_apple_events(macos_apple_events)
                .with_first_frame_guard(first_frame_guard)
                .with_live_control_guards(live_control_server)
                .with_hang_watchdog(hang_watchdog, prior_hang_notice)
                .with_interactive_accesskit_gating(true)
                .with_async_background_tasks(true)
                .with_window_geometry_tracker(geometry_tracker);
            if control.is_none()
                && let Some(data_dir) = crate::startup_log::log_dir()
            {
                app.queue_unread_crash_notice(&data_dir);
            }
            crate::os_open_file::install_os_open_file_repaint_ctx(cc.egui_ctx.clone());
            #[cfg(target_os = "macos")]
            {
                app.attach_macos_menus_on_windowed_startup();
                crate::mac_menu::install_egui_repaint_event_handler(cc.egui_ctx.clone());
            }
            if let Some(ctrl) = control {
                let _ = ctrl.egui_ctx_cell.set(cc.egui_ctx.clone());
                app = app.with_live_control(ctrl);
            }
            app.sync_window_theme(&cc.egui_ctx, primary_window_id);
            cc.egui_ctx.request_repaint();
            Ok(Box::new(app))
        }),
    );
    // Note: `pending_guards` (including `single_instance`) has already been dropped either inside
    // `CurveBookNativeApp::finish_exit` / `Drop` or when `eframe::run_native` dropped the creator
    // closure on failure — before `show_native_graphics_error_dialog` below.
    match run_result {
        Ok(()) => {
            if !device_lost_recovered_flag.load(Ordering::Acquire) {
                gpu_sentinel.disarm_on_clean_exit();
            }
            Ok(())
        }
        Err(err) => {
            let diagnostic = format_graphics_init_error(&err);
            crate::startup_log::log_line("wgpu.init_error", &diagnostic);
            eprintln!("{diagnostic}");
            if interactive_dialogs {
                show_native_graphics_error_dialog("CurveBook Graphics Initialization Error", &diagnostic);
            }
            Err(NativeDesktopLaunchError { message: diagnostic, dialog_shown: interactive_dialogs })
        }
    }
}

#[cfg(test)]
#[path = "scale_and_app_tests.rs"]
mod adapter_ranking_tests;
