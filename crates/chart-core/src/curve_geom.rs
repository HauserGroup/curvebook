//! Panic-free `kurbo` geometry bridge for `curvebook-chart`:
//!
//! - Bidirectional `Path2D <-> kurbo::BezPath` conversion filtering non-finite coordinates.
//! - Analytic cubic Bézier clipping against axis-aligned rectangles (`PathSeg::intersect_line` +
//!   `ParamCurve::subsegment`), preserving native `PathCmd::CubicTo` segments.
//! - Exact tight path bounding boxes via `ParamCurveExtrema::bounding_box`.

use std::ops::Range;

use curvebook_math::SafeClamp;
use kurbo::{
    BezPath, CubicBez, CurveFitSample, Line, ParamCurve, ParamCurveExtrema, ParamCurveFit, PathEl, PathSeg, Point, Rect, Vec2, fit_to_bezpath,
};

use crate::scene::{Path2D, PathCmd, PointPt, RectPt};

/// Default geometric tolerance (in PostScript points) for cubic Bézier curve fitting
/// (`0.15 pt` ≈ 0.6 px at 300 DPI).
pub const DEFAULT_CURVE_FIT_TOLERANCE_PT: f64 = 0.15;

const MIN_CURVE_FIT_TOLERANCE_PT: f64 = 0.05;
const MAX_CURVE_FIT_TOLERANCE_PT: f64 = 2.0;
const INSIDE_EPS_PT: f64 = 1e-6;
const PARAM_DEDUP_EPS: f64 = 1e-9;

#[inline]
fn is_finite_point(p: PointPt) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

#[inline]
fn is_finite_kurbo_point(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

#[inline]
fn is_finite_rect(r: RectPt) -> bool {
    r.x.is_finite()
        && r.y.is_finite()
        && r.width.is_finite()
        && r.height.is_finite()
        && r.width >= 0.0
        && r.height >= 0.0
        && r.right().is_finite()
        && r.bottom().is_finite()
}

#[inline]
fn to_kurbo_point(p: PointPt) -> Point {
    Point::new(p.x, p.y)
}

#[inline]
fn from_kurbo_point(p: Point) -> PointPt {
    PointPt::new(p.x, p.y)
}

#[inline]
fn point_inside_rect_eps(p: PointPt, r: RectPt, eps: f64) -> bool {
    is_finite_point(p) && p.x >= r.x - eps && p.x <= r.right() + eps && p.y >= r.y - eps && p.y <= r.bottom() + eps
}

#[inline]
fn clamp_point_to_rect(p: PointPt, r: RectPt) -> PointPt {
    let x = if p.x < r.x {
        r.x
    } else if p.x > r.right() {
        r.right()
    } else {
        p.x
    };
    let y = if p.y < r.y {
        r.y
    } else if p.y > r.bottom() {
        r.bottom()
    } else {
        p.y
    };
    PointPt::new(x, y)
}

/// Convert a CurveBook [`Path2D`] into a [`kurbo::BezPath`], skipping commands with non-finite
/// coordinates and ensuring every drawing command is preceded by a valid `MoveTo`.
#[must_use]
pub fn path_to_bezpath(path: &Path2D) -> BezPath {
    let mut bez = BezPath::with_capacity(path.commands.len());
    let mut has_move = false;
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if is_finite_point(p) {
                    bez.move_to(to_kurbo_point(p));
                    has_move = true;
                } else {
                    has_move = false;
                }
            }
            PathCmd::LineTo(p) => {
                if is_finite_point(p) {
                    if has_move {
                        bez.line_to(to_kurbo_point(p));
                    } else {
                        bez.move_to(to_kurbo_point(p));
                        has_move = true;
                    }
                } else {
                    has_move = false;
                }
            }
            PathCmd::QuadTo { control, to } => {
                if is_finite_point(control) && is_finite_point(to) {
                    if has_move {
                        bez.quad_to(to_kurbo_point(control), to_kurbo_point(to));
                    } else {
                        bez.move_to(to_kurbo_point(to));
                        has_move = true;
                    }
                } else {
                    has_move = false;
                }
            }
            PathCmd::CubicTo { c1, c2, to } => {
                if is_finite_point(c1) && is_finite_point(c2) && is_finite_point(to) {
                    if has_move {
                        bez.curve_to(to_kurbo_point(c1), to_kurbo_point(c2), to_kurbo_point(to));
                    } else {
                        bez.move_to(to_kurbo_point(to));
                        has_move = true;
                    }
                } else {
                    has_move = false;
                }
            }
            PathCmd::Close => {
                if has_move {
                    bez.close_path();
                }
            }
        }
    }
    bez
}

