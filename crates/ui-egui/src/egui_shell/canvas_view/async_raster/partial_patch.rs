//! Incremental dirty-rect `TextureHandle::set_partial` canvas patching for localized edits.

use std::sync::Arc;

use curvebook_chart::{ChartScene, DirtySceneRect, RectPt, scene_dirty_bounds_pt};
use curvebook_doc::SheetId;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_render::render_viewport_words;
use egui::{Color32, Id, Pos2, Rect};

use crate::UiApp;
use crate::egui_shell::canvas_view::CanvasViewEguiState;

use super::{CompositeSceneSpec, RasterRequestKey, ViewportGeometry, canvas_texture_slot_id, drag_preview, raster_words_to_color_image};

/// Maximum UI-thread time budget (milliseconds) for synchronous dirty-rect partial patching.
pub(super) const PARTIAL_PATCH_BUDGET_MS: f64 = 8.0;

/// Conservative device-pixel AA/stroke padding applied around a dirty scene rect before snapping.
const PARTIAL_PATCH_AA_PAD_PX: f64 = 4.0;

/// Conservative primitive-count ceiling for synchronous dirty-rect culling on the UI thread.
const MAX_SYNC_PARTIAL_PRIMITIVES: usize = 20_000;

#[derive(Clone)]
struct CommittedCanvasScene {
    sheet_id: SheetId,
    mutation_seq: u64,
    scene: Arc<ChartScene>,
    /// Measured duration (ms) of the full-viewport render that committed this texture, if known.
    full_render_ms: Option<f64>,
    /// Measured cost per megapixel of the most recent partial patch on this slot, if any.
    last_patch_ms_per_mpx: Option<f64>,
}

fn committed_scene_slot_id(slot_tag: &str) -> Id {
    Id::unique(("egui_shell.canvas_committed_scene", slot_tag))
}

/// Record the committed [`ChartScene`] currently displayed in `slot_tag`'s GPU texture after a
/// full-viewport render, resetting any prior partial-patch rate (`CB-1575`).
pub(super) fn record_committed_scene(
    ctx: &egui::Context,
    slot_tag: &str,
    sheet_id: &SheetId,
    mutation_seq: u64,
    scene: &Arc<ChartScene>,
    full_render_ms: Option<f64>,
) {
    let slot_id = committed_scene_slot_id(slot_tag);
    let sanitized_ms = full_render_ms.filter(|ms| ms.is_finite() && *ms > 0.0);
    crate::egui_shell::insert_temp_gc(
        ctx,
        slot_id,
        CommittedCanvasScene {
            sheet_id: sheet_id.clone(),
            mutation_seq,
            scene: Arc::clone(scene),
            full_render_ms: sanitized_ms,
            last_patch_ms_per_mpx: None,
        },
    );
}

/// Keep an existing [`CommittedCanvasScene`] for `slot_tag` alive for the current frame.
pub(super) fn keep_alive_committed_scene(ctx: &egui::Context, slot_tag: &str) {
    let slot_id = committed_scene_slot_id(slot_tag);
    if ctx.data(|d| d.get_temp::<CommittedCanvasScene>(slot_id).is_some()) {
        crate::egui_shell::keep_alive_temp::<CommittedCanvasScene>(ctx, slot_id);
    }
}

/// Clear any committed scene retained for `slot_tag` (e.g. after a rasterization failure).
pub(super) fn clear_committed_scene(ctx: &egui::Context, slot_tag: &str) {
    let slot_id = committed_scene_slot_id(slot_tag);
    ctx.data_mut(|d| {
        d.remove::<CommittedCanvasScene>(slot_id);
    });
}

#[cfg(test)]
pub(super) fn has_committed_scene_for_test(ctx: &egui::Context, slot_tag: &str) -> bool {
    let slot_id = committed_scene_slot_id(slot_tag);
    ctx.data(|d| d.get_temp::<CommittedCanvasScene>(slot_id).is_some())
}

#[cfg(test)]
pub(super) fn committed_patch_rate_for_test(ctx: &egui::Context, slot_tag: &str) -> Option<f64> {
    let slot_id = committed_scene_slot_id(slot_tag);
    ctx.data(|d| d.get_temp::<CommittedCanvasScene>(slot_id)).and_then(|c| c.last_patch_ms_per_mpx)
}

