//! Exact ink bounding-box measurement and non-destructive crop-to-content for [`ChartScene`]
//! (`FIG-A11`, `R38.42`).
//!
//! All vector and raster export backends (`SVG`, `PDF`, `PNG`, `TIFF`, `JPEG`, `EMF`, `PPTX`,
//! `DOCX`) consume the exact same cropped [`ChartScene`] so preview and exported dimensions match
//! identically (`F1.2`).

use curvebook_text::ExportTypography;

use crate::dirty_bounds::{intersect_rect_pt, primitive_dirty_bounds_pt};
use crate::{ChartScene, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, TextAnchor};

/// Default minimal margin (in PostScript points) added around ink bounds when cropping (`F2.6`).
pub const DEFAULT_CROP_MARGIN_PT: f64 = 4.0;

/// Maximum permitted crop margin (in PostScript points).
pub const MAX_CROP_MARGIN_PT: f64 = 144.0;

/// F2.6 spacing-scale presets offered for minimal publication crop margins (in points).
pub const CROP_MARGIN_PRESETS_PT: [f64; 5] = [2.0, 4.0, 6.0, 8.0, 12.0];

fn expand_union(acc: &mut Option<(f64, f64, f64, f64)>, r: RectPt) {
    if !r.x.is_finite() || !r.y.is_finite() || !r.width.is_finite() || !r.height.is_finite() {
        return;
    }
    let x0 = r.x;
    let y0 = r.y;
    let x1 = r.x + r.width.max(0.0);
    let y1 = r.y + r.height.max(0.0);
    if !x1.is_finite() || !y1.is_finite() {
        return;
    }
    *acc = Some(match *acc {
        Some((ax0, ay0, ax1, ay1)) => (ax0.min(x0), ay0.min(y0), ax1.max(x1), ay1.max(y1)),
        None => (x0, y0, x1, y1),
    });
}

fn accurate_text_ink_bounds_pt(text: &PositionedText, typography: &ExportTypography) -> Option<RectPt> {
    if !text.font_size_pt.is_finite() || text.font_size_pt <= 0.0 || !text.anchor_pt.x.is_finite() || !text.anchor_pt.y.is_finite() {
        return None;
    }
    let measured = curvebook_text::measure_text_pt_with_typography(&text.rich, text.font_size_pt, typography, None);
    let w = measured.width_pt.max(0.0);
    let h = measured.height_pt().max(text.font_size_pt);
    if w <= 0.0 || h <= 0.0 || !w.is_finite() || !h.is_finite() {
        return None;
    }
    let (x0, x1) = match text.anchor {
        TextAnchor::Start => (0.0, w),
        TextAnchor::Middle => (-0.5 * w, 0.5 * w),
        TextAnchor::End => (-w, 0.0),
    };
    let y0 = -0.82 * text.font_size_pt;
    let y1 = (y0 + h).max(0.22 * text.font_size_pt);
    let angle_deg = if text.rotation_deg.is_finite() { text.rotation_deg } else { 0.0 };
    let (sin_a, cos_a) = angle_deg.to_radians().sin_cos();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (lx, ly) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
        let wx = text.anchor_pt.x + lx * cos_a - ly * sin_a;
        let wy = text.anchor_pt.y + lx * sin_a + ly * cos_a;
        if !wx.is_finite() || !wy.is_finite() {
            return None;
        }
        min_x = min_x.min(wx);
        min_y = min_y.min(wy);
        max_x = max_x.max(wx);
        max_y = max_y.max(wy);
    }
    Some(RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)))
}

/// Measure the union ink bounding box (in PostScript points) of all visible non-background
/// primitives and raster layers in `scene` using the global default [`ExportTypography`].
#[must_use]
pub fn scene_ink_bounds_pt(scene: &ChartScene) -> Option<RectPt> {
    scene_ink_bounds_pt_with_typography(scene, ExportTypography::global_default())
}

