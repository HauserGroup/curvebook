#![forbid(unsafe_code)]

//! Persistent OS window geometry (non-maximized inner size + maximized state) and macOS
//! document-edited window-chrome synchronization.

use std::sync::Arc;

use curvebook_math::SafeClamp;
use eframe::egui;

use super::CurveBookNativeApp;
use crate::desktop_host::DesktopWindowId;

pub(crate) const MIN_WINDOW_WIDTH_PT: f32 = 640.0;
pub(crate) const MIN_WINDOW_HEIGHT_PT: f32 = 420.0;
pub(crate) const DEFAULT_WINDOW_WIDTH_PT: f32 = 1280.0;
pub(crate) const DEFAULT_WINDOW_HEIGHT_PT: f32 = 800.0;
pub(crate) const MAX_WINDOW_WIDTH_PT: f32 = 7680.0;
pub(crate) const MAX_WINDOW_HEIGHT_PT: f32 = 4320.0;
const MAX_SCALED_MIN_WINDOW_WIDTH_PT: f32 = 1024.0;
const MAX_SCALED_MIN_WINDOW_HEIGHT_PT: f32 = 700.0;
const MAX_MONITOR_MIN_SIZE_FRACTION: f32 = 0.85;

/// Key stored inside `PreferencesFile::extra` for persisted window dimensions and maximized state.
pub const WINDOW_GEOMETRY_PREF_KEY: &str = "window_geometry";

fn sanitize_dim(val: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if val.is_finite() && val > 0.0 { val.round().clamp_or_lo(min, max) } else { fallback }
}

/// Persisted OS window dimensions (in logical points) and maximized state.
///
/// Window `(x, y)` position is intentionally omitted so the OS/compositor handles multi-monitor
/// and Wayland placement safely.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowGeometryPreferences {
    /// Last non-maximized inner width in logical points.
    pub width: f32,
    /// Last non-maximized inner height in logical points.
    pub height: f32,
    /// Whether the OS window was maximized.
    pub maximized: bool,
}

impl Default for WindowGeometryPreferences {
    fn default() -> Self {
        Self { width: DEFAULT_WINDOW_WIDTH_PT, height: DEFAULT_WINDOW_HEIGHT_PT, maximized: false }
    }
}

impl WindowGeometryPreferences {
    /// Return a sanitized copy with finite positive dimensions clamped to `[MIN, MAX]`, falling
    /// back to defaults for `NaN`, `±Inf`, or non-positive values.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            width: sanitize_dim(self.width, MIN_WINDOW_WIDTH_PT, MAX_WINDOW_WIDTH_PT, DEFAULT_WINDOW_WIDTH_PT),
            height: sanitize_dim(self.height, MIN_WINDOW_HEIGHT_PT, MAX_WINDOW_HEIGHT_PT, DEFAULT_WINDOW_HEIGHT_PT),
            maximized: self.maximized,
        }
    }

    /// Update in-memory geometry from live viewport metrics.
    ///
    /// Ignores minimized states (which report bogus tiny dimensions on Windows) and preserves the
    /// last non-maximized `(width, height)` while `maximized` is `true`. Returns `true` if changed.
    pub fn update_from_viewport(&mut self, inner_size_pt: Option<egui::Vec2>, maximized: Option<bool>, minimized: Option<bool>) -> bool {
        if minimized == Some(true) {
            return false;
        }
        let mut next = self.clamped();
        if let Some(is_max) = maximized {
            next.maximized = is_max;
        }
        if !next.maximized
            && let Some(sz) = inner_size_pt
            && sz.x.is_finite()
            && sz.y.is_finite()
            && sz.x >= 1.0
            && sz.y >= 1.0
        {
            next.width = sanitize_dim(sz.x, MIN_WINDOW_WIDTH_PT, MAX_WINDOW_WIDTH_PT, next.width);
            next.height = sanitize_dim(sz.y, MIN_WINDOW_HEIGHT_PT, MAX_WINDOW_HEIGHT_PT, next.height);
        }
        if next != *self {
            *self = next;
            true
        } else {
            false
        }
    }

    /// Apply clamped inner size, minimum size, and maximized flag to a startup [`egui::ViewportBuilder`].
    #[must_use]
    pub fn apply_to_viewport_builder(self, builder: egui::ViewportBuilder) -> egui::ViewportBuilder {
        let g = self.clamped();
        builder.with_inner_size([g.width, g.height]).with_min_inner_size([MIN_WINDOW_WIDTH_PT, MIN_WINDOW_HEIGHT_PT]).with_maximized(g.maximized)
    }
}

