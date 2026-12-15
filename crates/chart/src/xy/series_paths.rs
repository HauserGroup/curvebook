//! XY connecting path, clipped segment/area path, spline interpolation, and polyline decimation builders.

use curvebook_doc::LineConnectionKind;
use curvebook_math::AxisScale;

use super::SegmentedAxis;
use crate::scales::{
    ResolvedSegment, clip_edge_for_area_top, clip_edge_to_segment_cell, clip_point_segment_for_area_top, clip_point_segment_to_rect,
    segment_cell_rect,
};
use crate::scene::{Path2D, PathCmd, PointPt, RectPt};

fn append_clipped_segment(path: &mut Path2D, last_pt: &mut Option<PointPt>, p0: PointPt, p1: PointPt) {
    let same_start = last_pt.is_some_and(|prev| (prev.x - p0.x).abs() <= 1e-4 && (prev.y - p0.y).abs() <= 1e-4);
    if !same_start {
        path.commands.push(PathCmd::MoveTo(p0));
    }
    path.commands.push(PathCmd::LineTo(p1));
    *last_pt = Some(p1);
}

fn clip_edge_with_pt_offset(
    p0: (f64, f64),
    p1: (f64, f64),
    x_seg: &ResolvedSegment,
    y_seg: &ResolvedSegment,
    pt_offset: (f64, f64),
    plot_clip: RectPt,
) -> Option<(PointPt, PointPt)> {
    let (c0, c1) = clip_edge_to_segment_cell(p0, p1, x_seg, y_seg)?;
    if pt_offset.0 == 0.0 && pt_offset.1 == 0.0 {
        return Some((c0, c1));
    }
    let s0 = PointPt::new(c0.x + pt_offset.0, c0.y + pt_offset.1);
    let s1 = PointPt::new(c1.x + pt_offset.0, c1.y + pt_offset.1);
    clip_point_segment_to_rect(s0, s1, plot_clip)
}

fn point_inside_rect(p: PointPt, r: RectPt) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.x >= r.x - 1e-6 && p.x <= r.right() + 1e-6 && p.y >= r.y - 1e-6 && p.y <= r.bottom() + 1e-6
}

fn eval_cubic(p0: PointPt, c1: PointPt, c2: PointPt, p1: PointPt, t: f64) -> PointPt {
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let t2 = t * t;
    let w0 = mt2 * mt;
    let w1 = 3.0 * mt2 * t;
    let w2 = 3.0 * mt * t2;
    let w3 = t2 * t;
    PointPt::new(w0 * p0.x + w1 * c1.x + w2 * c2.x + w3 * p1.x, w0 * p0.y + w1 * c1.y + w2 * c2.y + w3 * p1.y)
}

fn project_run_unclamped_for_spline(
    run: &[(f64, f64)],
    x_seg: &ResolvedSegment,
    y_seg: &ResolvedSegment,
    pt_offset: (f64, f64),
) -> Option<Vec<PointPt>> {
    const MAX_SPLINE_COORD_PT: f64 = 1e6;
    let x_map = x_seg.mapping();
    let y_map = y_seg.mapping();
    let mut out = Vec::with_capacity(run.len());
    for &(xv, yv) in run {
        if x_seg.scale == AxisScale::Reciprocal {
            let anchor = if x_seg.domain_min != 0.0 { x_seg.domain_min } else { x_seg.domain_max };
            if xv == 0.0 || (anchor != 0.0 && xv.signum() != anchor.signum()) {
                return None;
            }
        }
        if y_seg.scale == AxisScale::Reciprocal {
            let anchor = if y_seg.domain_min != 0.0 { y_seg.domain_min } else { y_seg.domain_max };
            if yv == 0.0 || (anchor != 0.0 && yv.signum() != anchor.signum()) {
                return None;
            }
        }
        let px = x_map.map_value(xv, x_seg.span_start_pt, x_seg.span_end_pt)? + pt_offset.0;
        let py = y_map.map_value(yv, y_seg.span_start_pt, y_seg.span_end_pt)? + pt_offset.1;
        if !px.is_finite() || !py.is_finite() || px.abs() > MAX_SPLINE_COORD_PT || py.abs() > MAX_SPLINE_COORD_PT {
            return None;
        }
        out.push(PointPt::new(px, py));
    }
    Some(out)
}

