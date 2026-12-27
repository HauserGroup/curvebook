//! Pixel snapping of horizontal and vertical strokes onto the output-pixel grid (`F2.10`).
//!
//! `grid_px` is the size of one output pixel in raster pixels: `1.0` normally and `2.0` while
//! supersampling, so snapped lines still cover whole pixels after downsampling (`CB-2024`).

use curvebook_chart::{LineCap, Path2D, PathCmd};
use vello_cpu::kurbo::{Affine, BezPath, Point};

use super::vello_backend::map_pt_affine;

#[inline]
pub(super) fn snap_ortho_stroke_width_px(raw_width_px: f64, grid_px: f64) -> f64 {
    (raw_width_px / grid_px).round().max(1.0) * grid_px
}

#[inline]
fn snap_ortho_center_px(c_px: f64, w_px: f64, grid_px: f64) -> f64 {
    let c = c_px / grid_px;
    if !c.is_finite() {
        return c_px;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let w_int = (w_px / grid_px).round().max(1.0) as u32;
    (if w_int % 2 == 1 { c.floor() + 0.5 } else { c.round() }) * grid_px
}

fn snap_orthogonal_points(pts: &mut [Point], closed: bool, snapped_w: f64, cap: LineCap, grid_px: f64) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let seg_count = if closed { n } else { n - 1 };
    let mut touches_h = vec![false; n];
    let mut touches_v = vec![false; n];
    for i in 0..seg_count {
        let j = (i + 1) % n;
        let (Some(&a), Some(&b)) = (pts.get(i), pts.get(j)) else { continue };
        let dx = (b.x - a.x).abs();
        let dy = (b.y - a.y).abs();
        if dx <= 1e-9 && dy > 1e-9 {
            for idx in [i, j] {
                if let Some(f) = touches_v.get_mut(idx) {
                    *f = true;
                }
            }
        } else if dy <= 1e-9 && dx > 1e-9 {
            for idx in [i, j] {
                if let Some(f) = touches_h.get_mut(idx) {
                    *f = true;
                }
            }
        }
    }
    for i in 0..n {
        let h = touches_h.get(i).copied().unwrap_or(false);
        let v = touches_v.get(i).copied().unwrap_or(false);
        let Some(p) = pts.get_mut(i) else { continue };
        if v {
            p.x = snap_ortho_center_px(p.x, snapped_w, grid_px);
        } else if h {
            p.x = match cap {
                LineCap::Butt => (p.x / grid_px).round() * grid_px,
                LineCap::Square => snap_ortho_center_px(p.x, snapped_w, grid_px),
                LineCap::Round => p.x,
            };
        }
        if h {
            p.y = snap_ortho_center_px(p.y, snapped_w, grid_px);
        } else if v {
            p.y = match cap {
                LineCap::Butt => (p.y / grid_px).round() * grid_px,
                LineCap::Square => snap_ortho_center_px(p.y, snapped_w, grid_px),
                LineCap::Round => p.y,
            };
        }
    }
}

/// If `path` consists solely of horizontal and vertical straight segments in pixel space,
/// populate `out` with a `BezPath` snapped to the `grid_px` output-pixel grid using `snapped_w`
/// and `cap` (`F2.10`).
pub(super) fn try_snap_orthogonal_bezpath_into(path: &Path2D, view: Affine, snapped_w: f64, cap: LineCap, grid_px: f64, out: &mut BezPath) -> bool {
    let mut subpaths: Vec<(Vec<Point>, bool)> = Vec::new();
    let mut cur: Vec<Point> = Vec::new();
    let mut saw_any_segment = false;
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if !cur.is_empty() {
                    subpaths.push((std::mem::take(&mut cur), false));
                }
                let Some(pt) = map_pt_affine(view, p.x, p.y) else { return false };
                cur.push(pt);
            }
            PathCmd::LineTo(p) => {
                let Some(pt) = map_pt_affine(view, p.x, p.y) else { return false };
                if let Some(&prev) = cur.last() {
                    let dx = (pt.x - prev.x).abs();
                    let dy = (pt.y - prev.y).abs();
                    if dx > 1e-9 && dy > 1e-9 {
                        return false;
                    }
                    if dx > 1e-9 || dy > 1e-9 {
                        saw_any_segment = true;
                    }
                }
                cur.push(pt);
            }
            PathCmd::Close => {
                if !cur.is_empty() {
                    if let (Some(&first), Some(&last)) = (cur.first(), cur.last())
                        && cur.len() >= 2
                    {
                        let dx = (first.x - last.x).abs();
                        let dy = (first.y - last.y).abs();
                        if dx > 1e-9 && dy > 1e-9 {
                            return false;
                        }
                        if dx > 1e-9 || dy > 1e-9 {
                            saw_any_segment = true;
                        }
                    }
                    subpaths.push((std::mem::take(&mut cur), true));
                }
            }
            PathCmd::QuadTo { .. } | PathCmd::CubicTo { .. } => return false,
        }
    }
    if !cur.is_empty() {
        subpaths.push((cur, false));
    }
    if subpaths.is_empty() || !saw_any_segment {
        return false;
    }

    out.truncate(0);
    for (mut pts, closed) in subpaths {
        snap_orthogonal_points(&mut pts, closed, snapped_w, cap, grid_px);
        if let Some((first, rest)) = pts.split_first() {
            out.move_to(*first);
            for &p in rest {
                out.line_to(p);
            }
            if closed {
                out.close_path();
            }
        }
    }
    true
}
