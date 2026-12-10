use curvebook_chart::{Path2D, PathCmd};

use super::{BEZIER_FLATNESS_TOL_PX, ClipRectPx, MAX_BEZIER_DEPTH, MAX_FLATTENED_PATH_POINTS, PointPx, Subpath, reclaim_subpaths, take_point_vec};

pub(super) struct FlattenCtx {
    cull_bounds: Option<ClipRectPx>,
    pub(super) remaining_points: usize,
}

impl FlattenCtx {
    pub(super) const fn new(cull_bounds: Option<ClipRectPx>) -> Self {
        Self { cull_bounds, remaining_points: MAX_FLATTENED_PATH_POINTS }
    }

    pub(super) fn take_point(&mut self) -> bool {
        if let Some(next) = self.remaining_points.checked_sub(1) {
            self.remaining_points = next;
            true
        } else {
            false
        }
    }
}

pub(super) fn push_flattened_endpoint(out: &mut Vec<PointPx>, pt: PointPx, ctx: &mut FlattenCtx) {
    if out.last().is_none_or(|prev| prev.dist_sq(pt) > 1e-18) && ctx.take_point() {
        out.push(pt);
    }
}

pub(super) fn flatten_path_into(
    path: &Path2D,
    sx: f64,
    sy: f64,
    cull_bounds: Option<ClipRectPx>,
    subpaths: &mut Vec<Subpath>,
    pool: &mut Vec<Vec<PointPx>>,
) {
    reclaim_subpaths(subpaths, pool);
    let mut ctx = FlattenCtx::new(cull_bounds);
    let mut current: Option<Subpath> = None;
    let mut start_pt: Option<PointPx> = None;

    for cmd in &path.commands {
        if ctx.remaining_points == 0 {
            break;
        }
        match *cmd {
            PathCmd::MoveTo(pt) => {
                if let Some(mut sub) = current.take() {
                    if sub.has_segment {
                        subpaths.push(sub);
                    } else if pool.len() < 16 {
                        sub.points.clear();
                        pool.push(sub.points);
                    }
                }
                let p = PointPx::new(pt.x * sx, pt.y * sy);
                if p.is_finite() && ctx.take_point() {
                    start_pt = Some(p);
                    current = Some(Subpath { points: take_point_vec(pool, p), closed: false, has_segment: false });
                } else {
                    start_pt = None;
                }
            }
            PathCmd::LineTo(pt) => {
                let p = PointPx::new(pt.x * sx, pt.y * sy);
                if p.is_finite() {
                    push_line_point(&mut current, &mut start_pt, p, &mut ctx, pool);
                }
            }
            PathCmd::QuadTo { control, to } => {
                let c = PointPx::new(control.x * sx, control.y * sy);
                let p = PointPx::new(to.x * sx, to.y * sy);
                if c.is_finite() && p.is_finite() {
                    push_quad_points(&mut current, &mut start_pt, c, p, &mut ctx, pool);
                }
            }
            PathCmd::CubicTo { c1, c2, to } => {
                let p1 = PointPx::new(c1.x * sx, c1.y * sy);
                let p2 = PointPx::new(c2.x * sx, c2.y * sy);
                let p = PointPx::new(to.x * sx, to.y * sy);
                if p1.is_finite() && p2.is_finite() && p.is_finite() {
                    push_cubic_points(&mut current, &mut start_pt, p1, p2, p, &mut ctx, pool);
                }
            }
            PathCmd::Close => {
                if let Some(mut sub) = current.take() {
                    sub.closed = true;
                    if !sub.points.is_empty() {
                        subpaths.push(sub);
                    } else if pool.len() < 16 {
                        sub.points.clear();
                        pool.push(sub.points);
                    }
                }
                if let Some(st) = start_pt
                    && ctx.take_point()
                {
                    current = Some(Subpath { points: take_point_vec(pool, st), closed: false, has_segment: false });
                }
            }
        }
    }

    if let Some(mut sub) = current {
        if sub.has_segment {
            subpaths.push(sub);
        } else if pool.len() < 16 {
            sub.points.clear();
            pool.push(sub.points);
        }
    }
}

pub(super) fn push_line_point(
    current: &mut Option<Subpath>,
    start_pt: &mut Option<PointPx>,
    p: PointPx,
    ctx: &mut FlattenCtx,
    pool: &mut Vec<Vec<PointPx>>,
) {
    if let Some(sub) = current.as_mut() {
        sub.has_segment = true;
        push_flattened_endpoint(&mut sub.points, p, ctx);
    } else if ctx.take_point() {
        *start_pt = Some(p);
        *current = Some(Subpath { points: take_point_vec(pool, p), closed: false, has_segment: false });
    }
}

pub(super) fn push_quad_points(
    current: &mut Option<Subpath>,
    start_pt: &mut Option<PointPx>,
    c: PointPx,
    to: PointPx,
    ctx: &mut FlattenCtx,
    pool: &mut Vec<Vec<PointPx>>,
) {
    let Some(sub) = current.as_mut() else {
        if ctx.take_point() {
            *start_pt = Some(to);
            *current = Some(Subpath { points: take_point_vec(pool, to), closed: false, has_segment: false });
        }
        return;
    };
    sub.has_segment = true;
    if let Some(&p0) = sub.points.last() {
        flatten_quad(p0, c, to, 0, ctx, &mut sub.points);
    }
}