#[derive(Clone, Copy)]
struct SplineCellClipCtx<'a> {
    x_seg: &'a ResolvedSegment,
    y_seg: &'a ResolvedSegment,
    kind: LineConnectionKind,
    pt_offset: (f64, f64),
    seg_rect: RectPt,
    plot_clip: RectPt,
}

fn clip_and_offset_point_segment(
    from: PointPt,
    to: PointPt,
    seg_rect: RectPt,
    pt_offset: (f64, f64),
    plot_clip: RectPt,
) -> Option<(PointPt, PointPt)> {
    let (c0, c1) = clip_point_segment_to_rect(from, to, seg_rect)?;
    if pt_offset.0 == 0.0 && pt_offset.1 == 0.0 {
        return Some((c0, c1));
    }
    let s0 = PointPt::new(c0.x + pt_offset.0, c0.y + pt_offset.1);
    let s1 = PointPt::new(c1.x + pt_offset.0, c1.y + pt_offset.1);
    clip_point_segment_to_rect(s0, s1, plot_clip)
}

fn append_clipped_spline_run(cell_path: &mut Path2D, last_pt: &mut Option<PointPt>, run: &[(f64, f64)], ctx: SplineCellClipCtx<'_>) {
    let SplineCellClipCtx { x_seg, y_seg, kind, pt_offset, seg_rect, plot_clip } = ctx;
    let has_pt_offset = pt_offset.0 != 0.0 || pt_offset.1 != 0.0;
    // Fast path: when every vertex in the run lies inside this segment cell, emit native CubicTo directly.
    if !has_pt_offset
        && run.iter().all(|&(xv, yv)| x_seg.map_strict(xv).is_some() && y_seg.map_strict(yv).is_some())
        && let Some(pts) = project_run_unclamped_for_spline(run, x_seg, y_seg, (0.0, 0.0))
        && let Some(path) = build_connecting_path(&pts, kind)
    {
        cell_path.commands.extend(path.commands);
        *last_pt = None;
        return;
    }

    // Always project without page-space offset, clip to `seg_rect` first, then apply `pt_offset`
    // and clip to `plot_clip` so broken-axis cells never project duplicate traces across gaps.
    if let Some(proj) = project_run_unclamped_for_spline(run, x_seg, y_seg, (0.0, 0.0))
        && let Some(raw_path) = build_connecting_path(&proj, kind)
    {
        let mut cur: Option<PointPt> = None;
        for cmd in raw_path.commands {
            match cmd {
                PathCmd::MoveTo(p) => {
                    cur = Some(p);
                    *last_pt = None;
                }
                PathCmd::LineTo(to) => {
                    if let Some(from) = cur {
                        if let Some((c0, c1)) = clip_and_offset_point_segment(from, to, seg_rect, pt_offset, plot_clip) {
                            append_clipped_segment(cell_path, last_pt, c0, c1);
                        } else {
                            *last_pt = None;
                        }
                    }
                    cur = Some(to);
                }
                PathCmd::CubicTo { c1, c2, to } => {
                    if let Some(from) = cur {
                        if point_inside_rect(from, seg_rect)
                            && point_inside_rect(c1, seg_rect)
                            && point_inside_rect(c2, seg_rect)
                            && point_inside_rect(to, seg_rect)
                        {
                            let s_from = PointPt::new(from.x + pt_offset.0, from.y + pt_offset.1);
                            let s_c1 = PointPt::new(c1.x + pt_offset.0, c1.y + pt_offset.1);
                            let s_c2 = PointPt::new(c2.x + pt_offset.0, c2.y + pt_offset.1);
                            let s_to = PointPt::new(to.x + pt_offset.0, to.y + pt_offset.1);
                            if !has_pt_offset
                                || (point_inside_rect(s_from, plot_clip)
                                    && point_inside_rect(s_c1, plot_clip)
                                    && point_inside_rect(s_c2, plot_clip)
                                    && point_inside_rect(s_to, plot_clip))
                            {
                                let same_start = last_pt.is_some_and(|prev| (prev.x - s_from.x).abs() <= 1e-4 && (prev.y - s_from.y).abs() <= 1e-4);
                                if !same_start {
                                    cell_path.commands.push(PathCmd::MoveTo(s_from));
                                }
                                cell_path.commands.push(PathCmd::CubicTo { c1: s_c1, c2: s_c2, to: s_to });
                                *last_pt = Some(s_to);
                            } else {
                                const STEPS: usize = 24;
                                let mut prev_s = s_from;
                                for step in 1..=STEPS {
                                    let t = (step as f64) / (STEPS as f64);
                                    let next_s = eval_cubic(s_from, s_c1, s_c2, s_to, t);
                                    if let Some((a, b)) = clip_point_segment_to_rect(prev_s, next_s, plot_clip) {
                                        append_clipped_segment(cell_path, last_pt, a, b);
                                    } else {
                                        *last_pt = None;
                                    }
                                    prev_s = next_s;
                                }
                            }
                        } else {
                            const STEPS: usize = 24;
                            let mut prev_s = from;
                            for step in 1..=STEPS {
                                let t = (step as f64) / (STEPS as f64);
                                let next_s = eval_cubic(from, c1, c2, to, t);
                                if let Some((a, b)) = clip_and_offset_point_segment(prev_s, next_s, seg_rect, pt_offset, plot_clip) {
                                    append_clipped_segment(cell_path, last_pt, a, b);
                                } else {
                                    *last_pt = None;
                                }
                                prev_s = next_s;
                            }
                        }
                    }
                    cur = Some(to);
                }
                PathCmd::QuadTo { to, .. } => {
                    cur = Some(to);
                }
                PathCmd::Close => {}
            }
        }
        return;
    }

    // Extreme outlier or domain-incompatible segment: fall back to overflow-safe analytic line clipping.
    for pair in run.windows(2) {
        let &[p0, p1] = pair else { continue };
        if let Some((c0, c1)) = clip_edge_with_pt_offset(p0, p1, x_seg, y_seg, pt_offset, plot_clip) {
            append_clipped_segment(cell_path, last_pt, c0, c1);
        } else {
            *last_pt = None;
        }
    }
}

