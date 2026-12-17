//! Portfolio Gallery thumbnail LRU cache and capped vector preview fallback (`R10.35`, `CB-1202`, `CB-1203`, `CB-1207`).

use curvebook_chart::{ChartScene, PathCmd, PointPt, ScenePrimitive};
use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_render::{RenderTargetSpec, apply_canvas_preview_filter, render_scene};
use egui::{CornerRadius, Id, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};

use crate::UiApp;
use crate::egui_shell::{Tokens, rgba8_to_color32};

use super::{
    AsyncRasterPoll, AsyncRasterWorkerHandle, CompiledSceneLruCache, RasterRequestKey, SYNC_FAST_PATH_MAX_PRIMITIVES, SubmitJobSpec,
    compiled_scene_lru_id, raster_to_color_image, resolve_cached_scene, resolve_sheet_content_rev,
};

const MAX_GALLERY_THUMB_CACHE: usize = 48;

pub(super) fn gallery_thumb_lru_id() -> Id {
    Id::unique("egui_shell.gallery_thumb_lru")
}

#[derive(Clone)]
struct GalleryThumbSlotMeta {
    content_rev: u64,
    width_px: u32,
    height_px: u32,
    filter_slug: String,
    tex_id: egui::TextureId,
    has_warnings: bool,
    scene_size_pt: (f64, f64),
    failed: bool,
}

#[derive(Clone, Default)]
pub(super) struct GalleryThumbLruCache {
    entries: Vec<(SheetId, GalleryThumbSlotMeta, Option<egui::TextureHandle>)>,
}

impl GalleryThumbLruCache {
    pub(super) fn retain_live(&mut self, live: impl Fn(&SheetId) -> bool) {
        self.entries.retain(|(sid, _, _)| live(sid));
    }
    fn get_and_touch_for_bounds(
        &mut self,
        sheet_id: &SheetId,
        content_rev: u64,
        bounds: Rect,
        ppp: f32,
        filter_slug: &str,
    ) -> Option<GalleryThumbSlotMeta> {
        let pos = self.entries.iter().position(|(sid, _, _)| sid == sheet_id)?;
        let meta = &self.entries[pos].1;
        if meta.content_rev != content_rev || meta.filter_slug != filter_slug {
            return None;
        }
        let paper_rect = fit_scene_into_thumb_rect(bounds, meta.scene_size_pt.0, meta.scene_size_pt.1);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let width_px = (paper_rect.width() * ppp).round().clamp_or_lo(96.0, 520.0) as u32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let height_px = (paper_rect.height() * ppp).round().clamp_or_lo(64.0, 360.0) as u32;
        if meta.width_px != width_px || meta.height_px != height_px {
            return None;
        }
        let item = self.entries.remove(pos);
        let out = item.1.clone();
        self.entries.push(item);
        Some(out)
    }

    fn get_stale_texture(&self, sheet_id: &SheetId) -> Option<egui::TextureId> {
        self.entries.iter().find(|(sid, meta, handle)| sid == sheet_id && !meta.failed && handle.is_some()).map(|(_, meta, _)| meta.tex_id)
    }

    fn take_existing_handle(&mut self, sheet_id: &SheetId) -> Option<egui::TextureHandle> {
        self.entries.iter().position(|(sid, _, _)| sid == sheet_id).and_then(|pos| self.entries.remove(pos).2)
    }

    fn insert_handle(&mut self, sheet_id: SheetId, meta: GalleryThumbSlotMeta, tex: egui::TextureHandle) {
        if let Some(pos) = self.entries.iter().position(|(sid, _, _)| sid == &sheet_id) {
            self.entries.remove(pos);
        }
        self.entries.push((sheet_id, meta, Some(tex)));
        while self.entries.len() > MAX_GALLERY_THUMB_CACHE {
            self.entries.remove(0);
        }
    }

