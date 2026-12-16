//! Selective per-layer rasterization helper for vector export backends (`curvebook-svg`,
//! `curvebook-pdf`).
//!
//! Rasterizes ONLY the primitives inside a [`RasterLayer`] onto a transparent RGBA buffer at the
//! requested DPI while preserving active clip rectangles, so vector exporters can embed dense
//! scatter layers as a single image while keeping axes, ticks, text, and fitted curves vector.

use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, PositionedText, RasterLayer, RectPt, ScenePrimitive, SceneRasterImage};
use curvebook_doc::{CropInsetsPt, ImageMimeKind, MAX_IMAGE_DIM_PX, MAX_IMAGE_PIXELS};
use curvebook_math::SafeClamp;
use curvebook_text::ExportTypography;

use crate::RenderTargetSpec;
use crate::rasterizer::{MAX_RASTER_DIM_PX, MAX_RASTER_PIXELS, RenderError, RenderOptions, SceneRenderer};

/// A [`RasterLayer`] paired with its rasterized straight-alpha RGBA [`SceneRasterImage`].
#[derive(Debug, Clone)]
pub struct ResolvedRasterLayer {
    /// Inclusive start index in the source [`ChartScene::primitives`].
    pub primitive_start: usize,
    /// Exclusive end index in the source [`ChartScene::primitives`].
    pub primitive_end: usize,
    /// Rendered transparent-background image ready for embedding in PDF or SVG.
    pub image: SceneRasterImage,
}

fn shift_point(p: PointPt, dx: f64, dy: f64) -> PointPt {
    PointPt::new(p.x + dx, p.y + dy)
}

fn shift_rect(r: RectPt, dx: f64, dy: f64) -> RectPt {
    RectPt::new(r.x + dx, r.y + dy, r.width, r.height)
}

fn shift_path(path: &Path2D, dx: f64, dy: f64) -> Path2D {
    let commands = path
        .commands
        .iter()
        .map(|cmd| match *cmd {
            PathCmd::MoveTo(p) => PathCmd::MoveTo(shift_point(p, dx, dy)),
            PathCmd::LineTo(p) => PathCmd::LineTo(shift_point(p, dx, dy)),
            PathCmd::QuadTo { control, to } => PathCmd::QuadTo { control: shift_point(control, dx, dy), to: shift_point(to, dx, dy) },
            PathCmd::CubicTo { c1, c2, to } => {
                PathCmd::CubicTo { c1: shift_point(c1, dx, dy), c2: shift_point(c2, dx, dy), to: shift_point(to, dx, dy) }
            }
            PathCmd::Close => PathCmd::Close,
        })
        .collect();
    Path2D { commands }
}

fn shift_primitive(prim: &ScenePrimitive, dx: f64, dy: f64) -> ScenePrimitive {
    match prim {
        ScenePrimitive::Path { path, fill, stroke, clip } => {
            ScenePrimitive::Path { path: shift_path(path, dx, dy), fill: *fill, stroke: *stroke, clip: clip.map(|r| shift_rect(r, dx, dy)) }
        }
        ScenePrimitive::Text(t) => ScenePrimitive::Text(PositionedText {
            rich: t.rich.clone(),
            anchor_pt: shift_point(t.anchor_pt, dx, dy),
            anchor: t.anchor,
            font_size_pt: t.font_size_pt,
            rotation_deg: t.rotation_deg,
            color: t.color,
        }),
        ScenePrimitive::RasterImage(img) => ScenePrimitive::RasterImage(SceneRasterImage {
            asset_id: img.asset_id.clone(),
            media_type: img.media_type,
            pixel_size: img.pixel_size,
            rgba: img.rgba.clone(),
            bounds_pt: shift_rect(img.bounds_pt, dx, dy),
            crop: img.crop,
            rotation_deg: img.rotation_deg,
            clip: img.clip.map(|r| shift_rect(r, dx, dy)),
        }),
        ScenePrimitive::PushClip { rect } => ScenePrimitive::PushClip { rect: shift_rect(*rect, dx, dy) },
        ScenePrimitive::PopClip => ScenePrimitive::PopClip,
        ScenePrimitive::PushGroup { id } => ScenePrimitive::PushGroup { id: id.clone() },
        ScenePrimitive::PopGroup => ScenePrimitive::PopGroup,
    }
}

