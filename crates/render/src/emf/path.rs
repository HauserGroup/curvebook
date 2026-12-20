use curvebook_chart::{FillPaint, FillRule, Path2D, PathCmd, PointPt, RectPt, StrokePaint};
use curvebook_palette::Rgba8;

use crate::rasterizer::RenderError;

use super::{
    BoundsRect, EMR_BEGINPATH, EMR_CLOSEFIGURE, EMR_ENDPATH, EMR_FILLPATH, EMR_LINETO, EMR_MOVETOEX, EMR_POLYBEZIERTO, EMR_STROKEANDFILLPATH,
    EMR_STROKEPATH, EmfWriter, MAX_EMF_BEZIER_CHUNK_POINTS, POLYFILL_ALTERNATE, POLYFILL_WINDING, STOCK_BLACK_PEN, STOCK_NULL_BRUSH, STOCK_NULL_PEN,
    blend_over_bg, point_is_finite, point_to_logical, pt_to_dev_px, push_rect_bytes, rect_is_finite,
};

impl EmfWriter {
    pub(super) fn emit_path(
        &mut self,
        path: &Path2D,
        fill: Option<FillPaint>,
        stroke: Option<StrokePaint>,
        clip: Option<RectPt>,
    ) -> Result<(), RenderError> {
        if path.commands.is_empty() {
            return Ok(());
        }
        let active_fill = fill.filter(|f| f.color.a > 0);
        let active_stroke = stroke.filter(|s| s.color.a > 0 && s.width_pt.is_finite() && s.width_pt > 0.0);
        if active_fill.is_none() && active_stroke.is_none() {
            return Ok(());
        }

        let mut pushed_local_clip = false;
        if let Some(clip_rect) = clip {
            if !rect_is_finite(clip_rect) {
                // A non-finite local clip clips everything away; never fall back to drawing unclipped.
                return Ok(());
            }
            self.push_clip(clip_rect)?;
            pushed_local_clip = true;
        }

        let path_box = path_bbox_pt(path);
        let mut transient_brush: Option<u32> = None;
        let has_fill = if let Some(fill_paint) = active_fill {
            let color = if fill_paint.color.a == u8::MAX {
                fill_paint.color
            } else {
                let under_color = self.effective_under_color(path_box);
                blend_over_bg(fill_paint.color, under_color)
            };
            if let Some(b) = path_box
                && self.filled_layers.len() < 512
            {
                self.filled_layers.push((b, color));
            }
            let (h, cached) = self.acquire_solid_brush(color)?;
            self.select_brush(h)?;
            if !cached {
                transient_brush = Some(h);
            }
            true
        } else {
            self.select_brush(STOCK_NULL_BRUSH)?;
            false
        };

        let mut transient_pen: Option<u32> = None;
        let has_stroke = if let Some(stroke_paint) = active_stroke {
            let (h, cached) = self.acquire_pen(stroke_paint)?;
            self.select_pen(h)?;
            if !cached {
                transient_pen = Some(h);
            }
            true
        } else {
            self.select_pen(STOCK_NULL_PEN)?;
            false
        };

        if let Some(path_bounds) = self.emit_path_geometry(path, active_stroke.map(|s| s.width_pt))? {
            self.bounds.include_rect(path_bounds);
            let action = match (has_fill, has_stroke) {
                (true, true) => EMR_STROKEANDFILLPATH,
                (true, false) => EMR_FILLPATH,
                (false, true) => EMR_STROKEPATH,
                (false, false) => 0,
            };
            if action != 0 {
                if let Some(fill_paint) = active_fill {
                    let desired_mode = match fill_paint.fill_rule {
                        FillRule::NonZero => POLYFILL_WINDING,
                        FillRule::EvenOdd => POLYFILL_ALTERNATE,
                    };
                    self.set_polyfill_mode(desired_mode)?;
                }
                let b = path_bounds.as_ltrb(self.metrics.vp_w, self.metrics.vp_h);
                self.emit_rect_record(action, b)?;
            }
        }

        if let Some(h) = transient_pen {
            self.select_pen(STOCK_BLACK_PEN)?;
            self.delete_object(h)?;
        }
        if let Some(h) = transient_brush {
            self.select_brush(STOCK_NULL_BRUSH)?;
            self.delete_object(h)?;
        }
        if pushed_local_clip {
            self.pop_clip()?;
        }
        Ok(())
    }