/// Convert a [`kurbo::BezPath`] back into a CurveBook [`Path2D`], filtering any non-finite
/// coordinates.
#[must_use]
pub fn bezpath_to_path(bez: &BezPath) -> Path2D {
    let mut commands = Vec::with_capacity(bez.elements().len());
    let mut has_move = false;
    for el in bez.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                if is_finite_kurbo_point(p) {
                    commands.push(PathCmd::MoveTo(from_kurbo_point(p)));
                    has_move = true;
                } else {
                    has_move = false;
                }
            }
            PathEl::LineTo(p) => {
                if is_finite_kurbo_point(p) {
                    if has_move {
                        commands.push(PathCmd::LineTo(from_kurbo_point(p)));
                    } else {
                        commands.push(PathCmd::MoveTo(from_kurbo_point(p)));
                        has_move = true;
                    }
                } else {
                    has_move = false;
                }
            }
            PathEl::QuadTo(control, to) => {
                if is_finite_kurbo_point(control) && is_finite_kurbo_point(to) {
                    if has_move {
                        commands.push(PathCmd::QuadTo { control: from_kurbo_point(control), to: from_kurbo_point(to) });
                    } else {
                        commands.push(PathCmd::MoveTo(from_kurbo_point(to)));
                        has_move = true;
                    }
                } else {
                    has_move = false;
                }
            }
            PathEl::CurveTo(c1, c2, to) => {
                if is_finite_kurbo_point(c1) && is_finite_kurbo_point(c2) && is_finite_kurbo_point(to) {
                    if has_move {
                        commands.push(PathCmd::CubicTo { c1: from_kurbo_point(c1), c2: from_kurbo_point(c2), to: from_kurbo_point(to) });
                    } else {
                        commands.push(PathCmd::MoveTo(from_kurbo_point(to)));
                        has_move = true;
                    }
                } else {
                    has_move = false;
                }
            }
            PathEl::ClosePath => {
                if has_move {
                    commands.push(PathCmd::Close);
                }
            }
        }
    }
    Path2D { commands }
}

