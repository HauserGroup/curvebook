//! Live move-drag preview for graph annotations.
//!
//! Annotation pixels live in the rasterized figure, which only re-renders after a drag commits
//! (and on heavy figures only once the background worker finishes). Without this preview the
//! selection outline followed the pointer while the text box contents stayed behind until
//! release. While a move gesture is active, the figure is split once into a base layer (everything
//! except the dragged annotation) and an overlay layer (the annotation alone, transparent
//! elsewhere). Each layer is rasterized once per gesture and viewport, so each frame of the drag
//! only translates the overlay texture. After release the preview stays on screen until the
//! committed figure's raster replaces it, so the annotation never jumps back to its old place.

use std::sync::Arc;

use curvebook_chart::ChartScene;
use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;
use curvebook_render::{RasterImage, render_scene_viewport};
use egui::layers::ShapeIdx;
use egui::{Color32, Pos2, Rect, vec2};

use super::{
    AsyncRasterPoll, AsyncRasterWorkerHandle, CompositeSceneSpec, RasterRequestKey, SubmitJobSpec, ViewportGeometry, canvas_texture_slot_id,
    is_light_scene, quantize_view_affine_bits, raster_to_color_image, reproject_frame_rect, upload_canvas_texture,
};
use crate::UiApp;
use crate::egui_shell::canvas_view::{CanvasViewEguiState, ImageGestureKind};

/// Frames a released preview waits for its move to commit before it gives up and is dropped.
const RELEASE_GRACE_FRAMES: u64 = 2;

/// Active or just-released move-drag preview of one graph annotation.
#[derive(Debug, Clone, PartialEq)]
pub struct AnnotationDragPreview {
    sheet_id: SheetId,
    slot_tag: String,
    /// Document revision the two layer scenes were split from.
    mutation_seq: u64,
    annotation_index: usize,
    base_scene: Arc<ChartScene>,
    overlay_scene: Arc<ChartScene>,
    base: Option<PreviewLayer>,
    overlay: Option<PreviewLayer>,
    /// Document-space translation of the dragged annotation from its committed position.
    offset_pt: [f64; 2],
    /// `cumulative_frame_nr` of the first frame painted after the gesture ended.
    released_frame: Option<u64>,
    /// Overlay image added this pass, repositioned by [`paint_pending_drag_overlay`] once the
    /// gesture has consumed this frame's pointer motion.
    pending_overlay: Option<PendingOverlay>,
}

#[derive(Debug, Clone, PartialEq)]
struct PreviewLayer {
    key: RasterRequestKey,
    /// `None` when rasterization failed (kept so a failure is not retried every frame).
    tex: Option<egui::TextureId>,
    doc_rect: [f64; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct PendingOverlay {
    shape: ShapeIdx,
    tex: egui::TextureId,
    rect: Rect,
    clip: Rect,
    px_per_pt: [f32; 2],
}

/// How the canvas compositor should treat the annotation drag preview this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DragPreviewMode {
    /// No preview: composite the figure raster as usual.
    Inactive,
    /// A move is in progress (or just released and not yet committed): paint the preview layers.
    Dragging,
    /// The move committed: render the new figure, painting the preview until its raster lands.
    AwaitingCommit,
}

const FULL_UV: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 1.0, y: 1.0 } };

fn base_tag(slot_tag: &str) -> String {
    format!("{slot_tag}.drag_base")
}

fn overlay_tag(slot_tag: &str) -> String {
    format!("{slot_tag}.drag_overlay")
}

/// Document-space translation and target index of the active graph-annotation move on `sheet_id`.
fn active_move_offset(state: &CanvasViewEguiState, sheet_id: &SheetId) -> Option<(usize, [f64; 2])> {
    let g = state.image_gesture.as_ref()?;
    if g.is_layout || &g.sheet_id != sheet_id || g.kind != ImageGestureKind::Move {
        return None;
    }
    let offset = match (g.initial_line_pts, g.current_line_pts) {
        (Some([init, _]), Some([cur, _])) => [cur.0 - init.0, cur.1 - init.1],
        _ => [g.current_bounds_pt.x - g.initial_bounds_pt.x, g.current_bounds_pt.y - g.initial_bounds_pt.y],
    };
    offset.iter().all(|v| v.is_finite()).then_some((g.target_index, offset))
}

