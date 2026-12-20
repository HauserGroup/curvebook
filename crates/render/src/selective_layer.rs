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

/// Maximum number of selective raster layers permitted on a single scene (`CB-1325`).
pub const MAX_SELECTIVE_RASTER_LAYERS: usize = 256;

/// Maximum cumulative pixel count across all selective raster layers on a single scene (`CB-1325`).
pub const MAX_SELECTIVE_RASTER_TOTAL_PIXELS: u64 = MAX_RASTER_PIXELS;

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
            content_hash: img.content_hash.clone(),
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
    let mut width_px = (bounds_pt.width * eff_scale).round().clamp_or_lo(1.0, max_dim) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut height_px = (bounds_pt.height * eff_scale).round().clamp_or_lo(1.0, max_dim) as u32;
    while u64::from(width_px).saturating_mul(u64::from(height_px)) > max_pixels {
        if width_px >= height_px && width_px > 1 {
            width_px -= 1;
        } else if height_px > 1 {
            height_px -= 1;
        } else {
            break;
        }
    }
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

fn rasterize_layer_with_target(
    renderer: &mut SceneRenderer,
    scene: &ChartScene,
    layer: &RasterLayer,
    target: RenderTargetSpec,
    typography: &ExportTypography,
) -> Result<Option<SceneRasterImage>, RenderError> {
    let Some(sub) = build_layer_subscene(scene, layer)? else {
        return Ok(None);
    };
    let img = renderer.render_scene(&sub, target, RenderOptions { transparent_bg: true, ..RenderOptions::default() }, typography, None)?;
    Ok(Some(SceneRasterImage {
        asset_id: format!("raster-layer-{}", layer.id),
        media_type: ImageMimeKind::Png,
        pixel_size: (img.width_px, img.height_px),
        rgba: curvebook_doc::SharedVec::from_vec(img.rgba),
        bounds_pt: layer.bounds_pt,
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: layer.clip,
        content_hash: Default::default(),
    }))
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
    rasterize_layer_with_target(renderer, scene, layer, target, typography)
}

type PlannedLayerSpec<'a> = (&'a RasterLayer, RenderTargetSpec);

fn plan_selective_raster_layers_with_budget(
    scene: &ChartScene,
    override_dpi: Option<u16>,
    pixel_budget: u64,
) -> Result<(Vec<PlannedLayerSpec<'_>>, u64), RenderError> {
    if override_dpi == Some(0) {
        return Err(RenderError::InvalidTarget { message: String::from("selective raster layer DPI must be positive") });
    }
    if scene.raster_layers.is_empty() {
        return Ok((Vec::new(), 0));
    }
    if scene.raster_layers.len() > MAX_SELECTIVE_RASTER_LAYERS {
        return Err(RenderError::InvalidTarget {
            message: format!("selective raster layer count {} exceeds maximum {MAX_SELECTIVE_RASTER_LAYERS}", scene.raster_layers.len()),
        });
    }

    let mut ordered: Vec<&RasterLayer> = scene.raster_layers.iter().collect();
    ordered.sort_by_key(|l| (l.primitive_start, l.primitive_end));

    let mut prev_end = 0_usize;
    let mut planned: Vec<(&RasterLayer, RenderTargetSpec)> = Vec::with_capacity(ordered.len());
    let mut raw_total = 0_u128;
    for layer in ordered {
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
        let dpi = override_dpi.unwrap_or(layer.dpi);
        let target = layer_target_spec(layer.bounds_pt, dpi)?;
        if layer.primitive_start < layer.primitive_end {
            raw_total = raw_total.saturating_add(u128::from(target.width_px).saturating_mul(u128::from(target.height_px)));
        }
        planned.push((layer, target));
        prev_end = layer.primitive_end;
    }

    // Gracefully downscale every layer proportionally when cumulative pixels exceed `pixel_budget`
    // rather than failing valid dense figures (`CB-1339`).
    let budget_u128 = u128::from(pixel_budget.max(1));
    if raw_total > budget_u128 {
        #[allow(clippy::cast_precision_loss)]
        let scale = ((budget_u128 as f64) / (raw_total as f64)).sqrt();
        let max_dim = f64::from(MAX_IMAGE_DIM_PX.min(MAX_RASTER_DIM_PX));
        for (layer, target) in &mut planned {
            if layer.primitive_start >= layer.primitive_end {
                continue;
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let w = (f64::from(target.width_px) * scale).floor().clamp_or_lo(1.0, max_dim) as u32;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let h = (f64::from(target.height_px) * scale).floor().clamp_or_lo(1.0, max_dim) as u32;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let eff_dpi = (f64::from(w) / layer.bounds_pt.width * 72.0).round().clamp_or_lo(1.0, f64::from(u16::MAX)) as u16;
            *target = RenderTargetSpec { width_px: w, height_px: h, dpi: eff_dpi };
        }
        // Final integer-rounding guard: trim the largest layer dimension if any 1x1 clamp pushed sum over budget.
        loop {
            let sum: u128 = planned
                .iter()
                .filter(|(l, _)| l.primitive_start < l.primitive_end)
                .map(|(_, t)| u128::from(t.width_px).saturating_mul(u128::from(t.height_px)))
                .sum();
            if sum <= budget_u128 {
                break;
            }
            let Some((_, largest)) = planned
                .iter_mut()
                .filter(|(l, t)| l.primitive_start < l.primitive_end && (t.width_px > 1 || t.height_px > 1))
                .max_by_key(|(_, t)| u64::from(t.width_px).saturating_mul(u64::from(t.height_px)))
            else {
                break;
            };
            if largest.width_px >= largest.height_px && largest.width_px > 1 {
                largest.width_px -= 1;
            } else if largest.height_px > 1 {
                largest.height_px -= 1;
            }
        }
    }

    let final_total: u64 = planned
        .iter()
        .filter(|(l, _)| l.primitive_start < l.primitive_end)
        .fold(0_u64, |acc, (_, t)| acc.saturating_add(u64::from(t.width_px).saturating_mul(u64::from(t.height_px))));
    Ok((planned, final_total))
}

/// Validate `scene.raster_layers` indices, non-overlap, layer count, and per-layer target bounds
/// without allocating or rasterizing any pixel buffers (`CB-1325`, `CB-1339`).
///
/// When cumulative pixels exceed [`MAX_SELECTIVE_RASTER_TOTAL_PIXELS`], planned layer targets are
/// proportionally downscaled to stay within budget rather than failing valid dense exports.
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] if `override_dpi == Some(0)`, layer count exceeds
/// [`MAX_SELECTIVE_RASTER_LAYERS`], layer ranges overlap or exceed `scene.primitives.len()`, or
/// bounds/DPI are invalid.
pub fn validate_selective_raster_layers(scene: &ChartScene, override_dpi: Option<u16>) -> Result<(Vec<&RasterLayer>, u64), RenderError> {
    let (planned, total_pixels) = plan_selective_raster_layers_with_budget(scene, override_dpi, MAX_SELECTIVE_RASTER_TOTAL_PIXELS)?;
    Ok((planned.into_iter().map(|(layer, _)| layer).collect(), total_pixels))
}

