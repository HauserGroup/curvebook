//! Panic-free `kurbo` geometry bridge for `curvebook-chart`:
//!
//! - Bidirectional `Path2D <-> kurbo::BezPath` conversion filtering non-finite coordinates.
//! - Analytic cubic Bézier clipping against axis-aligned rectangles (`PathSeg::intersect_line` +
//!   `ParamCurve::subsegment`), preserving native `PathCmd::CubicTo` segments.
//! - Exact tight path bounding boxes via `ParamCurveExtrema::bounding_box`.

use kurbo::{BezPath, CubicBez, Line, ParamCurve, ParamCurveExtrema, PathEl, PathSeg, Point, Rect};

use crate::scene::{Path2D, PathCmd, PointPt, RectPt};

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
    is_finite_point(p)
        && p.x >= r.x - eps
        && p.x <= r.right() + eps
        && p.y >= r.y - eps
        && p.y <= r.bottom() + eps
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
                        commands.push(PathCmd::QuadTo {
                            control: from_kurbo_point(control),
                            to: from_kurbo_point(to),
                        });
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
                        commands.push(PathCmd::CubicTo {
                            c1: from_kurbo_point(c1),
                            c2: from_kurbo_point(c2),
                            to: from_kurbo_point(to),
                        });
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
pub fn clip_cubic_to_rect(
    p0: PointPt,
    c1: PointPt,
    c2: PointPt,
    p3: PointPt,
    rect: RectPt,
) -> Vec<(PointPt, PointPt, PointPt, PointPt)> {
    if !is_finite_point(p0)
        || !is_finite_point(c1)
        || !is_finite_point(c2)
        || !is_finite_point(p3)
        || !is_finite_rect(rect)
    {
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

    let cubic = CubicBez::new(
        to_kurbo_point(p0),
        to_kurbo_point(c1),
        to_kurbo_point(c2),
        to_kurbo_point(p3),
    );
    let bbox = cubic.bounding_box();
    if !bbox.x0.is_finite()
        || !bbox.y0.is_finite()
        || !bbox.x1.is_finite()
        || !bbox.y1.is_finite()
    {
        return Vec::new();
    }

    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.right();
    let y1 = rect.bottom();

    // Fast-reject: exact curve bounding box does not intersect `rect`.
    if bbox.x1 < x0 - INSIDE_EPS_PT
        || bbox.x0 > x1 + INSIDE_EPS_PT
        || bbox.y1 < y0 - INSIDE_EPS_PT
        || bbox.y0 > y1 + INSIDE_EPS_PT
    {
        return Vec::new();
    }

    // Fast-accept when exact curve extrema (not just control hull) lie completely inside `rect`.
    if bbox.x0 >= x0 - INSIDE_EPS_PT
        && bbox.x1 <= x1 + INSIDE_EPS_PT
        && bbox.y0 >= y0 - INSIDE_EPS_PT
        && bbox.y1 <= y1 + INSIDE_EPS_PT
    {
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
        for cmd in &path.commands {
            if let PathCmd::MoveTo(p) = *cmd {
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