fn layer_target_spec(bounds_pt: RectPt, dpi: u16) -> Result<RenderTargetSpec, RenderError> {
    if dpi == 0 {
        return Err(RenderError::InvalidTarget { message: String::from("selective raster layer DPI must be positive") });
    }
    if !bounds_pt.x.is_finite()
        || !bounds_pt.y.is_finite()
        || !bounds_pt.width.is_finite()
        || !bounds_pt.height.is_finite()
        || bounds_pt.width <= 0.0
        || bounds_pt.height <= 0.0
    {
        return Err(RenderError::InvalidTarget { message: String::from("selective raster layer bounds_pt must be finite and positive") });
    }
    let max_dim = f64::from(MAX_IMAGE_DIM_PX.min(MAX_RASTER_DIM_PX));
    let max_pixels = MAX_IMAGE_PIXELS.min(MAX_RASTER_PIXELS);
    let raw_scale = f64::from(dpi) / 72.0;
    #[allow(clippy::cast_precision_loss)]
    let max_area_scale = (max_pixels as f64 / (bounds_pt.width * bounds_pt.height)).sqrt();
    let max_dim_scale = (max_dim / bounds_pt.width).min(max_dim / bounds_pt.height);
    let eff_scale = raw_scale.min(max_dim_scale).min(max_area_scale);
    if !eff_scale.is_finite() || eff_scale <= 0.0 {
        return Err(RenderError::InvalidTarget { message: String::from("selective raster layer scale is invalid") });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let width_px = (bounds_pt.width * eff_scale).round().clamp_or_lo(1.0, max_dim) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let height_px = (bounds_pt.height * eff_scale).round().clamp_or_lo(1.0, max_dim) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let eff_dpi = if (eff_scale - raw_scale).abs() <= 1e-9 { dpi } else { (eff_scale * 72.0).round().clamp_or_lo(1.0, f64::from(u16::MAX)) as u16 };
    Ok(RenderTargetSpec { width_px, height_px, dpi: eff_dpi })
}

fn build_layer_subscene(scene: &ChartScene, layer: &RasterLayer) -> Result<Option<ChartScene>, RenderError> {
    if layer.primitive_start > layer.primitive_end || layer.primitive_end > scene.primitives.len() {
        return Err(RenderError::InvalidTarget {
            message: format!(
                "selective raster layer `{}` range {}..{} out of bounds (scene has {} primitives)",
                layer.id,
                layer.primitive_start,
                layer.primitive_end,
                scene.primitives.len()
            ),
        });
    }
    if layer.primitive_start == layer.primitive_end {
        return Ok(None);
    }

    let b = layer.bounds_pt;
    let dx = -b.x;
    let dy = -b.y;
    let mut sub = ChartScene::new(format!("{}-{}", scene.sheet_id, layer.id), layer.id.clone(), b.width, b.height, None);
    sub.plot_rect_pt = shift_rect(scene.plot_rect_pt, dx, dy);

    let Some(prefix) = scene.primitives.get(..layer.primitive_start) else {
        return Err(RenderError::InvalidTarget { message: String::from("invalid selective raster layer start index") });
    };
    let Some(slice) = scene.primitives.get(layer.primitive_start..layer.primitive_end) else {
        return Err(RenderError::InvalidTarget { message: String::from("invalid selective raster layer slice") });
    };

    let mut active_clips: Vec<RectPt> = Vec::new();
    for prim in prefix {
        match prim {
            ScenePrimitive::PushClip { rect } => active_clips.push(*rect),
            ScenePrimitive::PopClip => {
                let _ = active_clips.pop();
            }
            _ => {}
        }
    }

    let mut open_clips = active_clips.len();
    for clip_rect in active_clips {
        sub.primitives.push(ScenePrimitive::PushClip { rect: shift_rect(clip_rect, dx, dy) });
    }
    for prim in slice {
        match prim {
            ScenePrimitive::PushClip { .. } => open_clips = open_clips.saturating_add(1),
            ScenePrimitive::PopClip => {
                if open_clips == 0 {
                    continue;
                }
                open_clips -= 1;
            }
            _ => {}
        }
        sub.primitives.push(shift_primitive(prim, dx, dy));
    }
    for _ in 0..open_clips {
        sub.primitives.push(ScenePrimitive::PopClip);
    }
    Ok(Some(sub))
}

/// Rasterize a single [`RasterLayer`] from `scene` onto a transparent-background
/// [`SceneRasterImage`] using `renderer` at `override_dpi` (or `layer.dpi` when `None`).
///
/// # Errors
/// Returns [`RenderError`] when layer indices, bounds, or DPI are invalid or exceed raster budgets.
pub fn rasterize_layer_with_renderer(
    renderer: &mut SceneRenderer,
    scene: &ChartScene,
    layer: &RasterLayer,
    override_dpi: Option<u16>,
    typography: &ExportTypography,
) -> Result<Option<SceneRasterImage>, RenderError> {
    let dpi = override_dpi.unwrap_or(layer.dpi);
    let target = layer_target_spec(layer.bounds_pt, dpi)?;
    let Some(sub) = build_layer_subscene(scene, layer)? else {
        return Ok(None);
    };
    let img = renderer.render_scene(&sub, target, RenderOptions { transparent_bg: true, ..RenderOptions::default() }, typography, None)?;
    Ok(Some(SceneRasterImage {
        asset_id: format!("raster-layer-{}", layer.id),
        media_type: ImageMimeKind::Png,
        pixel_size: (img.width_px, img.height_px),
        rgba: img.rgba,
        bounds_pt: layer.bounds_pt,
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: layer.clip,
    }))
}

/// Validate and rasterize every [`RasterLayer`] on `scene` into sorted non-overlapping
/// [`ResolvedRasterLayer`] entries ready for SVG/PDF embedding.
///
/// # Errors
/// Returns [`RenderError`] when `override_dpi == Some(0)`, layer ranges overlap or exceed
/// `scene.primitives.len()`, or rasterization fails.
pub fn resolve_selective_raster_layers(
    scene: &ChartScene,
    override_dpi: Option<u16>,
    typography: &ExportTypography,
) -> Result<Vec<ResolvedRasterLayer>, RenderError> {
    if override_dpi == Some(0) {
        return Err(RenderError::InvalidTarget { message: String::from("selective raster layer DPI must be positive") });
    }
    if scene.raster_layers.is_empty() {
        return Ok(Vec::new());
    }

    let mut ordered: Vec<&RasterLayer> = scene.raster_layers.iter().collect();
    ordered.sort_by_key(|l| (l.primitive_start, l.primitive_end));

    let mut prev_end = 0_usize;
    for layer in &ordered {
        if layer.primitive_start < prev_end {
            return Err(RenderError::InvalidTarget {
                message: format!("overlapping selective raster layer `{}` at {}", layer.id, layer.primitive_start),
            });
        }
        if layer.primitive_start > layer.primitive_end || layer.primitive_end > scene.primitives.len() {
            return Err(RenderError::InvalidTarget {
                message: format!("selective raster layer `{}` range {}..{} out of bounds", layer.id, layer.primitive_start, layer.primitive_end),
            });
        }
        prev_end = layer.primitive_end;
    }

    let mut renderer = SceneRenderer::new();
    let mut out = Vec::with_capacity(ordered.len());
    for layer in ordered {
        if let Some(image) = rasterize_layer_with_renderer(&mut renderer, scene, layer, override_dpi, typography)? {
            out.push(ResolvedRasterLayer { primitive_start: layer.primitive_start, primitive_end: layer.primitive_end, image });
        }
    }
    Ok(out)
}