/// Measure the union ink bounding box (in PostScript points) of all visible non-background
/// primitives and raster layers in `scene` using exact glyph measurements from `typography`.
///
/// Leading full-canvas background fill rectangles matching `scene.background` are skipped so
/// empty canvas margins never inflate the measured ink box. Returns `None` when the scene contains
/// no visible ink.
#[must_use]
pub fn scene_ink_bounds_pt_with_typography(scene: &ChartScene, typography: &ExportTypography) -> Option<RectPt> {
    let skip_leading = scene.background.map_or(0, |bg| scene.leading_full_bg_primitive_count(bg));
    let mut union: Option<(f64, f64, f64, f64)> = None;
    let mut clip_stack: Vec<RectPt> = Vec::new();

    for prim in scene.primitives.iter().skip(skip_leading) {
        match prim {
            ScenePrimitive::PushClip { rect } => clip_stack.push(*rect),
            ScenePrimitive::PopClip => {
                clip_stack.pop();
            }
            ScenePrimitive::Text(text) => {
                if let Some(mut r) = accurate_text_ink_bounds_pt(text, typography) {
                    for &c in &clip_stack {
                        let Some(clipped) = intersect_rect_pt(r, c) else {
                            r = RectPt::new(0.0, 0.0, 0.0, 0.0);
                            break;
                        };
                        r = clipped;
                    }
                    if r.width > 0.0 && r.height > 0.0 {
                        expand_union(&mut union, r);
                    }
                }
            }
            _ => {
                if let Ok(Some(mut r)) = primitive_dirty_bounds_pt(prim) {
                    for &c in &clip_stack {
                        let Some(clipped) = intersect_rect_pt(r, c) else {
                            r = RectPt::new(0.0, 0.0, 0.0, 0.0);
                            break;
                        };
                        r = clipped;
                    }
                    if r.width > 0.0 && r.height > 0.0 {
                        expand_union(&mut union, r);
                    }
                }
            }
        }
    }

    for layer in &scene.raster_layers {
        let mut r = layer.bounds_pt;
        if let Some(c) = layer.clip {
            let Some(clipped) = intersect_rect_pt(r, c) else {
                continue;
            };
            r = clipped;
        }
        for &c in &clip_stack {
            let Some(clipped) = intersect_rect_pt(r, c) else {
                r = RectPt::new(0.0, 0.0, 0.0, 0.0);
                break;
            };
            r = clipped;
        }
        if r.width > 0.0 && r.height > 0.0 {
            expand_union(&mut union, r);
        }
    }

    let (x0, y0, x1, y1) = union?;
    let w = (x1 - x0).max(0.0);
    let h = (y1 - y0).max(0.0);
    (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then(|| RectPt::new(x0, y0, w, h))
}

const fn translate_pt(p: PointPt, dx: f64, dy: f64) -> PointPt {
    PointPt::new(p.x + dx, p.y + dy)
}

const fn translate_rect(r: RectPt, dx: f64, dy: f64) -> RectPt {
    RectPt { x: r.x + dx, y: r.y + dy, width: r.width, height: r.height }
}

fn translate_path(path: &mut Path2D, dx: f64, dy: f64) {
    for cmd in &mut path.commands {
        match cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => *p = translate_pt(*p, dx, dy),
            PathCmd::QuadTo { control, to } => {
                *control = translate_pt(*control, dx, dy);
                *to = translate_pt(*to, dx, dy);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                *c1 = translate_pt(*c1, dx, dy);
                *c2 = translate_pt(*c2, dx, dy);
                *to = translate_pt(*to, dx, dy);
            }
            PathCmd::Close => {}
        }
    }
}

/// Crop `scene` non-destructively to its exact ink bounding box plus `margin_pt` on all sides.
#[must_use]
pub fn crop_scene_to_content(scene: &ChartScene, margin_pt: f64) -> ChartScene {
    crop_scene_to_content_with_typography(scene, margin_pt, ExportTypography::global_default())
}

