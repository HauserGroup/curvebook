//! Deterministic single-threaded `vello_cpu` (`u8_pipeline`) rasterization backend for
//! [`curvebook_chart::ChartScene`].

use std::sync::Arc;

use curvebook_chart::{
    ChartScene, FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint,
    TextAnchor,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{CanvasPreviewFilter, Rgba8};
use curvebook_text::metrics::split_rich_text_lines;
use curvebook_text::{ExportFallbackEvent, ExportTypography, GlyphOutlineCmd, RICH_TEXT_LINE_HEIGHT_MULT, outline_rich_text_rotated_with_typography};
use vello_cpu::color::{AlphaColor, PremulRgba8, Srgb};
use vello_cpu::kurbo::{Affine, BezPath, Cap, Join, Point, Rect, Stroke};
use vello_cpu::peniko::{Extend, Fill, ImageAlphaType, ImageQuality, ImageSampler};
use vello_cpu::{
    Image, ImageSource, Level, PixelFormat, PixelMetadata, Pixmap, RasterizerSettings, RenderContext, RenderMode, RenderSettings, Resources,
    TargetInit,
};

use crate::RenderTargetSpec;

use super::{ClipRectPx, RasterImage, RenderError, RenderOptions, apply_canvas_preview_filter, initial_background_fill, validate_raster_target_dims};

const MITER_LIMIT: f64 = 4.0;
/// Emitted dashes per stroke batch for hand-dashed polylines (bounds the batch `BezPath`, never the output).
const MAX_DASHES_PER_BATCH: usize = 65_536;
const MAX_GLYPH_COORD_PX: f64 = 1.0e6;
const MAX_CURVE_COORD_PX: f64 = 1.0e6;

#[derive(Debug, Clone, Copy)]
struct PointPx {
    x: f64,
    y: f64,
}

impl PointPx {
    #[inline]
    fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    #[inline]
    fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// Rasterize `scene` using the deterministic single-threaded `vello_cpu` `u8_pipeline` backend.
///
/// Enforces [`super::MAX_RASTER_DIM_PX`] and [`super::MAX_RASTER_PIXELS`] budgets and
/// unpremultiplies the output into straight-alpha RGBA8 [`RasterImage`].
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when `target` or scene bounds are invalid or exceed
/// resource budgets.
pub(super) fn render_scene_vello(
    scene: &ChartScene,
    target: RenderTargetSpec,
    options: RenderOptions,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Result<RasterImage, RenderError> {
    if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
        return Err(RenderError::InvalidTarget { message: String::from("scene dimensions must be finite and positive") });
    }
    let sx = f64::from(target.width_px) / scene.width_pt;
    let sy = f64::from(target.height_px) / scene.height_pt;
    if !sx.is_finite() || !sy.is_finite() || sx <= 0.0 || sy <= 0.0 {
        return Err(RenderError::InvalidTarget { message: String::from("scene scale factors must be finite and positive") });
    }
    render_scene_with_affine(scene, target.width_px, target.height_px, target.dpi, [sx, 0.0, 0.0, sy, 0.0, 0.0], options, typography, fallbacks)
}

/// Rasterize only the visible viewport `(width_px x height_px)` of `scene` mapped through
/// `view_affine` (`[a, b, c, d, tx, ty]`, document points -> viewport pixels), applying `filter`.
///
/// Enforces [`super::MAX_RASTER_DIM_PX`] and [`super::MAX_RASTER_PIXELS`] on the viewport target
/// so high-zoom views (400%–3200%) rasterize only visible pixels within bounded memory.
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when scene dimensions, `view_affine`, or viewport pixel
/// dimensions are invalid or exceed resource budgets.
pub fn render_scene_viewport(
    scene: &ChartScene,
    width_px: u32,
    height_px: u32,
    view_affine: [f64; 6],
    filter: CanvasPreviewFilter,
) -> Result<RasterImage, RenderError> {
    if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
        return Err(RenderError::InvalidTarget { message: String::from("scene dimensions must be finite and positive") });
    }
    if view_affine.iter().any(|c| !c.is_finite()) {
        return Err(RenderError::InvalidTarget { message: String::from("viewport affine transform must contain only finite coefficients") });
    }
    let det = (view_affine[0] * view_affine[3] - view_affine[1] * view_affine[2]).abs();
    if !det.is_finite() || det <= 0.0 {
        return Err(RenderError::InvalidTarget { message: String::from("viewport affine transform must be invertible") });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let dpi = (det.sqrt() * 72.0).round().clamp_or_lo(1.0, f64::from(u16::MAX)) as u16;
    let mut img =
        render_scene_with_affine(scene, width_px, height_px, dpi, view_affine, RenderOptions::default(), ExportTypography::global_default(), None)?;
    if filter != CanvasPreviewFilter::Normal {
        apply_canvas_preview_filter(&mut img, filter);
    }
    Ok(img)
}

#[allow(clippy::too_many_arguments)]
fn render_scene_with_affine(
    scene: &ChartScene,
    width_px: u32,
    height_px: u32,
    dpi: u16,
    view_affine: [f64; 6],
    options: RenderOptions,
    typography: &ExportTypography,
    mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Result<RasterImage, RenderError> {
    let total_pixels = validate_raster_target_dims(width_px, height_px, dpi, "raster")?;
    let pixel_count = usize::try_from(total_pixels)
        .map_err(|_| RenderError::InvalidTarget { message: String::from("raster dimensions overflow addressable pixel count") })?;
    let byte_len =
        pixel_count.checked_mul(4).ok_or_else(|| RenderError::InvalidTarget { message: String::from("raster byte buffer size overflow") })?;
    let width_u16 =
        u16::try_from(width_px).map_err(|_| RenderError::InvalidTarget { message: format!("raster width {width_px} exceeds backend u16 limit") })?;
    let height_u16 = u16::try_from(height_px)
        .map_err(|_| RenderError::InvalidTarget { message: format!("raster height {height_px} exceeds backend u16 limit") })?;

    let det = (view_affine[0] * view_affine[3] - view_affine[1] * view_affine[2]).abs();
    if !det.is_finite() || det <= 0.0 {
        return Err(RenderError::InvalidTarget { message: String::from("scene scale factors must be finite and positive") });
    }
    let stroke_scale = det.sqrt();
    let view = Affine::new(view_affine);
    if scene.primitives.len() > super::MAX_RASTER_PRIMITIVES {
        return Err(RenderError::InvalidTarget {
            message: format!("scene primitive count {} exceeds maximum {}", scene.primitives.len(), super::MAX_RASTER_PRIMITIVES),
        });
    }

    let (initial_bg, skip_first_bg) = if options.transparent_bg {
        let skip = scene.background.is_some_and(|bg| scene.has_matching_full_bg_rect(bg));
        (Rgba8::TRANSPARENT, skip)
    } else {
        let bg = initial_background_fill(scene);
        let skip = bg.a == u8::MAX && scene.has_matching_full_bg_rect(bg);
        (bg, skip)
    };

    // Deterministic single-threaded u8_pipeline context.
    let render_settings = RenderSettings { level: Level::try_detect().unwrap_or(Level::baseline()), num_threads: 0 };
    let mut ctx = RenderContext::new_with(width_u16, height_u16, render_settings);
    let mut resources = Resources::new();

    if initial_bg.a > 0 {
        ctx.set_transform(view);
        ctx.set_fill_rule(Fill::NonZero);
        ctx.set_paint(rgba8_to_vello_color(initial_bg));
        ctx.fill_rect(&Rect::new(0.0, 0.0, scene.width_pt, scene.height_pt));
        ctx.reset_transform();
    }

    let canvas_clip = ClipRectPx::from_canvas(width_px, height_px);
    let mut clip_stack = vec![canvas_clip];
    let mut active_vello_clip: Option<ClipRectPx> = None;
    let mut scratch_bez = BezPath::new();
    let mut circle_batch = OpaqueCircleBatch::default();

    let start_idx = usize::from(skip_first_bg);
    for prim in scene.primitives.iter().skip(start_idx) {
        let active_clip = clip_stack.last().copied().unwrap_or(canvas_clip);
        match prim {
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                let effective_clip = resolve_effective_clip(active_clip, *clip, view);
                if !effective_clip.is_empty() && !path.is_empty() {
                    if let Some((fp_col, sp_col, center, r_px, width_px)) =
                        match_opaque_filled_stroked_circle(path, *fill, *stroke, view, stroke_scale)
                    {
                        let pad = r_px + 0.5 * width_px + 1.5;
                        let circle_bounds = ClipRectPx {
                            min_x: center.x - pad,
                            min_y: center.y - pad,
                            max_x: center.x + pad,
                            max_y: center.y + pad,
                        };
                        if circle_bounds.intersects(effective_clip) {
                            if !circle_batch.can_append(fp_col, sp_col, effective_clip) {
                                circle_batch.flush(&mut ctx, &mut active_vello_clip, canvas_clip);
                            }
                            circle_batch.push(fp_col, sp_col, effective_clip, center, r_px, width_px);
                        }
                    } else if let Some(bounds_px) = visible_path_bounds_px(path, *fill, *stroke, view, stroke_scale, effective_clip) {
                        circle_batch.flush(&mut ctx, &mut active_vello_clip, canvas_clip);
                        sync_vello_clip(&mut ctx, &mut active_vello_clip, effective_clip, canvas_clip);
                        draw_path(&mut ctx, path, *fill, *stroke, view, stroke_scale, effective_clip, bounds_px, &mut scratch_bez);
                    }
                }
            }
            ScenePrimitive::Text(text) => {
                if !active_clip.is_empty() && text_intersects_clip(text, view, active_clip) {
                    circle_batch.flush(&mut ctx, &mut active_vello_clip, canvas_clip);
                    sync_vello_clip(&mut ctx, &mut active_vello_clip, active_clip, canvas_clip);
                    draw_text(&mut ctx, text, view, typography, fallbacks.as_deref_mut());
                }
            }
            ScenePrimitive::RasterImage(raster) => {
                let effective_clip = resolve_effective_clip(active_clip, raster.clip, view);
                if !effective_clip.is_empty() && raster_image_intersects_clip(raster, view, effective_clip) {
                    circle_batch.flush(&mut ctx, &mut active_vello_clip, canvas_clip);
                    sync_vello_clip(&mut ctx, &mut active_vello_clip, effective_clip, canvas_clip);
                    draw_raster_image(&mut ctx, raster, view);
                }
            }
            ScenePrimitive::PushClip { rect } => {
                let next = match clip_rect_from_pt_affine(*rect, view) {
                    Some(local) => active_clip.intersect(local),
                    None => ClipRectPx::empty(),
                };
                if clip_stack.len() > super::MAX_RASTER_CLIP_DEPTH {
                    return Err(RenderError::InvalidTarget { message: format!("clip stack depth exceeds maximum {}", super::MAX_RASTER_CLIP_DEPTH) });
                }
                clip_stack.push(next);
            }
            ScenePrimitive::PopClip => {
                if clip_stack.len() > 1 {
                    let _ = clip_stack.pop();
                }
            }
        }
    }

    circle_batch.flush(&mut ctx, &mut active_vello_clip, canvas_clip);
    if active_vello_clip.is_some() {
        ctx.pop_clip();
    }

    ctx.flush();

    let mut pixmap = Pixmap::new(width_u16, height_u16);
    let raster_settings = RasterizerSettings {
        render_mode: RenderMode::OptimizeSpeed,
        target_init: TargetInit::Clear(AlphaColor::TRANSPARENT),
        pixel_format: PixelFormat::Rgba8,
        offset: (0, 0),
    };
    ctx.render_with(&mut pixmap, &mut resources, raster_settings);

    let mut rgba = vec![0u8; byte_len];
    for (dst, &px) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(pixmap.data()) {
        *dst = unpremultiply_pixel(px);
    }

    Ok(RasterImage { width_px, height_px, dpi, rgba })
}

#[inline]
fn rgba8_to_vello_color(c: Rgba8) -> AlphaColor<Srgb> {
    AlphaColor::<Srgb>::from_rgba8(c.r, c.g, c.b, c.a)
}

#[inline]
#[allow(clippy::cast_possible_truncation)]
fn unpremultiply_pixel(px: PremulRgba8) -> [u8; 4] {
    match px.a {
        0 => [0, 0, 0, 0],
        255 => [px.r, px.g, px.b, 255],
        a => {
            let a32 = u32::from(a);
            let bias = a32.saturating_sub(1);
            let r = ((u32::from(px.r) * 255 + bias) / a32).min(255) as u8;
            let g = ((u32::from(px.g) * 255 + bias) / a32).min(255) as u8;
            let b = ((u32::from(px.b) * 255 + bias) / a32).min(255) as u8;
            [r, g, b, a]
        }
    }
}

#[inline]
fn map_pt_affine(view: Affine, x_pt: f64, y_pt: f64) -> Option<Point> {
    if !x_pt.is_finite() || !y_pt.is_finite() {
        return None;
    }
    let pt = view * Point::new(x_pt, y_pt);
    (pt.x.is_finite() && pt.y.is_finite()).then_some(pt)
}

fn clip_rect_from_pt_affine(rect: RectPt, view: Affine) -> Option<ClipRectPx> {
    if !rect.x.is_finite() || !rect.y.is_finite() || !rect.width.is_finite() || !rect.height.is_finite() {
        return None;
    }
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.x + rect.width.max(0.0);
    let y1 = rect.y + rect.height.max(0.0);
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (cx, cy) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
        let pt = map_pt_affine(view, cx, cy)?;
        min_x = min_x.min(pt.x);
        min_y = min_y.min(pt.y);
        max_x = max_x.max(pt.x);
        max_y = max_y.max(pt.y);
    }
    (min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite()).then_some(ClipRectPx { min_x, min_y, max_x, max_y })
}

fn resolve_effective_clip(active_clip: ClipRectPx, local_clip: Option<RectPt>, view: Affine) -> ClipRectPx {
    match local_clip.and_then(|r| clip_rect_from_pt_affine(r, view)) {
        Some(local) => active_clip.intersect(local),
        None if local_clip.is_some() => ClipRectPx::empty(),
        None => active_clip,
    }
}

fn needs_clip_rect(clip: ClipRectPx, canvas_clip: ClipRectPx) -> bool {
    clip.min_x > canvas_clip.min_x || clip.min_y > canvas_clip.min_y || clip.max_x < canvas_clip.max_x || clip.max_y < canvas_clip.max_y
}

fn clip_rect_eq(a: ClipRectPx, b: ClipRectPx) -> bool {
    a.min_x.to_bits() == b.min_x.to_bits()
        && a.min_y.to_bits() == b.min_y.to_bits()
        && a.max_x.to_bits() == b.max_x.to_bits()
        && a.max_y.to_bits() == b.max_y.to_bits()
}

fn sync_vello_clip(ctx: &mut RenderContext, active: &mut Option<ClipRectPx>, target: ClipRectPx, canvas_clip: ClipRectPx) {
    let desired = needs_clip_rect(target, canvas_clip).then_some(target);
    if match (*active, desired) {
        (None, None) => true,
        (Some(a), Some(b)) => clip_rect_eq(a, b),
        _ => false,
    } {
        return;
    }
    if active.is_some() {
        ctx.pop_clip();
        *active = None;
    }
    if let Some(clip) = desired {
        let mut rect_path = BezPath::new();
        rect_path.move_to(Point::new(clip.min_x, clip.min_y));
        rect_path.line_to(Point::new(clip.max_x, clip.min_y));
        rect_path.line_to(Point::new(clip.max_x, clip.max_y));
        rect_path.line_to(Point::new(clip.min_x, clip.max_y));
        rect_path.close_path();
        ctx.set_transform(Affine::IDENTITY);
        ctx.set_fill_rule(Fill::NonZero);
        ctx.push_clip_path(&rect_path);
        *active = Some(clip);
    }
}

/// Compute the transformed pixel-space control-point AABB of `path` (before stroke expansion).
///
/// Returns:
/// - `Some(Some(bounds))` when the path has finite control points and all 4 mapped corners are finite.
/// - `Some(None)` when the path has no finite control points at all (empty / safe to skip).
/// - `None` when mapping a corner overflowed `f64` (caller must conservatively not cull).
fn path_control_bounds_px(path: &Path2D, view: Affine) -> Option<Option<ClipRectPx>> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut include = |x: f64, y: f64| {
        if x.is_finite() && y.is_finite() {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    };
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => include(p.x, p.y),
            PathCmd::QuadTo { control, to } => {
                include(control.x, control.y);
                include(to.x, to.y);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                include(c1.x, c1.y);
                include(c2.x, c2.y);
                include(to.x, to.y);
            }
            PathCmd::Close => {}
        }
    }
    if !min_x.is_finite() {
        return Some(None);
    }
    let mut px_min_x = f64::INFINITY;
    let mut px_min_y = f64::INFINITY;
    let mut px_max_x = f64::NEG_INFINITY;
    let mut px_max_y = f64::NEG_INFINITY;
    for (cx, cy) in [(min_x, min_y), (max_x, min_y), (max_x, max_y), (min_x, max_y)] {
        let pt = map_pt_affine(view, cx, cy)?;
        px_min_x = px_min_x.min(pt.x);
        px_min_y = px_min_y.min(pt.y);
        px_max_x = px_max_x.max(pt.x);
        px_max_y = px_max_y.max(pt.y);
    }
    Some(Some(ClipRectPx { min_x: px_min_x, min_y: px_min_y, max_x: px_max_x, max_y: px_max_y }))
}

