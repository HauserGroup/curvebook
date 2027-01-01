//! Conservative scene-diff dirty bounding box calculation in PostScript points (`RectPt`)
//! for incremental `TextureHandle::set_partial` canvas patching.

use curvebook_text::RICH_TEXT_LINE_HEIGHT_MULT;

use crate::{ChartScene, LineJoin, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint, TextAnchor, rotated_cropped_aabb_pt};

/// Maximum total differing primitives across `prev` and `next` before falling back to a full
/// redraw instead of computing per-primitive bounding boxes.
const MAX_DIRTY_DIFF_PRIMITIVES: usize = 512;

/// Miter limit used by the CPU rasterizer (`vello_backend::MITER_LIMIT`).
const MITER_LIMIT: f64 = 4.0;

/// Conservative dirty region between two revisions of a [`ChartScene`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DirtySceneRect {
    /// Both scenes produce identical raster output; no pixels need re-rendering.
    None,
    /// Only pixels intersecting this scene-space rectangle (in PostScript points) may have changed.
    Partial(RectPt),
    /// Canvas size, background, clip stack, or a large/unbounded change requires a full re-render.
    Full,
}

#[derive(Debug, Clone, Copy)]
struct BoundsAcc {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl BoundsAcc {
    const fn empty() -> Self {
        Self { min_x: f64::INFINITY, min_y: f64::INFINITY, max_x: f64::NEG_INFINITY, max_y: f64::NEG_INFINITY }
    }

    fn include_rect(&mut self, r: RectPt) {
        if !r.x.is_finite() || !r.y.is_finite() || !r.width.is_finite() || !r.height.is_finite() {
            return;
        }
        let x1 = r.x + r.width.max(0.0);
        let y1 = r.y + r.height.max(0.0);
        if !x1.is_finite() || !y1.is_finite() {
            return;
        }
        self.min_x = self.min_x.min(r.x);
        self.min_y = self.min_y.min(r.y);
        self.max_x = self.max_x.max(x1);
        self.max_y = self.max_y.max(y1);
    }

    fn finish_clamped(self, canvas_w: f64, canvas_h: f64) -> Option<RectPt> {
        if !self.min_x.is_finite() || !self.min_y.is_finite() || !self.max_x.is_finite() || !self.max_y.is_finite() {
            return None;
        }
        let x0 = self.min_x.max(0.0).min(canvas_w);
        let y0 = self.min_y.max(0.0).min(canvas_h);
        let x1 = self.max_x.max(0.0).min(canvas_w);
        let y1 = self.max_y.max(0.0).min(canvas_h);
        if x1 <= x0 || y1 <= y0 { None } else { Some(RectPt::new(x0, y0, x1 - x0, y1 - y0)) }
    }
}

pub(crate) fn intersect_rect_pt(a: RectPt, b: RectPt) -> Option<RectPt> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() || x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some(RectPt::new(x0, y0, x1 - x0, y1 - y0))
    }
}

fn stroke_margin_pt(stroke: Option<StrokePaint>) -> f64 {
    match stroke {
        Some(sp) if sp.color.a > 0 && sp.width_pt.is_finite() && sp.width_pt > 0.0 => {
            if sp.join == LineJoin::Miter {
                (MITER_LIMIT * 0.5 * sp.width_pt).max(sp.width_pt) + 1.0
            } else {
                sp.width_pt + 1.0
            }
        }
        _ => 1.0,
    }
}

fn text_bounds_pt(text: &PositionedText) -> Result<Option<RectPt>, ()> {
    if !text.font_size_pt.is_finite() || text.font_size_pt <= 0.0 || !text.anchor_pt.x.is_finite() || !text.anchor_pt.y.is_finite() {
        return Ok(None);
    }
    let mut line_count: usize = 1;
    let mut cur_line_chars: usize = 0;
    let mut max_line_chars: usize = 0;
    for span in &text.rich.spans {
        for ch in span.text.chars() {
            if ch == '\n' {
                max_line_chars = max_line_chars.max(cur_line_chars);
                cur_line_chars = 0;
                line_count = line_count.saturating_add(1);
            } else {
                cur_line_chars = cur_line_chars.saturating_add(1);
            }
        }
    }
    max_line_chars = max_line_chars.max(cur_line_chars);
    if max_line_chars == 0 {
        return Ok(None);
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
    let y0 = -2.0 * fs;
    #[allow(clippy::cast_precision_loss)]
    let y1 = (line_count.saturating_sub(1) as f64) * line_step + 1.5 * fs;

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
            return Err(());
        }
        min_x = min_x.min(wx);
        min_y = min_y.min(wy);
        max_x = max_x.max(wx);
        max_y = max_y.max(wy);
    }
    Ok(Some(RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)).expand(2.0)))
}