/// Streaming 0.5 pt X-column min/max polyline decimator (`CB-1159`).
///
/// Within each contiguous run of points falling in the same 0.5 pt X bucket, retains only
/// `(first, min_y, max_y, last)` in chronological order, collapsing 10^6-vertex dense time series
/// to O(plot_width_pt) vertices while preserving exact visual envelope and any X reversals.
struct MinMaxXDecimator {
    bucket: Option<XColumnBucket>,
    last_emitted: Option<PointPt>,
}

struct XColumnBucket {
    bx: i64,
    first: PointPt,
    min_pt: PointPt,
    min_ord: usize,
    max_pt: PointPt,
    max_ord: usize,
    last: PointPt,
    count: usize,
}

impl MinMaxXDecimator {
    fn new() -> Self {
        Self { bucket: None, last_emitted: None }
    }

    fn push_segment(&mut self, path: &mut Path2D, c0: PointPt, c1: PointPt) {
        let contiguous = self.bucket.as_ref().is_some_and(|b| (b.last.x - c0.x).abs() <= 1e-6 && (b.last.y - c0.y).abs() <= 1e-6);
        if !contiguous {
            self.flush_and_break(path);
            self.push_point(path, c0);
        }
        self.push_point(path, c1);
    }

    fn push_point(&mut self, path: &mut Path2D, pt: PointPt) {
        let bx = (pt.x * 2.0).floor() as i64;
        if let Some(ref mut b) = self.bucket {
            if b.bx == bx {
                let ord = b.count;
                if pt.y < b.min_pt.y {
                    b.min_pt = pt;
                    b.min_ord = ord;
                }
                if pt.y > b.max_pt.y {
                    b.max_pt = pt;
                    b.max_ord = ord;
                }
                b.last = pt;
                b.count += 1;
                return;
            }
            self.flush_bucket(path);
        }
        self.bucket = Some(XColumnBucket { bx, first: pt, min_pt: pt, min_ord: 0, max_pt: pt, max_ord: 0, last: pt, count: 1 });
    }