fn path_stroke_margin_px(stroke: Option<StrokePaint>, stroke_scale: f64) -> f64 {
    match stroke {
        Some(sp) if sp.color.a > 0 && sp.width_pt.is_finite() && sp.width_pt > 0.0 => {
            let w = (sp.width_pt * stroke_scale).max(1.0);
            if sp.join == LineJoin::Miter { (MITER_LIMIT * 0.5 * w).max(w) + 2.0 } else { w + 2.0 }
        }
        _ => 1.5,
    }
}

/// Return `Some(raw_bounds_opt)` if `path` has visible paint and its expanded control-point hull
/// intersects `clip` (or cannot be bounded finitely); return `None` when the path can be culled.
pub(super) fn visible_path_bounds_px(
    path: &Path2D,
    fill: Option<FillPaint>,
    stroke: Option<StrokePaint>,
    view: Affine,
    stroke_scale: f64,
    clip: ClipRectPx,
) -> Option<Option<ClipRectPx>> {
    let needs_fill = fill.is_some_and(|f| f.color.a > 0);
    let needs_stroke = stroke.is_some_and(|s| s.color.a > 0 && s.width_pt.is_finite() && s.width_pt > 0.0);
    if !needs_fill && !needs_stroke {
        return None;
    }
    match path_control_bounds_px(path, view) {
        Some(Some(raw)) => {
            let expanded = raw.expand(path_stroke_margin_px(stroke, stroke_scale));
            expanded.intersects(clip).then_some(Some(raw))
        }
        Some(None) => None,
        None => Some(None),
    }
}

