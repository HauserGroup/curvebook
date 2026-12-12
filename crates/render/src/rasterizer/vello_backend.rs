//! Deterministic single-threaded `vello_cpu` (`u8_pipeline`) rasterization backend for
//! [`curvebook_chart::ChartScene`].

use std::sync::Arc;

use curvebook_chart::{
    ChartScene, FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{CanvasPreviewFilter, Rgba8};
use curvebook_text::metrics::split_rich_text_lines;
use curvebook_text::{ExportFallbackEvent, ExportTypography, GlyphOutlineCmd, RICH_TEXT_LINE_HEIGHT_MULT, outline_rich_text_rotated_with_typography};
use vello_cpu::color::{AlphaColor, PremulRgba8, Srgb};
use vello_cpu::kurbo::{Affine, BezPath, Cap, Join, Point, Rect, Stroke};
use vello_cpu::peniko::{Extend, Fill, ImageQuality, ImageSampler};
use vello_cpu::{
    CompositeMode, Image, ImageSource, Level, PixelFormat, Pixmap, RasterizerSettings, RenderContext, RenderMode, RenderSettings, Resources,
};

use crate::RenderTargetSpec;

use super::{ClipRectPx, RasterImage, RenderError, RenderOptions, apply_canvas_preview_filter, initial_background_fill, validate_raster_target_dims};

const MITER_LIMIT: f64 = 4.0;
const MAX_DASH_SEGMENTS: usize = 65_536;
const MAX_GLYPH_COORD_PX: f64 = 1.0e6;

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

    let start_idx = usize::from(skip_first_bg);
    for prim in scene.primitives.iter().skip(start_idx) {
        let active_clip = clip_stack.last().copied().unwrap_or(canvas_clip);
        match prim {
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                let effective_clip = resolve_effective_clip(active_clip, *clip, view);
                if !effective_clip.is_empty() && !path.is_empty() {
                    draw_path(&mut ctx, path, *fill, *stroke, view, stroke_scale, effective_clip, canvas_clip);
                }
            }
            ScenePrimitive::Text(text) => {
                if !active_clip.is_empty() {
                    draw_text(&mut ctx, text, view, active_clip, canvas_clip, typography, fallbacks.as_deref_mut());
                }
            }
            ScenePrimitive::RasterImage(raster) => {
                let effective_clip = resolve_effective_clip(active_clip, raster.clip, view);
                if !effective_clip.is_empty() {
                    draw_raster_image(&mut ctx, raster, view, effective_clip, canvas_clip);
                }
            }
            ScenePrimitive::PushClip { rect } => {
                let next = match clip_rect_from_pt_affine(*rect, view) {
                    Some(local) => active_clip.intersect(local),
                    None => ClipRectPx::empty(),
                };
                clip_stack.push(next);
            }
            ScenePrimitive::PopClip => {
                if clip_stack.len() > 1 {
                    let _ = clip_stack.pop();
                }
            }
        }
    }

    ctx.flush();

    let mut pixmap = Pixmap::new(width_u16, height_u16);
    let raster_settings = RasterizerSettings {
        render_mode: RenderMode::OptimizeSpeed,
        composite_mode: CompositeMode::Replace,
        pixel_format: PixelFormat::Rgba8,
        offset: (0, 0),
    };
    ctx.render_with(&mut pixmap, &mut resources, raster_settings);

    let mut rgba = Vec::new();
    rgba.try_reserve_exact(byte_len).map_err(|err| RenderError::InvalidTarget {
        message: format!("failed to reserve {byte_len} bytes for raster image ({width_px}x{height_px}): {err}"),
    })?;
    for &px in pixmap.data() {
        rgba.extend_from_slice(&unpremultiply_pixel(px));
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

fn push_clip_rect(ctx: &mut RenderContext, clip: ClipRectPx, canvas_clip: ClipRectPx) -> bool {
    if !needs_clip_rect(clip, canvas_clip) {
        return false;
    }
    let mut rect_path = BezPath::new();
    rect_path.move_to(Point::new(clip.min_x, clip.min_y));
    rect_path.line_to(Point::new(clip.max_x, clip.min_y));
    rect_path.line_to(Point::new(clip.max_x, clip.max_y));
    rect_path.line_to(Point::new(clip.min_x, clip.max_y));
    rect_path.close_path();
    ctx.set_transform(Affine::IDENTITY);
    ctx.set_fill_rule(Fill::NonZero);
    ctx.push_clip_path(&rect_path);
    true
}

fn path_to_bezpath_px(path: &Path2D, view: Affine) -> BezPath {
    let mut bez = BezPath::with_capacity(path.commands.len());
    let mut has_current = false;
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if let Some(pt) = map_pt_affine(view, p.x, p.y) {
                    bez.move_to(pt);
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
                }
            }
            PathCmd::QuadTo { control, to } => {
                if let (Some(c), Some(t)) = (map_pt_affine(view, control.x, control.y), map_pt_affine(view, to.x, to.y)) {
                    if !has_current {
                        bez.move_to(c);
                        has_current = true;
                    }
                    bez.quad_to(c, t);
                }
            }
            PathCmd::CubicTo { c1, c2, to } => {
                if let (Some(p1), Some(p2), Some(t)) =
                    (map_pt_affine(view, c1.x, c1.y), map_pt_affine(view, c2.x, c2.y), map_pt_affine(view, to.x, to.y))
                {
                    if !has_current {
                        bez.move_to(p1);
                        has_current = true;
                    }
                    bez.curve_to(p1, p2, t);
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
    bez
}

fn path_has_curves(path: &Path2D) -> bool {
    path.commands.iter().any(|cmd| matches!(cmd, PathCmd::QuadTo { .. } | PathCmd::CubicTo { .. }))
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

#[allow(clippy::too_many_arguments)]
fn draw_path(
    ctx: &mut RenderContext,
    path: &Path2D,
    fill: Option<FillPaint>,
    stroke: Option<StrokePaint>,
    view: Affine,
    stroke_scale: f64,
    clip: ClipRectPx,
    canvas_clip: ClipRectPx,
) {
    let needs_fill = fill.is_some_and(|f| f.color.a > 0);
    let needs_stroke = stroke.is_some_and(|s| s.color.a > 0 && s.width_pt.is_finite() && s.width_pt > 0.0);
    if !needs_fill && !needs_stroke {
        return;
    }

    let pushed_clip = push_clip_rect(ctx, clip, canvas_clip);
    ctx.set_transform(Affine::IDENTITY);

    let bez = if needs_fill || stroke.is_some_and(|s| s.dash.dash_multipliers().is_empty() || path_has_curves(path)) {
        Some(path_to_bezpath_px(path, view))
    } else {
        None
    };

    if let Some(fill_paint) = fill
        && fill_paint.color.a > 0
        && let Some(ref b) = bez
    {
        ctx.set_fill_rule(match fill_paint.fill_rule {
            FillRule::NonZero => Fill::NonZero,
            FillRule::EvenOdd => Fill::EvenOdd,
        });
        ctx.set_paint(rgba8_to_vello_color(fill_paint.color));
        ctx.fill_path(b);
    }

    if let Some(sp) = stroke
        && sp.color.a > 0
        && sp.width_pt.is_finite()
        && sp.width_pt > 0.0
    {
        let width_px = (sp.width_pt * stroke_scale).max(0.5);
        let mults = sp.dash.dash_multipliers();
        let base_stroke = Stroke::new(width_px).with_caps(map_cap(sp.cap)).with_join(map_join(sp.join)).with_miter_limit(MITER_LIMIT);
        ctx.set_paint(rgba8_to_vello_color(sp.color));

        if mults.is_empty() {
            if let Some(ref b) = bez {
                ctx.set_stroke(base_stroke);
                ctx.stroke_path(b);
            }
        } else if !path_has_curves(path) {
            // Clip straight dashed polylines analytically against the expanded clip rectangle so
            // huge off-canvas lines preserve exact dash phase in O(1) time and dense polylines
            // stay within MAX_DASH_SEGMENTS.
            let margin = (MITER_LIMIT * 0.5 * width_px).max(width_px) + 2.0;
            let dash_clip = clip.expand(margin);
            let dashed_bez = build_clipped_dashed_polyline(path, view, width_px, mults, dash_clip);
            if !dashed_bez.is_empty() {
                ctx.set_stroke(base_stroke);
                ctx.stroke_path(&dashed_bez);
            }
        } else if let Some(ref b) = bez {
            let pattern: Vec<f64> = mults.iter().map(|&m| (m * width_px).max(0.25)).collect();
            ctx.set_stroke(base_stroke.with_dashes(0.0, pattern));
            ctx.stroke_path(b);
        }
    }

    if pushed_clip {
        ctx.pop_clip_path();
    }
}

fn draw_text(
    ctx: &mut RenderContext,
    text: &PositionedText,
    view: Affine,
    clip: ClipRectPx,
    canvas_clip: ClipRectPx,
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

    let pushed_clip = push_clip_rect(ctx, clip, canvas_clip);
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

    if pushed_clip {
        ctx.pop_clip_path();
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

fn draw_raster_image(ctx: &mut RenderContext, prim: &SceneRasterImage, view: Affine, clip: ClipRectPx, canvas_clip: ClipRectPx) {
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

    let mut may_have_transparency = false;
    let mut pixels = Vec::with_capacity((src_w as usize).saturating_mul(src_h as usize));
    for &[r, g, b, a] in prim.rgba.as_chunks::<4>().0 {
        may_have_transparency |= a != u8::MAX;
        pixels.push(premultiply_rgba8(r, g, b, a));
    }
    let pixmap = Pixmap::from_parts_with_opacity(pixels, w_u16, h_u16, may_have_transparency);

    let cx = bounds.x + 0.5 * bounds.width;
    let cy = bounds.y + 0.5 * bounds.height;
    let world_from_doc = view * Affine::translate((cx, cy)) * Affine::rotate(prim.rotation_deg.to_radians()) * Affine::translate((-cx, -cy));
    let doc_from_src_px =
        Affine::translate((bounds.x, bounds.y)) * Affine::scale_non_uniform(bounds.width / f64::from(src_w), bounds.height / f64::from(src_h));

    let pushed_clip = push_clip_rect(ctx, clip, canvas_clip);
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
    if pushed_clip {
        ctx.pop_clip_path();
    }
}

#[inline]
#[allow(clippy::cast_possible_truncation)]
fn premultiply_rgba8(r: u8, g: u8, b: u8, a: u8) -> PremulRgba8 {
    match a {
        0 => PremulRgba8 { r: 0, g: 0, b: 0, a: 0 },
        255 => PremulRgba8 { r, g, b, a: 255 },
        _ => {
            let a16 = u16::from(a);
            let mul = |c: u8| ((u16::from(c) * a16 + 127) / 255) as u8;
            PremulRgba8 { r: mul(r), g: mul(g), b: mul(b), a }
        }
    }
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

fn build_clipped_dashed_polyline(path: &Path2D, view: Affine, width_px: f64, mults: &[f64], clip: ClipRectPx) -> BezPath {
    let pattern: Vec<f64> = mults.iter().map(|&m| (m * width_px).max(0.25)).collect();
    let period: f64 = pattern.iter().copied().sum();
    if pattern.is_empty() || !period.is_finite() || period <= 0.0 {
        return BezPath::new();
    }

    let mut out = BezPath::new();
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

    let mut dash_segments = 0usize;
    let mut dash_pts: Vec<PointPx> = Vec::new();

    for (points, closed) in subpaths {
        if dash_segments >= MAX_DASH_SEGMENTS {
            break;
        }
        let mut pat_idx = 0usize;
        let mut pat_rem = pattern.first().copied().unwrap_or(width_px);
        dash_pts.clear();
        let seg_count = if closed { points.len() } else { points.len().saturating_sub(1) };

        for i in 0..seg_count {
            if dash_segments >= MAX_DASH_SEGMENTS {
                break;
            }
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
                if dash_segments >= MAX_DASH_SEGMENTS {
                    flush_dash_pts(&mut dash_pts, &mut out);
                    return out;
                }
                let take = (vis_len - u).min(pat_rem);
                let next_u = u + take;
                if next_u <= u {
                    break;
                }
                dash_segments += 1;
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

    out
}

fn flush_dash_pts(dash_pts: &mut Vec<PointPx>, out: &mut BezPath) {
    if let Some(&first) = dash_pts.first()
        && dash_pts.len() >= 2
    {
        out.move_to(Point::new(first.x, first.y));
        for &pt in dash_pts.iter().skip(1) {
            out.line_to(Point::new(pt.x, pt.y));
        }
    }
    dash_pts.clear();
}