    fn flush_bucket(&mut self, path: &mut Path2D) {
        let Some(b) = self.bucket.take() else { return };
        let mut emit = |pt: PointPt| match self.last_emitted {
            None => {
                path.commands.push(PathCmd::MoveTo(pt));
                self.last_emitted = Some(pt);
            }
            Some(prev) => {
                if (prev.x - pt.x).abs() > 1e-6 || (prev.y - pt.y).abs() > 1e-6 {
                    path.commands.push(PathCmd::LineTo(pt));
                    self.last_emitted = Some(pt);
                }
            }
        };
        emit(b.first);
        if b.count > 2 {
            if b.min_ord <= b.max_ord {
                emit(b.min_pt);
                emit(b.max_pt);
            } else {
                emit(b.max_pt);
                emit(b.min_pt);
            }
        }
        emit(b.last);
    }

    fn flush_and_break(&mut self, path: &mut Path2D) {
        self.flush_bucket(path);
        self.last_emitted = None;
    }
}

/// Analytically clip XY connecting line runs per `(x_seg, y_seg)` cell, returning `(y_seg_idx, clip_rect, path)`.
pub(super) fn build_clipped_xy_cell_paths(
    data_runs: &[Vec<(f64, f64)>],
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    kind: LineConnectionKind,
    pt_offset: (f64, f64),
    plot_clip: RectPt,
) -> Vec<(usize, RectPt, Path2D)> {
    let mut out = Vec::new();
    let has_pt_offset = pt_offset.0 != 0.0 || pt_offset.1 != 0.0;
    for x_seg in &x_axis.segments {
        for (yi, y_seg) in y_axis.segments.iter().enumerate() {
            let seg_rect = segment_cell_rect(x_seg, y_seg);
            let cell_clip = if has_pt_offset { plot_clip } else { seg_rect };
            let decimate_threshold = ((seg_rect.width.max(1.0) * 4.0) as usize).max(2_048);
            for run in data_runs {
                if run.len() < 2 {
                    continue;
                }
                let mut run_path = Path2D::new();
                let mut last_pt: Option<PointPt> = None;
                let use_decimator = run.len() > decimate_threshold;
                match kind {
                    LineConnectionKind::PointToPoint => {
                        if use_decimator {
                            let mut dec = MinMaxXDecimator::new();
                            for pair in run.windows(2) {
                                let &[p0, p1] = pair else { continue };
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(p0, p1, x_seg, y_seg, pt_offset, plot_clip) {
                                    dec.push_segment(&mut run_path, c0, c1);
                                } else {
                                    dec.flush_and_break(&mut run_path);
                                }
                            }
                            dec.flush_and_break(&mut run_path);
                        } else {
                            for pair in run.windows(2) {
                                let &[p0, p1] = pair else { continue };
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(p0, p1, x_seg, y_seg, pt_offset, plot_clip) {
                                    append_clipped_segment(&mut run_path, &mut last_pt, c0, c1);
                                } else {
                                    last_pt = None;
                                }
                            }
                        }
                    }
                    LineConnectionKind::Staircase => {
                        if use_decimator {
                            let mut dec = MinMaxXDecimator::new();
                            for pair in run.windows(2) {
                                let &[p0, p1] = pair else { continue };
                                let corner = (p1.0, p0.1);
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(p0, corner, x_seg, y_seg, pt_offset, plot_clip) {
                                    dec.push_segment(&mut run_path, c0, c1);
                                } else {
                                    dec.flush_and_break(&mut run_path);
                                }
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(corner, p1, x_seg, y_seg, pt_offset, plot_clip) {
                                    dec.push_segment(&mut run_path, c0, c1);
                                } else {
                                    dec.flush_and_break(&mut run_path);
                                }
                            }
                            dec.flush_and_break(&mut run_path);
                        } else {
                            for pair in run.windows(2) {
                                let &[p0, p1] = pair else { continue };
                                let corner = (p1.0, p0.1);
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(p0, corner, x_seg, y_seg, pt_offset, plot_clip) {
                                    append_clipped_segment(&mut run_path, &mut last_pt, c0, c1);
                                } else {
                                    last_pt = None;
                                }
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(corner, p1, x_seg, y_seg, pt_offset, plot_clip) {
                                    append_clipped_segment(&mut run_path, &mut last_pt, c0, c1);
                                } else {
                                    last_pt = None;
                                }
                            }
                        }
                    }
                    LineConnectionKind::MonotonicCubicSpline | LineConnectionKind::AkimaSpline => {
                        append_clipped_spline_run(
                            &mut run_path,
                            &mut last_pt,
                            run,
                            SplineCellClipCtx { x_seg, y_seg, kind, pt_offset, seg_rect, plot_clip },
                        );
                    }
                }
                if !run_path.is_empty() {
                    out.push((yi, cell_clip, run_path));
                }
            }
        }
    }
    out
}

