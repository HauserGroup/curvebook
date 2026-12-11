use curvebook_chart::{LineCap, LineJoin, StrokePaint};
use curvebook_math::SafeClamp;
use curvebook_palette::LineDashStyle;

use super::scanline::{ScanTarget, clipped_pixel_bounds};
use super::{ClipRectPx, MAX_DASH_SEGMENTS, MITER_LIMIT, PointPx, SUBPIXEL_OFFSETS, ScanScratch, Subpath};

enum StrokePieceKind {
    ConvexPoly { verts: [PointPx; 4], len: usize },
    Disk { cx: f64, cy: f64, r: f64 },
}

pub(super) struct StrokePiece {
    kind: StrokePieceKind,
    y_min: f64,
    y_max: f64,
    x_min: f64,
    x_max: f64,
}

impl StrokePiece {
    fn poly(pts: &[PointPx]) -> Option<Self> {
        if pts.len() < 3 || pts.len() > 4 {
            return None;
        }
        let mut verts = [PointPx::new(0.0, 0.0); 4];
        let mut x_min = f64::INFINITY;
        let mut x_max = f64::NEG_INFINITY;
        let mut y_min = f64::INFINITY;
        let mut y_max = f64::NEG_INFINITY;
        for (slot, &pt) in verts.iter_mut().zip(pts.iter()) {
            *slot = pt;
            x_min = x_min.min(pt.x);
            x_max = x_max.max(pt.x);
            y_min = y_min.min(pt.y);
            y_max = y_max.max(pt.y);
        }
        Some(Self { kind: StrokePieceKind::ConvexPoly { verts, len: pts.len() }, y_min, y_max, x_min, x_max })
    }

    fn disk(cx: f64, cy: f64, r: f64) -> Self {
        Self { kind: StrokePieceKind::Disk { cx, cy, r }, y_min: cy - r, y_max: cy + r, x_min: cx - r, x_max: cx + r }
    }

    fn x_interval_at(&self, y_sub: f64) -> Option<(f64, f64)> {
        if y_sub < self.y_min || y_sub > self.y_max {
            return None;
        }
        match self.kind {
            StrokePieceKind::Disk { cx, cy, r } => {
                let dy = y_sub - cy;
                let rem = r * r - dy * dy;
                if rem <= 0.0 {
                    None
                } else {
                    let dx = rem.sqrt();
                    Some((cx - dx, cx + dx))
                }
            }
            StrokePieceKind::ConvexPoly { verts, len } => convex_poly_interval(verts.get(..len).unwrap_or(&verts), y_sub),
        }
    }
}

fn convex_poly_interval(verts: &[PointPx], y_sub: f64) -> Option<(f64, f64)> {
    let mut x_lo = f64::INFINITY;
    let mut x_hi = f64::NEG_INFINITY;
    let n = verts.len();
    for i in 0..n {
        let Some(&a) = verts.get(i) else { continue };
        let Some(&b) = verts.get((i + 1) % n) else { continue };
        let crosses = (a.y <= y_sub && b.y >= y_sub) || (b.y <= y_sub && a.y >= y_sub);
        if !crosses {
            continue;
        }
        let dy = b.y - a.y;
        if dy.abs() <= 1e-12 {
            if (a.y - y_sub).abs() <= 1e-12 {
                x_lo = x_lo.min(a.x).min(b.x);
                x_hi = x_hi.max(a.x).max(b.x);
            }
        } else {
            let t = (y_sub - a.y) / dy;
            let x = (1.0 - t) * a.x + t * b.x;
            x_lo = x_lo.min(x);
            x_hi = x_hi.max(x);
        }
    }
    if x_lo.is_finite() && x_hi.is_finite() && x_hi > x_lo { Some((x_lo, x_hi)) } else { None }
}