    fn mark_failed(&mut self, req_key: &RasterRequestKey, has_warnings: bool, scene_size_pt: (f64, f64)) {
        let sheet_id = &req_key.sheet_id;
        let existing = self.entries.iter().position(|(sid, _, _)| sid == sheet_id).map(|pos| self.entries.remove(pos));
        let (prev_tex_id, prev_handle) = existing.map_or((egui::TextureId::default(), None), |(_, m, h)| (m.tex_id, h));
        let meta = GalleryThumbSlotMeta {
            content_rev: req_key.mutation_seq,
            width_px: req_key.width_px,
            height_px: req_key.height_px,
            filter_slug: req_key.filter_slug.clone(),
            tex_id: prev_tex_id,
            has_warnings,
            scene_size_pt,
            failed: true,
        };
        self.entries.push((sheet_id.clone(), meta, prev_handle));
        while self.entries.len() > MAX_GALLERY_THUMB_CACHE {
            self.entries.remove(0);
        }
    }
}

fn upload_gallery_thumb_lru(
    ctx: &egui::Context,
    cache_id: Id,
    req_key: &RasterRequestKey,
    color_img: egui::ColorImage,
    has_warnings: bool,
    scene_size_pt: (f64, f64),
) -> egui::TextureId {
    let sheet_id = &req_key.sheet_id;
    let existing = ctx.data_mut(|d| d.get_temp_mut_or_default::<GalleryThumbLruCache>(cache_id).take_existing_handle(sheet_id));
    let tex = match existing {
        Some(mut handle) => {
            handle.set(color_img, egui::TextureOptions::LINEAR);
            handle
        }
        None => ctx.load_texture(format!("canvas_scene_gallery_thumb_{}", sheet_id.as_str()), color_img, egui::TextureOptions::LINEAR),
    };
    let tex_id = tex.id();
    let meta = GalleryThumbSlotMeta {
        content_rev: req_key.mutation_seq,
        width_px: req_key.width_px,
        height_px: req_key.height_px,
        filter_slug: req_key.filter_slug.clone(),
        tex_id,
        has_warnings,
        scene_size_pt,
        failed: false,
    };
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<GalleryThumbLruCache>(cache_id).insert_handle(sheet_id.clone(), meta, tex);
        // Once the gallery thumbnail texture is uploaded, release any gallery-only full scene (`CB-1207`).
        d.get_temp_mut_or_default::<CompiledSceneLruCache>(compiled_scene_lru_id()).evict_gallery_only(sheet_id);
    });
    tex_id
}

fn fit_scene_into_thumb_rect(bounds: Rect, scene_w: f64, scene_h: f64) -> Rect {
    let w = (scene_w.max(1.0)) as f32;
    let h = (scene_h.max(1.0)) as f32;
    let scale = (bounds.width() / w).min(bounds.height() / h).max(0.01);
    let fit_w = (w * scale).min(bounds.width()).max(4.0);
    let fit_h = (h * scale).min(bounds.height()).max(4.0);
    Rect::from_center_size(bounds.center(), vec2(fit_w, fit_h))
}

