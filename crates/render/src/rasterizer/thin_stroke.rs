//! Fine-tolerance pre-flattening for thin curved strokes (`<= 1.25 px`).
//!
//! `vello_cpu` flattens Bezier curves at a default coarse tolerance (`0.25 px`), which can cause
//! coverage dropouts or uneven aliasing on thin (`<= 1.25 px`) curved strokes such as dose-response
//! sigmoids and spline fits. Pre-flattening curves into device-pixel polylines at a width-scaled
//! fine tolerance stabilizes coverage while enforcing a strict per-curve subdivision budget.

use vello_cpu::kurbo::{BezPath, PathEl, Point};

/// Maximum stroke width (in device pixels) that triggers fine pre-flattening for curved paths.
pub(super) const THIN_CURVE_WIDTH_THRESHOLD_PX: f64 = 1.25;

/// Baseline `vello_cpu` flattening tolerance in device pixels.
const VELLO_DEFAULT_TOL_PX: f64 = 0.25;

/// Strict upper bound on emitted polyline segments per quadratic or cubic Bezier segment.
const MAX_FLATTEN_SUBDIVISIONS_PER_CURVE: usize = 512;

/// Maximum recursive halving depth (`2^9 == 512 == MAX_FLATTEN_SUBDIVISIONS_PER_CURVE`).
const MAX_SUBDIV_DEPTH: u8 = 9;

/// Bounded stack capacity (`MAX_SUBDIV_DEPTH + 1`) for zero-allocation de Casteljau subdivision.
const SUBDIV_STACK_CAP: usize = (MAX_SUBDIV_DEPTH as usize) + 1;

struct SubdivStack<T: Copy> {
    slots: [Option<T>; SUBDIV_STACK_CAP],
    len: usize,
}

impl<T: Copy> SubdivStack<T> {
    const fn new() -> Self {
        Self { slots: [None; SUBDIV_STACK_CAP], len: 0 }
    }

    #[inline]
    fn push(&mut self, item: T) {
        if let Some(slot) = self.slots.get_mut(self.len) {
            *slot = Some(item);
            self.len += 1;
        }
    }

    #[inline]
    fn pop(&mut self) -> Option<T> {
        let next_len = self.len.checked_sub(1)?;
        self.len = next_len;
        self.slots.get_mut(next_len).and_then(Option::take)
    }
}