struct StrokeEmitBufs<'a> {
    dash_pattern: &'a mut Vec<f64>,
    dash_pts: &'a mut Vec<PointPx>,
    dirs: &'a mut Vec<PointPx>,
    pieces: &'a mut Vec<StrokePiece>,
}

/// Snap a stroke width (in device pixels) to the nearest whole pixel >= 1.0 (`F2.10`).
#[inline]
pub(super) fn snap_ortho_stroke_width_px(raw_width_px: f64) -> f64 {
    raw_width_px.round().max(1.0)
}

/// Snap an orthogonal stroke center coordinate `c` (in device pixels) so both edges of a stroke
/// of whole-pixel width `w_px` fall on exact integer pixel boundaries (`F2.10`):
/// - Odd `w_px`: `floor(c) + 0.5`
/// - Even `w_px`: `round(c)`
#[inline]
pub(super) fn snap_ortho_center_px(c: f64, w_px: f64) -> f64 {
    if !c.is_finite() {
        return c;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let w_int = w_px.round().max(1.0) as u32;
    if w_int % 2 == 1 { c.floor() + 0.5 } else { c.round() }
}

fn is_orthogonal_subpath(points: &[PointPx], closed: bool) -> bool {
    if points.len() < 2 {
        return false;
    }
    let seg_count = if closed { points.len() } else { points.len() - 1 };
    let mut saw_segment = false;
    for i in 0..seg_count {
        let Some(&a) = points.get(i) else { continue };
        let Some(&b) = points.get((i + 1) % points.len()) else { continue };
        let dx = (b.x - a.x).abs();
        let dy = (b.y - a.y).abs();
        if dx <= 1e-9 && dy <= 1e-9 {
            continue;
        }
        saw_segment = true;
        if dx > 1e-9 && dy > 1e-9 {
            return false;
        }
    }
    saw_segment
}

fn snap_orthogonal_subpath_points(points: &mut [PointPx], closed: bool, snapped_w: f64, cap: LineCap) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let seg_count = if closed { n } else { n - 1 };
    // Track per-vertex whether it touches a horizontal or vertical segment.
    let mut touches_h = vec![false; n];
    let mut touches_v = vec![false; n];
    for i in 0..seg_count {
        let j = (i + 1) % n;
        let (Some(&a), Some(&b)) = (points.get(i), points.get(j)) else { continue };
        let dx = (b.x - a.x).abs();
        let dy = (b.y - a.y).abs();
        if dx <= 1e-9 && dy > 1e-9 {
            if let Some(f) = touches_v.get_mut(i) {
                *f = true;
            }
            if let Some(f) = touches_v.get_mut(j) {
                *f = true;
            }
        } else if dy <= 1e-9 && dx > 1e-9 {
            if let Some(f) = touches_h.get_mut(i) {
                *f = true;
            }
            if let Some(f) = touches_h.get_mut(j) {
                *f = true;
            }
        }
    }

    for i in 0..n {
        let h = touches_h.get(i).copied().unwrap_or(false);
        let v = touches_v.get(i).copied().unwrap_or(false);
        let Some(p) = points.get_mut(i) else { continue };
        if v {
            p.x = snap_ortho_center_px(p.x, snapped_w);
        } else if h {
            p.x = match cap {
                LineCap::Butt => p.x.round(),
                LineCap::Square => snap_ortho_center_px(p.x, snapped_w),
                LineCap::Round => p.x,
            };
        }
        if h {
            p.y = snap_ortho_center_px(p.y, snapped_w);
        } else if v {
            p.y = match cap {
                LineCap::Butt => p.y.round(),
                LineCap::Square => snap_ortho_center_px(p.y, snapped_w),
                LineCap::Round => p.y,
            };
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn stroke_subpaths_target(
    mut target: ScanTarget<'_>,
    subpaths: &[Subpath],
    stroke: &StrokePaint,
    stroke_scale: f64,
    clip: ClipRectPx,
    snap_orthogonal: bool,
    scan: &mut ScanScratch,
) {
    if clip.is_empty() {
        return;
    }
    let raw_width_px = stroke.width_pt * stroke_scale;
    let width_px = raw_width_px.max(0.5);
    let radius = 0.5 * width_px;
    let snapped_w = snap_ortho_stroke_width_px(raw_width_px);
    let snapped_r = 0.5 * snapped_w;
    let max_radius = radius.max(snapped_r);
    let clip_margin = (MITER_LIMIT * max_radius).max(max_radius * 2.0) + 2.0;
    let dash_clip = clip.expand(clip_margin);
    scan.pieces.clear();
    let mut dash_segments = 0usize;

    for sub in subpaths {
        normalize_subpath_points_into(&sub.points, sub.closed, &mut scan.clean_points);
        if scan.clean_points.is_empty() {
            continue;
        }
        let use_snap = snap_orthogonal && is_orthogonal_subpath(&scan.clean_points, sub.closed);
        let (eff_w, eff_r) = if use_snap {
            snap_orthogonal_subpath_points(&mut scan.clean_points, sub.closed, snapped_w, stroke.cap);
            (snapped_w, snapped_r)
        } else {
            (width_px, radius)
        };
        if stroke.dash == LineDashStyle::Solid {
            emit_solid_subpath_pieces(&scan.clean_points, sub.closed, eff_r, stroke.cap, stroke.join, &mut scan.dirs, &mut scan.pieces);
        } else {
            let mut bufs =
                StrokeEmitBufs { dash_pattern: &mut scan.dash_pattern, dash_pts: &mut scan.dash_pts, dirs: &mut scan.dirs, pieces: &mut scan.pieces };
            emit_dashed_subpath_pieces(&scan.clean_points, sub.closed, eff_w, eff_r, stroke, dash_clip, &mut dash_segments, &mut bufs);
        }
    }

    if scan.pieces.is_empty() {
        return;
    }

    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in &scan.pieces {
        min_x = min_x.min(p.x_min);
        max_x = max_x.max(p.x_max);
        min_y = min_y.min(p.y_min);
        max_y = max_y.max(p.y_max);
    }

    let (bound_w, bound_h) = target.bounds_px();
    let Some((x_start, x_end, y_start, y_end)) = clipped_pixel_bounds(min_x, min_y, max_x, max_y, clip, bound_w, bound_h) else {
        return;
    };
    let color_lut = target.build_color_lut();

    scan.pieces.sort_by(|a, b| a.y_min.total_cmp(&b.y_min));
    let row_len = (x_end - x_start) as usize;
    scan.row_masks.resize(row_len, 0);
    scan.active.clear();
    let mut next_piece = 0usize;

    for py in y_start..y_end {
        let row_top = f64::from(py);
        let row_bot = row_top + 1.0;
        while let Some(piece) = scan.pieces.get(next_piece) {
            if piece.y_min > row_bot {
                break;
            }
            scan.active.push(next_piece);
            next_piece += 1;
        }
        scan.active.retain(|&idx| scan.pieces.get(idx).is_some_and(|p| p.y_max >= row_top));
        if scan.active.is_empty() {
            continue;
        }

        scan.row_masks.fill(0);
        for (ky, &dy_off) in SUBPIXEL_OFFSETS.iter().enumerate() {
            let y_sub = row_top + dy_off;
            if y_sub < clip.min_y || y_sub >= clip.max_y {
                continue;
            }
            for &idx in &scan.active {
                if let Some((x_lo, x_hi)) = scan.pieces.get(idx).and_then(|p| p.x_interval_at(y_sub)) {
                    set_stroke_row_bits(x_lo, x_hi, ky, x_start, x_end, clip, &mut scan.row_masks);
                }
            }
        }

        target.write_stroke_row(py, x_start, &scan.row_masks, color_lut.as_ref());
    }
}

#[inline]
fn set_stroke_edge_pixel_bits(px: u32, x_start: u32, lo: f64, hi: f64, shift: usize, row_masks: &mut [u16]) {
    let idx = (px - x_start) as usize;
    let Some(slot) = row_masks.get_mut(idx) else { return };
    let px_f = f64::from(px);
    if lo <= px_f + 0.125 && px_f + 0.875 < hi {
        *slot |= 0x0Fu16 << shift;
    } else {
        let mut nibble = 0u16;
        for (kx, &dx_off) in SUBPIXEL_OFFSETS.iter().enumerate() {
            let x_sub = px_f + dx_off;
            if lo <= x_sub && x_sub < hi {
                nibble |= 1u16 << kx;
            }
        }
        *slot |= nibble << shift;
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn set_stroke_row_bits(x0: f64, x1: f64, ky: usize, x_start: u32, x_end: u32, clip: ClipRectPx, row_masks: &mut [u16]) {
    let lo = x0.max(clip.min_x);
    let hi = x1.min(clip.max_x);
    if hi <= lo {
        return;
    }
    let shift = ky * 4;
    let p_start = (lo.floor().max(f64::from(x_start)) as u32).min(x_end);
    let p_end = (hi.ceil().min(f64::from(x_end)) as u32).max(p_start);
    if p_start >= p_end {
        return;
    }
    set_stroke_edge_pixel_bits(p_start, x_start, lo, hi, shift, row_masks);
    if p_end > p_start + 1 {
        let full_nibble = 0x0Fu16 << shift;
        let inner_start = (p_start + 1 - x_start) as usize;
        let inner_end = (p_end - 1 - x_start) as usize;
        if inner_start < inner_end
            && let Some(inner) = row_masks.get_mut(inner_start..inner_end)
        {
            for slot in inner {
                *slot |= full_nibble;
            }
        }
        set_stroke_edge_pixel_bits(p_end - 1, x_start, lo, hi, shift, row_masks);
    }
}

fn normalize_subpath_points_into(points: &[PointPx], closed: bool, clean: &mut Vec<PointPx>) {
    clean.clear();
    for &p in points {
        if clean.last().is_none_or(|prev| prev.dist_sq(p) > 1e-18) {
            clean.push(p);
        }
    }
    if closed && clean.len() > 1 && clean.first().zip(clean.last()).is_some_and(|(a, b)| a.dist_sq(*b) <= 1e-18) {
        let _ = clean.pop();
    }
}

fn emit_solid_subpath_pieces(
    points: &[PointPx],
    closed: bool,
    r: f64,
    cap: LineCap,
    join: LineJoin,
    dirs: &mut Vec<PointPx>,
    out: &mut Vec<StrokePiece>,
) {
    if points.len() == 1 {
        if let Some(&pt) = points.first() {
            emit_zero_length_cap(pt, r, cap, out);
        }
        return;
    }

    let seg_count = if closed { points.len() } else { points.len() - 1 };
    dirs.clear();
    for i in 0..seg_count {
        let Some(&a) = points.get(i) else { continue };
        let Some(&b) = points.get((i + 1) % points.len()) else { continue };
        if let Some((dir, _len)) = unit_dir(a, b) {
            emit_segment_quad(a, b, dir, r, out);
            dirs.push(dir);
        }
    }

    if dirs.is_empty() {
        return;
    }

    let join_count = if closed { dirs.len() } else { dirs.len().saturating_sub(1) };
    for i in 0..join_count {
        let vertex_idx = if closed { (i + 1) % points.len() } else { i + 1 };
        let Some(&v) = points.get(vertex_idx) else { continue };
        let Some(&d0) = dirs.get(i) else { continue };
        let Some(&d1) = dirs.get((i + 1) % dirs.len()) else { continue };
        emit_join_piece(v, d0, d1, r, join, out);
    }

    if !closed && let (Some(&first), Some(&last), Some(&d_first), Some(&d_last)) = (points.first(), points.last(), dirs.first(), dirs.last()) {
        emit_endpoint_cap(first, PointPx::new(-d_first.x, -d_first.y), r, cap, out);
        emit_endpoint_cap(last, d_last, r, cap, out);
    }
}

#[derive(Debug, Clone, Copy)]
enum ClipEdge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy)]
struct ClippedSegment {
    start: PointPx,
    end: PointPx,
    entered: bool,
    exited: bool,
    skip_start: f64,
    skip_end: f64,
}

fn point_on_clip_edge(a: PointPx, b: PointPx, dx: f64, dy: f64, edge: ClipEdge, rect: ClipRectPx) -> PointPx {
    match edge {
        ClipEdge::Left | ClipEdge::Right => {
            let x = match edge {
                ClipEdge::Left => rect.min_x,
                _ => rect.max_x,
            };
            let raw_y = if (x - a.x).abs() <= (x - b.x).abs() { a.y + (x - a.x) * (dy / dx) } else { b.y + (x - b.x) * (dy / dx) };
            let y = if raw_y.is_finite() { raw_y.clamp_or_lo(rect.min_y, rect.max_y) } else { a.y };
            PointPx::new(x, y)
        }
        ClipEdge::Top | ClipEdge::Bottom => {
            let y = match edge {
                ClipEdge::Top => rect.min_y,
                _ => rect.max_y,
            };
            let raw_x = if (y - a.y).abs() <= (y - b.y).abs() { a.x + (y - a.y) * (dx / dy) } else { b.x + (y - b.y) * (dx / dy) };
            let x = if raw_x.is_finite() { raw_x.clamp_or_lo(rect.min_x, rect.max_x) } else { a.x };
            PointPx::new(x, y)
        }
    }
}

fn clip_axis_aligned_1d(a0: f64, b0: f64, lo: f64, hi: f64) -> Option<(f64, f64, bool, bool)> {
    let d = b0 - a0;
    if d > 0.0 {
        let c0 = a0.max(lo);
        let c1 = b0.min(hi);
        if c1 - c0 <= 1e-9 {
            return None;
        }
        Some((c0, c1, c0 > a0, c1 < b0))
    } else if d < 0.0 {
        let c0 = a0.min(hi);
        let c1 = b0.max(lo);
        if c0 - c1 <= 1e-9 {
            return None;
        }
        Some((c0, c1, c0 < a0, c1 > b0))
    } else {
        None
    }
}

/// Clip segment `(a, b)` against `rect` cleanly even at extreme coordinate magnitudes.
fn clip_segment_to_rect(a: PointPx, b: PointPx, rect: ClipRectPx) -> Option<ClippedSegment> {
    if rect.is_empty() || !a.is_finite() || !b.is_finite() {
        return None;
    }
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    if !dx.is_finite() || !dy.is_finite() {
        return None;
    }
    if dy == 0.0 {
        if a.y < rect.min_y || a.y > rect.max_y {
            return None;
        }
        let (x0, x1, entered, exited) = clip_axis_aligned_1d(a.x, b.x, rect.min_x, rect.max_x)?;
        return Some(ClippedSegment {
            start: PointPx::new(x0, a.y),
            end: PointPx::new(x1, a.y),
            entered,
            exited,
            skip_start: (x0 - a.x).abs(),
            skip_end: (b.x - x1).abs(),
        });
    }
    if dx == 0.0 {
        if a.x < rect.min_x || a.x > rect.max_x {
            return None;
        }
        let (y0, y1, entered, exited) = clip_axis_aligned_1d(a.y, b.y, rect.min_y, rect.max_y)?;
        return Some(ClippedSegment {
            start: PointPx::new(a.x, y0),
            end: PointPx::new(a.x, y1),
            entered,
            exited,
            skip_start: (y0 - a.y).abs(),
            skip_end: (b.y - y1).abs(),
        });
    }

    let checks = [
        (-dx, a.x - rect.min_x, ClipEdge::Left),
        (dx, rect.max_x - a.x, ClipEdge::Right),
        (-dy, a.y - rect.min_y, ClipEdge::Top),
        (dy, rect.max_y - a.y, ClipEdge::Bottom),
    ];
    let mut t0 = 0.0f64;
    let mut t1 = 1.0f64;
    let mut enter_edge: Option<ClipEdge> = None;
    let mut exit_edge: Option<ClipEdge> = None;

    for (p, q, edge) in checks {
        let r = q / p;
        if !r.is_finite() {
            return None;
        }
        if p < 0.0 {
            if r > t0 {
                t0 = r;
                enter_edge = Some(edge);
            }
        } else if r < t1 {
            t1 = r;
            exit_edge = Some(edge);
        }
    }

    if t0 - t1 > 1e-12 || t1 < 0.0 || t0 > 1.0 {
        return None;
    }

    let start = match enter_edge {
        Some(edge) => point_on_clip_edge(a, b, dx, dy, edge, rect),
        None => a,
    };
    let end = match exit_edge {
        Some(edge) => point_on_clip_edge(a, b, dx, dy, edge, rect),
        None => b,
    };
    if (end.x - start.x).hypot(end.y - start.y) <= 1e-6 {
        return None;
    }

    Some(ClippedSegment {
        start,
        end,
        entered: enter_edge.is_some(),
        exited: exit_edge.is_some(),
        skip_start: (start.x - a.x).hypot(start.y - a.y),
        skip_end: (b.x - end.x).hypot(b.y - end.y),
    })
}

/// Advance dash phase analytically modulo `period` without stepping individual dashes.
pub(super) fn advance_dash_state(pattern: &[f64], period: f64, pat_idx: &mut usize, pat_rem: &mut f64, advance_len: f64) {
    if period <= 0.0 || !period.is_finite() || !advance_len.is_finite() || advance_len <= 0.0 || pattern.is_empty() {
        return;
    }
    let mut cur_phase = 0.0f64;
    for (i, &seg) in pattern.iter().enumerate() {
        match i.cmp(pat_idx) {
            std::cmp::Ordering::Less => cur_phase += seg,
            std::cmp::Ordering::Equal => {
                cur_phase += (seg - *pat_rem).max(0.0);
                break;
            }
            std::cmp::Ordering::Greater => break,
        }
    }
    let mut phase = (cur_phase + (advance_len % period)) % period;
    if !phase.is_finite() || phase < 0.0 || phase >= period {
        phase = 0.0;
    }
    for (i, &seg) in pattern.iter().enumerate() {
        if phase < seg - 1e-9 {
            *pat_idx = i;
            *pat_rem = (seg - phase).max(0.0);
            return;
        }
        phase = (phase - seg).max(0.0);
    }
    *pat_idx = 0;
    *pat_rem = pattern.first().copied().unwrap_or(0.25);
}

#[allow(clippy::too_many_arguments)]
fn emit_dashed_subpath_pieces(
    points: &[PointPx],
    closed: bool,
    width_px: f64,
    r: f64,
    stroke: &StrokePaint,
    clip: ClipRectPx,
    dash_segments: &mut usize,
    bufs: &mut StrokeEmitBufs<'_>,
) {
    let mults = stroke.dash.dash_multipliers();
    if mults.is_empty() || points.len() < 2 {
        emit_solid_subpath_pieces(points, closed, r, stroke.cap, stroke.join, bufs.dirs, bufs.pieces);
        return;
    }
    bufs.dash_pattern.clear();
    for &m in mults {
        bufs.dash_pattern.push((m * width_px).max(0.25));
    }
    let dash_period: f64 = bufs.dash_pattern.iter().copied().sum();
    let mut pat_idx = 0usize;
    let mut pat_rem = bufs.dash_pattern.first().copied().unwrap_or(width_px);
    bufs.dash_pts.clear();
    let seg_count = if closed { points.len() } else { points.len() - 1 };

    for i in 0..seg_count {
        if *dash_segments >= MAX_DASH_SEGMENTS {
            break;
        }
        let Some(&a) = points.get(i) else { continue };
        let Some(&b) = points.get((i + 1) % points.len()) else { continue };
        let Some((_, seg_len)) = unit_dir(a, b) else { continue };
        let Some(clipped) = clip_segment_to_rect(a, b, clip) else {
            if !bufs.dash_pts.is_empty() {
                emit_solid_subpath_pieces(bufs.dash_pts, false, r, stroke.cap, stroke.join, bufs.dirs, bufs.pieces);
                bufs.dash_pts.clear();
            }
            advance_dash_state(bufs.dash_pattern, dash_period, &mut pat_idx, &mut pat_rem, seg_len);
            continue;
        };
        let Some((dir, vis_len)) = unit_dir(clipped.start, clipped.end) else {
            if !bufs.dash_pts.is_empty() {
                emit_solid_subpath_pieces(bufs.dash_pts, false, r, stroke.cap, stroke.join, bufs.dirs, bufs.pieces);
                bufs.dash_pts.clear();
            }
            advance_dash_state(bufs.dash_pattern, dash_period, &mut pat_idx, &mut pat_rem, seg_len);
            continue;
        };

        if clipped.entered {
            if !bufs.dash_pts.is_empty() {
                emit_solid_subpath_pieces(bufs.dash_pts, false, r, stroke.cap, stroke.join, bufs.dirs, bufs.pieces);
                bufs.dash_pts.clear();
            }
            advance_dash_state(bufs.dash_pattern, dash_period, &mut pat_idx, &mut pat_rem, clipped.skip_start);
        }

        let mut u = 0.0f64;
        while u < vis_len - 1e-9 {
            if *dash_segments >= MAX_DASH_SEGMENTS {
                if !bufs.dash_pts.is_empty() {
                    emit_solid_subpath_pieces(bufs.dash_pts, false, r, stroke.cap, stroke.join, bufs.dirs, bufs.pieces);
                    bufs.dash_pts.clear();
                }
                return;
            }
            let take = (vis_len - u).min(pat_rem);
            let next_u = u + take;
            if next_u <= u {
                break;
            }
            *dash_segments += 1;
            let p_start = PointPx::new(clipped.start.x + dir.x * u, clipped.start.y + dir.y * u);
            let p_end = PointPx::new(clipped.start.x + dir.x * next_u, clipped.start.y + dir.y * next_u);
            if pat_idx.is_multiple_of(2) {
                if bufs.dash_pts.is_empty() {
                    bufs.dash_pts.push(p_start);
                }
                bufs.dash_pts.push(p_end);
            }
            pat_rem -= take;
            u = next_u;
            if pat_rem <= 1e-9 {
                if pat_idx.is_multiple_of(2) && !bufs.dash_pts.is_empty() {
                    emit_solid_subpath_pieces(bufs.dash_pts, false, r, stroke.cap, stroke.join, bufs.dirs, bufs.pieces);
                    bufs.dash_pts.clear();
                }
                pat_idx = (pat_idx + 1) % bufs.dash_pattern.len();
                pat_rem = bufs.dash_pattern.get(pat_idx).copied().unwrap_or(width_px);
            }
        }

        if clipped.exited {
            if !bufs.dash_pts.is_empty() {
                emit_solid_subpath_pieces(bufs.dash_pts, false, r, stroke.cap, stroke.join, bufs.dirs, bufs.pieces);
                bufs.dash_pts.clear();
            }
            advance_dash_state(bufs.dash_pattern, dash_period, &mut pat_idx, &mut pat_rem, clipped.skip_end);
        }
    }

    if !bufs.dash_pts.is_empty() {
        emit_solid_subpath_pieces(bufs.dash_pts, false, r, stroke.cap, stroke.join, bufs.dirs, bufs.pieces);
    }
}

fn unit_dir(a: PointPx, b: PointPx) -> Option<(PointPx, f64)> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = dx.hypot(dy);
    if !len.is_finite() || len <= 1e-9 { None } else { Some((PointPx::new(dx / len, dy / len), len)) }
}

fn emit_segment_quad(a: PointPx, b: PointPx, dir: PointPx, r: f64, out: &mut Vec<StrokePiece>) {
    let nx = -dir.y * r;
    let ny = dir.x * r;
    let verts =
        [PointPx::new(a.x + nx, a.y + ny), PointPx::new(b.x + nx, b.y + ny), PointPx::new(b.x - nx, b.y - ny), PointPx::new(a.x - nx, a.y - ny)];
    if let Some(piece) = StrokePiece::poly(&verts) {
        out.push(piece);
    }
}

fn emit_endpoint_cap(pt: PointPx, out_dir: PointPx, r: f64, cap: LineCap, out: &mut Vec<StrokePiece>) {
    match cap {
        LineCap::Butt => {}
        LineCap::Round => out.push(StrokePiece::disk(pt.x, pt.y, r)),
        LineCap::Square => {
            let end = PointPx::new(pt.x + out_dir.x * r, pt.y + out_dir.y * r);
            emit_segment_quad(pt, end, out_dir, r, out);
        }
    }
}

fn emit_zero_length_cap(pt: PointPx, r: f64, cap: LineCap, out: &mut Vec<StrokePiece>) {
    match cap {
        LineCap::Butt => {}
        LineCap::Round => out.push(StrokePiece::disk(pt.x, pt.y, r)),
        LineCap::Square => {
            let verts = [
                PointPx::new(pt.x - r, pt.y - r),
                PointPx::new(pt.x + r, pt.y - r),
                PointPx::new(pt.x + r, pt.y + r),
                PointPx::new(pt.x - r, pt.y + r),
            ];
            if let Some(piece) = StrokePiece::poly(&verts) {
                out.push(piece);
            }
        }
    }
}

fn emit_join_piece(v: PointPx, d0: PointPx, d1: PointPx, r: f64, join: LineJoin, out: &mut Vec<StrokePiece>) {
    let cross = d0.x * d1.y - d0.y * d1.x;
    let dot = d0.x * d1.x + d0.y * d1.y;
    if cross.abs() <= 1e-9 && dot > 0.0 {
        return;
    }
    if join == LineJoin::Round {
        out.push(StrokePiece::disk(v.x, v.y, r));
        return;
    }
    if cross.abs() <= 1e-9 {
        return;
    }

    let sign = if cross > 0.0 { 1.0 } else { -1.0 };
    let n0 = PointPx::new(sign * d0.y, -sign * d0.x);
    let n1 = PointPx::new(sign * d1.y, -sign * d1.x);
    let p_a = PointPx::new(v.x + r * n0.x, v.y + r * n0.y);
    let p_b = PointPx::new(v.x + r * n1.x, v.y + r * n1.y);

    if join == LineJoin::Miter {
        let bx = n0.x + n1.x;
        let by = n0.y + n1.y;
        let b_len_sq = bx * bx + by * by;
        // L / r = 2 / sqrt(b_len_sq); L / r <= MITER_LIMIT <=> b_len_sq >= (2 / MITER_LIMIT)^2
        let min_b_sq = (2.0 / MITER_LIMIT) * (2.0 / MITER_LIMIT);
        if b_len_sq >= min_b_sq {
            let scale = (2.0 * r) / b_len_sq;
            let miter = PointPx::new(v.x + scale * bx, v.y + scale * by);
            if let Some(piece) = StrokePiece::poly(&[v, p_a, miter, p_b]) {
                out.push(piece);
            }
            return;
        }
    }

    if let Some(piece) = StrokePiece::poly(&[v, p_a, p_b]) {
        out.push(piece);
    }
}