fn append_area_polyline(path: &mut Path2D, last_pt: &mut Option<PointPt>, pts: &[PointPt]) {
    if pts.len() < 2 {
        *last_pt = None;
        return;
    }
    for pair in pts.windows(2) {
        let &[p0, p1] = pair else { continue };
        append_clipped_segment(path, last_pt, p0, p1);
    }
}

fn append_clipped_spline_area_top(
    cell_path: &mut Path2D,
    last_pt: &mut Option<PointPt>,
    run: &[(f64, f64)],
    x_seg: &ResolvedSegment,
    y_seg: &ResolvedSegment,
    kind: LineConnectionKind,
    seg_rect: RectPt,
) {
    if let Some(proj) = project_run_unclamped_for_spline(run, x_seg, y_seg, (0.0, 0.0))
        && let Some(raw_path) = build_connecting_path(&proj, kind)
    {
        let mut cur: Option<PointPt> = None;
        for cmd in raw_path.commands {
            match cmd {
                PathCmd::MoveTo(p) => {
                    cur = Some(p);
                    *last_pt = None;
                }
                PathCmd::LineTo(to) => {
                    if let Some(from) = cur {
                        let pts = clip_point_segment_for_area_top(from, to, seg_rect);
                        append_area_polyline(cell_path, last_pt, &pts);
                    }
                    cur = Some(to);
                }
                PathCmd::CubicTo { c1, c2, to } => {
                    if let Some(from) = cur {
                        if point_inside_rect(from, seg_rect)
                            && point_inside_rect(c1, seg_rect)
                            && point_inside_rect(c2, seg_rect)
                            && point_inside_rect(to, seg_rect)
                        {
                            let same_start = last_pt.is_some_and(|prev| (prev.x - from.x).abs() <= 1e-4 && (prev.y - from.y).abs() <= 1e-4);
                            if !same_start {
                                cell_path.commands.push(PathCmd::MoveTo(from));
                            }
                            cell_path.commands.push(PathCmd::CubicTo { c1, c2, to });
                            *last_pt = Some(to);
                        } else {
                            const STEPS: usize = 24;
                            let mut prev_s = from;
                            for step in 1..=STEPS {
                                let t = (step as f64) / (STEPS as f64);
                                let next_s = eval_cubic(from, c1, c2, to, t);
                                let pts = clip_point_segment_for_area_top(prev_s, next_s, seg_rect);
                                append_area_polyline(cell_path, last_pt, &pts);
                                prev_s = next_s;
                            }
                        }
                    }
                    cur = Some(to);
                }
                PathCmd::QuadTo { to, .. } => {
                    cur = Some(to);
                }
                PathCmd::Close => {}
            }
        }
        return;
    }

    for pair in run.windows(2) {
        let &[p0, p1] = pair else { continue };
        let pts = clip_edge_for_area_top(p0, p1, x_seg, y_seg);
        append_area_polyline(cell_path, last_pt, &pts);
    }
}