/// Render a live cached raster thumbnail for a `GraphSheet` or `LayoutSheet` card inside Portfolio
/// Gallery, reusing the previous texture on mutation while `cb-canvas-raster` completes and
/// falling back to a capped vector preview on Frame 1 (`R10.35`, `CB-1202`, `CB-1203`, `CB-1207`).
/// Returns `true` when the compiled `ChartScene` emits rendering warnings.
pub(in crate::egui_shell) fn render_gallery_scene_thumbnail(
    ui: &egui::Ui,
    app: &UiApp,
    sheet_id: &SheetId,
    rect: Rect,
    tokens: &Tokens,
    synchronous_raster: bool,
) -> bool {
    let ppp = ui.ctx().pixels_per_point().max(1.0);
    let content_rev = resolve_sheet_content_rev(ui.ctx(), app, sheet_id);
    let filter_slug = app.preview_filter.as_str().to_owned();
    let gallery_cache_id = gallery_thumb_lru_id();

    // Fast path: if the gallery texture is already valid for `content_rev`, paint it directly
    // without compiling or pinning a full `ChartScene` (`CB-1202`, `CB-1207`).
    let cached_hit = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<GalleryThumbLruCache>(gallery_cache_id).get_and_touch_for_bounds(sheet_id, content_rev, rect, ppp, &filter_slug)
    });
    if let Some(ref entry) = cached_hit
        && !entry.failed
    {
        let paper_rect = fit_scene_into_thumb_rect(rect, entry.scene_size_pt.0, entry.scene_size_pt.1);
        let painter = ui.painter_at(paper_rect);
        painter.rect_filled(paper_rect, CornerRadius::same(2), tokens.paper_white);
        painter.image(entry.tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
        painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        return entry.has_warnings;
    }

    let Some(scene) = resolve_cached_scene(ui.ctx(), app, sheet_id, "gallery_thumb") else {
        return false;
    };
    let has_warnings = !scene.warnings.is_empty();
    let scene_size_pt = (scene.width_pt, scene.height_pt);
    let paper_rect = fit_scene_into_thumb_rect(rect, scene.width_pt, scene.height_pt);
    let painter = ui.painter_at(paper_rect);
    painter.rect_filled(paper_rect, CornerRadius::same(2), tokens.paper_white);

    if let Some(ref entry) = cached_hit
        && entry.failed
    {
        paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
        painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        return has_warnings;
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let width_px = (paper_rect.width() * ppp).round().clamp_or_lo(96.0, 520.0) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let height_px = (paper_rect.height() * ppp).round().clamp_or_lo(64.0, 360.0) as u32;
    let dpi = 96u16;

    let req_key = RasterRequestKey {
        sheet_id: sheet_id.clone(),
        mutation_seq: content_rev,
        width_px,
        height_px,
        dpi,
        filter_slug: filter_slug.clone(),
        view_affine_bits: [0; 6],
    };
    let worker = (!synchronous_raster).then(|| AsyncRasterWorkerHandle::get_or_spawn(ui.ctx())).flatten();
    if synchronous_raster || worker.is_none() {
        let mut rendered = render_scene(&scene, RenderTargetSpec { width_px, height_px, dpi }).ok();
        if let Some(ref mut img) = rendered
            && app.preview_filter != CanvasPreviewFilter::Normal
        {
            apply_canvas_preview_filter(img, app.preview_filter);
        }
        if let Some(raster) = rendered {
            let color_img = raster_to_color_image(&scene, &raster);
            let tex_id = upload_gallery_thumb_lru(ui.ctx(), gallery_cache_id, &req_key, color_img, has_warnings, scene_size_pt);
            painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
        } else {
            ui.ctx().data_mut(|d| {
                d.get_temp_mut_or_default::<GalleryThumbLruCache>(gallery_cache_id).mark_failed(&req_key, has_warnings, scene_size_pt);
            });
            paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
        }
        painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        return has_warnings;
    }

    if let Some(worker) = worker {
        let slot_key = (String::from("gallery_thumb"), sheet_id.clone());
        let submit_spec = SubmitJobSpec {
            slot_key,
            req_key: req_key.clone(),
            scene: &scene,
            filter: app.preview_filter,
            view_affine: None,
            may_copy: false,
            ctx_wake: ui.ctx(),
        };
        match worker.poll_or_submit(submit_spec) {
            AsyncRasterPoll::Ready(maybe_img) => {
                if let Some(color_img) = maybe_img {
                    let tex_id = upload_gallery_thumb_lru(ui.ctx(), gallery_cache_id, &req_key, color_img, has_warnings, scene_size_pt);
                    painter.image(tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
                } else {
                    ui.ctx().data_mut(|d| {
                        d.get_temp_mut_or_default::<GalleryThumbLruCache>(gallery_cache_id).mark_failed(&req_key, has_warnings, scene_size_pt);
                    });
                    paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
                }
                painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
                return has_warnings;
            }
            AsyncRasterPoll::InFlight | AsyncRasterPoll::Unavailable => {}
        }
    }

    // Reuse the previous texture for this `sheet_id` while the background worker renders (`CB-1203`).
    let stale_tex_id = ui.ctx().data(|d| d.get_temp::<GalleryThumbLruCache>(gallery_cache_id).and_then(|c| c.get_stale_texture(sheet_id)));
    if let Some(stale_tex_id) = stale_tex_id {
        painter.image(stale_tex_id, paper_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tokens.paper_white);
    } else {
        paint_chart_scene_vector_preview(&painter, &scene, paper_rect);
    }
    painter.rect_stroke(paper_rect, CornerRadius::same(2), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border), StrokeKind::Inside);
    has_warnings
}

pub(in crate::egui_shell) fn paint_chart_scene_vector_preview(painter: &egui::Painter, scene: &ChartScene, paper_rect: Rect) {
    let painter = &painter.with_clip_rect(paper_rect.intersect(painter.clip_rect()));
    // Cap vector preview fallback to light scenes so heavy graphs never re-tessellate tens of
    // thousands of paths on the UI thread while the raster worker catches up (`CB-1203`).
    if scene.primitives.len() > SYNC_FAST_PATH_MAX_PRIMITIVES {
        let inset = paper_rect.shrink((paper_rect.width().min(paper_rect.height()) * 0.14).clamp_or_lo(4.0, 24.0));
        if inset.is_positive() {
            let axis_stroke = Stroke::new(1.0, Tokens::default().graph_thumb_muted);
            painter.line_segment([pos2(inset.left(), inset.top()), pos2(inset.left(), inset.bottom())], axis_stroke);
            painter.line_segment([pos2(inset.left(), inset.bottom()), pos2(inset.right(), inset.bottom())], axis_stroke);
        }
        return;
    }

    let sx = paper_rect.width() / (scene.width_pt.max(1.0) as f32);
    let sy = paper_rect.height() / (scene.height_pt.max(1.0) as f32);
    let map_pt = |pt: PointPt| pos2(paper_rect.left() + (pt.x as f32) * sx, paper_rect.top() + (pt.y as f32) * sy);

    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill, stroke, .. } = prim {
            let mut pts = Vec::new();
            let mut closed = false;
            for cmd in &path.commands {
                match *cmd {
                    PathCmd::MoveTo(p) => {
                        if pts.len() >= 2 {
                            paint_polyline(painter, &pts, closed, fill.as_ref(), stroke.as_ref(), sx);
                        }
                        pts.clear();
                        closed = false;
                        pts.push(map_pt(p));
                    }
                    PathCmd::LineTo(p) | PathCmd::QuadTo { to: p, .. } | PathCmd::CubicTo { to: p, .. } => {
                        pts.push(map_pt(p));
                    }
                    PathCmd::Close => closed = true,
                }
            }
            if pts.len() >= 2 {
                paint_polyline(painter, &pts, closed, fill.as_ref(), stroke.as_ref(), sx);
            }
        }
    }
}

fn paint_polyline(
    painter: &egui::Painter,
    pts: &[Pos2],
    closed: bool,
    fill: Option<&curvebook_chart::FillPaint>,
    stroke: Option<&curvebook_chart::StrokePaint>,
    scale: f32,
) {
    if closed && let Some(f) = fill {
        painter.add(egui::Shape::convex_polygon(pts.to_vec(), rgba8_to_color32(f.color), Stroke::NONE));
    }
    if let Some(s) = stroke {
        let st = Stroke::new((s.width_pt as f32 * scale).max(0.75), rgba8_to_color32(s.color));
        if closed {
            painter.add(egui::Shape::closed_line(pts.to_vec(), st));
        } else {
            painter.add(egui::Shape::line(pts.to_vec(), st));
        }
    }
}
