//! Headless `egui` context slots, settled offscreen frame driver, screenshot rasterization cache,
//! and test-support surface scanner.

use curvebook_engine::EngineError;
use curvebook_math::SafeClamp;
use curvebook_render::{RasterImage, RenderError, RenderTargetSpec};

use crate::{UiApp, UiTreeSnapshot, ViewportMetrics, egui_shell, inspect};

/// Equality-transparent holder for a persistent headless `egui::Context` and simulation clock.
///
/// Cloning produces a fresh empty slot so cloned `UiApp` instances stay strictly isolated (`F8`).
pub(crate) struct HeadlessEguiCtxSlot {
    pub inner: std::sync::Arc<curvebook_platform::sync::Mutex<Option<(egui::Context, f64)>>>,
}

impl HeadlessEguiCtxSlot {
    pub(crate) fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }
}

impl Default for HeadlessEguiCtxSlot {
    fn default() -> Self {
        Self { inner: std::sync::Arc::new(curvebook_platform::sync::Mutex::new(None)) }
    }
}

impl Clone for HeadlessEguiCtxSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for HeadlessEguiCtxSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HeadlessEguiCtxSlot").finish()
    }
}

impl PartialEq for HeadlessEguiCtxSlot {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

struct ScreenshotEguiCache {
    ctx: egui::Context,
    rasterizer: egui_shell::rasterizer::EguiSoftwareRasterizer,
    time_sec: f64,
    last_viewport: (u32, u32, u16, u32),
    last_effective_scale: f32,
    last_fit_scale: f32,
    secondary_effective_scale: f32,
    secondary_fit_scale: f32,
}

/// Equality-transparent holder for a reusable offscreen screenshot `egui::Context` and
/// software rasterizer. Keeps font atlas and icon textures warm across screenshots on the
/// same [`UiApp`]; cloning produces a fresh empty slot so cloned apps stay isolated.
pub(crate) struct ScreenshotEguiSlot {
    inner: std::sync::Arc<curvebook_platform::sync::Mutex<Option<ScreenshotEguiCache>>>,
}

impl ScreenshotEguiSlot {
    pub(crate) fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }
}

impl Default for ScreenshotEguiSlot {
    fn default() -> Self {
        Self { inner: std::sync::Arc::new(curvebook_platform::sync::Mutex::new(None)) }
    }
}

impl Clone for ScreenshotEguiSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for ScreenshotEguiSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ScreenshotEguiSlot").finish()
    }
}

impl PartialEq for ScreenshotEguiSlot {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Per-canvas screenshot-only flags saved before a screenshot pass and restored afterwards, so the
/// rest of `egui_views` is never cloned or clobbered.
struct ScreenshotViewFlags {
    primary: CanvasFlags,
    secondary: CanvasFlags,
}

struct CanvasFlags {
    synchronous_raster: bool,
    cached_texture: Option<egui::TextureId>,
    last_effective_scale: f32,
    last_fit_scale: f32,
    defer_synchronous_raster: bool,
}

impl CanvasFlags {
    fn capture(v: &egui_shell::canvas_view::CanvasViewEguiState) -> Self {
        Self {
            synchronous_raster: v.synchronous_raster,
            cached_texture: v.slot.cached_texture,
            last_effective_scale: v.last_effective_scale,
            last_fit_scale: v.last_fit_scale,
            defer_synchronous_raster: v.defer_synchronous_raster,
        }
    }

    fn restore(&self, v: &mut egui_shell::canvas_view::CanvasViewEguiState) {
        v.synchronous_raster = self.synchronous_raster;
        v.slot.cached_texture = self.cached_texture;
        v.last_effective_scale = self.last_effective_scale;
        v.last_fit_scale = self.last_fit_scale;
        v.defer_synchronous_raster = self.defer_synchronous_raster;
    }
}

impl ScreenshotViewFlags {
    fn capture(views: &egui_shell::EguiShellViewState) -> Self {
        Self { primary: CanvasFlags::capture(&views.canvas_view), secondary: CanvasFlags::capture(&views.center_stage.secondary_canvas_view) }
    }