/// Analytically clip a cubic Bézier curve `(p0, c1, c2, p3)` to an axis-aligned rectangle `rect`.
///
/// Returns zero or more native cubic sub-segments `(p0, c1, c2, p3)` that lie inside `rect`.
/// Uses `kurbo`'s cubic-line intersection and exact de Casteljau subdivision (`subsegment`),
/// avoiding fixed-step polyline approximations.
#[must_use]
pub fn clip_cubic_to_rect(p0: PointPt, c1: PointPt, c2: PointPt, p3: PointPt, rect: RectPt) -> Vec<(PointPt, PointPt, PointPt, PointPt)> {
    if !is_finite_point(p0) || !is_finite_point(c1) || !is_finite_point(c2) || !is_finite_point(p3) || !is_finite_rect(rect) {
        return Vec::new();
    }

    // Fast-accept: convex hull of control points lies completely inside `rect`.
    if point_inside_rect_eps(p0, rect, INSIDE_EPS_PT)
        && point_inside_rect_eps(c1, rect, INSIDE_EPS_PT)
        && point_inside_rect_eps(c2, rect, INSIDE_EPS_PT)
        && point_inside_rect_eps(p3, rect, INSIDE_EPS_PT)
    {
        return vec![(p0, c1, c2, p3)];
    }

    let cubic = CubicBez::new(to_kurbo_point(p0), to_kurbo_point(c1), to_kurbo_point(c2), to_kurbo_point(p3));
    let bbox = cubic.bounding_box();
    if !bbox.x0.is_finite() || !bbox.y0.is_finite() || !bbox.x1.is_finite() || !bbox.y1.is_finite() {
        return Vec::new();
    }

    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.right();
    let y1 = rect.bottom();

    // Fast-reject: exact curve bounding box does not intersect `rect`.
    if bbox.x1 < x0 - INSIDE_EPS_PT || bbox.x0 > x1 + INSIDE_EPS_PT || bbox.y1 < y0 - INSIDE_EPS_PT || bbox.y0 > y1 + INSIDE_EPS_PT {
        return Vec::new();
    }

    // Fast-accept when exact curve extrema (not just control hull) lie completely inside `rect`.
    if bbox.x0 >= x0 - INSIDE_EPS_PT && bbox.x1 <= x1 + INSIDE_EPS_PT && bbox.y0 >= y0 - INSIDE_EPS_PT && bbox.y1 <= y1 + INSIDE_EPS_PT {
        return vec![(p0, c1, c2, p3)];
    }

    // Build 4 non-degenerate infinite boundary lines of `rect`.
    let y_span_end = if (y1 - y0).abs() > 0.0 { y1 } else { y0 + 1.0 };
    let x_span_end = if (x1 - x0).abs() > 0.0 { x1 } else { x0 + 1.0 };
    let edges = [
        Line::new(Point::new(x0, y0), Point::new(x0, y_span_end)),
        Line::new(Point::new(x1, y0), Point::new(x1, y_span_end)),
        Line::new(Point::new(x0, y0), Point::new(x_span_end, y0)),
        Line::new(Point::new(x0, y1), Point::new(x_span_end, y1)),
    ];

    let seg = PathSeg::Cubic(cubic);
    let mut ts: Vec<f64> = Vec::with_capacity(14);
    ts.push(0.0);
    ts.push(1.0);
    for edge in edges {
        for hit in seg.intersect_line(edge) {
            let t = hit.segment_t;
            if t.is_finite() && t > PARAM_DEDUP_EPS && t < 1.0 - PARAM_DEDUP_EPS {
                ts.push(t);
            }
        }
    }
    ts.sort_by(f64::total_cmp);

    // Deduplicate sorted parameters within `PARAM_DEDUP_EPS`.
    let mut unique_ts: Vec<f64> = Vec::with_capacity(ts.len());
    for t in ts {
        if unique_ts.last().is_none_or(|&prev| (t - prev).abs() > PARAM_DEDUP_EPS) {
            unique_ts.push(t);
        }
    }

    // Merge consecutive intervals whose midpoint lies inside `rect` so infinite-line
    // extensions never cause unnecessary splits.
    let mut inside_runs: Vec<(f64, f64)> = Vec::new();
    for pair in unique_ts.windows(2) {
        let &[t_a, t_b] = pair else { continue };
        if t_b - t_a <= PARAM_DEDUP_EPS {
            continue;
        }
        let mid = from_kurbo_point(cubic.eval(0.5 * (t_a + t_b)));
        if point_inside_rect_eps(mid, rect, INSIDE_EPS_PT) {
            if let Some(last) = inside_runs.last_mut()
                && (t_a - last.1).abs() <= PARAM_DEDUP_EPS
            {
                last.1 = t_b;
            } else {
                inside_runs.push((t_a, t_b));
            }
        }
    }

    let mut out = Vec::with_capacity(inside_runs.len());
    for (t_a, t_b) in inside_runs {
        let sub = cubic.subsegment(t_a..t_b);
        let sp0 = clamp_point_to_rect(from_kurbo_point(sub.p0), rect);
        let sc1 = from_kurbo_point(sub.p1);
        let sc2 = from_kurbo_point(sub.p2);
        let sp3 = clamp_point_to_rect(from_kurbo_point(sub.p3), rect);
        if is_finite_point(sp0) && is_finite_point(sc1) && is_finite_point(sc2) && is_finite_point(sp3) {
            out.push((sp0, sc1, sc2, sp3));
        }
    }
    out
}