/// Validate and rasterize every [`RasterLayer`] on `scene` into sorted non-overlapping
/// [`ResolvedRasterLayer`] entries using a caller-owned reusable [`SceneRenderer`] and explicit
/// cumulative `pixel_budget` (`CB-1325`, `CB-1339`).
///
/// # Errors
/// Returns [`RenderError`] when layer counts/bounds are invalid or rasterization fails.
pub fn resolve_selective_raster_layers_with_renderer_and_budget(
    renderer: &mut SceneRenderer,
    scene: &ChartScene,
    override_dpi: Option<u16>,
    pixel_budget: u64,
    typography: &ExportTypography,
) -> Result<Vec<ResolvedRasterLayer>, RenderError> {
    let (planned, _) = plan_selective_raster_layers_with_budget(scene, override_dpi, pixel_budget)?;
    if planned.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(planned.len());
    for (layer, target) in planned {
        if let Some(image) = rasterize_layer_with_target(renderer, scene, layer, target, typography)? {
            out.push(ResolvedRasterLayer { primitive_start: layer.primitive_start, primitive_end: layer.primitive_end, image });
        }
    }
    Ok(out)
}

/// Validate and rasterize every [`RasterLayer`] on `scene` into sorted non-overlapping
/// [`ResolvedRasterLayer`] entries using a caller-owned reusable [`SceneRenderer`] (`CB-1325`).
///
/// # Errors
/// Returns [`RenderError`] when layer counts/bounds are invalid or rasterization fails.
pub fn resolve_selective_raster_layers_with_renderer(
    renderer: &mut SceneRenderer,
    scene: &ChartScene,
    override_dpi: Option<u16>,
    typography: &ExportTypography,
) -> Result<Vec<ResolvedRasterLayer>, RenderError> {
    resolve_selective_raster_layers_with_renderer_and_budget(renderer, scene, override_dpi, MAX_SELECTIVE_RASTER_TOTAL_PIXELS, typography)
}

/// Validate and rasterize every [`RasterLayer`] on `scene` into sorted non-overlapping
/// [`ResolvedRasterLayer`] entries ready for SVG/PDF embedding (`CB-1349`).
///
/// # Errors
/// Returns [`RenderError`] when `override_dpi == Some(0)`, layer ranges overlap or exceed
/// `scene.primitives.len()`, layer count exceeds [`MAX_SELECTIVE_RASTER_LAYERS`], or rasterization fails.
pub fn resolve_selective_raster_layers(
    scene: &ChartScene,
    override_dpi: Option<u16>,
    typography: &ExportTypography,
) -> Result<Vec<ResolvedRasterLayer>, RenderError> {
    resolve_selective_raster_layers_with_renderer(&mut SceneRenderer::new(), scene, override_dpi, typography)
}