/// Conservative axis-aligned visibility check for a [`PositionedText`] primitive against `clip`.
pub(super) fn text_intersects_clip(text: &PositionedText, view: Affine, clip: ClipRectPx) -> bool {
    if !text.font_size_pt.is_finite() || text.font_size_pt <= 0.0 || !text.anchor_pt.x.is_finite() || !text.anchor_pt.y.is_finite() {
        return false;
    }
    let mut line_count: usize = 1;
    let mut cur_line_chars: usize = 0;
    let mut max_line_chars: usize = 0;
    for span in &text.rich.spans {
        for ch in span.text.chars() {
            if ch == '\n' {
                max_line_chars = max_line_chars.max(cur_line_chars);
                cur_line_chars = 0;
                line_count += 1;
            } else {
                cur_line_chars += 1;
            }
        }
    }
    max_line_chars = max_line_chars.max(cur_line_chars);
    if max_line_chars == 0 {
        return false;
    }

    let fs = text.font_size_pt;
    #[allow(clippy::cast_precision_loss)]
    let max_width = (max_line_chars as f64) * fs * 1.6 + 2.0 * fs;
    let (x0, x1) = match text.anchor {
        TextAnchor::Start => (-fs, max_width),
        TextAnchor::Middle => (-0.5 * max_width, 0.5 * max_width),
        TextAnchor::End => (-max_width, fs),
    };
    let line_step = fs * RICH_TEXT_LINE_HEIGHT_MULT;
    #[allow(clippy::cast_precision_loss)]
    let y0 = -2.0 * fs;
    #[allow(clippy::cast_precision_loss)]
    let y1 = ((line_count - 1) as f64) * line_step + 1.5 * fs;

    let angle_deg = if text.rotation_deg.is_finite() { text.rotation_deg } else { 0.0 };
    let (sin_a, cos_a) = angle_deg.to_radians().sin_cos();

    let mut px_min_x = f64::INFINITY;
    let mut px_min_y = f64::INFINITY;
    let mut px_max_x = f64::NEG_INFINITY;
    let mut px_max_y = f64::NEG_INFINITY;
    for (lx, ly) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
        let wx = text.anchor_pt.x + lx * cos_a - ly * sin_a;
        let wy = text.anchor_pt.y + lx * sin_a + ly * cos_a;
        let Some(pt) = map_pt_affine(view, wx, wy) else {
            return true;
        };
        px_min_x = px_min_x.min(pt.x);
        px_min_y = px_min_y.min(pt.y);
        px_max_x = px_max_x.max(pt.x);
        px_max_y = px_max_y.max(pt.y);
    }
    let bounds = ClipRectPx { min_x: px_min_x, min_y: px_min_y, max_x: px_max_x, max_y: px_max_y }.expand(2.0);
    bounds.intersects(clip)
}

fn raster_image_intersects_clip(prim: &SceneRasterImage, view: Affine, clip: ClipRectPx) -> bool {
    let b = prim.bounds_pt;
    if !b.x.is_finite()
        || !b.y.is_finite()
        || !b.width.is_finite()
        || !b.height.is_finite()
        || b.width <= 0.0
        || b.height <= 0.0
        || !prim.rotation_deg.is_finite()
    {
        return false;
    }
    let cx = b.x + 0.5 * b.width;
    let cy = b.y + 0.5 * b.height;
    let (sin_a, cos_a) = prim.rotation_deg.to_radians().sin_cos();
    let hw = 0.5 * b.width;
    let hh = 0.5 * b.height;
    let mut px_min_x = f64::INFINITY;
    let mut px_min_y = f64::INFINITY;
    let mut px_max_x = f64::NEG_INFINITY;
    let mut px_max_y = f64::NEG_INFINITY;
    for (dx, dy) in [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)] {
        let wx = cx + dx * cos_a - dy * sin_a;
        let wy = cy + dx * sin_a + dy * cos_a;
        let Some(pt) = map_pt_affine(view, wx, wy) else {
            return true;
        };
        px_min_x = px_min_x.min(pt.x);
        px_min_y = px_min_y.min(pt.y);
        px_max_x = px_max_x.max(pt.x);
        px_max_y = px_max_y.max(pt.y);
    }
    ClipRectPx { min_x: px_min_x, min_y: px_min_y, max_x: px_max_x, max_y: px_max_y }.expand(2.0).intersects(clip)
}

/// Clip an open straight-segment polyline against `clip` before building a `BezPath`, skipping
/// off-clip segments in O(1) per segment while preserving continuous subpaths and joins inside `clip`.
pub(super) fn fill_clipped_polyline_px_into(path: &Path2D, view: Affine, clip: ClipRectPx, bez: &mut BezPath) {
    bez.truncate(0);
    let mut prev_pt: Option<PointPx> = None;
    let mut pen_at: Option<PointPx> = None;

    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if let Some(pt) = map_pt_affine(view, p.x, p.y) {
                    prev_pt = Some(PointPx::new(pt.x, pt.y));
                    pen_at = None;
                }
            }
            PathCmd::LineTo(p) => {
                if let Some(pt) = map_pt_affine(view, p.x, p.y) {
                    let b = PointPx::new(pt.x, pt.y);
                    if let Some(a) = prev_pt
                        && ((b.x - a.x).abs() > 1e-9 || (b.y - a.y).abs() > 1e-9)
                    {
                        // Fast trivial reject: both endpoints on the same side outside `clip`.
                        if (a.x < clip.min_x && b.x < clip.min_x)
                            || (a.x > clip.max_x && b.x > clip.max_x)
                            || (a.y < clip.min_y && b.y < clip.min_y)
                            || (a.y > clip.max_y && b.y > clip.max_y)
                        {
                            pen_at = None;
                        } else if a.x >= clip.min_x
                            && a.x <= clip.max_x
                            && a.y >= clip.min_y
                            && a.y <= clip.max_y
                            && b.x >= clip.min_x
                            && b.x <= clip.max_x
                            && b.y >= clip.min_y
                            && b.y <= clip.max_y
                        {
                            // Fast trivial accept: both endpoints inside `clip`.
                            let need_move = !matches!(pen_at, Some(cur) if (cur.x - a.x).abs() <= 1e-9 && (cur.y - a.y).abs() <= 1e-9);
                            if need_move {
                                bez.move_to(Point::new(a.x, a.y));
                            }
                            bez.line_to(Point::new(b.x, b.y));
                            pen_at = Some(b);
                        } else if let Some(clipped) = clip_segment_to_rect(a, b, clip) {
                            let need_move = clipped.entered
                                || !matches!(
                                    pen_at,
                                    Some(cur) if (cur.x - clipped.start.x).abs() <= 1e-9 && (cur.y - clipped.start.y).abs() <= 1e-9
                                );
                            if need_move {
                                bez.move_to(Point::new(clipped.start.x, clipped.start.y));
                            }
                            bez.line_to(Point::new(clipped.end.x, clipped.end.y));
                            pen_at = if clipped.exited { None } else { Some(clipped.end) };
                        } else {
                            pen_at = None;
                        }
                    }
                    prev_pt = Some(b);
                }
            }
            PathCmd::Close | PathCmd::QuadTo { .. } | PathCmd::CubicTo { .. } => {
                pen_at = None;
            }
        }
    }
}

#[inline]
fn point_within_curve_bound(pt: Point) -> bool {
    pt.x.abs() <= MAX_CURVE_COORD_PX && pt.y.abs() <= MAX_CURVE_COORD_PX
}