fn raster_image_bounds_pt(raster: &SceneRasterImage) -> Result<Option<RectPt>, ()> {
    let b = raster.bounds_pt;
    if !b.x.is_finite() || !b.y.is_finite() || !b.width.is_finite() || !b.height.is_finite() {
        return Err(());
    }
    if b.width <= 0.0 || b.height <= 0.0 {
        return Ok(None);
    }
    let aabb =
        if raster.rotation_deg.is_finite() && raster.rotation_deg.abs() > 1e-9 { rotated_cropped_aabb_pt(b, b, raster.rotation_deg) } else { b };
    let expanded = aabb.expand(1.0);
    if let Some(clip) = raster.clip {
        if !clip.x.is_finite() || !clip.y.is_finite() || !clip.width.is_finite() || !clip.height.is_finite() {
            return Err(());
        }
        return Ok(intersect_rect_pt(expanded, clip));
    }
    Ok(Some(expanded))
}

/// Return `Ok(Some(rect))` for a bounded visible primitive, `Ok(None)` for a no-op/invisible
/// primitive, or `Err(())` when the primitive has unbounded/clip-stack effects requiring a full redraw.
pub(crate) fn primitive_dirty_bounds_pt(prim: &ScenePrimitive) -> Result<Option<RectPt>, ()> {
    match prim {
        ScenePrimitive::Path { path, fill, stroke, clip } => {
            let needs_fill = fill.is_some_and(|f| f.color.a > 0);
            let needs_stroke = stroke.is_some_and(|s| s.color.a > 0 && s.width_pt.is_finite() && s.width_pt > 0.0);
            if path.is_empty() || (!needs_fill && !needs_stroke) {
                return Ok(None);
            }
            let Some(raw) = path.bbox_pt() else {
                return Err(());
            };
            let expanded = raw.expand(stroke_margin_pt(*stroke));
            if let Some(c) = *clip {
                if !c.x.is_finite() || !c.y.is_finite() || !c.width.is_finite() || !c.height.is_finite() {
                    return Err(());
                }
                return Ok(intersect_rect_pt(expanded, c));
            }
            Ok(Some(expanded))
        }
        ScenePrimitive::Text(text) => text_bounds_pt(text),
        ScenePrimitive::RasterImage(raster) => raster_image_bounds_pt(raster),
        ScenePrimitive::PushClip { .. } | ScenePrimitive::PopClip => Err(()),
        ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup => Ok(None),
    }
}

/// Compute a conservative scene-space dirty rectangle between `prev` and `next`.
///
/// Returns:
/// - [`DirtySceneRect::Full`] if canvas dimensions, background, clip stack, or primitive count
///   delta exceeds conservative thresholds, or if any changed primitive cannot be finitely bounded.
/// - [`DirtySceneRect::None`] if both scenes have identical visible primitives.
/// - [`DirtySceneRect::Partial`] containing the clamped union [`RectPt`] of all differing
///   primitives across `prev` and `next`.
#[must_use]
pub fn scene_dirty_bounds_pt(prev: &ChartScene, next: &ChartScene) -> DirtySceneRect {
    if !prev.width_pt.is_finite()
        || !prev.height_pt.is_finite()
        || !next.width_pt.is_finite()
        || !next.height_pt.is_finite()
        || prev.width_pt <= 0.0
        || prev.height_pt <= 0.0
        || prev.width_pt.to_bits() != next.width_pt.to_bits()
        || prev.height_pt.to_bits() != next.height_pt.to_bits()
        || prev.background != next.background
    {
        return DirtySceneRect::Full;
    }

    let prev_prims = prev.primitives.as_slice();
    let next_prims = next.primitives.as_slice();
    let min_len = prev_prims.len().min(next_prims.len());

    let prefix = prev_prims.iter().zip(next_prims.iter()).take_while(|(a, b)| a == b).count();
    if prefix == prev_prims.len() && prefix == next_prims.len() {
        return DirtySceneRect::None;
    }

    let max_suffix = min_len.saturating_sub(prefix);
    let suffix = prev_prims.iter().rev().zip(next_prims.iter().rev()).take(max_suffix).take_while(|(a, b)| a == b).count();

    let prev_end = prev_prims.len().saturating_sub(suffix);
    let next_end = next_prims.len().saturating_sub(suffix);
    let Some(prev_mid) = prev_prims.get(prefix..prev_end) else {
        return DirtySceneRect::Full;
    };
    let Some(next_mid) = next_prims.get(prefix..next_end) else {
        return DirtySceneRect::Full;
    };

    if prev_mid.len().saturating_add(next_mid.len()) > MAX_DIRTY_DIFF_PRIMITIVES {
        return DirtySceneRect::Full;
    }

    let mut acc = BoundsAcc::empty();
    for prim in prev_mid.iter().chain(next_mid.iter()) {
        match primitive_dirty_bounds_pt(prim) {
            Ok(Some(bounds)) => acc.include_rect(bounds),
            Ok(None) => {}
            Err(()) => return DirtySceneRect::Full,
        }
    }

    match acc.finish_clamped(prev.width_pt, prev.height_pt) {
        Some(rect) => DirtySceneRect::Partial(rect),
        None => DirtySceneRect::None,
    }
}