#[cfg(test)]
pub(crate) fn configure_native_viewport_builder(
    builder: egui::ViewportBuilder,
    initial_title: String,
    is_macos: bool,
    in_window_menus: bool,
) -> egui::ViewportBuilder {
    configure_native_viewport_builder_with_geometry(builder, initial_title, is_macos, in_window_menus, WindowGeometryPreferences::default())
}

pub(crate) fn configure_native_viewport_builder_with_geometry(
    builder: egui::ViewportBuilder,
    initial_title: String,
    is_macos: bool,
    in_window_menus: bool,
    geometry: WindowGeometryPreferences,
) -> egui::ViewportBuilder {
    let mut vp = geometry
        .apply_to_viewport_builder(builder)
        .with_app_id("org.curvebook.CurveBook")
        .with_icon(super::scale_and_app::viewport_icon_for_launch())
        .with_title(initial_title);
    if is_macos && !in_window_menus {
        vp = vp.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    }
    vp
}

/// Extract validated [`WindowGeometryPreferences`] from `PreferencesFile::extra`.
///
/// # Errors
/// Returns an error string when `window_geometry` is present and malformed or non-positive.
pub fn extract_window_geometry_from_preferences_extra(
    extra: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<WindowGeometryPreferences>, String> {
    let Some(raw) = extra.get(WINDOW_GEOMETRY_PREF_KEY) else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let obj = raw.as_object().ok_or_else(|| String::from("window_geometry must be a JSON object"))?;
    let parse_dim = |key: &str| -> Result<f32, String> {
        let val =
            obj.get(key).and_then(serde_json::Value::as_f64).ok_or_else(|| format!("window_geometry.{key} must be a finite positive number"))?;
        if !val.is_finite() || val <= 0.0 {
            return Err(format!("window_geometry.{key} must be finite and positive"));
        }
        #[allow(clippy::cast_possible_truncation)]
        let dim = val as f32;
        if !dim.is_finite() || dim <= 0.0 {
            return Err(format!("window_geometry.{key} must be finite and positive"));
        }
        Ok(dim)
    };
    let width = parse_dim("width")?;
    let height = parse_dim("height")?;
    let maximized = match obj.get("maximized") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(|| String::from("window_geometry.maximized must be a boolean"))?,
    };
    Ok(Some(WindowGeometryPreferences { width, height, maximized }.clamped()))
}

/// Write clamped [`WindowGeometryPreferences`] into `PreferencesFile::extra` (removing the key
/// when equal to defaults).
pub fn write_window_geometry_to_preferences_extra(extra: &mut serde_json::Map<String, serde_json::Value>, geometry: WindowGeometryPreferences) {
    let clamped = geometry.clamped();
    if clamped == WindowGeometryPreferences::default() {
        extra.remove(WINDOW_GEOMETRY_PREF_KEY);
    } else {
        extra.insert(
            String::from(WINDOW_GEOMETRY_PREF_KEY),
            serde_json::json!({
                "width": clamped.width,
                "height": clamped.height,
                "maximized": clamped.maximized,
            }),
        );
    }
}

/// Shared in-memory tracker updated by [`CurveBookNativeApp`] on viewport changes and read on clean
/// exit by the preference-persistence hook (zero per-frame disk I/O; Pitfall #20).
#[derive(Debug, Clone)]
pub struct WindowGeometryTracker {
    state: Arc<curvebook_platform::sync::Mutex<WindowGeometryPreferences>>,
}

impl WindowGeometryTracker {
    /// Construct a new tracker seeded with the startup restored geometry.
    #[must_use]
    pub fn new(initial: WindowGeometryPreferences) -> Self {
        Self { state: Arc::new(curvebook_platform::sync::Mutex::named("gui_window.geometry_tracker", initial.clamped())) }
    }

    /// Snapshot the most recent tracked window geometry.
    #[must_use]
    pub fn current(&self) -> WindowGeometryPreferences {
        self.state.lock().map(|g| *g).unwrap_or_default()
    }

    /// Store an updated window geometry snapshot.
    pub fn set(&self, geometry: WindowGeometryPreferences) {
        if let Ok(mut guard) = self.state.lock() {
            *guard = geometry.clamped();
        }
    }
}