fn fill_bezpath_px_into(path: &Path2D, view: Affine, bez: &mut BezPath) {
    bez.truncate(0);
    let mut has_current = false;
    let mut current_pt = Point::ZERO;
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if let Some(pt) = map_pt_affine(view, p.x, p.y) {
                    bez.move_to(pt);
                    current_pt = pt;
                    has_current = true;
                }
            }
            PathCmd::LineTo(p) => {
                if let Some(pt) = map_pt_affine(view, p.x, p.y) {
                    if has_current {
                        bez.line_to(pt);
                    } else {
                        bez.move_to(pt);
                        has_current = true;
                    }
                    current_pt = pt;
                }
            }
            PathCmd::QuadTo { control, to } => {
                if let (Some(c), Some(t)) = (map_pt_affine(view, control.x, control.y), map_pt_affine(view, to.x, to.y)) {
                    if !has_current {
                        bez.move_to(c);
                        current_pt = c;
                        has_current = true;
                    }
                    if point_within_curve_bound(current_pt) && point_within_curve_bound(c) && point_within_curve_bound(t) {
                        bez.quad_to(c, t);
                    } else if point_within_curve_bound(t) {
                        bez.line_to(t);
                    }
                    current_pt = t;
                }
            }
            PathCmd::CubicTo { c1, c2, to } => {
                if let (Some(p1), Some(p2), Some(t)) =
                    (map_pt_affine(view, c1.x, c1.y), map_pt_affine(view, c2.x, c2.y), map_pt_affine(view, to.x, to.y))
                {
                    if !has_current {
                        bez.move_to(p1);
                        current_pt = p1;
                        has_current = true;
                    }
                    if point_within_curve_bound(current_pt)
                        && point_within_curve_bound(p1)
                        && point_within_curve_bound(p2)
                        && point_within_curve_bound(t)
                    {
                        bez.curve_to(p1, p2, t);
                    } else if point_within_curve_bound(t) {
                        bez.line_to(t);
                    }
                    current_pt = t;
                }
            }
            PathCmd::Close => {
                if has_current {
                    bez.close_path();
                    has_current = false;
                }
            }
        }
    }
}

#[inline]
fn snap_ortho_stroke_width_px(raw_width_px: f64) -> f64 {
    raw_width_px.round().max(1.0)
}

#[inline]
fn snap_ortho_center_px(c: f64, w_px: f64) -> f64 {
    if !c.is_finite() {
        return c;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let w_int = w_px.round().max(1.0) as u32;
    if w_int % 2 == 1 { c.floor() + 0.5 } else { c.round() }
}

fn snap_orthogonal_points(pts: &mut [Point], closed: bool, snapped_w: f64, cap: LineCap) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let seg_count = if closed { n } else { n - 1 };
    let mut touches_h = vec![false; n];
    let mut touches_v = vec![false; n];
    for i in 0..seg_count {
        let j = (i + 1) % n;
        let (Some(&a), Some(&b)) = (pts.get(i), pts.get(j)) else { continue };
        let dx = (b.x - a.x).abs();
        let dy = (b.y - a.y).abs();
        if dx <= 1e-9 && dy > 1e-9 {
            if let Some(f) = touches_v.get_mut(i) {
                *f = true;
            }
            if let Some(f) = touches_v.get_mut(j) {
                *f = true;
            }
        } else if dy <= 1e-9 && dx > 1e-9 {
            if let Some(f) = touches_h.get_mut(i) {
                *f = true;
            }
            if let Some(f) = touches_h.get_mut(j) {
                *f = true;
            }
        }
    }
    for i in 0..n {
        let h = touches_h.get(i).copied().unwrap_or(false);
        let v = touches_v.get(i).copied().unwrap_or(false);
        let Some(p) = pts.get_mut(i) else { continue };
        if v {
            p.x = snap_ortho_center_px(p.x, snapped_w);
        } else if h {
            p.x = match cap {
                LineCap::Butt => p.x.round(),
                LineCap::Square => snap_ortho_center_px(p.x, snapped_w),
                LineCap::Round => p.x,
            };
        }
        if h {
            p.y = snap_ortho_center_px(p.y, snapped_w);
        } else if v {
            p.y = match cap {
                LineCap::Butt => p.y.round(),
                LineCap::Square => snap_ortho_center_px(p.y, snapped_w),
                LineCap::Round => p.y,
            };
        }
    }
}

/// If `path` consists solely of horizontal and vertical straight segments in pixel space,
/// populate `out` with a pixel-snapped `BezPath` using `snapped_w` and `cap` (`F2.10`).
fn try_snap_orthogonal_bezpath_into(path: &Path2D, view: Affine, snapped_w: f64, cap: LineCap, out: &mut BezPath) -> bool {
    let mut subpaths: Vec<(Vec<Point>, bool)> = Vec::new();
    let mut cur: Vec<Point> = Vec::new();
    let mut saw_any_segment = false;
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if !cur.is_empty() {
                    subpaths.push((std::mem::take(&mut cur), false));
                }
                let Some(pt) = map_pt_affine(view, p.x, p.y) else { return false };
                cur.push(pt);
            }
            PathCmd::LineTo(p) => {
                let Some(pt) = map_pt_affine(view, p.x, p.y) else { return false };
                if let Some(&prev) = cur.last() {
                    let dx = (pt.x - prev.x).abs();
                    let dy = (pt.y - prev.y).abs();
                    if dx > 1e-9 && dy > 1e-9 {
                        return false;
                    }
                    if dx > 1e-9 || dy > 1e-9 {
                        saw_any_segment = true;
                    }
                }
                cur.push(pt);
            }
            PathCmd::Close => {
                if !cur.is_empty() {
                    if let (Some(&first), Some(&last)) = (cur.first(), cur.last())
                        && cur.len() >= 2
                    {
                        let dx = (first.x - last.x).abs();
                        let dy = (first.y - last.y).abs();
                        if dx > 1e-9 && dy > 1e-9 {
                            return false;
                        }
                        if dx > 1e-9 || dy > 1e-9 {
                            saw_any_segment = true;
                        }
                    }
                    subpaths.push((std::mem::take(&mut cur), true));
                }
            }
            PathCmd::QuadTo { .. } | PathCmd::CubicTo { .. } => return false,
        }
    }
    if !cur.is_empty() {
        subpaths.push((cur, false));
    }
    if subpaths.is_empty() || !saw_any_segment {
        return false;
    }

    out.truncate(0);
    for (mut pts, closed) in subpaths {
        snap_orthogonal_points(&mut pts, closed, snapped_w, cap);
        if let Some((first, rest)) = pts.split_first() {
            out.move_to(*first);
            for &p in rest {
                out.line_to(p);
            }
            if closed {
                out.close_path();
            }
        }
    }
    true
}

fn path_has_curves(path: &Path2D) -> bool {
    path.commands.iter().any(|cmd| matches!(cmd, PathCmd::QuadTo { .. } | PathCmd::CubicTo { .. }))
}

fn path_has_close(path: &Path2D) -> bool {
    path.commands.iter().any(|cmd| matches!(cmd, PathCmd::Close))
}

fn map_cap(cap: LineCap) -> Cap {
    match cap {
        LineCap::Butt => Cap::Butt,
        LineCap::Round => Cap::Round,
        LineCap::Square => Cap::Square,
    }
}

fn map_join(join: LineJoin) -> Join {
    match join {
        LineJoin::Miter => Join::Miter,
        LineJoin::Round => Join::Round,
        LineJoin::Bevel => Join::Bevel,
    }
}

/// Detect a 4-cubic axis-aligned circle emitted by `ellipse_path` / `rotated_ellipse_path`
/// and return `(center_px, radius_px)` when `view` maps it to a circle (`rx ≈ ry > 0`).
fn try_extract_circle_px(path: &Path2D, view: Affine) -> Option<(Point, f64)> {
    if path.commands.len() != 6 {
        return None;
    }
    let [
        PathCmd::MoveTo(p0),
        PathCmd::CubicTo { to: p1, .. },
        PathCmd::CubicTo { to: p2, .. },
        PathCmd::CubicTo { to: p3, .. },
        PathCmd::CubicTo { to: p4, .. },
        PathCmd::Close,
    ] = path.commands.as_slice()
    else {
        return None;
    };
    if (p0.x - p4.x).abs() > 1e-6 || (p0.y - p4.y).abs() > 1e-6 {
        return None;
    }
    let q0 = map_pt_affine(view, p0.x, p0.y)?;
    let q1 = map_pt_affine(view, p1.x, p1.y)?;
    let q2 = map_pt_affine(view, p2.x, p2.y)?;
    let q3 = map_pt_affine(view, p3.x, p3.y)?;
    let cx = 0.5 * (q0.x + q2.x);
    let cy = 0.5 * (q1.y + q3.y);
    let rx = 0.5 * (q0.x - q2.x).abs();
    let ry = 0.5 * (q1.y - q3.y).abs();
    if rx <= 1e-3 || (rx - ry).abs() > 1e-2 * rx.max(1.0) {
        return None;
    }
    // Verify the four cardinal vertices sit on the circle (rules out rotated or skewed paths).
    let tol = 1e-2 * rx.max(1.0);
    if (q0.y - cy).abs() > tol || (q2.y - cy).abs() > tol || (q1.x - cx).abs() > tol || (q3.x - cx).abs() > tol {
        return None;
    }
    Some((Point::new(cx, cy), 0.5 * (rx + ry)))
}