/// Compute the exact tight axis-aligned bounding box of `path` in PostScript points using
/// `kurbo`'s analytic curve extrema (`ParamCurveExtrema`).
///
/// Returns `None` if `path` is empty, contains any non-finite coordinate, or produces a
/// non-finite bounding box.
#[must_use]
pub fn path_tight_bounds_pt(path: &Path2D) -> Option<RectPt> {
    if path.commands.is_empty() {
        return None;
    }
    // Reject any path containing non-finite coordinates up front.
    for cmd in &path.commands {
        let ok = match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => is_finite_point(p),
            PathCmd::QuadTo { control, to } => is_finite_point(control) && is_finite_point(to),
            PathCmd::CubicTo { c1, c2, to } => is_finite_point(c1) && is_finite_point(c2) && is_finite_point(to),
            PathCmd::Close => true,
        };
        if !ok {
            return None;
        }
    }

    let bez = path_to_bezpath(path);
    let mut acc: Option<Rect> = None;
    for seg in bez.segments() {
        let b = seg.bounding_box();
        if !b.x0.is_finite() || !b.y0.is_finite() || !b.x1.is_finite() || !b.y1.is_finite() {
            return None;
        }
        acc = Some(match acc {
            Some(prev) => prev.union(b),
            None => b,
        });
    }

    // Handle degenerate paths containing only MoveTo commands (no segments).
    if acc.is_none() {
        for el in bez.elements() {
            if let PathEl::MoveTo(p) = el {
                let b = Rect::new(p.x, p.y, p.x, p.y);
                acc = Some(match acc {
                    Some(prev) => prev.union(b),
                    None => b,
                });
            }
        }
    }

    let rect = acc?;
    let w = rect.x1 - rect.x0;
    let h = rect.y1 - rect.y0;
    if !rect.x0.is_finite() || !rect.y0.is_finite() || !w.is_finite() || !h.is_finite() {
        return None;
    }
    Some(RectPt::new(rect.x0, rect.y0, w.max(0.0), h.max(0.0)))
}

struct PiecewiseLinearCurve<'a> {
    pts: &'a [PointPt],
    cum: &'a [f64],
    tangents: Vec<Vec2>,
}

impl<'a> PiecewiseLinearCurve<'a> {
    fn new(pts: &'a [PointPt], cum: &'a [f64]) -> Self {
        let n = pts.len();
        let mut tangents = Vec::with_capacity(n);
        for k in 0..n {
            let t = if k == 0 {
                // One-sided second-order tangent at start when >= 3 points exist.
                if let (Some(&p0), Some(&p1), Some(&p2), Some(&u0), Some(&u1), Some(&u2)) =
                    (pts.first(), pts.get(1), pts.get(2), cum.first(), cum.get(1), cum.get(2))
                {
                    let h0 = (u1 - u0).max(1e-12);
                    let h1 = (u2 - u1).max(1e-12);
                    let w0 = -(2.0 * h0 + h1) / (h0 * (h0 + h1));
                    let w1 = (h0 + h1) / (h0 * h1);
                    let w2 = -h0 / (h1 * (h0 + h1));
                    Vec2::new(w0 * p0.x + w1 * p1.x + w2 * p2.x, w0 * p0.y + w1 * p1.y + w2 * p2.y)
                } else {
                    Vec2::ZERO
                }
            } else if k + 1 == n {
                if let (Some(&p0), Some(&p1), Some(&p2), Some(&u0), Some(&u1), Some(&u2)) = (
                    pts.get(n.saturating_sub(3)),
                    pts.get(n.saturating_sub(2)),
                    pts.last(),
                    cum.get(n.saturating_sub(3)),
                    cum.get(n.saturating_sub(2)),
                    cum.last(),
                ) {
                    let h0 = (u1 - u0).max(1e-12);
                    let h1 = (u2 - u1).max(1e-12);
                    let w0 = h1 / (h0 * (h0 + h1));
                    let w1 = -(h0 + h1) / (h0 * h1);
                    let w2 = (h0 + 2.0 * h1) / (h1 * (h0 + h1));
                    Vec2::new(w0 * p0.x + w1 * p1.x + w2 * p2.x, w0 * p0.y + w1 * p1.y + w2 * p2.y)
                } else {
                    Vec2::ZERO
                }
            } else if let (Some(&prev), Some(&next), Some(&u_prev), Some(&u_next)) = (pts.get(k - 1), pts.get(k + 1), cum.get(k - 1), cum.get(k + 1))
            {
                let du = (u_next - u_prev).max(1e-12);
                Vec2::new((next.x - prev.x) / du, (next.y - prev.y) / du)
            } else {
                Vec2::ZERO
            };
            tangents.push(t);
        }
        Self { pts, cum, tangents }
    }