    fn restore(&self, views: &mut egui_shell::EguiShellViewState) {
        self.primary.restore(&mut views.canvas_view);
        self.secondary.restore(&mut views.center_stage.secondary_canvas_view);
    }
}

impl UiApp {
    /// Drive an offscreen `egui` frame until `!ctx.will_discard()` settles, executing queued
    /// [`egui_shell::PendingUiIntents`] strictly once after settlement.
    ///
    /// # Errors
    /// Returns [`EngineError`] if the layout fails to settle within 8 passes or committing
    /// settled UI/engine intents fails.
    pub fn run_settled_egui_shell_frame(
        &mut self,
        logical_size_pt: [f32; 2],
        pixels_per_point: f32,
        rasterizer: Option<&mut egui_shell::rasterizer::EguiSoftwareRasterizer>,
        build_ui: impl FnMut(&mut egui::Ui, &mut Self, &mut egui_shell::FrameInspectMeta, &mut egui_shell::PendingUiIntents),
    ) -> Result<(egui::Context, egui::FullOutput, egui_shell::FrameInspectMeta, egui_shell::GeometryStamp), EngineError> {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
        let (output, meta, stamp) = run_settled_egui_on_ctx(&ctx, self, logical_size_pt, pixels_per_point, 0.0, rasterizer, build_ui)?;
        Ok((ctx, output, meta, stamp))
    }

    /// Build a settled `ui.inspect` [`UiTreeSnapshot`] through [`egui_shell::inspect_bridge`] on the
    /// minimal shell / `About` view.
    #[must_use]
    pub fn inspect_egui_shell_snapshot(&mut self, metrics: ViewportMetrics, scope: Option<&str>, include_bounds: bool) -> UiTreeSnapshot {
        self.sync_views();
        #[allow(clippy::cast_possible_truncation)]
        let w_pt = metrics.logical_width.max(1.0) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let h_pt = metrics.logical_height.max(1.0) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let ppp = metrics.clamped_scale_factor() as f32;
        // Reuse the persistent headless context (warm fonts/icon textures) instead of building a fresh one per call.
        let (ctx, base_time) = self.headless_egui.inner.lock().ok().and_then(|g| g.as_ref().map(|(c, t)| (c.clone(), *t))).unwrap_or_else(|| {
            let ctx = egui::Context::default();
            egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
            (ctx, 0.0)
        });
        ctx.enable_accesskit();
        let run = run_settled_egui_on_ctx(&ctx, self, [w_pt, h_pt], ppp, base_time, None, |ui, app_ref, meta, intents| {
            let mut views = std::mem::take(&mut app_ref.egui_views);
            let _ = egui_shell::inspect_bridge::render_egui_shell_frame(ui, app_ref, &mut views, meta, intents);
            app_ref.egui_views = views;
        });
        if let Ok((mut output, meta, stamp)) = run {
            #[allow(clippy::cast_precision_loss)]
            let next_time = base_time + (stamp.frame_seq.max(1) as f64) / 60.0;
            if let Ok(mut guard) = self.headless_egui.inner.lock() {
                *guard = Some((ctx, next_time));
            }
            output.textures_delta.clear();
            egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui(
                self,
                &meta,
                output.platform_output.accesskit_update.as_ref(),
                scope,
                include_bounds,
                metrics,
            )
        } else {
            let empty_meta = egui_shell::FrameInspectMeta::default();
            egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui(self, &empty_meta, None, scope, include_bounds, metrics)
        }
    }

