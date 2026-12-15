//! Segment-to-rectangle clipping and analytical dashed-polyline emission for the Vello rasterizer.

use curvebook_chart::{Path2D, PathCmd};
use curvebook_math::SafeClamp;
use vello_cpu::kurbo::{Affine, BezPath, Point};

use super::super::ClipRectPx;
use super::{PointPx, map_pt_affine};

const MAX_DASHES_PER_BATCH: usize = 65_536;

#[derive(Clone, Copy)]
enum ClipEdge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy)]
pub(super) struct ClippedSegment {
    pub(super) start: PointPx,
    pub(super) end: PointPx,
    pub(super) entered: bool,
    pub(super) exited: bool,
    skip_start: f64,
    skip_end: f64,
}

fn point_on_clip_edge(a: PointPx, dx: f64, dy: f64, edge: ClipEdge, rect: ClipRectPx) -> PointPx {
    match edge {
        ClipEdge::Left => {
            let t = (rect.min_x - a.x) / dx;
            PointPx::new(rect.min_x, (a.y + t * dy).clamp_or_lo(rect.min_y, rect.max_y))
        }
        ClipEdge::Right => {
            let t = (rect.max_x - a.x) / dx;
            PointPx::new(rect.max_x, (a.y + t * dy).clamp_or_lo(rect.min_y, rect.max_y))
        }
        ClipEdge::Top => {
            let t = (rect.min_y - a.y) / dy;
            PointPx::new((a.x + t * dx).clamp_or_lo(rect.min_x, rect.max_x), rect.min_y)
        }
        ClipEdge::Bottom => {
            let t = (rect.max_y - a.y) / dy;
            PointPx::new((a.x + t * dx).clamp_or_lo(rect.min_x, rect.max_x), rect.max_y)
        }
    }
}

fn clip_axis_aligned_1d(a0: f64, b0: f64, lo: f64, hi: f64) -> Option<(f64, f64, bool, bool)> {
    if a0 < b0 {
        let c0 = a0.max(lo);
        let c1 = b0.min(hi);
        if c1 - c0 <= 1e-6 {
            return None;
        }
        Some((c0, c1, c0 > a0, c1 < b0))
    } else if a0 > b0 {
        let c0 = a0.min(hi);
        let c1 = b0.max(lo);
        if c0 - c1 <= 1e-6 {
            return None;
        }
        Some((c0, c1, c0 < a0, c1 > b0))
    } else {
        None
    }
}