/// Split `scene` into `(base, overlay)`: the figure without annotation `annotation_index`, and that
/// annotation's primitives alone on a transparent page. `None` when the annotation emitted no
/// primitives or its span is ambiguous or out of range.
pub(super) fn split_annotation_layers(scene: &ChartScene, annotation_index: usize) -> Option<(ChartScene, ChartScene)> {
    let mut spans = scene.annotation_spans.iter().filter(|s| s.annotation_index == annotation_index);
    let range = spans.next()?.primitives.clone();
    if spans.next().is_some() || range.is_empty() {
        return None;
    }
    let moved = scene.primitives.get(range.clone())?;
    let before = scene.primitives.get(..range.start)?;
    let after = scene.primitives.get(range.end..)?;

    let mut overlay = ChartScene::new(scene.sheet_id.clone(), scene.title.clone(), scene.width_pt, scene.height_pt, None);
    overlay.plot_rect_pt = scene.plot_rect_pt;
    overlay.primitives = moved.to_vec();

    // `ChartScene::new(.., None)` pushes no background rect; `before` already starts with the
    // source scene's own background primitive, so restoring `background` keeps fills identical.
    let mut base = ChartScene::new(scene.sheet_id.clone(), scene.title.clone(), scene.width_pt, scene.height_pt, None);
    base.background = scene.background;
    base.plot_rect_pt = scene.plot_rect_pt;
    base.primitives = before.iter().chain(after).cloned().collect();
    Some((base, overlay))
}

fn keep_drag_preview_texture_alive(ctx: &egui::Context, slot_tag: &str) {
    let tid = canvas_texture_slot_id(slot_tag);
    crate::egui_shell::keep_alive_in_ctx(ctx, tid, move |c| {
        c.data_mut(|d| {
            d.remove::<egui::TextureHandle>(tid);
        });
    });
}

/// Drop the preview and free its layer textures.
pub(super) fn clear_drag_preview(ctx: &egui::Context, state: &mut CanvasViewEguiState) {
    if let Some(preview) = state.annotation_drag_preview.take() {
        ctx.data_mut(|d| {
            d.remove::<egui::TextureHandle>(canvas_texture_slot_id(&base_tag(&preview.slot_tag)));
            d.remove::<egui::TextureHandle>(canvas_texture_slot_id(&overlay_tag(&preview.slot_tag)));
        });
    }
}

/// Start, update, or retire the drag preview for `spec.sheet_id` before compositing this frame.
pub(super) fn update_drag_preview(
    ctx: &egui::Context,
    app_seq: u64,
    spec: &CompositeSceneSpec<'_>,
    state: &mut CanvasViewEguiState,
) -> DragPreviewMode {
    if let Some((annotation_index, offset_pt)) = active_move_offset(state, spec.sheet_id) {
        let reusable = state.annotation_drag_preview.as_ref().is_some_and(|p| {
            p.sheet_id == *spec.sheet_id && p.slot_tag == spec.slot_tag && p.mutation_seq == app_seq && p.annotation_index == annotation_index
        });
        if !reusable {
            clear_drag_preview(ctx, state);
            let Some((base, overlay)) = split_annotation_layers(spec.scene, annotation_index) else {
                return DragPreviewMode::Inactive;
            };
            state.annotation_drag_preview = Some(AnnotationDragPreview {
                sheet_id: spec.sheet_id.clone(),
                slot_tag: spec.slot_tag.to_owned(),
                mutation_seq: app_seq,
                annotation_index,
                base_scene: Arc::new(base),
                overlay_scene: Arc::new(overlay),
                base: None,
                overlay: None,
                offset_pt,
                released_frame: None,
                pending_overlay: None,
            });
        }
        if let Some(preview) = state.annotation_drag_preview.as_mut() {
            preview.offset_pt = offset_pt;
            preview.released_frame = None;
        }
        return DragPreviewMode::Dragging;
    }

    let frame = ctx.cumulative_frame_nr();
    let Some(preview) = state.annotation_drag_preview.as_mut() else {
        return DragPreviewMode::Inactive;
    };
    if preview.sheet_id != *spec.sheet_id || preview.slot_tag != spec.slot_tag || preview.offset_pt == [0.0, 0.0] {
        clear_drag_preview(ctx, state);
        return DragPreviewMode::Inactive;
    }
    if preview.mutation_seq != app_seq {
        return DragPreviewMode::AwaitingCommit;
    }
    // Released but the move has not committed yet (intents settle after the frame): hold the
    // preview briefly, then give up so a rejected or no-op move snaps back.
    let released = *preview.released_frame.get_or_insert(frame);
    if frame.saturating_sub(released) < RELEASE_GRACE_FRAMES {
        ctx.request_repaint();
        return DragPreviewMode::Dragging;
    }
    clear_drag_preview(ctx, state);
    DragPreviewMode::Inactive
}