/// Crop `scene` non-destructively to its exact ink bounding box (measured using `typography`)
/// plus `margin_pt` on all sides.
///
/// Empty/blank scenes are returned unchanged rather than collapsing to `0 × 0 pt`. Leading
/// full-canvas background fill rects matching `scene.background` are resized to the cropped
/// canvas dimensions so all backends draw identical cropped paper bounds.
#[must_use]
pub fn crop_scene_to_content_with_typography(scene: &ChartScene, margin_pt: f64, typography: &ExportTypography) -> ChartScene {
    let Some(ink) = scene_ink_bounds_pt_with_typography(scene, typography) else {
        return scene.clone();
    };
    let margin =
        if margin_pt.is_finite() { curvebook_math::SafeClamp::clamp_or_lo(margin_pt, 0.0, MAX_CROP_MARGIN_PT) } else { DEFAULT_CROP_MARGIN_PT };
    let crop = ink.expand(margin);
    let dx = -crop.x;
    let dy = -crop.y;
    let new_w = crop.width.max(1.0);
    let new_h = crop.height.max(1.0);

    let mut out = scene.clone();
    out.width_pt = new_w;
    out.height_pt = new_h;
    out.plot_rect_pt = translate_rect(out.plot_rect_pt, dx, dy);

    let skip_leading = scene.background.map_or(0, |bg| scene.leading_full_bg_primitive_count(bg));
    if skip_leading > 0 {
        let resized_bg = Path2D::rect(RectPt::new(0.0, 0.0, new_w, new_h));
        for prim in out.primitives.iter_mut().take(skip_leading) {
            if let ScenePrimitive::Path { path, .. } = prim {
                *path = resized_bg.clone();
            }
        }
    }

    for prim in out.primitives.iter_mut().skip(skip_leading) {
        match prim {
            ScenePrimitive::Path { path, clip, .. } => {
                translate_path(path, dx, dy);
                if let Some(c) = clip {
                    *c = translate_rect(*c, dx, dy);
                }
            }
            ScenePrimitive::Text(text) => {
                text.anchor_pt = translate_pt(text.anchor_pt, dx, dy);
            }
            ScenePrimitive::RasterImage(raster) => {
                raster.bounds_pt = translate_rect(raster.bounds_pt, dx, dy);
                if let Some(c) = &mut raster.clip {
                    *c = translate_rect(*c, dx, dy);
                }
            }
            ScenePrimitive::PushClip { rect } => {
                *rect = translate_rect(*rect, dx, dy);
            }
            ScenePrimitive::PopClip | ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup => {}
        }
    }

    for pt in &mut out.plotted_points {
        pt.center_pt = translate_pt(pt.center_pt, dx, dy);
    }
    for hit in &mut out.text_hit_targets {
        hit.bounds_pt = translate_rect(hit.bounds_pt, dx, dy);
    }
    for layer in &mut out.raster_layers {
        layer.bounds_pt = translate_rect(layer.bounds_pt, dx, dy);
        if let Some(c) = &mut layer.clip {
            *c = translate_rect(*c, dx, dy);
        }
    }
    for inlay in &mut out.inlay_bounds {
        inlay.bounds_pt = translate_rect(inlay.bounds_pt, dx, dy);
    }
    out
}

const fn scale_pt(p: PointPt, s: f64) -> PointPt {
    PointPt::new(p.x * s, p.y * s)
}

const fn scale_rect(r: RectPt, s: f64) -> RectPt {
    RectPt { x: r.x * s, y: r.y * s, width: r.width * s, height: r.height * s }
}

fn scale_path(path: &mut Path2D, s: f64) {
    for cmd in &mut path.commands {
        match cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => *p = scale_pt(*p, s),
            PathCmd::QuadTo { control, to } => {
                *control = scale_pt(*control, s);
                *to = scale_pt(*to, s);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                *c1 = scale_pt(*c1, s);
                *c2 = scale_pt(*c2, s);
                *to = scale_pt(*to, s);
            }
            PathCmd::Close => {}
        }
    }
}

/// Uniformly scale `scene` in both X and Y so its width equals `target_width_pt`, preserving
/// aspect ratio, circular geometry, stroke weights, and relative text size/position across all
/// vector and raster export backends (`FIG-A11`, `R38.42`).
#[must_use]
pub fn scale_scene_uniformly_to_width_pt(scene: &ChartScene, target_width_pt: f64) -> ChartScene {
    if !target_width_pt.is_finite() || target_width_pt <= 0.0 || !scene.width_pt.is_finite() || scene.width_pt <= 0.0 {
        return scene.clone();
    }
    let s = target_width_pt / scene.width_pt;
    if !s.is_finite() || s <= 0.0 || (s - 1.0).abs() <= 1e-12 {
        return scene.clone();
    }
    let mut out = scene.clone();
    out.width_pt = target_width_pt;
    out.height_pt = (scene.height_pt * s).max(1.0);
    out.plot_rect_pt = scale_rect(out.plot_rect_pt, s);
    for prim in &mut out.primitives {
        match prim {
            ScenePrimitive::Path { path, stroke, clip, .. } => {
                scale_path(path, s);
                if let Some(st) = stroke {
                    st.width_pt *= s;
                }
                if let Some(c) = clip {
                    *c = scale_rect(*c, s);
                }
            }
            ScenePrimitive::Text(text) => {
                text.anchor_pt = scale_pt(text.anchor_pt, s);
                text.font_size_pt *= s;
            }
            ScenePrimitive::RasterImage(raster) => {
                raster.bounds_pt = scale_rect(raster.bounds_pt, s);
                if let Some(c) = &mut raster.clip {
                    *c = scale_rect(*c, s);
                }
            }
            ScenePrimitive::PushClip { rect } => {
                *rect = scale_rect(*rect, s);
            }
            ScenePrimitive::PopClip | ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup => {}
        }
    }
    for pt in &mut out.plotted_points {
        pt.center_pt = scale_pt(pt.center_pt, s);
        pt.radius_pt *= s;
    }
    for hit in &mut out.text_hit_targets {
        hit.bounds_pt = scale_rect(hit.bounds_pt, s);
    }
    for layer in &mut out.raster_layers {
        layer.bounds_pt = scale_rect(layer.bounds_pt, s);
        if let Some(c) = &mut layer.clip {
            *c = scale_rect(*c, s);
        }
    }
    for inlay in &mut out.inlay_bounds {
        inlay.bounds_pt = scale_rect(inlay.bounds_pt, s);
    }
    out
}