    fn effective_under_color(&self, path_box: Option<RectPt>) -> Rgba8 {
        let mut under = self.bg_color;
        let Some(b) = path_box else {
            return under;
        };
        let cx = b.x + 0.5 * b.width;
        let cy = b.y + 0.5 * b.height;
        for &(layer_rect, layer_color) in &self.filled_layers {
            let contains_center = cx >= layer_rect.x && cx <= layer_rect.right() && cy >= layer_rect.y && cy <= layer_rect.bottom();
            let contained_within = b.x >= layer_rect.x && b.y >= layer_rect.y && b.right() <= layer_rect.right() && b.bottom() <= layer_rect.bottom();
            if contains_center || contained_within {
                under = layer_color;
            }
        }
        under
    }

    fn emit_path_geometry(&mut self, path: &Path2D, stroke_width_pt: Option<f64>) -> Result<Option<BoundsRect>, RenderError> {
        let mut dev_bounds = BoundsRect::empty();
        let mut cur_pt: Option<PointPt> = None;
        let mut subpath_start: Option<PointPt> = None;
        let mut pending_moveto: Option<PointPt> = None;
        let mut bezier_start: Option<PointPt> = None;
        let mut pending_beziers: Vec<PointPt> = Vec::new();
        let mut has_segments = false;
        let mut began = false;

        let commit_moveto_if_pending =
            |writer: &mut Self, began: &mut bool, pending: &mut Option<PointPt>, bounds: &mut BoundsRect| -> Result<(), RenderError> {
                if let Some(mpt) = pending.take() {
                    if !*began {
                        writer.emit_empty_record(EMR_BEGINPATH)?;
                        *began = true;
                    }
                    let (lx, ly) = point_to_logical(mpt);
                    writer.emit_i32_pair_record(EMR_MOVETOEX, lx, ly)?;
                    bounds.include_pt(pt_to_dev_px(mpt.x), pt_to_dev_px(mpt.y));
                } else if !*began {
                    writer.emit_empty_record(EMR_BEGINPATH)?;
                    *began = true;
                }
                Ok(())
            };

        for cmd in &path.commands {
            match *cmd {
                PathCmd::MoveTo(pt) => {
                    if !point_is_finite(pt) {
                        return Err(RenderError::InvalidTarget { message: String::from("EMF path contains non-finite MoveTo vertex") });
                    }
                    if !pending_beziers.is_empty() {
                        commit_moveto_if_pending(self, &mut began, &mut pending_moveto, &mut dev_bounds)?;
                        self.flush_polybezier_to(bezier_start.take(), &mut pending_beziers, &mut dev_bounds)?;
                        has_segments = true;
                    }
                    pending_moveto = Some(pt);
                    cur_pt = Some(pt);
                    subpath_start = Some(pt);
                }
                PathCmd::LineTo(to) => {
                    if !point_is_finite(to) {
                        return Err(RenderError::InvalidTarget { message: String::from("EMF path contains non-finite LineTo vertex") });
                    }
                    if cur_pt.is_none() {
                        continue;
                    }
                    if !pending_beziers.is_empty() {
                        commit_moveto_if_pending(self, &mut began, &mut pending_moveto, &mut dev_bounds)?;
                        self.flush_polybezier_to(bezier_start.take(), &mut pending_beziers, &mut dev_bounds)?;
                    }
                    commit_moveto_if_pending(self, &mut began, &mut pending_moveto, &mut dev_bounds)?;
                    let (lx, ly) = point_to_logical(to);
                    self.emit_i32_pair_record(EMR_LINETO, lx, ly)?;
                    dev_bounds.include_pt(pt_to_dev_px(to.x), pt_to_dev_px(to.y));
                    cur_pt = Some(to);
                    has_segments = true;
                }
                PathCmd::QuadTo { control, to } => {
                    if !point_is_finite(control) || !point_is_finite(to) {
                        return Err(RenderError::InvalidTarget { message: String::from("EMF path contains non-finite QuadTo vertex") });
                    }
                    let Some(p0) = cur_pt else {
                        continue;
                    };
                    // Exact overflow-safe quadratic-to-cubic Bezier degree elevation.
                    let c1 = PointPt::new((1.0 / 3.0) * p0.x + (2.0 / 3.0) * control.x, (1.0 / 3.0) * p0.y + (2.0 / 3.0) * control.y);
                    let c2 = PointPt::new((1.0 / 3.0) * to.x + (2.0 / 3.0) * control.x, (1.0 / 3.0) * to.y + (2.0 / 3.0) * control.y);
                    if pending_beziers.is_empty() {
                        bezier_start = Some(p0);
                    }
                    pending_beziers.extend_from_slice(&[c1, c2, to]);
                    if pending_beziers.len() >= MAX_EMF_BEZIER_CHUNK_POINTS {
                        commit_moveto_if_pending(self, &mut began, &mut pending_moveto, &mut dev_bounds)?;
                        self.flush_polybezier_to(bezier_start.take(), &mut pending_beziers, &mut dev_bounds)?;
                        has_segments = true;
                    }
                    cur_pt = Some(to);
                }
                PathCmd::CubicTo { c1, c2, to } => {
                    if !point_is_finite(c1) || !point_is_finite(c2) || !point_is_finite(to) {
                        return Err(RenderError::InvalidTarget { message: String::from("EMF path contains non-finite CubicTo vertex") });
                    }
                    let Some(p0) = cur_pt else {
                        continue;
                    };
                    if pending_beziers.is_empty() {
                        bezier_start = Some(p0);
                    }
                    pending_beziers.extend_from_slice(&[c1, c2, to]);
                    if pending_beziers.len() >= MAX_EMF_BEZIER_CHUNK_POINTS {
                        commit_moveto_if_pending(self, &mut began, &mut pending_moveto, &mut dev_bounds)?;
                        self.flush_polybezier_to(bezier_start.take(), &mut pending_beziers, &mut dev_bounds)?;
                        has_segments = true;
                    }
                    cur_pt = Some(to);
                }
                PathCmd::Close => {
                    if !pending_beziers.is_empty() {
                        commit_moveto_if_pending(self, &mut began, &mut pending_moveto, &mut dev_bounds)?;
                        self.flush_polybezier_to(bezier_start.take(), &mut pending_beziers, &mut dev_bounds)?;
                        has_segments = true;
                    }
                    if began && pending_moveto.is_none() && subpath_start.is_some() {
                        self.emit_empty_record(EMR_CLOSEFIGURE)?;
                        cur_pt = subpath_start;
                        has_segments = true;
                    }
                }
            }
        }

        if !pending_beziers.is_empty() {
            commit_moveto_if_pending(self, &mut began, &mut pending_moveto, &mut dev_bounds)?;
            self.flush_polybezier_to(bezier_start.take(), &mut pending_beziers, &mut dev_bounds)?;
            has_segments = true;
        }
        if !began || !has_segments {
            return Ok(None);
        }
        self.emit_empty_record(EMR_ENDPATH)?;

        if let Some(w_pt) = stroke_width_pt
            && !dev_bounds.empty
        {
            let pad_dev = pt_to_dev_px(w_pt * 0.5).max(1);
            dev_bounds.left = dev_bounds.left.saturating_sub(pad_dev);
            dev_bounds.top = dev_bounds.top.saturating_sub(pad_dev);
            dev_bounds.right = dev_bounds.right.saturating_add(pad_dev);
            dev_bounds.bottom = dev_bounds.bottom.saturating_add(pad_dev);
        }
        Ok(Some(dev_bounds))
    }