/// Retire an awaiting-commit preview once the figure raster for revision `rendered_seq` is shown.
pub(super) fn retire_drag_preview_if_superseded(ctx: &egui::Context, rendered_seq: u64, state: &mut CanvasViewEguiState) {
    if state.annotation_drag_preview.as_ref().is_some_and(|p| p.mutation_seq != rendered_seq) {
        clear_drag_preview(ctx, state);
    }
}

/// Straight-alpha raster to `egui` image (`curvebook_render` returns unpremultiplied RGBA8).
fn straight_alpha_color_image(raster: &RasterImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([raster.width_px as usize, raster.height_px as usize], &raster.rgba)
}

/// Maximum pixel side for the pan-independent dragged-annotation overlay texture.
const MAX_OVERLAY_SIDE_PX: f64 = 2048.0;

/// Compute document-space bounds `[x0, y0, x1, y1]` covering the full page `[0, w] x [0, h]`,
/// independent of the current scrolled viewport so dragging a partially offscreen annotation or
/// edge-scrolling mid-drag never truncates or blanks the overlay.
pub(super) fn compute_overlay_doc_bounds(scene: &ChartScene) -> [f64; 4] {
    [0.0, 0.0, scene.width_pt.max(1.0), scene.height_pt.max(1.0)]
}