/// Transform `rect_pt` into viewport device pixels through `view_affine`, expand by AA padding,
/// clamp to `[0, width_px] x [0, height_px]`, and snap outward to whole eighths of `(width_px, height_px)`.
///
/// Returns `None` when the transformed rect does not intersect the visible viewport.
pub(super) fn snap_dirty_rect_to_eighths_px(rect_pt: RectPt, view_affine: [f64; 6], width_px: u32, height_px: u32) -> Option<[u32; 4]> {
    if width_px == 0
        || height_px == 0
        || !rect_pt.x.is_finite()
        || !rect_pt.y.is_finite()
        || !rect_pt.width.is_finite()
        || !rect_pt.height.is_finite()
        || view_affine.iter().any(|c| !c.is_finite())
    {
        return None;
    }
    let [a, b, c, d, tx, ty] = view_affine;
    let x0_pt = rect_pt.x;
    let y0_pt = rect_pt.y;
    let x1_pt = rect_pt.right();
    let y1_pt = rect_pt.bottom();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (px, py) in [(x0_pt, y0_pt), (x1_pt, y0_pt), (x1_pt, y1_pt), (x0_pt, y1_pt)] {
        let vx = a * px + c * py + tx;
        let vy = b * px + d * py + ty;
        if !vx.is_finite() || !vy.is_finite() {
            return Some([0, 0, width_px, height_px]);
        }
        min_x = min_x.min(vx);
        min_y = min_y.min(vy);
        max_x = max_x.max(vx);
        max_y = max_y.max(vy);
    }
    let w_f = f64::from(width_px);
    let h_f = f64::from(height_px);
    let cl_min_x = (min_x - PARTIAL_PATCH_AA_PAD_PX).max(0.0).min(w_f);
    let cl_min_y = (min_y - PARTIAL_PATCH_AA_PAD_PX).max(0.0).min(h_f);
    let cl_max_x = (max_x + PARTIAL_PATCH_AA_PAD_PX).max(0.0).min(w_f);
    let cl_max_y = (max_y + PARTIAL_PATCH_AA_PAD_PX).max(0.0).min(h_f);
    if cl_max_x <= cl_min_x || cl_max_y <= cl_min_y {
        return None;
    }

    let step_x = (width_px / 8).max(1);
    let step_y = (height_px / 8).max(1);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let raw_x0 = cl_min_x.floor() as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let raw_y0 = cl_min_y.floor() as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let raw_x1 = cl_max_x.ceil() as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let raw_y1 = cl_max_y.ceil() as u32;

    let x0 = (raw_x0 / step_x).saturating_mul(step_x).min(width_px);
    let y0 = (raw_y0 / step_y).saturating_mul(step_y).min(height_px);
    let x1 = raw_x1.div_ceil(step_x).saturating_mul(step_x).min(width_px);
    let y1 = raw_y1.div_ceil(step_y).saturating_mul(step_y).min(height_px);
    if x1 <= x0 || y1 <= y0 { None } else { Some([x0, y0, x1, y1]) }
}

/// True when `rect_px` is non-empty and covers at most 50% of the `(width_px x height_px)` viewport.
#[must_use]
pub(super) fn dirty_rect_fits_partial_budget(rect_px: [u32; 4], width_px: u32, height_px: u32) -> bool {
    let [x0, y0, x1, y1] = rect_px;
    let pw = x1.saturating_sub(x0);
    let ph = y1.saturating_sub(y0);
    if pw == 0 || ph == 0 || width_px == 0 || height_px == 0 {
        return false;
    }
    let dirty_area = u64::from(pw).saturating_mul(u64::from(ph));
    let total_area = u64::from(width_px).saturating_mul(u64::from(height_px));
    dirty_area.saturating_mul(2) <= total_area
}

/// Rasterize only sub-rectangle `rect_px = [x0, y0, x1, y1]` of `scene` into an `egui::ColorImage`
/// suitable for `TextureHandle::set_partial([x0, y0], ...)`.
pub(super) fn render_partial_patch_image(
    scene: &ChartScene,
    rect_px: [u32; 4],
    view_affine: [f64; 6],
    filter: CanvasPreviewFilter,
) -> Option<egui::ColorImage> {
    let [x0, y0, x1, y1] = rect_px;
    let pw = x1.saturating_sub(x0);
    let ph = y1.saturating_sub(y0);
    if pw == 0 || ph == 0 {
        return None;
    }
    let patch_affine =
        [view_affine[0], view_affine[1], view_affine[2], view_affine[3], view_affine[4] - f64::from(x0), view_affine[5] - f64::from(y0)];
    render_viewport_words(scene, pw, ph, patch_affine, filter).ok().map(raster_words_to_color_image)
}