/// Build per-cell area-fill upper boundary paths by clipping each run to the cell's X interval
/// and clamping its Y trajectory to the cell's Y interval (so an entirely off-scale upper curve
/// still produces the visible filled polygon between the baseline and the plot border).
pub(super) fn build_clipped_xy_area_cell_paths(
    data_runs: &[Vec<(f64, f64)>],
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    kind: LineConnectionKind,
    pt_offset: (f64, f64),
    plot_clip: RectPt,
) -> Vec<(usize, RectPt, Path2D)> {
    let mut out = Vec::new();
    let has_pt_offset = pt_offset.0 != 0.0 || pt_offset.1 != 0.0;
    for x_seg in &x_axis.segments {
        for (yi, y_seg) in y_axis.segments.iter().enumerate() {
            let seg_rect = segment_cell_rect(x_seg, y_seg);
            let cell_clip = if has_pt_offset { plot_clip } else { seg_rect };
            for run in data_runs {
                if run.len() < 2 {
                    continue;
                }
                let mut run_path = Path2D::new();
                let mut last_pt: Option<PointPt> = None;
                match kind {
                    LineConnectionKind::PointToPoint => {
                        for pair in run.windows(2) {
                            let &[p0, p1] = pair else { continue };
                            let pts = clip_edge_for_area_top(p0, p1, x_seg, y_seg);
                            append_area_polyline(&mut run_path, &mut last_pt, &pts);
                        }
                    }
                    LineConnectionKind::Staircase => {
                        for pair in run.windows(2) {
                            let &[p0, p1] = pair else { continue };
                            let corner = (p1.0, p0.1);
                            let pts0 = clip_edge_for_area_top(p0, corner, x_seg, y_seg);
                            append_area_polyline(&mut run_path, &mut last_pt, &pts0);
                            let pts1 = clip_edge_for_area_top(corner, p1, x_seg, y_seg);
                            append_area_polyline(&mut run_path, &mut last_pt, &pts1);
                        }
                    }
                    LineConnectionKind::MonotonicCubicSpline | LineConnectionKind::AkimaSpline => {
                        append_clipped_spline_area_top(&mut run_path, &mut last_pt, run, x_seg, y_seg, kind, seg_rect);
                    }
                }
                if !run_path.is_empty() {
                    out.push((yi, cell_clip, run_path));
                }
            }
        }
    }
    out
}

pub(super) fn build_area_polygon_from_path(mut top_path: Path2D, baseline_py: f64) -> Option<Path2D> {
    // Skip degenerate polygons where the entire clamped boundary coincides with the baseline
    // (e.g. both the curve and baseline lie on the same side outside this Y segment).
    let has_visible_height = top_path.commands.iter().any(|cmd| match *cmd {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => (p.y - baseline_py).abs() > 1e-6,
        PathCmd::QuadTo { control, to } => (control.y - baseline_py).abs() > 1e-6 || (to.y - baseline_py).abs() > 1e-6,
        PathCmd::CubicTo { c1, c2, to } => {
            (c1.y - baseline_py).abs() > 1e-6 || (c2.y - baseline_py).abs() > 1e-6 || (to.y - baseline_py).abs() > 1e-6
        }
        PathCmd::Close => false,
    });
    if !has_visible_height {
        return None;
    }
    // Convert interior MoveTo commands (from clipped peak exit/re-entry) into LineTo along the border
    // so the area under an off-scale peak remains continuously filled to the plot boundary.
    let mut seen_first = false;
    for cmd in &mut top_path.commands {
        if let PathCmd::MoveTo(p) = *cmd {
            if seen_first {
                *cmd = PathCmd::LineTo(p);
            } else {
                seen_first = true;
            }
        }
    }
    let (first, last) = path_start_and_end(&top_path)?;
    top_path.commands.push(PathCmd::LineTo(PointPt::new(last.x, baseline_py)));
    top_path.commands.push(PathCmd::LineTo(PointPt::new(first.x, baseline_py)));
    top_path.commands.push(PathCmd::Close);
    Some(top_path)
}