    fn with_screenshot_output<T>(
        &mut self,
        target: RenderTargetSpec,
        render_fn: impl FnOnce(
            &mut egui_shell::rasterizer::EguiSoftwareRasterizer,
            &egui::Context,
            &mut egui::FullOutput,
            egui_shell::rasterizer::EguiScreenshotRegions,
            egui::Color32,
        ) -> Result<T, RenderError>,
    ) -> Result<T, RenderError> {
        let has_env_fonts = std::env::var_os("CURVEBOOK_FONTS_DIR").is_some_and(|v| !v.is_empty());
        let viewport_key = (target.width_px, target.height_px, target.dpi, self.ui_scale().to_bits());
        let cached = if has_env_fonts { None } else { self.screenshot_egui.inner.lock().ok().and_then(|mut g| g.take()) };
        let (is_warm, viewport_changed, mut cache) = match cached {
            Some(c) => {
                let changed = c.last_viewport != viewport_key;
                (true, changed, c)
            }
            None => {
                let ctx = egui::Context::default();
                egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
                (
                    false,
                    true,
                    ScreenshotEguiCache {
                        ctx,
                        rasterizer: egui_shell::rasterizer::EguiSoftwareRasterizer::new(),
                        time_sec: 0.0,
                        last_viewport: viewport_key,
                        last_effective_scale: self.egui_views.canvas_view.last_effective_scale,
                        last_fit_scale: self.egui_views.canvas_view.last_fit_scale,
                        secondary_effective_scale: self.egui_views.center_stage.secondary_canvas_view.last_effective_scale,
                        secondary_fit_scale: self.egui_views.center_stage.secondary_canvas_view.last_fit_scale,
                    },
                )
            }
        };

        let ppp = egui_shell::rasterizer::pixels_per_point_for_dpi(target.dpi);
        #[allow(clippy::cast_precision_loss)]
        let w_pt = (target.width_px.max(1) as f32) / ppp;
        #[allow(clippy::cast_precision_loss)]
        let h_pt = (target.height_px.max(1) as f32) / ppp;
        let mut regions = egui_shell::rasterizer::EguiScreenshotRegions::default();
        let saved_flags = ScreenshotViewFlags::capture(&self.egui_views);
        self.egui_views.canvas_view.synchronous_raster = true;
        self.egui_views.canvas_view.slot.cached_texture = None;
        self.egui_views.center_stage.secondary_canvas_view.synchronous_raster = true;
        self.egui_views.center_stage.secondary_canvas_view.slot.cached_texture = None;
        if is_warm {
            self.egui_views.canvas_view.last_effective_scale = cache.last_effective_scale;
            self.egui_views.canvas_view.last_fit_scale = cache.last_fit_scale;
            self.egui_views.center_stage.secondary_canvas_view.last_effective_scale = cache.secondary_effective_scale;
            self.egui_views.center_stage.secondary_canvas_view.last_fit_scale = cache.secondary_fit_scale;
        }
        let defer_first_pass = !is_warm || viewport_changed;
        let mut pass_idx = 0u32;
        let run_res = run_settled_egui_on_ctx(
            &cache.ctx,
            self,
            [w_pt, h_pt],
            ppp,
            cache.time_sec,
            Some(&mut cache.rasterizer),
            |ui, app_ref, meta, intents| {
                let mut views = std::mem::take(&mut app_ref.egui_views);
                let defer = defer_first_pass && pass_idx == 0;
                pass_idx = pass_idx.saturating_add(1);
                views.canvas_view.defer_synchronous_raster = defer;
                views.center_stage.secondary_canvas_view.defer_synchronous_raster = defer;
                let rep = egui_shell::inspect_bridge::render_egui_shell_frame(ui, app_ref, &mut views, meta, intents);
                app_ref.egui_views = views;
                regions = rep.regions;
            },
        );
        cache.last_effective_scale = self.egui_views.canvas_view.last_effective_scale;
        cache.last_fit_scale = self.egui_views.canvas_view.last_fit_scale;
        cache.secondary_effective_scale = self.egui_views.center_stage.secondary_canvas_view.last_effective_scale;
        cache.secondary_fit_scale = self.egui_views.center_stage.secondary_canvas_view.last_fit_scale;
        saved_flags.restore(&mut self.egui_views);
        let result = run_res.map_err(|err| RenderError::InvalidTarget { message: err.to_string() }).and_then(|(mut output, _meta, stamp)| {
            let tokens = egui_shell::Tokens::from_theme_spec(&self.theme, &self.locale);
            let rendered = render_fn(&mut cache.rasterizer, &cache.ctx, &mut output, regions, tokens.surface_bg)?;
            #[allow(clippy::cast_precision_loss)]
            let delta_t = (stamp.frame_seq.max(1) as f64) * (1.0 / 60.0);
            cache.time_sec += delta_t;
            Ok(rendered)
        });
        // Always return the warm cache, including after a render error, so font atlas and textures survive.
        if !has_env_fonts {
            cache.last_viewport = viewport_key;
            if let Ok(mut guard) = self.screenshot_egui.inner.lock() {
                *guard = Some(cache);
            }
        }
        result
    }

    /// Render a settled `egui` shell frame into a straight-RGBA [`RasterImage`] cropped to `region`.
    ///
    /// # Errors
    /// Returns [`RenderError`] when screenshot dimensions fail validation or the requested crop
    /// region (such as `Dialog` when no modal is open) is unavailable.
    pub fn render_egui_shell_rgba(&mut self, target: RenderTargetSpec, region: inspect::ScreenshotRegionTarget) -> Result<RasterImage, RenderError> {
        self.with_screenshot_output(target, |rasterizer, ctx, output, regions, clear_color| {
            rasterizer.render_egui_screenshot_rgba(ctx, output, target, region, regions, clear_color)
        })
    }