#[cfg(test)]
mod tests {
    use curvebook_palette::Rgba8;
    use curvebook_text::RichText;

    use super::{DirtySceneRect, scene_dirty_bounds_pt};
    use crate::{ChartScene, FillPaint, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor};

    fn base_scene() -> ChartScene {
        let mut s = ChartScene::new("g-1", "Graph", 400.0, 300.0, Some(Rgba8::WHITE));
        s.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(40.0, 40.0, 200.0, 150.0)),
            fill: Some(FillPaint::solid(Rgba8::rgb(20, 80, 160))),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
        s.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(300.0, 200.0, 40.0, 30.0)),
            fill: Some(FillPaint::solid(Rgba8::rgb(200, 40, 40))),
            stroke: None,
            clip: None,
        });
        s
    }

    #[test]
    fn identical_scenes_return_none() {
        let a = base_scene();
        let b = a.clone();
        assert_eq!(scene_dirty_bounds_pt(&a, &b), DirtySceneRect::None);
    }

    #[test]
    fn dimension_or_background_change_returns_full() {
        let a = base_scene();
        let mut b = a.clone();
        b.width_pt = 420.0;
        assert_eq!(scene_dirty_bounds_pt(&a, &b), DirtySceneRect::Full);

        let mut c = a.clone();
        c.background = Some(Rgba8::rgb(240, 240, 240));
        assert_eq!(scene_dirty_bounds_pt(&a, &c), DirtySceneRect::Full);
    }

    #[test]
    fn clip_primitive_change_returns_full() {
        let a = base_scene();
        let mut b = a.clone();
        b.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(0.0, 0.0, 100.0, 100.0) });
        b.primitives.push(ScenePrimitive::PopClip);
        assert_eq!(scene_dirty_bounds_pt(&a, &b), DirtySceneRect::Full);
    }

    #[test]
    fn moved_primitive_returns_union_of_old_and_new_bounds() {
        let a = base_scene();
        let mut b = a.clone();
        if let Some(ScenePrimitive::Path { path, .. }) = b.primitives.last_mut() {
            *path = Path2D::rect(RectPt::new(320.0, 210.0, 40.0, 30.0));
        }
        let DirtySceneRect::Partial(rect) = scene_dirty_bounds_pt(&a, &b) else {
            panic!("expected partial dirty rect");
        };
        assert!(rect.x <= 300.0);
        assert!(rect.y <= 200.0);
        assert!(rect.right() >= 360.0);
        assert!(rect.bottom() >= 240.0);
        // Must not cover the untouched left rect at (40, 40).
        assert!(rect.x > 250.0);
    }

    #[test]
    fn changed_text_primitive_produces_partial_bounds() {
        let a = base_scene();
        let mut b = a.clone();
        b.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain("IC50"),
            anchor_pt: PointPt::new(100.0, 100.0),
            anchor: TextAnchor::Start,
            font_size_pt: 12.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        let DirtySceneRect::Partial(rect) = scene_dirty_bounds_pt(&a, &b) else {
            panic!("expected partial dirty rect for added text");
        };
        assert!(rect.x <= 100.0 && rect.right() >= 120.0);
        assert!(rect.y <= 100.0 && rect.bottom() >= 100.0);
    }
}