    fn flush_polybezier_to(&mut self, start_pt: Option<PointPt>, pts: &mut Vec<PointPt>, dev_bounds: &mut BoundsRect) -> Result<(), RenderError> {
        if pts.len() < 3 || !pts.len().is_multiple_of(3) {
            pts.clear();
            return Ok(());
        }
        let mut poly_bounds = BoundsRect::empty();
        if let Some(s) = start_pt {
            let dx = pt_to_dev_px(s.x);
            let dy = pt_to_dev_px(s.y);
            poly_bounds.include_pt(dx, dy);
            dev_bounds.include_pt(dx, dy);
        }
        for pt in pts.iter() {
            let dx = pt_to_dev_px(pt.x);
            let dy = pt_to_dev_px(pt.y);
            poly_bounds.include_pt(dx, dy);
            dev_bounds.include_pt(dx, dy);
        }
        let rcl = poly_bounds.as_ltrb(self.metrics.vp_w, self.metrics.vp_h);
        let cptl =
            u32::try_from(pts.len()).map_err(|_| RenderError::EncodingFailed { message: String::from("EMR_POLYBEZIERTO point count overflow") })?;
        let payload_len = pts
            .len()
            .checked_mul(8)
            .and_then(|b| b.checked_add(20))
            .ok_or_else(|| RenderError::EncodingFailed { message: String::from("EMR_POLYBEZIERTO payload size overflow") })?;
        self.ensure_budget(8usize.saturating_add(payload_len))?;
        let mut payload = Vec::with_capacity(payload_len);
        push_rect_bytes(&mut payload, rcl);
        payload.extend_from_slice(&cptl.to_le_bytes());
        for pt in pts.iter() {
            let (lx, ly) = point_to_logical(*pt);
            payload.extend_from_slice(&lx.to_le_bytes());
            payload.extend_from_slice(&ly.to_le_bytes());
        }
        pts.clear();
        self.emit_record(EMR_POLYBEZIERTO, &payload)
    }
}