    /// Render a settled `ui.screenshot` PNG through [`egui_shell::rasterizer::EguiSoftwareRasterizer`].
    ///
    /// # Errors
    /// Returns [`RenderError`] when screenshot dimensions fail validation or the requested crop
    /// region (such as `Dialog` when no modal is open) is unavailable.
    pub fn render_egui_shell_screenshot_png(
        &mut self,
        target: RenderTargetSpec,
        region: inspect::ScreenshotRegionTarget,
    ) -> Result<(Vec<u8>, u32, u32), RenderError> {
        self.with_screenshot_output(target, |rasterizer, ctx, output, regions, clear_color| {
            rasterizer.render_egui_screenshot_png(ctx, output, target, region, regions, clear_color)
        })
    }
}

/// Accessible label/value snapshot recorded for a single rendered `egui_shell` widget.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
pub struct EguiSurfaceA11yEntry {
    pub widget_id: String,
    pub label: String,
    pub value_text: Option<String>,
    pub command_id: Option<String>,
    pub disabled_reason: Option<String>,
    pub full_label: Option<String>,
}

/// Captured painted text runs and accessibility metadata from a settled `egui_shell` frame.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
pub struct EguiSurfaceCapture {
    pub text_runs: Vec<(String, String)>,
    pub a11y_entries: Vec<EguiSurfaceA11yEntry>,
    pub accesskit_labels: Vec<String>,
}

/// Reusable offscreen `egui_shell` surface scanner sharing cached fonts across multiple frames.
#[cfg(any(test, feature = "test-support"))]
pub struct EguiSurfaceScanner {
    ctx: egui::Context,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for EguiSurfaceScanner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl EguiSurfaceScanner {
    /// Initialize a reusable offscreen `egui::Context` with AccessKit and cached UI fonts enabled.
    #[must_use]
    pub fn new() -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
        Self { ctx }
    }