fn append_circle_to(center: Point, r: f64, out: &mut BezPath) {
    let cx = center.x;
    let cy = center.y;
    if r <= 2.4 {
        // 6-gon: max chord error at r=2.4 px is 0.32 px, fast path for dense tiny scatter dots.
        const S60: f64 = 0.866_025_403_784_438_6;
        let hx = r * 0.5;
        let hy = r * S60;
        out.move_to(Point::new(cx + r, cy));
        out.line_to(Point::new(cx + hx, cy + hy));
        out.line_to(Point::new(cx - hx, cy + hy));
        out.line_to(Point::new(cx - r, cy));
        out.line_to(Point::new(cx - hx, cy - hy));
        out.line_to(Point::new(cx + hx, cy - hy));
        out.close_path();
        return;
    }
    if r <= 4.0 {
        // 8-gon: max chord error at r=3.5 px is 0.26 px, skipping cubic flattening for tiny scatter dots.
        const S: f64 = std::f64::consts::FRAC_1_SQRT_2;
        let d = r * S;
        out.move_to(Point::new(cx + r, cy));
        out.line_to(Point::new(cx + d, cy + d));
        out.line_to(Point::new(cx, cy + r));
        out.line_to(Point::new(cx - d, cy + d));
        out.line_to(Point::new(cx - r, cy));
        out.line_to(Point::new(cx - d, cy - d));
        out.line_to(Point::new(cx, cy - r));
        out.line_to(Point::new(cx + d, cy - d));
        out.close_path();
        return;
    }
    if r <= 7.0 {
        // 12-gon: max chord error at r=7.0 px is 0.24 px.
        const C30: f64 = 0.866_025_403_784_438_6;
        let a = r * C30;
        let b = r * 0.5;
        out.move_to(Point::new(cx + r, cy));
        out.line_to(Point::new(cx + a, cy + b));
        out.line_to(Point::new(cx + b, cy + a));
        out.line_to(Point::new(cx, cy + r));
        out.line_to(Point::new(cx - b, cy + a));
        out.line_to(Point::new(cx - a, cy + b));
        out.line_to(Point::new(cx - r, cy));
        out.line_to(Point::new(cx - a, cy - b));
        out.line_to(Point::new(cx - b, cy - a));
        out.line_to(Point::new(cx, cy - r));
        out.line_to(Point::new(cx + b, cy - a));
        out.line_to(Point::new(cx + a, cy - b));
        out.close_path();
        return;
    }
    const KAPPA: f64 = 0.552_284_749_830_793_6;
    let k = r * KAPPA;
    out.move_to(Point::new(cx + r, cy));
    out.curve_to(Point::new(cx + r, cy + k), Point::new(cx + k, cy + r), Point::new(cx, cy + r));
    out.curve_to(Point::new(cx - k, cy + r), Point::new(cx - r, cy + k), Point::new(cx - r, cy));
    out.curve_to(Point::new(cx - r, cy - k), Point::new(cx - k, cy - r), Point::new(cx, cy - r));
    out.curve_to(Point::new(cx + k, cy - r), Point::new(cx + r, cy - k), Point::new(cx + r, cy));
    out.close_path();
}

fn match_opaque_filled_stroked_circle(
    path: &Path2D,
    fill: Option<FillPaint>,
    stroke: Option<StrokePaint>,
    view: Affine,
    stroke_scale: f64,
) -> Option<(Rgba8, Rgba8, Point, f64, f64)> {
    let (Some(fp), Some(sp)) = (fill, stroke) else {
        return None;
    };
    if fp.color.a != u8::MAX || sp.color.a != u8::MAX || !sp.width_pt.is_finite() || sp.width_pt <= 0.0 || !sp.dash.dash_multipliers().is_empty() {
        return None;
    }
    let (center, r_px) = try_extract_circle_px(path, view)?;
    let width_px = (sp.width_pt * stroke_scale).max(0.5);
    Some((fp.color, sp.color, center, r_px, width_px))
}

#[derive(Clone, Copy)]
struct BatchedCircle {
    center: Point,
    r_px: f64,
    width_px: f64,
}

#[derive(Default)]
struct OpaqueCircleBatch {
    key: Option<(Rgba8, Rgba8, ClipRectPx)>,
    circles: Vec<BatchedCircle>,
    outer: BezPath,
    inner: BezPath,
    seen_half_px: std::collections::HashSet<(i32, i32)>,
}

impl OpaqueCircleBatch {
    fn can_append(&self, fill_color: Rgba8, stroke_color: Rgba8, clip: ClipRectPx) -> bool {
        match self.key {
            None => true,
            Some((fc, sc, cl)) => fc == fill_color && sc == stroke_color && clip_rect_eq(cl, clip),
        }
    }