/// Compute the minimum logical inner window size (`[width, height]` in points) scaled by
/// `ui_scale` (`>= 1.0`), capped at `1024×700` pt and at `85%` of `monitor_size_pt` when known.
#[must_use]
pub(crate) fn scaled_min_inner_size_pt(ui_scale: f32, monitor_size_pt: Option<[f32; 2]>) -> [f32; 2] {
    let scale = if ui_scale.is_finite() { ui_scale.max(1.0) } else { 1.0 };
    let mut w = (MIN_WINDOW_WIDTH_PT * scale).round().clamp_or_lo(MIN_WINDOW_WIDTH_PT, MAX_SCALED_MIN_WINDOW_WIDTH_PT);
    let mut h = (MIN_WINDOW_HEIGHT_PT * scale).round().clamp_or_lo(MIN_WINDOW_HEIGHT_PT, MAX_SCALED_MIN_WINDOW_HEIGHT_PT);
    if let Some([mw, mh]) = monitor_size_pt {
        if mw.is_finite() && mw > 0.0 {
            w = w.min((mw * MAX_MONITOR_MIN_SIZE_FRACTION).floor().max(1.0));
        }
        if mh.is_finite() && mh > 0.0 {
            h = h.min((mh * MAX_MONITOR_MIN_SIZE_FRACTION).floor().max(1.0));
        }
    }
    [w, h]
}

/// Map CurveBook's active [`UiThemeMode`](curvebook_ui_egui::UiThemeMode) to the matching OS
/// window chrome polarity ([`egui::SystemTheme`]).
#[must_use]
pub(crate) const fn system_theme_for_ui_mode(mode: curvebook_ui_egui::UiThemeMode) -> egui::SystemTheme {
    match mode {
        curvebook_ui_egui::UiThemeMode::Light => egui::SystemTheme::Light,
        curvebook_ui_egui::UiThemeMode::Dark | curvebook_ui_egui::UiThemeMode::HighContrast => egui::SystemTheme::Dark,
    }
}

