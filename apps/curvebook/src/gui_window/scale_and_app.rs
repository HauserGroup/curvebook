#![forbid(unsafe_code)]

//! Font installation, UI scale adjustment, `eframe::App` trait implementation, wgpu diagnostics,
//! and native desktop launch entrypoints.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use curvebook_text::TrueTypeFont;
use eframe::egui;

use super::{CleanupHook, CurveBookNativeApp};
use crate::desktop_host::{DesktopHostRuntime, DesktopWindowId};
use crate::live_control::LiveControlChannel;

const MIN_WINDOW_WIDTH_PT: f32 = 640.0;
const MIN_WINDOW_HEIGHT_PT: f32 = 420.0;
const DEFAULT_WINDOW_WIDTH_PT: f32 = 1280.0;
const DEFAULT_WINDOW_HEIGHT_PT: f32 = 800.0;

/// Build `egui` font definitions using `curvebook_ui_egui::egui_shell::fonts`, optionally prepending an extra CLI TTF override.
#[must_use]
pub fn build_egui_font_definitions(extra_ttf: Option<&[u8]>) -> egui::FontDefinitions {
    let mut defs = curvebook_ui_egui::egui_shell::fonts::default_egui_font_definitions_cached();
    if let Some(bytes) = extra_ttf
        && TrueTypeFont::parse(bytes).is_some()
    {
        let key = String::from("cli-ttf-override");
        let mut font_data = egui::FontData::from_owned(bytes.to_vec());
        font_data.tweak = curvebook_ui_egui::egui_shell::fonts::primary_face_tweaks(bytes, 0).0;
        defs.font_data.insert(key.clone(), Arc::new(font_data));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            defs.families.entry(family).or_default().insert(0, key.clone());
        }
    }
    defs
}

/// Build and install CurveBook's desktop font definitions (including `BOLD_FONT_FAMILY` and
/// `ALIGNED_NUMERAL_FONT_FAMILY` metadata) into `ctx`.
pub fn install_desktop_font_definitions(ctx: &egui::Context, extra_ttf: Option<&[u8]>) {
    let fonts = build_egui_font_definitions(extra_ttf);
    curvebook_ui_egui::egui_shell::fonts::install_font_definitions(ctx, fonts);
    ctx.all_styles_mut(|style| {
        style.visuals.text_options.font_hinting = curvebook_ui_egui::egui_shell::Tokens::platform_font_hinting_for(cfg!(target_os = "macos"));
    });
}

impl Drop for CurveBookNativeApp {
    fn drop(&mut self) {
        self.drain_pending_control_on_exit();
        let _ = self.runtime.close_clean_windows_force();
    }
}

