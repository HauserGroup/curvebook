//! Exact nearest-point proximity queries on vector [`Path2D`] curves using `kurbo`.
//!
//! Uses per-segment AABB rejection (`ParamCurveExtrema::bounding_box`) followed by analytic
//! closest-point evaluation (`ParamCurveNearest::nearest`) on `Line`, `QuadBez`, and `CubicBez`
//! segments. All non-finite coordinates and degenerate segments are skipped safely without panics.

use curvebook_chart::{Path2D, PathCmd, PointPt};
use kurbo::{CubicBez, Line, ParamCurve, ParamCurveExtrema, ParamCurveNearest, Point, QuadBez};

const NEAREST_ACCURACY_PT: f64 = 1e-3;

/// Result of a closest-point proximity query against a [`Path2D`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveHit {
    pub nearest_pt: PointPt,
    pub distance_pt: f64,
    pub segment_index: usize,
    pub t: f64,
}

#[inline]
fn is_finite_pt(p: PointPt) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

#[inline]
fn to_kurbo(p: PointPt) -> Point {
    Point::new(p.x, p.y)
}

fn consider_segment<C: ParamCurve + ParamCurveExtrema + ParamCurveNearest>(
    seg: C,
    target: Point,
    segment_index: usize,
    best_dist: &mut f64,
    best_hit: &mut Option<CurveHit>,
) {
    let bbox = seg.bounding_box();
    if !bbox.x0.is_finite() || !bbox.y0.is_finite() || !bbox.x1.is_finite() || !bbox.y1.is_finite() {
        return;
    }
    let margin = *best_dist;
    if target.x < bbox.x0 - margin
        || target.x > bbox.x1 + margin
        || target.y < bbox.y0 - margin
        || target.y > bbox.y1 + margin
    {
        return;
    }

    let nearest = seg.nearest(target, NEAREST_ACCURACY_PT);
    if !nearest.distance_sq.is_finite() || nearest.distance_sq < 0.0 || !nearest.t.is_finite() {
        return;
    }
    let dist = nearest.distance_sq.sqrt();
    if !dist.is_finite() || dist > *best_dist {
        return;
    }
    if best_hit.is_some_and(|prev| dist >= prev.distance_pt) {
        return;
    }

    let hit_pt = seg.eval(nearest.t);
    if !hit_pt.x.is_finite() || !hit_pt.y.is_finite() {
        return;
    }
    *best_dist = dist;
    *best_hit = Some(CurveHit {
        nearest_pt: PointPt::new(hit_pt.x, hit_pt.y),
        distance_pt: dist,
        segment_index,
        t: nearest.t,
    });
}

/// Find the closest point on `path` to `pt` within `max_distance_pt`.
///
/// Returns `None` if `pt` or `max_distance_pt` is non-finite, `max_distance_pt < 0.0`,
/// `path` has no drawable finite segments, or no point lies within `max_distance_pt`.
#[must_use]
pub fn nearest_point_on_path(path: &Path2D, pt: PointPt, max_distance_pt: f64) -> Option<CurveHit> {
    if !is_finite_pt(pt) || !max_distance_pt.is_finite() || max_distance_pt < 0.0 || path.commands.is_empty() {
        return None;
    }

    let target = to_kurbo(pt);
    let mut best_dist = max_distance_pt;
    let mut best_hit: Option<CurveHit> = None;

    let mut cur: Option<PointPt> = None;
    let mut subpath_start: Option<PointPt> = None;
    let mut segment_index: usize = 0;

    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if is_finite_pt(p) {
                    cur = Some(p);
                    subpath_start = Some(p);
                } else {
                    cur = None;
                    subpath_start = None;
                }
            }
            PathCmd::LineTo(to) => {
                if !is_finite_pt(to) {
                    cur = None;
                    continue;
                }
                if let Some(from) = cur {
                    consider_segment(Line::new(to_kurbo(from), to_kurbo(to)), target, segment_index, &mut best_dist, &mut best_hit);
                    segment_index += 1;
                } else {
                    subpath_start = Some(to);
                }
                cur = Some(to);
            }
            PathCmd::QuadTo { control, to } => {
                if !is_finite_pt(control) || !is_finite_pt(to) {
                    cur = None;
                    continue;
                }
                if let Some(from) = cur {
                    consider_segment(
                        QuadBez::new(to_kurbo(from), to_kurbo(control), to_kurbo(to)),
                        target,
                        segment_index,
                        &mut best_dist,
                        &mut best_hit,
                    );
                    segment_index += 1;
                } else {
                    subpath_start = Some(to);
                }
                cur = Some(to);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                if !is_finite_pt(c1) || !is_finite_pt(c2) || !is_finite_pt(to) {
                    cur = None;
                    continue;
                }
                if let Some(from) = cur {
                    consider_segment(
                        CubicBez::new(to_kurbo(from), to_kurbo(c1), to_kurbo(c2), to_kurbo(to)),
                        target,
                        segment_index,
                        &mut best_dist,
                        &mut best_hit,
                    );
                    segment_index += 1;
                } else {
                    subpath_start = Some(to);
                }
                cur = Some(to);
            }
            PathCmd::Close => {
                if let (Some(from), Some(start)) = (cur, subpath_start) {
                    if (from.x - start.x).abs() > 1e-12 || (from.y - start.y).abs() > 1e-12 {
                        consider_segment(Line::new(to_kurbo(from), to_kurbo(start)), target, segment_index, &mut best_dist, &mut best_hit);
                        segment_index += 1;
                    }
                    cur = Some(start);
                }
            }
        }
    }

    best_hit
}