/// Attempt to patch the existing canvas texture in-place via `TextureHandle::set_partial` when
/// only `mutation_seq` changed and the dirty region fits within 50% of the viewport and the 8 ms
/// UI-thread budget. Returns `true` when the frame was fully handled and painted.
pub(super) fn try_apply_dirty_rect_patch(
    ui: &egui::Ui,
    app: &UiApp,
    spec: &CompositeSceneSpec<'_>,
    geom: &ViewportGeometry,
    req_key: &RasterRequestKey,
    state: &mut CanvasViewEguiState,
) -> bool {
    let Some(tex_id) = state.slot.cached_texture else {
        return false;
    };
    if state.slot.last_raster_failed
        || state.slot.last_sheet_id.as_ref() != Some(spec.sheet_id)
        || state.slot.last_width_px != geom.width_px
        || state.slot.last_height_px != geom.height_px
        || state.slot.last_dpi != geom.dpi
        || state.slot.last_filter_slug != req_key.filter_slug
        || state.slot.last_view_affine_bits != req_key.view_affine_bits
        || state.slot.last_mutation_seq == req_key.mutation_seq
    {
        return false;
    }
    if state.synchronous_raster && (state.defer_synchronous_raster || ui.ctx().will_discard()) {
        return false;
    }

    let ctx = ui.ctx();
    let slot_id = committed_scene_slot_id(spec.slot_tag);
    let Some(committed) = ctx.data(|d| d.get_temp::<CommittedCanvasScene>(slot_id)) else {
        return false;
    };
    if committed.sheet_id != *spec.sheet_id || committed.mutation_seq != state.slot.last_mutation_seq {
        return false;
    }

    let tex_slot_id = canvas_texture_slot_id(spec.slot_tag);
    let Some(mut handle) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(tex_slot_id)) else {
        return false;
    };
    if handle.id() != tex_id || handle.resolution() != [geom.width_px as usize, geom.height_px as usize] {
        return false;
    }

    let dirty_px = match scene_dirty_bounds_pt(&committed.scene, spec.scene) {
        DirtySceneRect::None => None,
        DirtySceneRect::Full => return false,
        DirtySceneRect::Partial(rect_pt) => match snap_dirty_rect_to_eighths_px(rect_pt, geom.view_affine, geom.width_px, geom.height_px) {
            Some(px) => {
                if !dirty_rect_fits_partial_budget(px, geom.width_px, geom.height_px) {
                    return false;
                }
                Some(px)
            }
            None => None,
        },
    };

    let mut measured_rate: Option<f64> = committed.last_patch_ms_per_mpx;
    if let Some(rect_px) = dirty_px {
        if !state.synchronous_raster && spec.scene.primitives.len() > MAX_SYNC_PARTIAL_PRIMITIVES {
            return false;
        }
        let dirty_area = u64::from(rect_px[2].saturating_sub(rect_px[0])).saturating_mul(u64::from(rect_px[3].saturating_sub(rect_px[1])));
        let total_area = u64::from(geom.width_px).saturating_mul(u64::from(geom.height_px)).max(1);
        #[allow(clippy::cast_precision_loss)]
        let dirty_mpx = (dirty_area as f64) / 1_000_000.0;
        if !state.synchronous_raster {
            if let Some(ms_per_mpx) = committed.last_patch_ms_per_mpx
                && ms_per_mpx * dirty_mpx > PARTIAL_PATCH_BUDGET_MS
            {
                return false;
            }
            #[allow(clippy::cast_precision_loss)]
            let area_frac = (dirty_area as f64) / (total_area as f64);
            if let Some(full_ms) = committed.full_render_ms
                && full_ms > 0.0
                && full_ms * area_frac > PARTIAL_PATCH_BUDGET_MS
            {
                return false;
            }
        }

        let started = std::time::Instant::now();
        let Some(patch_img) = render_partial_patch_image(spec.scene, rect_px, geom.view_affine, app.preview_filter) else {
            return false;
        };
        let elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0;
        if dirty_mpx > 1e-6 && elapsed_ms.is_finite() {
            measured_rate = Some(elapsed_ms / dirty_mpx);
        }
        handle.set_partial([rect_px[0] as usize, rect_px[1] as usize], patch_img, egui::TextureOptions::LINEAR);
        crate::egui_shell::insert_temp_gc(ctx, tex_slot_id, handle);
    }

    state.slot.rendering_in_flight = false;
    drag_preview::retire_drag_preview_if_superseded(ctx, req_key.mutation_seq, state);
    state.slot.last_mutation_seq = req_key.mutation_seq;
    crate::egui_shell::insert_temp_gc(
        ctx,
        slot_id,
        CommittedCanvasScene {
            sheet_id: spec.sheet_id.clone(),
            mutation_seq: req_key.mutation_seq,
            scene: Arc::clone(spec.scene),
            full_render_ms: committed.full_render_ms,
            last_patch_ms_per_mpx: measured_rate,
        },
    );
    spec.painter.image(tex_id, geom.visible_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    true
}