impl CurveBookNativeApp {
    /// Sync the OS window chrome polarity (`ViewportCommand::SetTheme`) only when it changes so we
    /// never emit redundant per-frame viewport commands (Pitfall #20).
    pub(crate) fn sync_window_theme(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        let Ok(win) = self.runtime.window(window_id) else {
            return;
        };
        let theme = system_theme_for_ui_mode(win.app().theme.mode);
        if self.frame.last_system_theme != Some(theme) {
            self.frame.last_system_theme = Some(theme);
            ctx.options_mut(|o| o.sync_window_theme = false);
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(theme));
        }
    }

    /// Attach a [`WindowGeometryTracker`] so viewport size and maximized updates are mirrored for
    /// clean-exit persistence without per-frame disk I/O.
    #[must_use]
    pub fn with_window_geometry_tracker(mut self, tracker: WindowGeometryTracker) -> Self {
        self.frame.window_geometry = tracker.current();
        self.frame.window_geometry_tracker = Some(tracker);
        self
    }

    /// Sample live viewport inner size and maximized state into in-memory tracking state.
    pub(crate) fn sync_window_geometry(&mut self, ctx: &egui::Context) {
        let (inner_size, maximized, minimized) = ctx.input(|i| {
            let vp = i.viewport();
            (vp.inner_rect.map(|r| r.size()), vp.maximized, vp.minimized)
        });
        if self.frame.window_geometry.update_from_viewport(inner_size, maximized, minimized)
            && let Some(tracker) = &self.frame.window_geometry_tracker
        {
            tracker.set(self.frame.window_geometry);
        }
    }

    /// Sync the macOS native unsaved-changes dot (`NSWindow::setDocumentEdited:`) only when the
    /// active window's dirty state changes (Pitfall #20).
    pub(crate) fn sync_window_document_edited(&mut self, window_id: DesktopWindowId) {
        let Ok(win) = self.runtime.window(window_id) else {
            return;
        };
        let dirty = win.app().session().is_dirty();
        if self.frame.last_document_edited != Some(dirty) {
            self.frame.last_document_edited = Some(dirty);
            crate::macos_apple_events::sync_macos_window_document_edited(dirty);
        }
    }

    /// Sync `ViewportCommand::MinInnerSize` with the active window's `ui_scale` and monitor size
    /// only when the computed minimum changes (Pitfall #20).
    pub(crate) fn sync_window_min_inner_size(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        let Ok(win) = self.runtime.window(window_id) else {
            return;
        };
        let monitor_size = ctx.input(|i| i.viewport().monitor_size.map(|sz| [sz.x, sz.y]));
        let min_size = scaled_min_inner_size_pt(win.app().ui_scale(), monitor_size);
        if self.frame.last_min_inner_size != Some(min_size) {
            self.frame.last_min_inner_size = Some(min_size);
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(min_size[0], min_size[1])));
        }
    }

    /// Synchronize OS window chrome theme, macOS document-edited dot, and scaled minimum inner size.
    pub(crate) fn sync_window_chrome(&mut self, ctx: &egui::Context, window_id: DesktopWindowId) {
        self.sync_window_theme(ctx, window_id);
        self.sync_window_document_edited(window_id);
        self.sync_window_min_inner_size(ctx, window_id);
    }

    /// Clear cached per-window chrome sync markers when the active logical window changes.
    pub(crate) const fn reset_window_chrome_sync_state(&mut self) {
        self.frame.last_system_theme = None;
        self.frame.last_document_edited = None;
        self.frame.last_min_inner_size = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamping_sanitizes_bounds_and_non_finite_values() {
        let tiny = WindowGeometryPreferences { width: 100.0, height: 50.0, maximized: false }.clamped();
        assert_eq!(tiny, WindowGeometryPreferences { width: MIN_WINDOW_WIDTH_PT, height: MIN_WINDOW_HEIGHT_PT, maximized: false });

        let huge = WindowGeometryPreferences { width: 20_000.0, height: 15_000.0, maximized: true }.clamped();
        assert_eq!(huge, WindowGeometryPreferences { width: MAX_WINDOW_WIDTH_PT, height: MAX_WINDOW_HEIGHT_PT, maximized: true });

        let bad = WindowGeometryPreferences { width: f32::NAN, height: f32::INFINITY, maximized: false }.clamped();
        assert_eq!(bad, WindowGeometryPreferences::default());

        let neg = WindowGeometryPreferences { width: -800.0, height: 0.0, maximized: true }.clamped();
        assert_eq!(neg, WindowGeometryPreferences { width: DEFAULT_WINDOW_WIDTH_PT, height: DEFAULT_WINDOW_HEIGHT_PT, maximized: true });
    }

    #[test]
    fn update_from_viewport_preserves_normal_size_while_maximized_and_ignores_minimized() {
        let mut geom = WindowGeometryPreferences::default();
        assert!(geom.update_from_viewport(Some(egui::vec2(1440.0, 900.0)), Some(false), Some(false)));
        assert_eq!(geom, WindowGeometryPreferences { width: 1440.0, height: 900.0, maximized: false });

        // Maximizing records `maximized = true` without overwriting the restored normal size.
        assert!(geom.update_from_viewport(Some(egui::vec2(2560.0, 1400.0)), Some(true), Some(false)));
        assert_eq!(geom, WindowGeometryPreferences { width: 1440.0, height: 900.0, maximized: true });

        // Repeated identical maximized frames are a no-op.
        assert!(!geom.update_from_viewport(Some(egui::vec2(2560.0, 1400.0)), Some(true), Some(false)));

        // Minimizing does not clobber either normal size or maximized flag.
        assert!(!geom.update_from_viewport(Some(egui::vec2(160.0, 28.0)), Some(false), Some(true)));
        assert_eq!(geom, WindowGeometryPreferences { width: 1440.0, height: 900.0, maximized: true });

        // Restoring from maximized updates the normal size again.
        assert!(geom.update_from_viewport(Some(egui::vec2(1500.0, 950.0)), Some(false), Some(false)));
        assert_eq!(geom, WindowGeometryPreferences { width: 1500.0, height: 950.0, maximized: false });
    }

    #[test]
    fn preferences_extra_roundtrip_omits_default_and_rejects_corrupt_values() -> Result<(), String> {
        let mut extra = serde_json::Map::new();
        assert_eq!(extract_window_geometry_from_preferences_extra(&extra)?, None);

        let custom = WindowGeometryPreferences { width: 1600.0, height: 1020.0, maximized: true };
        write_window_geometry_to_preferences_extra(&mut extra, custom);
        assert_eq!(extract_window_geometry_from_preferences_extra(&extra)?, Some(custom));

        // Resetting to default removes the key cleanly.
        write_window_geometry_to_preferences_extra(&mut extra, WindowGeometryPreferences::default());
        assert!(!extra.contains_key(WINDOW_GEOMETRY_PREF_KEY));

        // Corrupt / negative / wrong-type payloads return an error so startup warns and falls back.
        for bad in [
            serde_json::json!("not-an-object"),
            serde_json::json!({ "width": -10.0, "height": 800.0, "maximized": false }),
            serde_json::json!({ "width": 1200.0, "height": 0.0, "maximized": false }),
            serde_json::json!({ "width": 1200.0, "height": 800.0, "maximized": "yes" }),
        ] {
            extra.insert(String::from(WINDOW_GEOMETRY_PREF_KEY), bad);
            assert!(extract_window_geometry_from_preferences_extra(&extra).is_err());
        }
        Ok(())
    }

    #[test]
    fn viewport_builder_restores_clamped_size_and_maximized() {
        let geom = WindowGeometryPreferences { width: 1500.0, height: 920.0, maximized: true };
        let vp = configure_native_viewport_builder_with_geometry(egui::ViewportBuilder::default(), String::from("Study"), false, false, geom);
        assert_eq!(vp.inner_size, Some(egui::vec2(1500.0, 920.0)));
        assert_eq!(vp.min_inner_size, Some(egui::vec2(MIN_WINDOW_WIDTH_PT, MIN_WINDOW_HEIGHT_PT)));
        assert_eq!(vp.maximized, Some(true));
    }

    #[test]
    fn scaled_min_inner_size_respects_ui_scale_cap_monitor_cap_and_non_finite() {
        assert_eq!(scaled_min_inner_size_pt(1.0, None), [640.0, 420.0]);
        assert_eq!(scaled_min_inner_size_pt(0.75, None), [640.0, 420.0]);
        assert_eq!(scaled_min_inner_size_pt(1.5, None), [960.0, 630.0]);
        assert_eq!(scaled_min_inner_size_pt(2.0, None), [1024.0, 700.0]);
        assert_eq!(scaled_min_inner_size_pt(2.0, Some([1000.0, 700.0])), [850.0, 595.0]);
        assert_eq!(scaled_min_inner_size_pt(f32::NAN, Some([f32::INFINITY, -100.0])), [640.0, 420.0]);
        assert_eq!(scaled_min_inner_size_pt(f32::INFINITY, Some([0.0, f32::NAN])), [640.0, 420.0]);
    }

    #[test]
    fn sync_window_min_inner_size_emits_only_on_change_and_resets_on_switch() -> Result<(), String> {
        use crate::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
        use crate::gui_window::install_desktop_font_definitions;
        use curvebook_ui_egui::interaction::ViewportMetrics;

        let vp = ViewportMetrics::new(1280.0, 800.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            in_window_menus: true,
            new_instance: true,
            recovery_root: None,
            initial_viewport: vp,
            ..DesktopHostConfig::default()
        });
        let outcome = rt.dispatch(DesktopHostEvent::WindowOpened { initial_file: None, viewport: vp }).map_err(|e| e.to_string())?;
        let win_id = outcome.window_id.ok_or_else(|| String::from("missing opened window id"))?;
        let mut app = CurveBookNativeApp::new(rt, win_id, None);
        let ctx = egui::Context::default();
        install_desktop_font_definitions(&ctx, None);

        let step_min_cmds = |app: &mut CurveBookNativeApp, monitor: Option<egui::Vec2>| -> Result<Vec<egui::Vec2>, String> {
            let mut raw =
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
            raw.viewports.entry(egui::ViewportId::ROOT).or_default().monitor_size = monitor;
            let mut out = ctx.run_ui(raw, |ui| app.step_ui(ui));
            out.textures_delta.clear();
            let cmds = &out.viewport_output.get(&egui::ViewportId::ROOT).ok_or_else(|| String::from("missing root viewport"))?.commands;
            Ok(cmds
                .iter()
                .filter_map(|cmd| match cmd {
                    egui::ViewportCommand::MinInnerSize(sz) => Some(*sz),
                    _ => None,
                })
                .collect())
        };

        assert_eq!(step_min_cmds(&mut app, None)?, vec![egui::vec2(640.0, 420.0)]);
        assert_eq!(step_min_cmds(&mut app, None)?, Vec::<egui::Vec2>::new());

        let _ = app.runtime_mut().window_mut(win_id).map_err(|e| e.to_string())?.app_mut().set_ui_scale(1.5);
        assert_eq!(step_min_cmds(&mut app, None)?, vec![egui::vec2(960.0, 630.0)]);
        assert_eq!(step_min_cmds(&mut app, None)?, Vec::<egui::Vec2>::new());

        let _ = app.runtime_mut().window_mut(win_id).map_err(|e| e.to_string())?.app_mut().set_ui_scale(2.0);
        assert_eq!(step_min_cmds(&mut app, Some(egui::vec2(1000.0, 700.0)))?, vec![egui::vec2(850.0, 595.0)]);

        app.reset_window_chrome_sync_state();
        assert_eq!(app.frame.last_min_inner_size, None);
        assert_eq!(step_min_cmds(&mut app, Some(egui::vec2(1000.0, 700.0)))?, vec![egui::vec2(850.0, 595.0)]);
        Ok(())
    }
}