#[inline]
fn point_is_finite(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

#[inline]
fn midpoint(a: Point, b: Point) -> Point {
    // Halve before summing to prevent overflow on extreme finite coordinates.
    Point::new(0.5 * a.x + 0.5 * b.x, 0.5 * a.y + 0.5 * b.y)
}

#[inline]
fn quad_is_flat(p0: Point, p1: Point, p2: Point, tol: f64) -> bool {
    let chord_mid = midpoint(p0, p2);
    let dx = chord_mid.x - p1.x;
    let dy = chord_mid.y - p1.y;
    0.5 * dx.hypot(dy) <= tol
}

#[inline]
fn cubic_is_flat(p0: Point, p1: Point, p2: Point, p3: Point, tol: f64) -> bool {
    // Bound max deviation ||B(t) - L(t)|| <= 0.75 * max(||d1||, ||d2||) where
    // d1 = p1 - (2/3 p0 + 1/3 p3) and d2 = p2 - (1/3 p0 + 2/3 p3).
    const TWO_THIRDS: f64 = 2.0 / 3.0;
    const ONE_THIRD: f64 = 1.0 / 3.0;
    let d1x = p1.x - (TWO_THIRDS * p0.x + ONE_THIRD * p3.x);
    let d1y = p1.y - (TWO_THIRDS * p0.y + ONE_THIRD * p3.y);
    let d2x = p2.x - (ONE_THIRD * p0.x + TWO_THIRDS * p3.x);
    let d2y = p2.y - (ONE_THIRD * p0.y + TWO_THIRDS * p3.y);
    0.75 * d1x.hypot(d1y).max(d2x.hypot(d2y)) <= tol
}

fn flatten_quad_into(p0: Point, p1: Point, p2: Point, tol: f64, out: &mut BezPath) {
    let mut stack = SubdivStack::new();
    stack.push((p0, p1, p2, 0));
    let mut emitted = 0usize;

    while let Some((a, b, c, depth)) = stack.pop() {
        let can_subdivide = depth < MAX_SUBDIV_DEPTH && emitted.saturating_add(stack.len).saturating_add(2) <= MAX_FLATTEN_SUBDIVISIONS_PER_CURVE;
        if !can_subdivide || quad_is_flat(a, b, c, tol) {
            out.line_to(c);
            emitted = emitted.saturating_add(1);
            continue;
        }
        let q0 = midpoint(a, b);
        let q1 = midpoint(b, c);
        let mid = midpoint(q0, q1);
        if !point_is_finite(q0) || !point_is_finite(q1) || !point_is_finite(mid) {
            out.line_to(c);
            emitted = emitted.saturating_add(1);
            continue;
        }
        let next_depth = depth + 1;
        stack.push((mid, q1, c, next_depth));
        stack.push((a, q0, mid, next_depth));
    }
}

fn flatten_cubic_into(p0: Point, p1: Point, p2: Point, p3: Point, tol: f64, out: &mut BezPath) {
    let mut stack = SubdivStack::new();
    stack.push((p0, p1, p2, p3, 0));
    let mut emitted = 0usize;

    while let Some((a, b, c, d, depth)) = stack.pop() {
        let can_subdivide = depth < MAX_SUBDIV_DEPTH && emitted.saturating_add(stack.len).saturating_add(2) <= MAX_FLATTEN_SUBDIVISIONS_PER_CURVE;
        if !can_subdivide || cubic_is_flat(a, b, c, d, tol) {
            out.line_to(d);
            emitted = emitted.saturating_add(1);
            continue;
        }
        let p01 = midpoint(a, b);
        let p12 = midpoint(b, c);
        let p23 = midpoint(c, d);
        let p012 = midpoint(p01, p12);
        let p123 = midpoint(p12, p23);
        let p0123 = midpoint(p012, p123);
        if !point_is_finite(p012) || !point_is_finite(p123) || !point_is_finite(p0123) {
            out.line_to(d);
            emitted = emitted.saturating_add(1);
            continue;
        }
        let next_depth = depth + 1;
        stack.push((p0123, p123, p23, d, next_depth));
        stack.push((a, p01, p012, p0123, next_depth));
    }
}

/// Flatten curved segments (`QuadTo`, `CurveTo`) in `src` (already in device-pixel space) into
/// `out` using adaptive de Casteljau subdivision at a fine tolerance scaled to `width_px`.
///
/// `MoveTo`, `LineTo`, and `ClosePath` elements are preserved verbatim. Each curved segment is
/// strictly bounded to at most [`MAX_FLATTEN_SUBDIVISIONS_PER_CURVE`] emitted `LineTo` segments,
/// and non-finite coordinates are skipped safely.
pub(super) fn flatten_thin_curved_path(src: &BezPath, width_px: f64, out: &mut BezPath) {
    out.truncate(0);
    let tol = if width_px.is_finite() { (VELLO_DEFAULT_TOL_PX / 8.0).min(width_px / 32.0).max(1e-3) } else { VELLO_DEFAULT_TOL_PX / 8.0 };

    let mut current: Option<Point> = None;
    let mut subpath_start: Option<Point> = None;

    for el in src.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                if point_is_finite(p) {
                    out.move_to(p);
                    current = Some(p);
                    subpath_start = Some(p);
                } else {
                    current = None;
                    subpath_start = None;
                }
            }
            PathEl::LineTo(p) => {
                if point_is_finite(p) {
                    if current.is_some() {
                        out.line_to(p);
                    } else {
                        out.move_to(p);
                        subpath_start = Some(p);
                    }
                    current = Some(p);
                }
            }
            PathEl::QuadTo(p1, p2) => {
                if let Some(p0) = current
                    && point_is_finite(p0)
                    && point_is_finite(p1)
                    && point_is_finite(p2)
                {
                    flatten_quad_into(p0, p1, p2, tol, out);
                    current = Some(p2);
                }
            }
            PathEl::CurveTo(p1, p2, p3) => {
                if let Some(p0) = current
                    && point_is_finite(p0)
                    && point_is_finite(p1)
                    && point_is_finite(p2)
                    && point_is_finite(p3)
                {
                    flatten_cubic_into(p0, p1, p2, p3, tol, out);
                    current = Some(p3);
                }
            }
            PathEl::ClosePath => {
                if subpath_start.is_some() {
                    out.close_path();
                    current = subpath_start;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_lines_and_close_are_preserved_verbatim() {
        let mut src = BezPath::new();
        src.move_to(Point::new(1.0, 2.0));
        src.line_to(Point::new(10.0, 20.0));
        src.line_to(Point::new(30.0, 5.0));
        src.close_path();

        let mut out = BezPath::new();
        flatten_thin_curved_path(&src, 0.5, &mut out);
        assert_eq!(out.elements(), src.elements());
    }

    #[test]
    fn smooth_cubic_and_quadratic_flatten_to_lines_only() {
        let mut src = BezPath::new();
        src.move_to(Point::new(10.0, 80.0));
        src.curve_to(Point::new(70.0, 80.0), Point::new(130.0, 20.0), Point::new(190.0, 20.0));
        src.quad_to(Point::new(220.0, 60.0), Point::new(250.0, 40.0));

        let mut out = BezPath::new();
        flatten_thin_curved_path(&src, 0.5, &mut out);

        let line_count = out.elements().iter().filter(|el| matches!(el, PathEl::LineTo(_))).count();
        assert!(line_count >= 16, "expected fine flattening of curved segments, got {line_count} LineTo segments");
        assert!(
            out.elements().iter().all(|el| matches!(el, PathEl::MoveTo(_) | PathEl::LineTo(_) | PathEl::ClosePath)),
            "flattened path must contain no residual curve elements"
        );
        assert_eq!(out.elements().first(), Some(&PathEl::MoveTo(Point::new(10.0, 80.0))));
        assert_eq!(out.elements().last(), Some(&PathEl::LineTo(Point::new(250.0, 40.0))));
    }

    #[test]
    fn extreme_coordinates_respect_hard_subdivision_cap() {
        let mut src = BezPath::new();
        src.move_to(Point::new(0.0, 0.0));
        src.curve_to(Point::new(0.0, 1e9), Point::new(1e9, -1e9), Point::new(1e9, 0.0));

        let mut out = BezPath::new();
        flatten_thin_curved_path(&src, 0.5, &mut out);

        let line_count = out.elements().iter().filter(|el| matches!(el, PathEl::LineTo(_))).count();
        assert!(
            line_count <= MAX_FLATTEN_SUBDIVISIONS_PER_CURVE,
            "cubic flattening exceeded cap: {line_count} > {MAX_FLATTEN_SUBDIVISIONS_PER_CURVE}"
        );
        assert_eq!(out.elements().last(), Some(&PathEl::LineTo(Point::new(1e9, 0.0))));

        let mut quad_src = BezPath::new();
        quad_src.move_to(Point::new(0.0, 0.0));
        quad_src.quad_to(Point::new(5e8, 1e9), Point::new(1e9, 0.0));
        flatten_thin_curved_path(&quad_src, 0.5, &mut out);

        let quad_lines = out.elements().iter().filter(|el| matches!(el, PathEl::LineTo(_))).count();
        assert!(
            quad_lines <= MAX_FLATTEN_SUBDIVISIONS_PER_CURVE,
            "quad flattening exceeded cap: {quad_lines} > {MAX_FLATTEN_SUBDIVISIONS_PER_CURVE}"
        );
        assert_eq!(out.elements().last(), Some(&PathEl::LineTo(Point::new(1e9, 0.0))));
    }

    #[test]
    fn non_finite_coordinates_and_widths_are_handled_safely() {
        let mut src = BezPath::new();
        src.move_to(Point::new(0.0, 0.0));
        src.curve_to(Point::new(f64::NAN, 10.0), Point::new(20.0, 30.0), Point::new(40.0, 50.0));
        src.quad_to(Point::new(f64::INFINITY, 10.0), Point::new(20.0, 30.0));
        src.line_to(Point::new(f64::NEG_INFINITY, 0.0));
        src.move_to(Point::new(f64::NAN, f64::INFINITY));
        src.line_to(Point::new(5.0, 5.0));

        let mut out = BezPath::new();
        for bad_w in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.0] {
            flatten_thin_curved_path(&src, bad_w, &mut out);
            for el in out.elements() {
                match *el {
                    PathEl::MoveTo(p) | PathEl::LineTo(p) => {
                        assert!(point_is_finite(p), "emitted non-finite point {p:?} for width {bad_w}");
                    }
                    PathEl::QuadTo(a, b) => {
                        assert!(point_is_finite(a) && point_is_finite(b));
                    }
                    PathEl::CurveTo(a, b, c) => {
                        assert!(point_is_finite(a) && point_is_finite(b) && point_is_finite(c));
                    }
                    PathEl::ClosePath => {}
                }
            }
        }
    }
}