    fn push(&mut self, fill_color: Rgba8, stroke_color: Rgba8, clip: ClipRectPx, center: Point, r_px: f64, width_px: f64) {
        self.key = Some((fill_color, stroke_color, clip));
        if r_px <= 5.0 {
            #[allow(clippy::cast_possible_truncation)]
            let qx = (center.x * 2.0).round().clamp_or_lo(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
            #[allow(clippy::cast_possible_truncation)]
            let qy = (center.y * 2.0).round().clamp_or_lo(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
            if !self.seen_half_px.insert((qx, qy)) {
                return;
            }
        }
        self.circles.push(BatchedCircle { center, r_px, width_px });
    }

    fn flush(&mut self, ctx: &mut RenderContext, active_vello_clip: &mut Option<ClipRectPx>, canvas_clip: ClipRectPx) {
        let Some((fill_color, stroke_color, clip)) = self.key.take() else {
            return;
        };
        self.seen_half_px.clear();
        if self.circles.is_empty() {
            return;
        }
        sync_vello_clip(ctx, active_vello_clip, clip, canvas_clip);
        if self.circles.len() >= 8 && self.try_flush_stamped_pixmap(ctx, fill_color, stroke_color, clip) {
            self.circles.clear();
            return;
        }
        self.outer.truncate(0);
        self.inner.truncate(0);
        for c in &self.circles {
            let half_w = 0.5 * c.width_px;
            append_circle_to(c.center, c.r_px + half_w, &mut self.outer);
            if fill_color != stroke_color {
                let inner_r = c.r_px - half_w;
                if inner_r > 0.05 {
                    append_circle_to(c.center, inner_r, &mut self.inner);
                }
            }
        }
        self.circles.clear();
        if self.outer.is_empty() {
            return;
        }
        ctx.set_transform(Affine::IDENTITY);
        ctx.set_fill_rule(Fill::NonZero);
        ctx.set_paint(rgba8_to_vello_color(stroke_color));
        ctx.fill_path(&self.outer);
        if !self.inner.is_empty() {
            ctx.set_paint(rgba8_to_vello_color(fill_color));
            ctx.fill_path(&self.inner);
        }
        self.outer.truncate(0);
        self.inner.truncate(0);
    }

    /// Rasterize a dense batch of tiny opaque circles (`r <= 6 px`) directly into a tight
    /// bounding-box `Pixmap` and emit it as a single `vello_cpu` image rect (preserving exact
    /// z-order and clipping while avoiding thousands of per-dot vector paths).
    fn try_flush_stamped_pixmap(&self, ctx: &mut RenderContext, fill_color: Rgba8, stroke_color: Rgba8, clip: ClipRectPx) -> bool {
        if self.circles.iter().any(|c| c.r_px > 6.0) {
            return false;
        }
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for c in &self.circles {
            let pad = c.r_px + 0.5 * c.width_px + 1.5;
            min_x = min_x.min(c.center.x - pad);
            min_y = min_y.min(c.center.y - pad);
            max_x = max_x.max(c.center.x + pad);
            max_y = max_y.max(c.center.y + pad);
        }
        let x0 = min_x.max(clip.min_x).floor();
        let y0 = min_y.max(clip.min_y).floor();
        let x1 = max_x.min(clip.max_x).ceil();
        let y1 = max_y.min(clip.max_y).ceil();
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() || x1 <= x0 || y1 <= y0 {
            return true;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (bw_u32, bh_u32) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let (Ok(bw), Ok(bh)) = (u16::try_from(bw_u32), u16::try_from(bh_u32)) else {
            return false;
        };
        let Some(pixel_count) = usize::from(bw).checked_mul(usize::from(bh)) else {
            return false;
        };
        if pixel_count == 0 || pixel_count > 1_000_000 {
            return false;
        }

        let mut pixmap = Pixmap::new(bw, bh);
        let pixels = pixmap.data_mut();
        let bw_usize = usize::from(bw);
        let bh_usize = usize::from(bh);
        let same_color = fill_color == stroke_color;
        let (sr, sg, sb) = (f64::from(stroke_color.r), f64::from(stroke_color.g), f64::from(stroke_color.b));
        let (fr, fg, fb) = (f64::from(fill_color.r), f64::from(fill_color.g), f64::from(fill_color.b));

        // Cache a single pre-rasterized stamp keyed by quantized (r_px, width_px) so dense
        // uniform-radius scatter clouds compute `sqrt` once per batch instead of once per dot.
        let mut cached_stamp: Option<(u32, u32, usize, Vec<PremulRgba8>)> = None;

        for c in &self.circles {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let rq = (c.r_px * 16.0).round().max(0.0) as u32;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let wq = (c.width_px * 16.0).round().max(0.0) as u32;

            let needs_rebuild = cached_stamp.as_ref().is_none_or(|&(cr, cw, _, _)| cr != rq || cw != wq);
            if needs_rebuild {
                let half_w = 0.5 * c.width_px;
                let r_out = c.r_px + half_w;
                let r_in = (c.r_px - half_w).max(0.0);
                let outer_lim = r_out + 0.5;
                let outer_lim_sq = outer_lim * outer_lim;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let rad = outer_lim.ceil() as usize;
                let side = rad * 2 + 1;
                let center_f = rad as f64;
                let mut stamp = vec![PremulRgba8 { r: 0, g: 0, b: 0, a: 0 }; side * side];
                for sy in 0..side {
                    let dy = sy as f64 - center_f;
                    let dy2 = dy * dy;
                    let srow = sy * side;
                    for sx in 0..side {
                        let dx = sx as f64 - center_f;
                        let d2 = dx * dx + dy2;
                        if d2 >= outer_lim_sq {
                            continue;
                        }
                        let d = d2.sqrt();
                        let cov_out = (outer_lim - d).clamp_or_lo(0.0, 1.0);
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let sa = (cov_out * 255.0).round() as u8;
                        if sa == 0 {
                            continue;
                        }
                        let (cr, cg, cb) = if same_color || r_in <= 0.05 {
                            (sr, sg, sb)
                        } else {
                            let cov_in = (r_in + 0.5 - d).clamp_or_lo(0.0, 1.0);
                            (sr + (fr - sr) * cov_in, sg + (fg - sg) * cov_in, sb + (fb - sb) * cov_in)
                        };
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        if let Some(cell) = stamp.get_mut(srow + sx) {
                            *cell = PremulRgba8 {
                                r: (cr * cov_out).round().clamp_or_lo(0.0, 255.0) as u8,
                                g: (cg * cov_out).round().clamp_or_lo(0.0, 255.0) as u8,
                                b: (cb * cov_out).round().clamp_or_lo(0.0, 255.0) as u8,
                                a: sa,
                            };
                        }
                    }
                }
                cached_stamp = Some((rq, wq, rad, stamp));
            }

            let Some(&(_, _, rad, ref stamp)) = cached_stamp.as_ref() else {
                continue;
            };
            let side = rad * 2 + 1;
            #[allow(clippy::cast_possible_truncation)]
            let cx_i = (c.center.x - x0 - 0.5).round() as isize;
            #[allow(clippy::cast_possible_truncation)]
            let cy_i = (c.center.y - y0 - 0.5).round() as isize;
            let rad_i = rad as isize;
            let dst_x0 = cx_i - rad_i;
            let dst_y0 = cy_i - rad_i;
            let sx_start = (-dst_x0).max(0) as usize;
            let sy_start = (-dst_y0).max(0) as usize;
            let sx_end = ((bw_usize as isize) - dst_x0).max(0).min(side as isize) as usize;
            let sy_end = ((bh_usize as isize) - dst_y0).max(0).min(side as isize) as usize;
            if sx_start >= sx_end || sy_start >= sy_end {
                continue;
            }
            for sy in sy_start..sy_end {
                let py = (dst_y0 + sy as isize) as usize;
                let dst_row = py * bw_usize;
                let src_row = sy * side;
                for sx in sx_start..sx_end {
                    let Some(&src) = stamp.get(src_row + sx) else { continue };
                    if src.a == 0 {
                        continue;
                    }
                    let px = (dst_x0 + sx as isize) as usize;
                    if let Some(dst) = pixels.get_mut(dst_row + px) {
                        *dst = blend_premul_over(src, *dst);
                    }
                }
            }
        }

        ctx.set_transform(Affine::IDENTITY);
        ctx.set_paint_transform(Affine::translate((x0, y0)));
        ctx.set_fill_rule(Fill::NonZero);
        ctx.set_paint(Image {
            image: ImageSource::Pixmap(Arc::new(pixmap)),
            sampler: ImageSampler { x_extend: Extend::Pad, y_extend: Extend::Pad, quality: ImageQuality::Low, alpha: 1.0 },
        });
        ctx.fill_rect(&Rect::new(x0, y0, x1, y1));
        ctx.reset_paint_transform();
        true
    }
}

#[inline]
#[allow(clippy::cast_possible_truncation)]
fn blend_premul_over(src: PremulRgba8, dst: PremulRgba8) -> PremulRgba8 {
    if src.a == u8::MAX || dst.a == 0 {
        return src;
    }
    let inv = 255u16 - u16::from(src.a);
    let mix = |s: u8, d: u8| -> u8 { (u16::from(s) + (u16::from(d) * inv + 127) / 255).min(255) as u8 };
    PremulRgba8 { r: mix(src.r, dst.r), g: mix(src.g, dst.g), b: mix(src.b, dst.b), a: mix(src.a, dst.a) }
}

#[allow(clippy::too_many_arguments)]
fn draw_path(
    ctx: &mut RenderContext,
    path: &Path2D,
    fill: Option<FillPaint>,
    stroke: Option<StrokePaint>,
    view: Affine,
    stroke_scale: f64,
    clip: ClipRectPx,
    raw_bounds_px: Option<ClipRectPx>,
    scratch_bez: &mut BezPath,
) {
    let needs_fill = fill.is_some_and(|f| f.color.a > 0);
    let needs_stroke = stroke.is_some_and(|s| s.color.a > 0 && s.width_pt.is_finite() && s.width_pt > 0.0);
    if !needs_fill && !needs_stroke {
        return;
    }

    ctx.set_transform(Affine::IDENTITY);

    // For long open stroke-only solid polylines that extend outside the expanded clip rect,
    // clip the point run analytically before building `BezPath` so off-clip segments never reach
    // `vello_cpu` stroke expansion.
    let mut clipped_long_polyline = false;
    if !needs_fill
        && let Some(sp) = stroke
        && sp.color.a > 0
        && sp.width_pt.is_finite()
        && sp.width_pt > 0.0
        && sp.dash.dash_multipliers().is_empty()
        && path.commands.len() >= 16
        && !path_has_curves(path)
        && !path_has_close(path)
    {
        let width_px = (sp.width_pt * stroke_scale).max(0.5);
        let margin = (MITER_LIMIT * 0.5 * width_px).max(width_px) + 2.0;
        let expanded_clip = clip.expand(margin);
        let fully_inside = raw_bounds_px.is_some_and(|b| expanded_clip.contains_rect(b));
        if !fully_inside {
            fill_clipped_polyline_px_into(path, view, expanded_clip, scratch_bez);
            if scratch_bez.is_empty() {
                return;
            }
            clipped_long_polyline = true;
        }
    }

    let snapped_w_opt = if clipped_long_polyline {
        None
    } else {
        stroke.and_then(|sp| {
            if sp.color.a == 0 || !sp.width_pt.is_finite() || sp.width_pt <= 0.0 || !sp.dash.dash_multipliers().is_empty() {
                return None;
            }
            let snapped_w = snap_ortho_stroke_width_px((sp.width_pt * stroke_scale).max(0.5));
            try_snap_orthogonal_bezpath_into(path, view, snapped_w, sp.cap, scratch_bez).then_some(snapped_w)
        })
    };

    let has_bez = if clipped_long_polyline || snapped_w_opt.is_some() {
        true
    } else if needs_fill || stroke.is_some_and(|s| s.dash.dash_multipliers().is_empty() || path_has_curves(path)) {
        fill_bezpath_px_into(path, view, scratch_bez);
        true
    } else {
        false
    };

    if let Some(fill_paint) = fill
        && fill_paint.color.a > 0
        && has_bez
    {
        ctx.set_fill_rule(match fill_paint.fill_rule {
            FillRule::NonZero => Fill::NonZero,
            FillRule::EvenOdd => Fill::EvenOdd,
        });
        ctx.set_paint(rgba8_to_vello_color(fill_paint.color));
        ctx.fill_path(scratch_bez);
    }

    if let Some(sp) = stroke
        && sp.color.a > 0
        && sp.width_pt.is_finite()
        && sp.width_pt > 0.0
    {
        let width_px = snapped_w_opt.unwrap_or_else(|| (sp.width_pt * stroke_scale).max(0.5));
        let mults = sp.dash.dash_multipliers();
        let base_stroke = Stroke::new(width_px).with_caps(map_cap(sp.cap)).with_join(map_join(sp.join)).with_miter_limit(MITER_LIMIT);
        ctx.set_paint(rgba8_to_vello_color(sp.color));

        if mults.is_empty() {
            if has_bez {
                ctx.set_stroke(base_stroke);
                ctx.stroke_path(scratch_bez);
            }
        } else if !path_has_curves(path) {
            // Clip straight dashed polylines analytically against the expanded clip rectangle so
            // huge off-canvas lines preserve exact dash phase in O(1) time. Dense polylines are
            // stroked in batches of MAX_DASHES_PER_BATCH dashes, so the whole line is drawn.
            let margin = (MITER_LIMIT * 0.5 * width_px).max(width_px) + 2.0;
            let dash_clip = clip.expand(margin);
            ctx.set_stroke(base_stroke);
            build_clipped_dashed_polyline(path, view, width_px, mults, dash_clip, &mut |batch| ctx.stroke_path(batch));
        } else if has_bez {
            let pattern: Vec<f64> = mults.iter().map(|&m| (m * width_px).max(0.25)).collect();
            ctx.set_stroke(base_stroke.with_dashes(0.0, pattern));
            ctx.stroke_path(scratch_bez);
        }
    }
}

fn draw_text(
    ctx: &mut RenderContext,
    text: &PositionedText,
    view: Affine,
    typography: &ExportTypography,
    mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) {
    if !text.font_size_pt.is_finite() || text.font_size_pt <= 0.0 || !text.anchor_pt.x.is_finite() || !text.anchor_pt.y.is_finite() {
        return;
    }
    let lines = split_rich_text_lines(&text.rich);
    if lines.is_empty() {
        return;
    }

    let line_step = text.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
    let angle_deg = if text.rotation_deg.is_finite() { text.rotation_deg } else { 0.0 };
    let (sin_a, cos_a) = angle_deg.to_radians().sin_cos();

    ctx.set_transform(Affine::IDENTITY);
    ctx.set_fill_rule(Fill::NonZero);

    let mut glyph_path = BezPath::new();

    for (line_idx, line) in lines.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let y_line = (line_idx as f64) * line_step;
        let outlines = outline_rich_text_rotated_with_typography(line, 0.0, 0.0, text.font_size_pt, angle_deg, typography, fallbacks.as_deref_mut());
        if outlines.is_empty() {
            continue;
        }

        let total_advance: f64 = outlines.iter().map(|g| if g.advance_x_pt.is_finite() { g.advance_x_pt } else { 0.0 }).sum();
        let anchor_dx = text.anchor.horizontal_offset_pt(total_advance);
        let tx_pt = text.anchor_pt.x + anchor_dx * cos_a - y_line * sin_a;
        let ty_pt = text.anchor_pt.y + anchor_dx * sin_a + y_line * cos_a;

        for glyph in &outlines {
            if glyph.commands.is_empty() {
                continue;
            }
            let color = glyph.color.unwrap_or(text.color);
            if color.a == 0 {
                continue;
            }
            glyph_path.truncate(0);
            if build_glyph_bezpath(&glyph.commands, tx_pt, ty_pt, view, &mut glyph_path) && !glyph_path.is_empty() {
                ctx.set_paint(rgba8_to_vello_color(color));
                ctx.fill_path(&glyph_path);
            }
        }
    }
}

fn build_glyph_bezpath(cmds: &[GlyphOutlineCmd], tx_pt: f64, ty_pt: f64, view: Affine, out: &mut BezPath) -> bool {
    let map = |x_pt: f64, y_pt: f64| -> Option<Point> {
        let pt = map_pt_affine(view, x_pt + tx_pt, y_pt + ty_pt)?;
        (pt.x.abs() <= MAX_GLYPH_COORD_PX && pt.y.abs() <= MAX_GLYPH_COORD_PX).then_some(pt)
    };

    let mut has_current = false;
    for cmd in cmds {
        match *cmd {
            GlyphOutlineCmd::MoveTo { x_pt, y_pt } => {
                let Some(p) = map(x_pt, y_pt) else {
                    return false;
                };
                out.move_to(p);
                has_current = true;
            }
            GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                let Some(p) = map(x_pt, y_pt) else {
                    return false;
                };
                if has_current {
                    out.line_to(p);
                } else {
                    out.move_to(p);
                    has_current = true;
                }
            }
            GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                let (Some(c), Some(p)) = (map(cx_pt, cy_pt), map(x_pt, y_pt)) else {
                    return false;
                };
                if !has_current {
                    out.move_to(c);
                    has_current = true;
                }
                out.quad_to(c, p);
            }
            GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                let (Some(c1), Some(c2), Some(p)) = (map(c1x_pt, c1y_pt), map(c2x_pt, c2y_pt), map(x_pt, y_pt)) else {
                    return false;
                };
                if !has_current {
                    out.move_to(c1);
                    has_current = true;
                }
                out.curve_to(c1, c2, p);
            }
            GlyphOutlineCmd::Close => {
                if has_current {
                    out.close_path();
                    has_current = false;
                }
            }
        }
    }
    true
}