/// Clip segment `(a, b)` against `rect` cleanly even at extreme coordinate magnitudes.
pub(super) fn clip_segment_to_rect(a: PointPx, b: PointPx, rect: ClipRectPx) -> Option<ClippedSegment> {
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
        Some(edge) => point_on_clip_edge(a, dx, dy, edge, rect),
        None => a,
    };
    let end = match exit_edge {
        Some(edge) => point_on_clip_edge(a, dx, dy, edge, rect),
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
pub(in crate::rasterizer) fn advance_dash_state(pattern: &[f64], period: f64, pat_idx: &mut usize, pat_rem: &mut f64, advance_len: f64) {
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

/// Dash the straight polyline `path` by hand, clipped to `clip`, and hand the dashes to `emit`
/// in batches of at most [`MAX_DASHES_PER_BATCH`]. Every visible dash is emitted (CB-1132).
pub(super) fn build_clipped_dashed_polyline(
    path: &Path2D,
    view: Affine,
    width_px: f64,
    mults: &[f64],
    clip: ClipRectPx,
    emit: &mut dyn FnMut(&BezPath),
) {
    let pattern: Vec<f64> = mults.iter().map(|&m| (m * width_px).max(0.25)).collect();
    let period: f64 = pattern.iter().copied().sum();
    if pattern.is_empty() || !period.is_finite() || period <= 0.0 {
        return;
    }

    let mut out = DashBatch { path: BezPath::new(), dashes: 0, emit };
    let mut subpaths: Vec<(Vec<PointPx>, bool)> = Vec::new();
    let mut current: Vec<PointPx> = Vec::new();

    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if current.len() >= 2 {
                    subpaths.push((std::mem::take(&mut current), false));
                } else {
                    current.clear();
                }
                if let Some(pt) = map_pt_affine(view, p.x, p.y) {
                    current.push(PointPx::new(pt.x, pt.y));
                }
            }
            PathCmd::LineTo(p) => {
                if let Some(pt) = map_pt_affine(view, p.x, p.y) {
                    current.push(PointPx::new(pt.x, pt.y));
                }
            }
            PathCmd::Close => {
                if current.len() >= 2 {
                    subpaths.push((std::mem::take(&mut current), true));
                } else {
                    current.clear();
                }
            }
            PathCmd::QuadTo { .. } | PathCmd::CubicTo { .. } => {}
        }
    }
    if current.len() >= 2 {
        subpaths.push((current, false));
    }

    let mut dash_pts: Vec<PointPx> = Vec::new();

    for (points, closed) in subpaths {
        let mut pat_idx = 0usize;
        let mut pat_rem = pattern.first().copied().unwrap_or(width_px);
        dash_pts.clear();
        let seg_count = if closed { points.len() } else { points.len().saturating_sub(1) };

        for i in 0..seg_count {
            let Some(&a) = points.get(i) else {
                continue;
            };
            let Some(&b) = points.get((i + 1) % points.len()) else {
                continue;
            };
            let seg_len = (b.x - a.x).hypot(b.y - a.y);
            if !seg_len.is_finite() || seg_len <= 1e-9 {
                continue;
            }
            let Some(clipped) = clip_segment_to_rect(a, b, clip) else {
                flush_dash_pts(&mut dash_pts, &mut out);
                advance_dash_state(&pattern, period, &mut pat_idx, &mut pat_rem, seg_len);
                continue;
            };
            let vdx = clipped.end.x - clipped.start.x;
            let vdy = clipped.end.y - clipped.start.y;
            let vis_len = vdx.hypot(vdy);
            if !vis_len.is_finite() || vis_len <= 1e-9 {
                flush_dash_pts(&mut dash_pts, &mut out);
                advance_dash_state(&pattern, period, &mut pat_idx, &mut pat_rem, seg_len);
                continue;
            }
            let dir_x = vdx / vis_len;
            let dir_y = vdy / vis_len;

            if clipped.entered {
                flush_dash_pts(&mut dash_pts, &mut out);
                advance_dash_state(&pattern, period, &mut pat_idx, &mut pat_rem, clipped.skip_start);
            }

            let mut u = 0.0f64;
            while u < vis_len - 1e-9 {
                let take = (vis_len - u).min(pat_rem);
                let next_u = u + take;
                if next_u <= u {
                    break;
                }
                let p_start = PointPx::new(clipped.start.x + dir_x * u, clipped.start.y + dir_y * u);
                let p_end = PointPx::new(clipped.start.x + dir_x * next_u, clipped.start.y + dir_y * next_u);
                if pat_idx.is_multiple_of(2) {
                    if dash_pts.is_empty() {
                        dash_pts.push(p_start);
                    }
                    dash_pts.push(p_end);
                }
                u = next_u;
                pat_rem -= take;
                if pat_rem <= 1e-9 {
                    if pat_idx.is_multiple_of(2) {
                        flush_dash_pts(&mut dash_pts, &mut out);
                    }
                    pat_idx = (pat_idx + 1) % pattern.len();
                    pat_rem = pattern.get(pat_idx).copied().unwrap_or(width_px);
                }
            }

            if clipped.exited {
                flush_dash_pts(&mut dash_pts, &mut out);
                advance_dash_state(&pattern, period, &mut pat_idx, &mut pat_rem, clipped.skip_end);
            }
        }

        flush_dash_pts(&mut dash_pts, &mut out);
    }

    out.finish();
}

/// Dashes collected for one stroke call; counts emitted dashes ("on" runs), not per-vertex pieces.
struct DashBatch<'a> {
    path: BezPath,
    dashes: usize,
    emit: &'a mut dyn FnMut(&BezPath),
}

impl DashBatch<'_> {
    fn finish(&mut self) {
        if !self.path.is_empty() {
            (self.emit)(&self.path);
        }
        self.path.truncate(0);
        self.dashes = 0;
    }
}

fn flush_dash_pts(dash_pts: &mut Vec<PointPx>, out: &mut DashBatch<'_>) {
    if let Some(&first) = dash_pts.first()
        && dash_pts.len() >= 2
    {
        out.path.move_to(Point::new(first.x, first.y));
        for &pt in dash_pts.iter().skip(1) {
            out.path.line_to(Point::new(pt.x, pt.y));
        }
        out.dashes += 1;
        if out.dashes >= MAX_DASHES_PER_BATCH {
            out.finish();
        }
    }
    dash_pts.clear();
}