#[cfg(test)]
mod tests {
    use curvebook_palette::Rgba8;
    use curvebook_text::RichText;

    use super::*;
    use crate::{FillPaint, PlottedPointMeta, PositionedText, SourceCellId, StrokePaint, TextAnchor};

    #[test]
    fn ink_bounds_and_crop_skip_background_preserve_empty_and_shift_metadata() {
        // Empty scene with full-canvas background fill yields None and stays unchanged.
        let empty = ChartScene::new("g-empty", "Empty", 360.0, 240.0, Some(Rgba8::WHITE));
        assert_eq!(scene_ink_bounds_pt(&empty), None);
        let empty_cropped = crop_scene_to_content(&empty, 4.0);
        assert_eq!((empty_cropped.width_pt, empty_cropped.height_pt), (360.0, 240.0));

        // Scene with an off-center rectangle and label crops tightly around ink + margin.
        let mut scene = ChartScene::new("g-ink", "Ink", 400.0, 300.0, Some(Rgba8::WHITE));
        scene.plot_rect_pt = RectPt::new(80.0, 60.0, 120.0, 100.0);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(100.0, 80.0, 60.0, 40.0)),
            fill: Some(FillPaint::solid(Rgba8::BLACK)),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain("Unit"),
            anchor_pt: PointPt::new(130.0, 140.0),
            anchor: TextAnchor::Middle,
            font_size_pt: 8.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        scene.plotted_points.push(PlottedPointMeta {
            center_pt: PointPt::new(130.0, 100.0),
            radius_pt: 3.0,
            source_cell: SourceCellId { sheet_id: curvebook_doc::SheetId::new("d1"), row: 0, col: 0, subcol: 0 },
            series_label: String::from("S1"),
            value_summary: String::from("1"),
        });

        // CB-2120: a dense scatter layer's clip must follow the plot frame through crop and scale.
        scene.raster_layers.push(crate::RasterLayer::new("dense", 0, 1, scene.plot_rect_pt, Some(scene.plot_rect_pt), 300));
        for moved in [crop_scene_to_content(&scene, 4.0), scale_scene_uniformly_to_width_pt(&scene, 800.0)] {
            assert_ne!(moved.plot_rect_pt, scene.plot_rect_pt);
            assert_eq!(moved.raster_layers[0].clip, Some(moved.plot_rect_pt));
        }
        scene.raster_layers.clear();

        let ink = scene_ink_bounds_pt(&scene).expect("ink bounds");
        assert!(ink.width < 400.0 && ink.height < 300.0, "background must not inflate ink box: {ink:?}");

        let cropped = crop_scene_to_content(&scene, 4.0);
        assert!(cropped.width_pt < scene.width_pt && cropped.height_pt < scene.height_pt);
        assert!((cropped.width_pt - (ink.width + 8.0)).abs() < 1e-6);
        assert!((cropped.height_pt - (ink.height + 8.0)).abs() < 1e-6);
        assert!(cropped.has_matching_full_bg_rect(Rgba8::WHITE));
        let shifted_pt = cropped.plotted_points[0].center_pt;
        assert!(shifted_pt.x < scene.plotted_points[0].center_pt.x && shifted_pt.y < scene.plotted_points[0].center_pt.y);
    }
}
