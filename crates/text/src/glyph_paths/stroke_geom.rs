use curvebook_math::SafeClamp;

use crate::markup::{SpanSlope, SpanWeight};

use super::GlyphOutlineCmd;
use super::stroke_tables::build_glyph_strokes;

// ---------------------------------------------------------------------------
// Clean-room Vector Glyph Outline Generator (normalized box -> closed contours)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) enum StrokeItem {
    Open(Vec<(f64, f64)>),
    Ring(Vec<(f64, f64)>),
    Dot(f64, f64, f64),
    Solid(Vec<(f64, f64)>),
}

#[derive(Clone, Copy)]
pub(super) struct CleanroomOutlineParams {
    pub pen_x: f64,
    pub origin_y: f64,
    pub glyph_size: f64,
    pub adv_em: f64,
    pub weight: SpanWeight,
    pub slope: SpanSlope,
    pub y_shift: f64,
}

pub(super) fn cleanroom_vector_outline(ch: char, params: CleanroomOutlineParams) -> Vec<GlyphOutlineCmd> {
    cleanroom_vector_outline_with_y_shift(ch, CleanroomOutlineParams { y_shift: 0.0, ..params })
}

pub(super) fn cleanroom_vector_outline_with_y_shift(ch: char, params: CleanroomOutlineParams) -> Vec<GlyphOutlineCmd> {
    let CleanroomOutlineParams { pen_x, origin_y, glyph_size, adv_em, weight, slope, y_shift } = params;
    let half_stroke = match weight {
        SpanWeight::Regular => 0.043,
        SpanWeight::Bold => 0.062,
    };
    let slant = if slope == SpanSlope::Italic { 0.2125 } else { 0.0 };
    let items = build_glyph_strokes(ch);

    // Map normalized x in [0, 1] into padded glyph advance width [pad_l .. adv_em - pad_r].
    let cell_adv = if adv_em > 0.0 { adv_em } else { 0.36 };
    let pad = (cell_adv * 0.10).clamp_or_lo(0.03, 0.09);
    let draw_w = (cell_adv - 2.0 * pad).max(0.08);
    let map_pt = |(nx, ny): (f64, f64)| -> (f64, f64) { (pad + nx * draw_w, ny + y_shift) };

    let mut contours: Vec<Vec<(f64, f64)>> = Vec::new();
    for item in items {
        match item {
            StrokeItem::Open(pts) => {
                let mapped: Vec<(f64, f64)> = pts.into_iter().map(map_pt).collect();
                if let Some(poly) = thicken_open_polyline(&mapped, half_stroke) {
                    contours.push(poly);
                }
            }
            StrokeItem::Ring(pts) => {
                let mapped: Vec<(f64, f64)> = pts.into_iter().map(map_pt).collect();
                thicken_closed_ring(&mapped, half_stroke, &mut contours);
            }
            StrokeItem::Dot(nx, ny, radius_mult) => {
                let (cx, cy) = map_pt((nx, ny));
                contours.push(make_circle_cw_yup(cx, cy, half_stroke * radius_mult, 12));
            }
            StrokeItem::Solid(pts) => {
                let mut mapped: Vec<(f64, f64)> = pts.into_iter().map(map_pt).collect();
                ensure_cw_yup(&mut mapped);
                if mapped.len() >= 3 {
                    contours.push(mapped);
                }
            }
        }
    }

    let mut commands = Vec::with_capacity(contours.len() * 12);
    for contour in contours {
        if contour.len() < 3 {
            continue;
        }
        for (idx, &(ux, uy)) in contour.iter().enumerate() {
            let x_slanted = ux + uy * slant;
            let x_pt = pen_x + x_slanted * glyph_size;
            let y_pt = origin_y - uy * glyph_size;
            if idx == 0 {
                commands.push(GlyphOutlineCmd::MoveTo { x_pt, y_pt });
            } else {
                commands.push(GlyphOutlineCmd::LineTo { x_pt, y_pt });
            }
        }
        commands.push(GlyphOutlineCmd::Close);
    }
    commands
}

fn thicken_open_polyline(pts: &[(f64, f64)], half_w: f64) -> Option<Vec<(f64, f64)>> {
    let clean = dedup_points(pts);
    let &[first, ref rest @ ..] = clean.as_slice() else {
        return None;
    };
    let Some(&last) = rest.last() else {
        return Some(make_circle_cw_yup(first.0, first.1, half_w * 1.25, 12));
    };

    let seg_count = rest.len();
    let mut tangents = Vec::with_capacity(seg_count);
    let mut normals = Vec::with_capacity(seg_count);
    for (&a, &b) in clean.iter().zip(rest.iter()) {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let len = dx.hypot(dy);
        let (tx, ty) = if len > 1e-9 { (dx / len, dy / len) } else { (1.0, 0.0) };
        tangents.push((tx, ty));
        normals.push((-ty, tx));
    }

    let (&n0, &t0) = (normals.first()?, tangents.first()?);
    let (&n_last, &t_last) = (normals.last()?, tangents.last()?);
    let interior = clean.get(1..seg_count).unwrap_or_default();
    let prev_normals = normals.get(..seg_count - 1).unwrap_or_default();
    let next_normals = normals.get(1..).unwrap_or_default();

    let mut poly = Vec::with_capacity(clean.len() * 2 + 6);
    // Start at first point left edge
    poly.push((first.0 + n0.0 * half_w, first.1 + n0.1 * half_w));
    for ((&pt, &n_prev), &n_next) in interior.iter().zip(prev_normals).zip(next_normals) {
        push_join_offset(&mut poly, pt, n_prev, n_next, half_w, true);
    }
    // End cap at last point
    poly.push((last.0 + n_last.0 * half_w, last.1 + n_last.1 * half_w));
    poly.push((last.0 + t_last.0 * half_w * 0.72, last.1 + t_last.1 * half_w * 0.72));
    poly.push((last.0 - n_last.0 * half_w, last.1 - n_last.1 * half_w));

    for ((&pt, &n_prev), &n_next) in interior.iter().zip(prev_normals).zip(next_normals).rev() {
        let nr0 = (-n_next.0, -n_next.1);
        let nr1 = (-n_prev.0, -n_prev.1);
        push_join_offset(&mut poly, pt, nr0, nr1, half_w, true);
    }

    poly.push((first.0 - n0.0 * half_w, first.1 - n0.1 * half_w));
    poly.push((first.0 - t0.0 * half_w * 0.72, first.1 - t0.1 * half_w * 0.72));
    Some(poly)
}