pub(super) fn build_connecting_path(run: &[PointPt], kind: LineConnectionKind) -> Option<Path2D> {
    let [first, rest @ ..] = run else {
        return None;
    };
    if rest.is_empty() {
        return None;
    }
    let mut commands = Vec::with_capacity(run.len() * 2);
    match kind {
        LineConnectionKind::PointToPoint => {
            commands.push(PathCmd::MoveTo(*first));
            for &p in rest {
                commands.push(PathCmd::LineTo(p));
            }
        }
        LineConnectionKind::Staircase => {
            commands.push(PathCmd::MoveTo(*first));
            for win in run.windows(2) {
                let &[p0, p1] = win else { continue };
                commands.push(PathCmd::LineTo(PointPt::new(p1.x, p0.y)));
                commands.push(PathCmd::LineTo(p1));
            }
        }
        LineConnectionKind::MonotonicCubicSpline => {
            append_hermite_path(&mut commands, run, false);
        }
        LineConnectionKind::AkimaSpline => {
            append_hermite_path(&mut commands, run, true);
        }
    }
    Some(Path2D { commands })
}

fn path_start_and_end(path: &Path2D) -> Option<(PointPt, PointPt)> {
    let first = match path.commands.first()? {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::QuadTo { to: p, .. } | PathCmd::CubicTo { to: p, .. } => *p,
        PathCmd::Close => return None,
    };
    let last = path.commands.iter().rev().find_map(|cmd| match cmd {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::QuadTo { to: p, .. } | PathCmd::CubicTo { to: p, .. } => Some(*p),
        PathCmd::Close => None,
    })?;
    Some((first, last))
}

/// Append a `MoveTo` + cubic Hermite spline segments (Fritsch & Carlson, *SIAM J. Numer. Anal.*
/// 17(2):238–246, 1980; Akima, *J. ACM* 17(4):589–602, 1970).
///
/// Supports strictly increasing scene `x`, strictly decreasing scene `x` (reversed X axes), and
/// unsorted runs with distinct `x` coordinates. Falls back deterministically to straight `LineTo`
/// segments when `n == 2` or when any two points have tied scene `x` (`|dx| <= 1e-9`).
fn append_hermite_path(commands: &mut Vec<PathCmd>, pts: &[PointPt], use_akima: bool) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    if let &[p0, p1] = pts {
        commands.push(PathCmd::MoveTo(p0));
        commands.push(PathCmd::LineTo(p1));
        return;
    }

    if pts.windows(2).all(|w| matches!(w, [a, b] if b.x > a.x + 1e-9)) {
        let tangents = compute_spline_slopes_increasing(pts, use_akima);
        emit_cubic_hermite_run(commands, pts, &tangents);
        return;
    }

    if pts.windows(2).all(|w| matches!(w, [a, b] if b.x < a.x - 1e-9)) {
        let rev_pts: Vec<PointPt> = pts.iter().copied().rev().collect();
        let mut tangents = compute_spline_slopes_increasing(&rev_pts, use_akima);
        tangents.reverse();
        emit_cubic_hermite_run(commands, pts, &tangents);
        return;
    }

    let mut sorted = pts.to_vec();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x));
    if sorted.windows(2).all(|w| matches!(w, [a, b] if b.x > a.x + 1e-9)) {
        let tangents = compute_spline_slopes_increasing(&sorted, use_akima);
        emit_cubic_hermite_run(commands, &sorted, &tangents);
    } else if let [first, rest @ ..] = pts {
        commands.push(PathCmd::MoveTo(*first));
        for &p in rest {
            commands.push(PathCmd::LineTo(p));
        }
    }
}

fn compute_spline_slopes_increasing(pts: &[PointPt], use_akima: bool) -> Vec<f64> {
    if use_akima { akima_slopes(pts) } else { fritsch_carlson_slopes(pts) }
}

fn emit_cubic_hermite_run(commands: &mut Vec<PathCmd>, pts: &[PointPt], tangents: &[f64]) {
    let Some(&first) = pts.first() else {
        return;
    };
    commands.push(PathCmd::MoveTo(first));
    for i in 0..(pts.len().saturating_sub(1)) {
        let (Some(&p0), Some(&p1), Some(&m0), Some(&m1)) = (pts.get(i), pts.get(i + 1), tangents.get(i), tangents.get(i + 1)) else {
            continue;
        };
        let dx = p1.x - p0.x;
        let c1 = PointPt::new(p0.x + dx / 3.0, p0.y + m0 * dx / 3.0);
        let c2 = PointPt::new(p1.x - dx / 3.0, p1.y - m1 * dx / 3.0);
        commands.push(PathCmd::CubicTo { c1, c2, to: p1 });
    }
}