    fn segment_index_for(&self, t: f64, sign: f64) -> usize {
        let last_seg = self.pts.len().saturating_sub(2);
        let pos = self.cum.partition_point(|&u| u <= t);
        let mut i = pos.saturating_sub(1).min(last_seg);
        if sign < 0.0
            && i > 0
            && let Some(&knot) = self.cum.get(i)
            && (t - knot).abs() <= 1e-12
        {
            i -= 1;
        }
        i
    }

    fn eval_on_segment(&self, i: usize, t: f64) -> (Point, Vec2, f64) {
        let (Some(&p0), Some(&p1), Some(&t0), Some(&t1)) = (self.pts.get(i), self.pts.get(i + 1), self.cum.get(i), self.cum.get(i + 1)) else {
            return (Point::ZERO, Vec2::ZERO, 0.0);
        };
        let dt = (t1 - t0).max(1e-12);
        let local = ((t - t0) / dt).clamp_or_lo(0.0, 1.0);
        let px = p0.x + local * (p1.x - p0.x);
        let py = p0.y + local * (p1.y - p0.y);
        let deriv = Vec2::new((p1.x - p0.x) / dt, (p1.y - p0.y) / dt);
        (Point::new(px, py), deriv, local)
    }
}

impl ParamCurveFit for PiecewiseLinearCurve<'_> {
    fn sample_pt_tangent(&self, t: f64, sign: f64) -> CurveFitSample {
        let tc = if t.is_finite() { t.clamp_or_lo(0.0, 1.0) } else { 0.0 };
        let i = self.segment_index_for(tc, sign);
        let (p, seg_deriv, local) = self.eval_on_segment(i, tc);
        let tangent = match (self.tangents.get(i), self.tangents.get(i + 1)) {
            (Some(&ta), Some(&tb)) => {
                let interp = ta * (1.0 - local) + tb * local;
                if interp.hypot2() > 1e-12 { interp } else { seg_deriv }
            }
            _ => seg_deriv,
        };
        CurveFitSample { p, tangent }
    }

    fn sample_pt_deriv(&self, t: f64) -> (Point, Vec2) {
        let tc = if t.is_finite() { t.clamp_or_lo(0.0, 1.0) } else { 0.0 };
        let i = self.segment_index_for(tc, 1.0);
        let (p, deriv, _) = self.eval_on_segment(i, tc);
        (p, deriv)
    }

    fn break_cusp(&self, range: Range<f64>) -> Option<f64> {
        // Detect sharp corners (> 60 deg turn) strictly inside `range` so kinks (e.g. clipped
        // axis-floor flats) split cleanly without Bézier overshoot.
        const COS_CUSP_THRESHOLD: f64 = 0.5;
        let lo = range.start + 1e-9;
        let hi = range.end - 1e-9;
        if hi <= lo || self.pts.len() < 3 {
            return None;
        }
        let start_idx = self.cum.partition_point(|&u| u <= lo).max(1);
        let end_idx = self.cum.partition_point(|&u| u < hi).min(self.pts.len().saturating_sub(1));
        let mut best: Option<(f64, f64)> = None;
        for k in start_idx..end_idx {
            let (Some(&prev), Some(&curr), Some(&next), Some(&tk)) = (self.pts.get(k - 1), self.pts.get(k), self.pts.get(k + 1), self.cum.get(k))
            else {
                continue;
            };
            let v0x = curr.x - prev.x;
            let v0y = curr.y - prev.y;
            let v1x = next.x - curr.x;
            let v1y = next.y - curr.y;
            let l0 = v0x.hypot(v0y);
            let l1 = v1x.hypot(v1y);
            if l0 <= 1e-12 || l1 <= 1e-12 {
                continue;
            }
            let cos_angle = (v0x * v1x + v0y * v1y) / (l0 * l1);
            if cos_angle < COS_CUSP_THRESHOLD && best.is_none_or(|(best_cos, _)| cos_angle < best_cos) {
                best = Some((cos_angle, tk));
            }
        }
        best.map(|(_, tk)| tk)
    }
}