pub(super) fn push_cubic_points(
    current: &mut Option<Subpath>,
    start_pt: &mut Option<PointPx>,
    c1: PointPx,
    c2: PointPx,
    to: PointPx,
    ctx: &mut FlattenCtx,
    pool: &mut Vec<Vec<PointPx>>,
) {
    let Some(sub) = current.as_mut() else {
        if ctx.take_point() {
            *start_pt = Some(to);
            *current = Some(Subpath { points: take_point_vec(pool, to), closed: false, has_segment: false });
        }
        return;
    };
    sub.has_segment = true;
    if let Some(&p0) = sub.points.last() {
        flatten_cubic(p0, c1, c2, to, 0, ctx, &mut sub.points);
    }
}

fn hull_outside_bounds(min_x: f64, max_x: f64, min_y: f64, max_y: f64, bounds: ClipRectPx) -> bool {
    max_x < bounds.min_x || min_x > bounds.max_x || max_y < bounds.min_y || min_y > bounds.max_y
}

pub(super) fn flatten_quad(p0: PointPx, p1: PointPx, p2: PointPx, depth: u8, ctx: &mut FlattenCtx, out: &mut Vec<PointPx>) {
    if ctx.remaining_points == 0 {
        return;
    }
    if let Some(bounds) = ctx.cull_bounds
        && hull_outside_bounds(p0.x.min(p1.x).min(p2.x), p0.x.max(p1.x).max(p2.x), p0.y.min(p1.y).min(p2.y), p0.y.max(p1.y).max(p2.y), bounds)
    {
        push_flattened_endpoint(out, p2, ctx);
        return;
    }
    let mid_x = 0.5 * p0.x + 0.5 * p2.x;
    let mid_y = 0.5 * p0.y + 0.5 * p2.y;
    let dx = p1.x - mid_x;
    let dy = p1.y - mid_y;
    let err_sq = dx * dx + dy * dy;
    let max_dev_sq = 4.0 * BEZIER_FLATNESS_TOL_PX * BEZIER_FLATNESS_TOL_PX;
    if depth >= MAX_BEZIER_DEPTH || !err_sq.is_finite() || err_sq <= max_dev_sq {
        push_flattened_endpoint(out, p2, ctx);
        return;
    }
    let q0 = PointPx::new(0.5 * p0.x + 0.5 * p1.x, 0.5 * p0.y + 0.5 * p1.y);
    let q1 = PointPx::new(0.5 * p1.x + 0.5 * p2.x, 0.5 * p1.y + 0.5 * p2.y);
    let r = PointPx::new(0.5 * q0.x + 0.5 * q1.x, 0.5 * q0.y + 0.5 * q1.y);
    if !q0.is_finite() || !q1.is_finite() || !r.is_finite() {
        push_flattened_endpoint(out, p2, ctx);
        return;
    }
    flatten_quad(p0, q0, r, depth + 1, ctx, out);
    flatten_quad(r, q1, p2, depth + 1, ctx, out);
}

pub(super) fn flatten_cubic(p0: PointPx, p1: PointPx, p2: PointPx, p3: PointPx, depth: u8, ctx: &mut FlattenCtx, out: &mut Vec<PointPx>) {
    if ctx.remaining_points == 0 {
        return;
    }
    if let Some(bounds) = ctx.cull_bounds {
        let min_x = p0.x.min(p1.x).min(p2.x).min(p3.x);
        let max_x = p0.x.max(p1.x).max(p2.x).max(p3.x);
        let min_y = p0.y.min(p1.y).min(p2.y).min(p3.y);
        let max_y = p0.y.max(p1.y).max(p2.y).max(p3.y);
        if hull_outside_bounds(min_x, max_x, min_y, max_y, bounds) {
            push_flattened_endpoint(out, p3, ctx);
            return;
        }
    }
    let ux = 3.0 * p1.x - 2.0 * p0.x - p3.x;
    let uy = 3.0 * p1.y - 2.0 * p0.y - p3.y;
    let vx = 3.0 * p2.x - p0.x - 2.0 * p3.x;
    let vy = 3.0 * p2.y - p0.y - 2.0 * p3.y;
    let max_uv_sq = (ux * ux + uy * uy).max(vx * vx + vy * vy);
    let limit_sq = 16.0 * BEZIER_FLATNESS_TOL_PX * BEZIER_FLATNESS_TOL_PX;
    if depth >= MAX_BEZIER_DEPTH || !max_uv_sq.is_finite() || max_uv_sq <= limit_sq {
        push_flattened_endpoint(out, p3, ctx);
        return;
    }
    let q0 = PointPx::new(0.5 * p0.x + 0.5 * p1.x, 0.5 * p0.y + 0.5 * p1.y);
    let q1 = PointPx::new(0.5 * p1.x + 0.5 * p2.x, 0.5 * p1.y + 0.5 * p2.y);
    let q2 = PointPx::new(0.5 * p2.x + 0.5 * p3.x, 0.5 * p2.y + 0.5 * p3.y);
    let r0 = PointPx::new(0.5 * q0.x + 0.5 * q1.x, 0.5 * q0.y + 0.5 * q1.y);
    let r1 = PointPx::new(0.5 * q1.x + 0.5 * q2.x, 0.5 * q1.y + 0.5 * q2.y);
    let s = PointPx::new(0.5 * r0.x + 0.5 * r1.x, 0.5 * r0.y + 0.5 * r1.y);
    if !q0.is_finite() || !q1.is_finite() || !q2.is_finite() || !r0.is_finite() || !r1.is_finite() || !s.is_finite() {
        push_flattened_endpoint(out, p3, ctx);
        return;
    }
    flatten_cubic(p0, q0, r0, s, depth + 1, ctx, out);
    flatten_cubic(s, r1, q2, p3, depth + 1, ctx, out);
}