fn draw_raster_image(ctx: &mut RenderContext, prim: &SceneRasterImage, view: Affine) {
    let (src_w, src_h) = prim.pixel_size;
    let Some(expected_len) = (src_w as usize).checked_mul(src_h as usize).and_then(|p| p.checked_mul(4)) else {
        return;
    };
    let (Ok(w_u16), Ok(h_u16)) = (u16::try_from(src_w), u16::try_from(src_h)) else {
        return;
    };
    if src_w == 0
        || src_h == 0
        || prim.rgba.len() != expected_len
        || !prim.rotation_deg.is_finite()
        || !prim.bounds_pt.width.is_finite()
        || !prim.bounds_pt.height.is_finite()
        || prim.bounds_pt.width <= 0.0
        || prim.bounds_pt.height <= 0.0
    {
        return;
    }

    let bounds = prim.bounds_pt;
    let Some(vis_doc) = prim.crop.visible_rect(curvebook_doc::RectPt::from(bounds)) else {
        return;
    };
    let vis = RectPt::from(vis_doc);
    if vis.width <= 0.0 || vis.height <= 0.0 {
        return;
    }

    let pixmap = Pixmap::from_parts(prim.rgba.clone(), w_u16, h_u16, PixelMetadata::new(ImageAlphaType::Alpha, true));

    let cx = bounds.x + 0.5 * bounds.width;
    let cy = bounds.y + 0.5 * bounds.height;
    let world_from_doc = view * Affine::translate((cx, cy)) * Affine::rotate(prim.rotation_deg.to_radians()) * Affine::translate((-cx, -cy));
    let doc_from_src_px =
        Affine::translate((bounds.x, bounds.y)) * Affine::scale_non_uniform(bounds.width / f64::from(src_w), bounds.height / f64::from(src_h));

    ctx.set_transform(world_from_doc);
    ctx.set_paint_transform(doc_from_src_px);
    ctx.set_fill_rule(Fill::NonZero);
    ctx.set_paint(Image {
        image: ImageSource::Pixmap(Arc::new(pixmap)),
        sampler: ImageSampler { x_extend: Extend::Pad, y_extend: Extend::Pad, quality: ImageQuality::Medium, alpha: 1.0 },
    });
    ctx.fill_rect(&Rect::new(vis.x, vis.y, vis.right(), vis.bottom()));
    ctx.reset_paint_transform();
    ctx.reset_transform();
}

#[derive(Clone, Copy)]
enum ClipEdge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy)]
struct ClippedSegment {
    start: PointPx,
    end: PointPx,
    entered: bool,
    exited: bool,
    skip_start: f64,
    skip_end: f64,
}

fn point_on_clip_edge(a: PointPx, dx: f64, dy: f64, edge: ClipEdge, rect: ClipRectPx) -> PointPx {
    match edge {
        ClipEdge::Left => {
            let t = (rect.min_x - a.x) / dx;
            PointPx::new(rect.min_x, (a.y + t * dy).clamp_or_lo(rect.min_y, rect.max_y))
        }
        ClipEdge::Right => {
            let t = (rect.max_x - a.x) / dx;
            PointPx::new(rect.max_x, (a.y + t * dy).clamp_or_lo(rect.min_y, rect.max_y))
        }
        ClipEdge::Top => {
            let t = (rect.min_y - a.y) / dy;
            PointPx::new((a.x + t * dx).clamp_or_lo(rect.min_x, rect.max_x), rect.min_y)
        }
        ClipEdge::Bottom => {
            let t = (rect.max_y - a.y) / dy;
            PointPx::new((a.x + t * dx).clamp_or_lo(rect.min_x, rect.max_x), rect.max_y)
        }
    }
}

fn clip_axis_aligned_1d(a0: f64, b0: f64, lo: f64, hi: f64) -> Option<(f64, f64, bool, bool)> {
    if a0 < b0 {
        let c0 = a0.max(lo);
        let c1 = b0.min(hi);
        if c1 - c0 <= 1e-6 {
            return None;
        }
        Some((c0, c1, c0 > a0, c1 < b0))
    } else if a0 > b0 {
        let c0 = a0.min(hi);
        let c1 = b0.max(lo);
        if c0 - c1 <= 1e-6 {
            return None;
        }
        Some((c0, c1, c0 < a0, c1 > b0))
    } else {
        None
    }
}