fn thicken_closed_ring(pts: &[(f64, f64)], half_w: f64, out: &mut Vec<Vec<(f64, f64)>>) {
    let mut ring = dedup_points(pts);
    if ring.len() >= 2
        && let (Some(&f), Some(&l)) = (ring.first(), ring.last())
        && (f.0 - l.0).hypot(f.1 - l.1) < 1e-6
    {
        ring.pop();
    }
    if ring.len() < 3 {
        return;
    }
    ensure_cw_yup(&mut ring);

    let (mut min_x, mut max_x, mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for &(x, y) in &ring {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let min_span = (max_x - min_x).min(max_y - min_y);
    let inner_w = half_w.min((min_span * 0.34).max(0.008));

    let n = ring.len();
    let mut normals = Vec::with_capacity(n);
    for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let len = dx.hypot(dy);
        let (tx, ty) = if len > 1e-9 { (dx / len, dy / len) } else { (1.0, 0.0) };
        normals.push((-ty, tx));
    }

    let mut outer = Vec::with_capacity(n * 2);
    for (&pt, (&prev_n, &next_n)) in ring.iter().zip(normals.iter().cycle().skip(n - 1).zip(normals.iter())) {
        push_join_offset(&mut outer, pt, prev_n, next_n, half_w, false);
    }

    let mut inner = Vec::with_capacity(n * 2);
    for i in (0..n).rev() {
        let (Some(&pt), Some(&prev_n), Some(&next_n)) = (ring.get(i), normals.get((i + n - 1) % n), normals.get(i)) else {
            continue;
        };
        let in_prev = (-prev_n.0, -prev_n.1);
        let in_next = (-next_n.0, -next_n.1);
        push_join_offset(&mut inner, pt, in_next, in_prev, inner_w, false);
    }

    out.push(outer);
    if signed_area_yup(&inner).abs() > 1e-6 {
        out.push(inner);
    }
}

fn push_join_offset(poly: &mut Vec<(f64, f64)>, pt: (f64, f64), n_in: (f64, f64), n_out: (f64, f64), half_w: f64, allow_bevel: bool) {
    let dot = n_in.0 * n_out.0 + n_in.1 * n_out.1;
    let denom = 1.0 + dot;
    if denom > 0.35 {
        let mx = n_in.0 + n_out.0;
        let my = n_in.1 + n_out.1;
        let scale = (half_w / denom).min(half_w * 2.0);
        poly.push((pt.0 + mx * scale, pt.1 + my * scale));
    } else if allow_bevel {
        poly.push((pt.0 + n_in.0 * half_w, pt.1 + n_in.1 * half_w));
        poly.push((pt.0 + n_out.0 * half_w, pt.1 + n_out.1 * half_w));
    } else {
        let avg_x = n_in.0 + n_out.0;
        let avg_y = n_in.1 + n_out.1;
        let len = avg_x.hypot(avg_y);
        if len > 1e-9 {
            poly.push((pt.0 + (avg_x / len) * half_w, pt.1 + (avg_y / len) * half_w));
        } else {
            poly.push((pt.0 + n_in.0 * half_w, pt.1 + n_in.1 * half_w));
        }
    }
}

fn dedup_points(pts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last().is_none_or(|&prev| (prev.0 - p.0).hypot(prev.1 - p.1) > 1e-6) {
            out.push(p);
        }
    }
    out
}

fn signed_area_yup(pts: &[(f64, f64)]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let sum: f64 = pts.iter().zip(pts.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    0.5 * sum
}

fn ensure_cw_yup(pts: &mut [(f64, f64)]) {
    if signed_area_yup(pts) > 0.0 {
        pts.reverse();
    }
}

pub(super) fn make_circle_cw_yup(cx: f64, cy: f64, r: f64, steps: usize) -> Vec<(f64, f64)> {
    let mut pts = Vec::with_capacity(steps);
    for i in 0..steps {
        let theta = -2.0 * std::f64::consts::PI * (i as f64) / (steps as f64);
        let (s, c) = theta.sin_cos();
        pts.push((cx + r * c, cy + r * s));
    }
    pts
}

pub(super) fn arc(cx: f64, cy: f64, rx: f64, ry: f64, start_deg: f64, end_deg: f64, steps: usize) -> Vec<(f64, f64)> {
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = (i as f64) / (steps as f64);
        let ang = (start_deg + (end_deg - start_deg) * t).to_radians();
        let (s, c) = ang.sin_cos();
        pts.push((cx + rx * c, cy + ry * s));
    }
    pts
}