/// Compute pan-independent `(width_px, height_px, view_affine, doc_rect)` for the overlay layer
/// using the current physical pixel scale `(geom.view_affine[0], geom.view_affine[3])`.
pub(in crate::egui_shell::canvas_view) fn compute_overlay_render_geometry(scene: &ChartScene, scale_xy: [f64; 2]) -> (u32, u32, [f64; 6], [f64; 4]) {
    let doc_rect = compute_overlay_doc_bounds(scene);
    let doc_w = (doc_rect[2] - doc_rect[0]).max(1.0);
    let doc_h = (doc_rect[3] - doc_rect[1]).max(1.0);
    let sx = if scale_xy[0].is_finite() && scale_xy[0] > 0.0 { scale_xy[0] } else { 1.0 };
    let sy = if scale_xy[1].is_finite() && scale_xy[1] > 0.0 { scale_xy[1] } else { 1.0 };
    let raw_w = (doc_w * sx).max(16.0);
    let raw_h = (doc_h * sy).max(16.0);
    let downscale = (MAX_OVERLAY_SIDE_PX / raw_w.max(raw_h)).min(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let w_px = (raw_w * downscale).round().clamp_or_lo(16.0, MAX_OVERLAY_SIDE_PX) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let h_px = (raw_h * downscale).round().clamp_or_lo(16.0, MAX_OVERLAY_SIDE_PX) as u32;
    let ov_sx = f64::from(w_px) / doc_w;
    let ov_sy = f64::from(h_px) / doc_h;
    let ov_affine = [ov_sx, 0.0, 0.0, ov_sy, -doc_rect[0] * ov_sx, -doc_rect[1] * ov_sy];
    (w_px, h_px, ov_affine, doc_rect)
}

/// Paint the preview's base layer and the dragged annotation for this frame.
///
/// Returns `false` when nothing could be painted yet (so the caller falls back to its usual path).
pub(super) fn paint_drag_preview(
    ui: &egui::Ui,
    app: &UiApp,
    spec: &CompositeSceneSpec<'_>,
    geom: &ViewportGeometry,
    req_key: &RasterRequestKey,
    state: &mut CanvasViewEguiState,
) -> bool {
    let Some(mut preview) = state.annotation_drag_preview.take() else {
        return false;
    };
    let ctx = ui.ctx();
    let mut layer_key = req_key.clone();
    layer_key.mutation_seq = preview.mutation_seq;

    // The overlay holds only the dragged annotation, rasterized in pan-independent annotation bounds
    // so dragging a partially offscreen item or edge-scrolling mid-drag never truncates or blanks it.
    let (ov_w_px, ov_h_px, ov_affine, ov_doc_rect) =
        compute_overlay_render_geometry(&preview.overlay_scene, [geom.view_affine[0], geom.view_affine[3]]);
    let mut overlay_key = layer_key.clone();
    overlay_key.width_px = ov_w_px;
    overlay_key.height_px = ov_h_px;
    overlay_key.view_affine_bits = quantize_view_affine_bits(ov_affine);
    if preview.overlay.as_ref().is_none_or(|l| l.key != overlay_key) {
        let rendered = render_scene_viewport(&preview.overlay_scene, ov_w_px, ov_h_px, ov_affine, app.preview_filter).ok();
        let tex = rendered.map(|r| {
            let tag = overlay_tag(&preview.slot_tag);
            keep_drag_preview_texture_alive(ctx, &tag);
            upload_canvas_texture(ctx, &tag, straight_alpha_color_image(&r))
        });
        preview.overlay = Some(PreviewLayer { key: overlay_key, tex, doc_rect: ov_doc_rect });
    } else if preview.overlay.as_ref().is_some_and(|l| l.tex.is_some()) {
        keep_drag_preview_texture_alive(ctx, &overlay_tag(&preview.slot_tag));
    }

    if preview.base.as_ref().is_none_or(|l| l.key != layer_key) {
        let rendered: Option<Option<egui::ColorImage>> =
            if state.synchronous_raster || is_light_scene(&preview.base_scene, geom.width_px, geom.height_px) {
                Some(
                    render_scene_viewport(&preview.base_scene, geom.width_px, geom.height_px, geom.view_affine, app.preview_filter)
                        .ok()
                        .map(|r| raster_to_color_image(&preview.base_scene, &r)),
                )
            } else {
                match AsyncRasterWorkerHandle::get_or_spawn(ctx).map(|worker| {
                    worker.poll_or_submit(SubmitJobSpec {
                        slot_key: (base_tag(&preview.slot_tag), preview.sheet_id.clone()),
                        req_key: layer_key.clone(),
                        scene: &preview.base_scene,
                        filter: app.preview_filter,
                        view_affine: Some(geom.view_affine),
                        may_copy: false,
                        ctx_wake: ctx,
                    })
                }) {
                    Some(AsyncRasterPoll::Ready(img)) => Some(img),
                    Some(AsyncRasterPoll::InFlight) => None,
                    Some(AsyncRasterPoll::Unavailable) | None => Some(
                        render_scene_viewport(&preview.base_scene, geom.width_px, geom.height_px, geom.view_affine, app.preview_filter)
                            .ok()
                            .map(|r| raster_to_color_image(&preview.base_scene, &r)),
                    ),
                }
            };
        if let Some(img) = rendered {
            let tex = img.map(|c| {
                let tag = base_tag(&preview.slot_tag);
                keep_drag_preview_texture_alive(ctx, &tag);
                upload_canvas_texture(ctx, &tag, c)
            });
            preview.base = Some(PreviewLayer { key: layer_key.clone(), tex, doc_rect: geom.doc_rect });
        }
    } else if preview.base.as_ref().is_some_and(|l| l.tex.is_some()) {
        keep_drag_preview_texture_alive(ctx, &base_tag(&preview.slot_tag));
    }

    let (w_pt, h_pt) = (spec.scene.width_pt, spec.scene.height_pt);
    let reproject = |doc_rect: [f64; 4]| reproject_frame_rect(doc_rect, spec.paper_rect, w_pt, h_pt).unwrap_or(spec.paper_rect);

    // Base: the figure without the annotation. Until a (possibly stale) base exists, fall back to
    // the full figure so the canvas never flashes blank; the old annotation shows only briefly.
    let base_paint = preview.base.as_ref().and_then(|l| l.tex.map(|t| (t, l.doc_rect))).or_else(|| {
        state.slot.cached_texture.filter(|_| state.slot.last_sheet_id.as_ref() == Some(spec.sheet_id)).zip(state.slot.last_rendered_doc_rect)
    });
    let Some((base_tex, base_doc_rect)) = base_paint else {
        state.annotation_drag_preview = Some(preview);
        return false;
    };
    spec.painter.image(base_tex, reproject(base_doc_rect), FULL_UV, Color32::WHITE); // design-token-exempt: untinted canvas texture blit

    preview.pending_overlay = None;
    if let Some((tex, doc_rect)) = preview.overlay.as_ref().and_then(|l| l.tex.map(|t| (t, l.doc_rect))) {
        let px_per_pt = [spec.paper_rect.width() / (w_pt.max(1.0) as f32), spec.paper_rect.height() / (h_pt.max(1.0) as f32)];
        let rect = reproject(doc_rect);
        let clip = spec.painter.clip_rect();
        let shape = spec.painter.with_clip_rect(clip).add(overlay_shape(ctx, tex, rect, px_per_pt, preview.offset_pt));
        preview.pending_overlay = Some(PendingOverlay { shape, tex, rect, clip, px_per_pt });
    }
    state.annotation_drag_preview = Some(preview);
    true
}

fn overlay_shape(ctx: &egui::Context, tex: egui::TextureId, rect: Rect, px_per_pt: [f32; 2], offset_pt: [f64; 2]) -> egui::Shape {
    // Snap the translation to whole physical pixels so dragged text stays crisp.
    let ppp = ctx.pixels_per_point().max(0.25);
    #[allow(clippy::cast_possible_truncation)]
    let delta = vec2(((offset_pt[0] as f32) * px_per_pt[0] * ppp).round() / ppp, ((offset_pt[1] as f32) * px_per_pt[1] * ppp).round() / ppp);
    egui::Shape::image(tex, rect.translate(delta), FULL_UV, Color32::WHITE) // design-token-exempt: untinted canvas texture blit
}

/// Move this pass's overlay image to the gesture's latest offset.
///
/// The figure composites before the canvas overlays process pointer motion, so the overlay added
/// in [`paint_drag_preview`] uses the previous frame's offset. Calling this after the overlays
/// keeps the annotation exactly under its selection outline instead of one frame behind it.
pub(in crate::egui_shell::canvas_view) fn paint_pending_drag_overlay(painter: &egui::Painter, state: &mut CanvasViewEguiState) {
    let latest = state
        .annotation_drag_preview
        .as_ref()
        .and_then(|p| active_move_offset(state, &p.sheet_id).filter(|(idx, _)| *idx == p.annotation_index).map(|(_, offset)| offset));
    let Some(preview) = state.annotation_drag_preview.as_mut() else {
        return;
    };
    if let Some(offset) = latest {
        preview.offset_pt = offset;
    }
    let Some(pending) = preview.pending_overlay.take() else {
        return;
    };
    painter
        .with_clip_rect(pending.clip)
        .set(pending.shape, overlay_shape(painter.ctx(), pending.tex, pending.rect, pending.px_per_pt, preview.offset_pt));
}