/// Clip segment `(a, b)` against `rect` cleanly even at extreme coordinate magnitudes.
fn clip_segment_to_rect(a: PointPx, b: PointPx, rect: ClipRectPx) -> Option<ClippedSegment> {
    if rect.is_empty() || !a.is_finite() || !b.is_finite() {
        return None;
    }
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    if !dx.is_finite() || !dy.is_finite() {
        return None;
    }
    if dy == 0.0 {
        if a.y < rect.min_y || a.y > rect.max_y {
            return None;
        }
        let (x0, x1, entered, exited) = clip_axis_aligned_1d(a.x, b.x, rect.min_x, rect.max_x)?;
        return Some(ClippedSegment {
            start: PointPx::new(x0, a.y),
            end: PointPx::new(x1, a.y),
            entered,
            exited,
            skip_start: (x0 - a.x).abs(),
            skip_end: (b.x - x1).abs(),
        });
    }
    if dx == 0.0 {
        if a.x < rect.min_x || a.x > rect.max_x {
            return None;
        }
        let (y0, y1, entered, exited) = clip_axis_aligned_1d(a.y, b.y, rect.min_y, rect.max_y)?;
        return Some(ClippedSegment {
            start: PointPx::new(a.x, y0),
            end: PointPx::new(a.x, y1),
            entered,
            exited,
            skip_start: (y0 - a.y).abs(),
            skip_end: (b.y - y1).abs(),
        });
    }

    let checks = [
        (-dx, a.x - rect.min_x, ClipEdge::Left),
        (dx, rect.max_x - a.x, ClipEdge::Right),
        (-dy, a.y - rect.min_y, ClipEdge::Top),
        (dy, rect.max_y - a.y, ClipEdge::Bottom),
    ];
    let mut t0 = 0.0f64;
    let mut t1 = 1.0f64;
    let mut enter_edge: Option<ClipEdge> = None;
    let mut exit_edge: Option<ClipEdge> = None;

    for (p, q, edge) in checks {
        let r = q / p;
        if !r.is_finite() {
            return None;
        }
        if p < 0.0 {
            if r > t0 {
                t0 = r;
                enter_edge = Some(edge);
            }
        } else if r < t1 {
            t1 = r;
            exit_edge = Some(edge);
        }
    }

    if t0 - t1 > 1e-12 || t1 < 0.0 || t0 > 1.0 {
        return None;
    }

    let start = match enter_edge {
        Some(edge) => point_on_clip_edge(a, dx, dy, edge, rect),
        None => a,
    };
    let end = match exit_edge {
        Some(edge) => point_on_clip_edge(a, dx, dy, edge, rect),
        None => b,
    };
    if (end.x - start.x).hypot(end.y - start.y) <= 1e-6 {
        return None;
    }

    Some(ClippedSegment {
        start,
        end,
        entered: enter_edge.is_some(),
        exited: exit_edge.is_some(),
        skip_start: (start.x - a.x).hypot(start.y - a.y),
        skip_end: (b.x - end.x).hypot(b.y - end.y),
    })
}

/// Advance dash phase analytically modulo `period` without stepping individual dashes.
pub(super) fn advance_dash_state(pattern: &[f64], period: f64, pat_idx: &mut usize, pat_rem: &mut f64, advance_len: f64) {
    if period <= 0.0 || !period.is_finite() || !advance_len.is_finite() || advance_len <= 0.0 || pattern.is_empty() {
        return;
    }
    let mut cur_phase = 0.0f64;
    for (i, &seg) in pattern.iter().enumerate() {
        match i.cmp(pat_idx) {
            std::cmp::Ordering::Less => cur_phase += seg,
            std::cmp::Ordering::Equal => {
                cur_phase += (seg - *pat_rem).max(0.0);
                break;
            }
            std::cmp::Ordering::Greater => break,
        }
    }
    let mut phase = (cur_phase + (advance_len % period)) % period;
    if !phase.is_finite() || phase < 0.0 || phase >= period {
        phase = 0.0;
    }
    for (i, &seg) in pattern.iter().enumerate() {
        if phase < seg - 1e-9 {
            *pat_idx = i;
            *pat_rem = (seg - phase).max(0.0);
            return;
        }
        phase = (phase - seg).max(0.0);
    }
    *pat_idx = 0;
    *pat_rem = pattern.first().copied().unwrap_or(0.25);
}

/// Dash the straight polyline `path` by hand, clipped to `clip`, and hand the dashes to `emit`
/// in batches of at most [`MAX_DASHES_PER_BATCH`]. Every visible dash is emitted (CB-1132).
fn build_clipped_dashed_polyline(path: &Path2D, view: Affine, width_px: f64, mults: &[f64], clip: ClipRectPx, emit: &mut dyn FnMut(&BezPath)) {
    let pattern: Vec<f64> = mults.iter().map(|&m| (m * width_px).max(0.25)).collect();
    let period: f64 = pattern.iter().copied().sum();
    if pattern.is_empty() || !period.is_finite() || period <= 0.0 {
        return;
    }

    let mut out = DashBatch { path: BezPath::new(), dashes: 0, emit };
    let mut subpaths: Vec<(Vec<PointPx>, bool)> = Vec::new();
    let mut current: Vec<PointPx> = Vec::new();

    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if current.len() >= 2 {
                    subpaths.push((std::mem::take(&mut current), false));
                } else {
                    current.clear();
                }
                if let Some(pt) = map_pt_affine(view, p.x, p.y) {
                    current.push(PointPx::new(pt.x, pt.y));
                }
            }
            PathCmd::LineTo(p) => {
                if let Some(pt) = map_pt_affine(view, p.x, p.y) {
                    current.push(PointPx::new(pt.x, pt.y));
                }
            }
            PathCmd::Close => {
                if current.len() >= 2 {
                    subpaths.push((std::mem::take(&mut current), true));
                } else {
                    current.clear();
                }
            }
            PathCmd::QuadTo { .. } | PathCmd::CubicTo { .. } => {}
        }
    }
    if current.len() >= 2 {
        subpaths.push((current, false));
    }

    let mut dash_pts: Vec<PointPx> = Vec::new();

    for (points, closed) in subpaths {
        let mut pat_idx = 0usize;
        let mut pat_rem = pattern.first().copied().unwrap_or(width_px);
        dash_pts.clear();
        let seg_count = if closed { points.len() } else { points.len().saturating_sub(1) };

        for i in 0..seg_count {
            let Some(&a) = points.get(i) else {
                continue;
            };
            let Some(&b) = points.get((i + 1) % points.len()) else {
                continue;
            };
            let seg_len = (b.x - a.x).hypot(b.y - a.y);
            if !seg_len.is_finite() || seg_len <= 1e-9 {
                continue;
            }
            let Some(clipped) = clip_segment_to_rect(a, b, clip) else {
                flush_dash_pts(&mut dash_pts, &mut out);
                advance_dash_state(&pattern, period, &mut pat_idx, &mut pat_rem, seg_len);
                continue;
            };
            let vdx = clipped.end.x - clipped.start.x;
            let vdy = clipped.end.y - clipped.start.y;
            let vis_len = vdx.hypot(vdy);
            if !vis_len.is_finite() || vis_len <= 1e-9 {
                flush_dash_pts(&mut dash_pts, &mut out);
                advance_dash_state(&pattern, period, &mut pat_idx, &mut pat_rem, seg_len);
                continue;
            }
            let dir_x = vdx / vis_len;
            let dir_y = vdy / vis_len;

            if clipped.entered {
                flush_dash_pts(&mut dash_pts, &mut out);
                advance_dash_state(&pattern, period, &mut pat_idx, &mut pat_rem, clipped.skip_start);
            }

            let mut u = 0.0f64;
            while u < vis_len - 1e-9 {
                let take = (vis_len - u).min(pat_rem);
                let next_u = u + take;
                if next_u <= u {
                    break;
                }
                let p_start = PointPx::new(clipped.start.x + dir_x * u, clipped.start.y + dir_y * u);
                let p_end = PointPx::new(clipped.start.x + dir_x * next_u, clipped.start.y + dir_y * next_u);
                if pat_idx.is_multiple_of(2) {
                    if dash_pts.is_empty() {
                        dash_pts.push(p_start);
                    }
                    dash_pts.push(p_end);
                }
                u = next_u;
                pat_rem -= take;
                if pat_rem <= 1e-9 {
                    if pat_idx.is_multiple_of(2) {
                        flush_dash_pts(&mut dash_pts, &mut out);
                    }
                    pat_idx = (pat_idx + 1) % pattern.len();
                    pat_rem = pattern.get(pat_idx).copied().unwrap_or(width_px);
                }
            }

            if clipped.exited {
                flush_dash_pts(&mut dash_pts, &mut out);
                advance_dash_state(&pattern, period, &mut pat_idx, &mut pat_rem, clipped.skip_end);
            }
        }

        flush_dash_pts(&mut dash_pts, &mut out);
    }

    out.finish();
}

/// Dashes collected for one stroke call; counts emitted dashes ("on" runs), not per-vertex pieces.
struct DashBatch<'a> {
    path: BezPath,
    dashes: usize,
    emit: &'a mut dyn FnMut(&BezPath),
}

impl DashBatch<'_> {
    fn finish(&mut self) {
        if !self.path.is_empty() {
            (self.emit)(&self.path);
        }
        self.path.truncate(0);
        self.dashes = 0;
    }
}

fn flush_dash_pts(dash_pts: &mut Vec<PointPx>, out: &mut DashBatch<'_>) {
    if let Some(&first) = dash_pts.first()
        && dash_pts.len() >= 2
    {
        out.path.move_to(Point::new(first.x, first.y));
        for &pt in dash_pts.iter().skip(1) {
            out.path.line_to(Point::new(pt.x, pt.y));
        }
        out.dashes += 1;
        if out.dashes >= MAX_DASHES_PER_BATCH {
            out.finish();
        }
    }
    dash_pts.clear();
}