    /// Render `app` under `metrics` until settled and return all painted text runs,
    /// `FrameInspectNodeMeta` entries, and AccessKit node labels/values.
    #[must_use]
    pub fn scan(&self, app: &mut UiApp, metrics: ViewportMetrics) -> EguiSurfaceCapture {
        app.sync_views();
        #[allow(clippy::cast_possible_truncation)]
        let w_pt = metrics.logical_width.max(1.0) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let h_pt = metrics.logical_height.max(1.0) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let ppp = metrics.clamped_scale_factor() as f32;

        let Ok((output, meta, _stamp)) = run_settled_egui_on_ctx(&self.ctx, app, [w_pt, h_pt], ppp, 0.0, None, |ui, app_ref, meta, intents| {
            let mut views = std::mem::take(&mut app_ref.egui_views);
            let _ = egui_shell::inspect_bridge::render_egui_shell_frame(ui, app_ref, &mut views, meta, intents);
            app_ref.egui_views = views;
        }) else {
            return EguiSurfaceCapture::default();
        };

        let text_runs = egui_shell::driver::extract_rendered_text_runs(&output.shapes)
            .into_iter()
            .map(|run| {
                let owner = meta.entries.iter().find(|e| e.clipped_rect.intersects(run.text_rect)).map(|e| e.widget_id.clone()).unwrap_or_default();
                (owner, run.full_text)
            })
            .collect();

        let a11y_entries = meta
            .entries
            .into_iter()
            .map(|e| EguiSurfaceA11yEntry {
                widget_id: e.widget_id,
                label: e.label,
                value_text: e.value.map(|v| match v {
                    serde_json::Value::String(s) => s,
                    other => other.to_string(),
                }),
                command_id: e.command_id,
                disabled_reason: e.disabled_reason,
                full_label: e.full_label,
            })
            .collect();

        let mut accesskit_labels = Vec::new();
        if let Some(update) = &output.platform_output.accesskit_update {
            for (_, node) in &update.nodes {
                if let Some(lbl) = node.label()
                    && !lbl.trim().is_empty()
                {
                    accesskit_labels.push(lbl.to_owned());
                }
                if let Some(val) = node.value()
                    && !val.trim().is_empty()
                {
                    accesskit_labels.push(val.to_owned());
                }
            }
        }

        EguiSurfaceCapture { text_runs, a11y_entries, accesskit_labels }
    }
}

fn run_settled_egui_on_ctx(
    ctx: &egui::Context,
    app: &mut UiApp,
    logical_size_pt: [f32; 2],
    pixels_per_point: f32,
    base_time_sec: f64,
    mut rasterizer: Option<&mut egui_shell::rasterizer::EguiSoftwareRasterizer>,
    mut build_ui: impl FnMut(&mut egui::Ui, &mut UiApp, &mut egui_shell::FrameInspectMeta, &mut egui_shell::PendingUiIntents),
) -> Result<(egui::FullOutput, egui_shell::FrameInspectMeta, egui_shell::GeometryStamp), EngineError> {
    let w_pt = if logical_size_pt[0].is_finite() && logical_size_pt[0] > 0.0 { logical_size_pt[0] } else { 1024.0 };
    let h_pt = if logical_size_pt[1].is_finite() && logical_size_pt[1] > 0.0 { logical_size_pt[1] } else { 640.0 };
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.0 { pixels_per_point } else { 1.0 };
    let zoom = app.ui_scale();
    // Pre-seed `zoom_factor` BEFORE calling `apply_theme_to_ctx` (never `set_zoom_factor` prior
    // to frame 0, which queues `new_zoom_factor` and makes `egui` overwrite pass-0 `screen_rect`
    // with its `10_000x10_000` default `content_rect`). Apply theme tokens before `ctx.run_ui`
    // so pass-0 `ui.style().visuals` reflects the target light/dark theme immediately.
    let native_ppp = (ppp / zoom).max(0.05);
    ctx.options_mut(|o| {
        o.zoom_with_keyboard = false;
        o.zoom_factor = zoom;
    });
    egui_shell::Tokens::from_theme_spec(&app.theme, &app.locale).apply_theme_to_ctx(ctx);
    ctx.all_styles_mut(|style| {
        style.visuals.text_cursor.blink = false;
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.animation_time = 0.0;
    });
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let width_px = (w_pt * ppp).round().clamp_or_lo(1.0, 16_384.0) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let height_px = (h_pt * ppp).round().clamp_or_lo(1.0, 16_384.0) as u32;

    let mut meta = egui_shell::FrameInspectMeta::default();
    let mut carried_intents = egui_shell::PendingUiIntents::default();
    for pass in 0..8_u32 {
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w_pt, h_pt))),
            time: Some(base_time_sec + f64::from(pass) * (1.0 / 60.0)),
            viewports: [(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(native_ppp), ..Default::default() })]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let focused_before = ctx.memory(egui::Memory::focused);
        let mut not_discarded = false;
        let mut output = ctx.run_ui(raw_input, |ui| {
            let mut pass_intents = egui_shell::PendingUiIntents::default();
            build_ui(ui, app, &mut meta, &mut pass_intents);
            carried_intents.merge_pass(pass_intents);
            not_discarded = !ui.ctx().will_discard();
        });
        let focus_changed = ctx.memory(egui::Memory::focused) != focused_before;
        let wants_immediate_repaint =
            output.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.repaint_delay == std::time::Duration::ZERO);
        let settled_in_pass =
            not_discarded && !output.platform_output.requested_discard() && (!focus_changed || pass >= 4) && (!wants_immediate_repaint || pass >= 4);
        let stamp = egui_shell::GeometryStamp::from_context(u64::from(pass) + 1, ctx, [width_px, height_px], settled_in_pass);
        if let Some(rast) = rasterizer.as_deref_mut() {
            rast.consume_textures_set(&mut output.textures_delta);
            if !settled_in_pass {
                rast.consume_textures_free(&mut output.textures_delta);
            }
        } else {
            output.textures_delta.clear();
        }
        if settled_in_pass {
            let commit_res = carried_intents.commit_if_settled(app, false);
            app.sync_views();
            commit_res?;
            return Ok((output, meta, stamp));
        }
    }
    Err(EngineError::with_code(curvebook_doc::ErrorCode::InternalError, "egui shell layout pass exceeded maximum discard retries without settling"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_cb875_screenshot_cache_survives_render_fn_error() {
        if std::env::var_os("CURVEBOOK_FONTS_DIR").is_some_and(|v| !v.is_empty()) {
            return;
        }
        let mut app = UiApp::new();
        let target = RenderTargetSpec { width_px: 320, height_px: 240, dpi: 96 };
        let res: Result<(), RenderError> =
            app.with_screenshot_output(target, |_, _, _, _, _| Err(RenderError::InvalidTarget { message: String::from("forced") }));
        assert!(res.is_err());
        let warm = app.screenshot_egui.inner.lock().map(|g| g.is_some()).unwrap_or(false);
        assert!(warm, "warm screenshot cache must be restored after a render_fn error");
    }
}