fn plain_polyline_path(pts: &[PointPt]) -> Path2D {
    let mut commands = Vec::with_capacity(pts.len());
    for &p in pts {
        if !is_finite_point(p) {
            continue;
        }
        if commands.is_empty() {
            commands.push(PathCmd::MoveTo(p));
        } else {
            commands.push(PathCmd::LineTo(p));
        }
    }
    Path2D { commands }
}

fn dist_point_to_segment_sq(p: PointPt, a: PointPt, b: PointPt) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-18 {
        let ex = p.x - a.x;
        let ey = p.y - a.y;
        return ex * ex + ey * ey;
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp_or_lo(0.0, 1.0);
    let qx = a.x + t * dx;
    let qy = a.y + t * dy;
    let ex = p.x - qx;
    let ey = p.y - qy;
    ex * ex + ey * ey
}

fn sample_exceeds_poly_limit(sample: PointPt, poly: &[PointPt], limit_sq: f64, seg_cursor: &mut usize) -> bool {
    let n_segs = poly.len().saturating_sub(1);
    if n_segs == 0 {
        return false;
    }
    let center = (*seg_cursor).min(n_segs - 1);
    let check_seg = |idx: usize| -> bool { matches!(poly.get(idx..=idx + 1), Some([a, b]) if dist_point_to_segment_sq(sample, *a, *b) <= limit_sq) };
    if check_seg(center) {
        *seg_cursor = center;
        return false;
    }
    for offset in 1..n_segs {
        if let Some(fwd) = center.checked_add(offset)
            && fwd < n_segs
            && check_seg(fwd)
        {
            *seg_cursor = fwd;
            return false;
        }
        if let Some(back) = center.checked_sub(offset)
            && check_seg(back)
        {
            *seg_cursor = back;
            return false;
        }
    }
    true
}

fn fitted_path_exceeds_tolerance(fitted: &Path2D, poly: &[PointPt], limit_pt: f64) -> bool {
    if poly.len() < 2 {
        return false;
    }
    let limit_sq = limit_pt * limit_pt;
    let mut seg_cursor = 0usize;
    let mut cur: Option<PointPt> = None;
    for cmd in &fitted.commands {
        match *cmd {
            PathCmd::MoveTo(p) => cur = Some(p),
            PathCmd::LineTo(p) => cur = Some(p),
            PathCmd::QuadTo { control, to } => {
                if let Some(p0) = cur {
                    for s in 1_u8..16_u8 {
                        let t = f64::from(s) / 16.0;
                        let mt = 1.0 - t;
                        let sample = PointPt::new(
                            mt * mt * p0.x + 2.0 * mt * t * control.x + t * t * to.x,
                            mt * mt * p0.y + 2.0 * mt * t * control.y + t * t * to.y,
                        );
                        if sample_exceeds_poly_limit(sample, poly, limit_sq, &mut seg_cursor) {
                            return true;
                        }
                    }
                }
                cur = Some(to);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                if let Some(p0) = cur {
                    for s in 1_u8..16_u8 {
                        let t = f64::from(s) / 16.0;
                        let mt = 1.0 - t;
                        let mt2 = mt * mt;
                        let t2 = t * t;
                        let w0 = mt2 * mt;
                        let w1 = 3.0 * mt2 * t;
                        let w2 = 3.0 * mt * t2;
                        let w3 = t2 * t;
                        let sample = PointPt::new(w0 * p0.x + w1 * c1.x + w2 * c2.x + w3 * to.x, w0 * p0.y + w1 * c1.y + w2 * c2.y + w3 * to.y);
                        if sample_exceeds_poly_limit(sample, poly, limit_sq, &mut seg_cursor) {
                            return true;
                        }
                    }
                }
                cur = Some(to);
            }
            PathCmd::Close => {}
        }
    }
    false
}