fn fritsch_carlson_slopes(pts: &[PointPt]) -> Vec<f64> {
    let n = pts.len();
    if n < 2 {
        return vec![0.0; n];
    }
    let delta: Vec<f64> = pts
        .windows(2)
        .filter_map(|w| match w {
            [p0, p1] => {
                let dx = (p1.x - p0.x).max(1e-9);
                Some((p1.y - p0.y) / dx)
            }
            _ => None,
        })
        .collect();
    let mut m = vec![0.0; n];
    if let (Some(first_m), Some(&first_d)) = (m.first_mut(), delta.first()) {
        *first_m = first_d;
    }
    if let (Some(last_m), Some(&last_d)) = (m.last_mut(), delta.last()) {
        *last_m = last_d;
    }
    for i in 1..(n - 1) {
        let (Some(&d_prev), Some(&d_cur)) = (delta.get(i - 1), delta.get(i)) else { continue };
        let Some(slot) = m.get_mut(i) else { continue };
        if d_prev * d_cur <= 0.0 {
            *slot = 0.0;
        } else if let (Some(&p_prev), Some(&p_cur), Some(&p_next)) = (pts.get(i - 1), pts.get(i), pts.get(i + 1)) {
            let h0 = p_cur.x - p_prev.x;
            let h1 = p_next.x - p_cur.x;
            let w1 = 2.0 * h1 + h0;
            let w2 = h1 + 2.0 * h0;
            *slot = (w1 + w2) / (w1 / d_prev + w2 / d_cur);
        }
    }
    // Enforce Fritsch-Carlson overshoot cap
    for (i, &d) in delta.iter().enumerate() {
        let Some([mi, mi1]) = m.get_mut(i..=i + 1) else { continue };
        if d.abs() < 1e-12 {
            *mi = 0.0;
            *mi1 = 0.0;
        } else {
            let alpha = *mi / d;
            let beta = *mi1 / d;
            let sq = alpha * alpha + beta * beta;
            if sq > 9.0 {
                let tau = 3.0 / sq.sqrt();
                *mi = tau * alpha * d;
                *mi1 = tau * beta * d;
            }
        }
    }
    m
}

fn akima_slopes(pts: &[PointPt]) -> Vec<f64> {
    let n = pts.len();
    if n < 2 {
        return vec![0.0; n];
    }
    let m_len = n - 1;
    let mut s = Vec::with_capacity(m_len + 4);
    s.push(0.0);
    s.push(0.0);
    for win in pts.windows(2) {
        if let &[p0, p1] = win {
            let dx = (p1.x - p0.x).max(1e-9);
            s.push((p1.y - p0.y) / dx);
        }
    }
    s.push(0.0);
    s.push(0.0);
    // Boundary chord extensions per Akima (1970)
    let s_at = |buf: &[f64], idx: usize| buf.get(idx).copied().unwrap_or(0.0);
    let s1 = 2.0 * s_at(&s, 2) - s_at(&s, 3.min(m_len + 1));
    if let Some(slot) = s.get_mut(1) {
        *slot = s1;
    }
    let s0 = 2.0 * s1 - s_at(&s, 2);
    if let Some(slot) = s.first_mut() {
        *slot = s0;
    }
    let sm2 = 2.0 * s_at(&s, m_len + 1) - s_at(&s, m_len.max(2));
    if let Some(slot) = s.get_mut(m_len + 2) {
        *slot = sm2;
    }
    let sm3 = 2.0 * sm2 - s_at(&s, m_len + 1);
    if let Some(slot) = s.get_mut(m_len + 3) {
        *slot = sm3;
    }

    let mut out = vec![0.0; n];
    for (slot, win) in out.iter_mut().zip(s.windows(4)) {
        let &[sm2_v, sm1_v, s0_v, sp1_v] = win else { continue };
        let w1 = (sp1_v - s0_v).abs();
        let w2 = (sm1_v - sm2_v).abs();
        let denom = w1 + w2;
        *slot = if denom > 1e-12 { (w1 * sm1_v + w2 * s0_v) / denom } else { 0.5 * (sm1_v + s0_v) };
    }
    out
}