fn path_bbox_pt(path: &Path2D) -> Option<RectPt> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut push_pt = |p: PointPt| {
        if p.x.is_finite() && p.y.is_finite() {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
    };
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => push_pt(p),
            PathCmd::QuadTo { control, to } => {
                push_pt(control);
                push_pt(to);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                push_pt(c1);
                push_pt(c2);
                push_pt(to);
            }
            PathCmd::Close => {}
        }
    }
    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some(RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use curvebook_chart::{Path2D, PathCmd, PointPt, RectPt};

    use super::path_bbox_pt;

    #[test]
    fn path_bbox_pt_computes_bounds_and_returns_none_when_empty_or_nonfinite() {
        assert_eq!(path_bbox_pt(&Path2D::new()), None);

        let mut nonfinite = Path2D::new();
        nonfinite.commands.push(PathCmd::MoveTo(PointPt::new(f64::NAN, 1.0)));
        nonfinite.commands.push(PathCmd::LineTo(PointPt::new(2.0, f64::INFINITY)));
        assert_eq!(path_bbox_pt(&nonfinite), None);

        let mut path = Path2D::new();
        path.commands.push(PathCmd::MoveTo(PointPt::new(10.0, 20.0)));
        path.commands.push(PathCmd::LineTo(PointPt::new(30.0, 15.0)));
        path.commands.push(PathCmd::QuadTo { control: PointPt::new(5.0, 50.0), to: PointPt::new(40.0, 25.0) });
        path.commands.push(PathCmd::CubicTo { c1: PointPt::new(45.0, 10.0), c2: PointPt::new(12.0, 60.0), to: PointPt::new(20.0, 30.0) });
        path.commands.push(PathCmd::Close);

        let bbox = path_bbox_pt(&path).expect("finite path bbox");
        assert_eq!(bbox, RectPt::new(5.0, 10.0, 40.0, 50.0));
    }
}