fn clamp_fitted_endpoints(fitted: &mut Path2D, clean: &[PointPt]) {
    if let (Some(&first_pt), Some(PathCmd::MoveTo(p))) = (clean.first(), fitted.commands.first_mut()) {
        *p = first_pt;
    }
    if let Some(&last_pt) = clean.last()
        && let Some(last_cmd) = fitted.commands.last_mut()
    {
        match last_cmd {
            PathCmd::LineTo(p) | PathCmd::MoveTo(p) => *p = last_pt,
            PathCmd::QuadTo { to, .. } | PathCmd::CubicTo { to, .. } => *to = last_pt,
            PathCmd::Close => {}
        }
    }
}

/// Fit a dense smooth polyline `pts` to an error-bounded sequence of native cubic Bézier
/// segments using `kurbo::fit_to_bezpath`.
///
/// - Filters non-finite points and collapses consecutive duplicates within `1e-9 pt`.
/// - Clamps `tolerance_pt` safely to `[0.05, 2.0]` pt (defaulting to `0.15 pt` if non-finite).
/// - Preserves exact start and end endpoints.
/// - Falls back to a plain `LineTo` polyline when fewer than 4 distinct points are present or
///   if the fitted path has more commands than the input polyline.
#[must_use]
pub fn fit_polyline_to_cubics(pts: &[PointPt], tolerance_pt: f64) -> Path2D {
    let mut clean: Vec<PointPt> = Vec::with_capacity(pts.len());
    let mut cum: Vec<f64> = Vec::with_capacity(pts.len());
    let mut total_len = 0.0_f64;

    for &p in pts {
        if !is_finite_point(p) {
            continue;
        }
        if let Some(&prev) = clean.last() {
            let d = (p.x - prev.x).hypot(p.y - prev.y);
            if !d.is_finite() || d <= 1e-9 {
                continue;
            }
            total_len += d;
        }
        clean.push(p);
        cum.push(total_len);
    }

    if clean.len() < 4 || !total_len.is_finite() || total_len <= 1e-6 {
        return plain_polyline_path(&clean);
    }

    // Normalize cumulative chord lengths to [0.0, 1.0].
    for u in &mut cum {
        *u /= total_len;
    }
    if let Some(first) = cum.first_mut() {
        *first = 0.0;
    }
    if let Some(last) = cum.last_mut() {
        *last = 1.0;
    }

    let tol = if tolerance_pt.is_finite() {
        tolerance_pt.clamp_or_lo(MIN_CURVE_FIT_TOLERANCE_PT, MAX_CURVE_FIT_TOLERANCE_PT)
    } else {
        DEFAULT_CURVE_FIT_TOLERANCE_PT
    };

    // Fast path for monotonic collinear / straight polylines (e.g. linear regression fits, half-violin spines):
    // collapse directly to a single exact `MoveTo` + `LineTo`, rejecting backtracking excursions.
    if let (Some(&first), Some(&last)) = (clean.first(), clean.last()) {
        let dx = last.x - first.x;
        let dy = last.y - first.y;
        let span = dx.hypot(dy);
        if span > 1e-9 && total_len <= span + 2.0 * tol {
            let mut prev_proj = -tol;
            let mut monotonic_collinear = true;
            for &p in &clean {
                let rx = p.x - first.x;
                let ry = p.y - first.y;
                let dev = (rx * dy - ry * dx).abs() / span;
                let proj = (rx * dx + ry * dy) / span;
                if !dev.is_finite() || !proj.is_finite() || dev > tol || proj < -tol || proj > span + tol || proj < prev_proj - tol {
                    monotonic_collinear = false;
                    break;
                }
                prev_proj = prev_proj.max(proj);
            }
            if monotonic_collinear {
                return Path2D { commands: vec![PathCmd::MoveTo(first), PathCmd::LineTo(last)] };
            }
        }
    }

    let curve = PiecewiseLinearCurve::new(&clean, &cum);
    // `kurbo::fit_to_bezpath` uses quadrature-estimated error; scaling its internal accuracy
    // budget by 0.25x keeps smooth fits compact while guarding worst-case overshoot.
    let mut fitted = bezpath_to_path(&fit_to_bezpath(&curve, 0.25 * tol));
    if fitted.commands.len() < 2 || fitted.commands.len() > clean.len() {
        return plain_polyline_path(&clean);
    }
    clamp_fitted_endpoints(&mut fitted, &clean);

    let limit = 1.5 * tol;
    if fitted_path_exceeds_tolerance(&fitted, &clean, limit) {
        let mut tighter = bezpath_to_path(&fit_to_bezpath(&curve, 0.1 * tol));
        clamp_fitted_endpoints(&mut tighter, &clean);
        if tighter.commands.len() < 2 || tighter.commands.len() > clean.len() || fitted_path_exceeds_tolerance(&tighter, &clean, limit) {
            return plain_polyline_path(&clean);
        }
        return tighter;
    }

    fitted
}