impl eframe::App for CurveBookNativeApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.drain_synthetic_events_into(raw_input);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.step_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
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
        if let Some(sentinel) = &self.graphics.gpu_startup_sentinel
            && sentinel.is_armed()
        {
            if self.frame.frame_seq >= 2 {
                sentinel.mark_frame_survived();
            } else {
                ui.ctx().request_repaint();
            }
        }
    }

    fn on_exit(&mut self) {
        self.finish_exit();
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum UiScaleAdjust {
    In,
    Out,
    Reset,
}

impl CurveBookNativeApp {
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
fn viewport_icon_for_launch() -> egui::IconData {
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

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AdapterCandidate<'a> {
    pub(super) backend: eframe::egui_wgpu::wgpu::Backend,
    pub(super) device_type: eframe::egui_wgpu::wgpu::DeviceType,
    pub(super) surface_supported: bool,
    pub(super) name: &'a str,
}

#[cfg(any(target_os = "windows", test))]
fn windows_adapter_rank_key(
    backend: eframe::egui_wgpu::wgpu::Backend,
    device_type: eframe::egui_wgpu::wgpu::DeviceType,
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
) -> (u8, u8) {
    use eframe::egui_wgpu::wgpu::{Backend, DeviceType, PowerPreference};

    let device_rank = if prefer_cpu {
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
    };

    let backend_rank = match backend {
        Backend::Dx12 => 0,
        Backend::Vulkan => 1,
        Backend::Gl => 2,
        Backend::Metal | Backend::BrowserWebGpu | Backend::Noop => 3,
    };

    (device_rank, backend_rank)
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn rank_windows_adapter_indices(
    candidates: &[AdapterCandidate<'_>],
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..candidates.len()).collect();
    indices.sort_by_key(|&idx| {
        let (device_rank, backend_rank) =
            candidates.get(idx).map_or((u8::MAX, u8::MAX), |c| windows_adapter_rank_key(c.backend, c.device_type, power_preference, prefer_cpu));
        (device_rank, backend_rank, idx)
    });
    indices
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn select_windows_adapter_index_with(
    candidates: &mut [AdapterCandidate<'_>],
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
    mut probe_surface: impl FnMut(usize) -> bool,
) -> Option<usize> {
    for idx in rank_windows_adapter_indices(candidates, power_preference, prefer_cpu) {
        let supported = probe_surface(idx);
        if let Some(candidate) = candidates.get_mut(idx) {
            candidate.surface_supported = supported;
        }
        if supported {
            return Some(idx);
        }
    }
    None
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn format_no_compatible_windows_adapter_error(candidates: &[AdapterCandidate<'_>]) -> String {
    if candidates.is_empty() {
        return String::from("no wgpu adapters were enumerated on Windows");
    }
    let summary = candidates
        .iter()
        .map(|c| format!("{:?} ({:?}/{:?}, surface_supported={})", c.name, c.backend, c.device_type, c.surface_supported))
        .collect::<Vec<_>>()
        .join(", ");
    format!("no surface-compatible wgpu adapter found on Windows; enumerated adapters: {summary}")
}

#[cfg(target_os = "windows")]
fn build_windows_adapter_selector(
    power_preference: eframe::egui_wgpu::wgpu::PowerPreference,
    prefer_cpu: bool,
) -> eframe::egui_wgpu::NativeAdapterSelectorMethod {
    Arc::new(move |adapters, surface| {
        let infos: Vec<eframe::egui_wgpu::wgpu::AdapterInfo> = adapters.iter().map(eframe::egui_wgpu::wgpu::Adapter::get_info).collect();
        let mut candidates: Vec<AdapterCandidate<'_>> = infos
            .iter()
            .map(|info| AdapterCandidate { backend: info.backend, device_type: info.device_type, surface_supported: false, name: info.name.as_str() })
            .collect();
        if let Some(idx) = select_windows_adapter_index_with(&mut candidates, power_preference, prefer_cpu, |idx| {
            adapters.get(idx).is_some_and(|adapter| surface.is_none_or(|s| adapter.is_surface_supported(s)))
        }) && let Some(adapter) = adapters.get(idx)
        {
            if let Some(info) = infos.get(idx) {
                crate::startup_log::log_line(
                    "wgpu.adapter_selected",
                    &format!(
                        "index={idx} backend={:?} device_type={:?} name={:?} prefer_cpu={prefer_cpu}",
                        info.backend, info.device_type, info.name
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

const MAX_SURFACE_SKIP_REPAINTS: u32 = 8;

pub(super) fn build_wgpu_configuration(
    surface_repaint_ctx: Arc<curvebook_platform::sync::Mutex<Option<egui::Context>>>,
    rung: super::gpu_startup::GpuFallbackRung,
    env_backends_override: Option<eframe::egui_wgpu::wgpu::Backends>,
) -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{SurfaceConfig, SurfaceErrorAction, WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew, wgpu};

    let mut create_new = WgpuSetupCreateNew::without_display_handle();
    #[cfg(target_os = "windows")]
    {
        let power_preference = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
        let (backends, ignored_empty_env) = super::gpu_startup::resolve_windows_wgpu_backends(env_backends_override, rung);
        if ignored_empty_env {
            crate::startup_log::log_line("wgpu.config", "ignoring empty or unrecognized WGPU_BACKEND value; falling back to Windows default rung");
        }
        let prefer_cpu = rung.prefers_cpu_adapter();
        create_new.power_preference = power_preference;
        create_new.instance_descriptor.backends = backends;
        create_new.native_adapter_selector = Some(build_windows_adapter_selector(power_preference, prefer_cpu));
        crate::startup_log::log_line(
            "wgpu.config",
            &format!("rung={rung:?} backends={backends:?} power_preference={power_preference:?} prefer_cpu={prefer_cpu}"),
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
        crate::startup_log::log_line("wgpu.config", &format!("rung={rung:?} backends={:?}", create_new.instance_descriptor.backends));
    }

    let logged_surface_diagnostic = Arc::new(AtomicBool::new(false));
    let skipped_frame_repaints = Arc::new(AtomicU32::new(0));
    WgpuConfiguration {
        surface: SurfaceConfig::LOW_LATENCY,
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
    let has_display = {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        }
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        {
            true
        }
    };
    has_display && std::env::var_os("CI").is_none()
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
            &pending_device_lost,
            &egui_ctx,
            "wgpu.uncaptured_error",
            "uncaptured GPU error",
            &detail,
        );
    }));
}

pub(crate) fn configure_native_viewport_builder(
    builder: egui::ViewportBuilder,
    initial_title: String,
    is_macos: bool,
    in_window_menus: bool,
) -> egui::ViewportBuilder {
    let mut vp = builder
        .with_app_id("org.curvebook.CurveBook")
        .with_icon(viewport_icon_for_launch())
        .with_inner_size([DEFAULT_WINDOW_WIDTH_PT, DEFAULT_WINDOW_HEIGHT_PT])
        .with_min_inner_size([MIN_WINDOW_WIDTH_PT, MIN_WINDOW_HEIGHT_PT])
        .with_title(initial_title);
    if is_macos && !in_window_menus {
        vp = vp.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    }
    vp
}

/// Launch the interactive native desktop window while optionally attaching a [`LiveControlChannel`]
/// so external `--control` automation and human window input share the same live `UiApp` session.
///
/// # Errors
/// Returns an error if no open window is present or `eframe` window startup fails.
pub fn run_native_desktop_with_control(
    mut runtime: DesktopHostRuntime,
    extra_ttf: Option<Vec<u8>>,
    on_exit_cleanup: CleanupHook,
    control: Option<LiveControlChannel>,
) -> Result<(), NativeDesktopLaunchError> {
    struct PendingRuntimeShutdownGuard(Option<DesktopHostRuntime>);

    impl PendingRuntimeShutdownGuard {
        fn take(&mut self) -> Option<DesktopHostRuntime> {
            self.0.take()
        }
    }

    impl Drop for PendingRuntimeShutdownGuard {
        fn drop(&mut self) {
            if let Some(mut rt) = self.0.take() {
                let _ = rt.close_clean_windows_force();
            }
        }
    }

    let interactive_dialogs = control.is_none() && should_show_native_error_dialog();
    if control.is_none() {
        runtime.set_url_opener(std::sync::Arc::new(curvebook_ui_egui::SystemPlatformUrlOpener::live()));
        runtime.set_live_os_print_dialog(true);
    }
    let mut pending_runtime = PendingRuntimeShutdownGuard(Some(runtime));
    let primary_window_id =
        pending_runtime.0.as_ref().and_then(|rt| rt.focused_window_id().or_else(|| rt.window_ids().into_iter().next())).ok_or_else(|| {
            NativeDesktopLaunchError { message: String::from("no open window available for interactive desktop launch"), dialog_shown: false }
        })?;
    let initial_title = pending_runtime
        .0
        .as_ref()
        .and_then(|rt| rt.window(primary_window_id).ok().map(crate::desktop_host::DesktopWindowSession::window_title))
        .unwrap_or_else(|| String::from("CurveBook"));
    let in_window_menus = pending_runtime
        .0
        .as_ref()
        .is_some_and(|rt| rt.window(primary_window_id).is_ok_and(crate::desktop_host::DesktopWindowSession::in_window_menus));

    let env_backends_override = eframe::egui_wgpu::wgpu::Backends::from_env();
    let has_valid_env_override = env_backends_override.is_some_and(|b| !b.is_empty());
    let gpu_sentinel = Arc::new(super::gpu_startup::GpuStartupSentinel::from_startup_log_dir(
        std::env::consts::OS,
        env!("CARGO_PKG_VERSION"),
        has_valid_env_override,
    ));
    let active_rung = gpu_sentinel.active_rung();

    let surface_repaint_ctx = Arc::new(curvebook_platform::sync::Mutex::new(None));
    let native_options = eframe::NativeOptions {
        viewport: configure_native_viewport_builder(egui::ViewportBuilder::default(), initial_title, cfg!(target_os = "macos"), in_window_menus),
        wgpu_options: build_wgpu_configuration(Arc::clone(&surface_repaint_ctx), active_rung, env_backends_override),
        ..Default::default()
    };

    gpu_sentinel.arm();
    let app_sentinel = Arc::clone(&gpu_sentinel);
    let font_bytes = extra_ttf;
    let run_result = eframe::run_native(
        "CurveBook",
        native_options,
        Box::new(move |cc| {
            if let Ok(mut guard) = surface_repaint_ctx.lock() {
                *guard = Some(cc.egui_ctx.clone());
            }
            let pending_device_lost = Arc::new(curvebook_platform::sync::Mutex::new(None));
            if let Some(ref render_state) = cc.wgpu_render_state {
                let info = render_state.adapter.get_info();
                crate::startup_log::log_line(
                    "wgpu.adapter",
                    &format!(
                        "backend={:?} device_type={:?} name={:?} driver={:?} driver_info={:?}",
                        info.backend, info.device_type, info.name, info.driver, info.driver_info
                    ),
                );
                install_wgpu_device_error_handlers(render_state, cc.egui_ctx.clone(), Arc::clone(&pending_device_lost));
            }
            install_desktop_font_definitions(&cc.egui_ctx, font_bytes.as_deref());
            let Some(runtime) = pending_runtime.take() else {
                return Err(Box::new(std::io::Error::other("desktop runtime already consumed")));
            };
            let mut app = CurveBookNativeApp::new(runtime, primary_window_id, Some(on_exit_cleanup))
                .with_device_lost_slot(pending_device_lost, interactive_dialogs)
                .with_gpu_startup_sentinel(app_sentinel);
            crate::mac_menu::install_os_open_file_repaint_ctx(cc.egui_ctx.clone());
            #[cfg(target_os = "macos")]
            {
                app.attach_macos_menus_on_windowed_startup();
                crate::mac_menu::install_egui_repaint_event_handler(cc.egui_ctx.clone());
            }
            if let Some(ctrl) = control {
                let _ = ctrl.egui_ctx_cell.set(cc.egui_ctx.clone());
                app = app.with_live_control(ctrl);
            }
            cc.egui_ctx.request_repaint();
            Ok(Box::new(app))
        }),
    );
    match run_result {
        Ok(()) => {
            gpu_sentinel.disarm_on_clean_exit();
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