/// Build a closed smooth violin contour by fitting the right and left KDE flanks with
/// [`fit_polyline_to_cubics`] and stitching them into a single closed [`Path2D`].
#[must_use]
pub fn build_fitted_violin_path(right_pts: &[PointPt], left_pts: &[PointPt], tolerance_pt: f64) -> Path2D {
    let right_path = fit_polyline_to_cubics(right_pts, tolerance_pt);
    let rev_left: Vec<PointPt> = left_pts.iter().copied().rev().collect();
    let left_path = fit_polyline_to_cubics(&rev_left, tolerance_pt);

    if right_path.is_empty() && left_path.is_empty() {
        return Path2D::new();
    }

    let mut commands = Vec::with_capacity(right_path.commands.len() + left_path.commands.len() + 1);
    let mut last_pt: Option<PointPt> = None;
    for cmd in right_path.commands {
        if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::QuadTo { to: p, .. } | PathCmd::CubicTo { to: p, .. } = cmd {
            last_pt = Some(p);
        }
        commands.push(cmd);
    }
    for (idx, cmd) in left_path.commands.into_iter().enumerate() {
        if idx == 0
            && let PathCmd::MoveTo(p) = cmd
        {
            if let Some(prev) = last_pt {
                if (prev.x - p.x).abs() > 1e-6 || (prev.y - p.y).abs() > 1e-6 {
                    commands.push(PathCmd::LineTo(p));
                }
            } else {
                commands.push(PathCmd::MoveTo(p));
            }
            continue;
        }
        commands.push(cmd);
    }
    if !commands.is_empty() {
        commands.push(PathCmd::Close);
    }
    Path2D { commands }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_path_exceeds_tolerance_enforced_above_200k_work_product() {
        let poly: Vec<PointPt> = (0..2_002).map(|i| PointPt::new(i as f64, 0.0)).collect();
        let mut commands = Vec::with_capacity(121);
        commands.push(PathCmd::MoveTo(PointPt::new(0.0, 0.0)));
        for seg in 0..120 {
            let x0 = (seg as f64) * 16.0;
            let x1 = x0 + 16.0;
            let bulge_y = if seg == 60 { 12.0 } else { 0.0 };
            commands.push(PathCmd::CubicTo { c1: PointPt::new(x0 + 5.0, bulge_y), c2: PointPt::new(x1 - 5.0, bulge_y), to: PointPt::new(x1, 0.0) });
        }
        let fitted = Path2D { commands };
        assert!(fitted.commands.len().saturating_mul(poly.len()) > 200_000);
        assert!(fitted_path_exceeds_tolerance(&fitted, &poly, 0.25), "overshooting cubic must still be detected when cmd*poly exceeds 200k");
    }
}
