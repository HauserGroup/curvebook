//! Deterministic bounded 2D label-repulsion layout with leader-line geometry
//! for dense diagnostic scatter figures (Volcano plots, PCA biplots).

use curvebook_math::SafeClamp;

use crate::scene::{PointPt, RectPt};

/// Input label candidate anchored to a plotted data point.
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct RepelLabelInput {
    /// Target data point center in typographic points (`pt`).
    pub anchor_pt: PointPt,
    /// Estimated text bounding box width in points (`pt`).
    pub width_pt: f64,
    /// Estimated text bounding box height in points (`pt`).
    pub height_pt: f64,
    /// Priority score (higher priority resists displacement more strongly).
    pub priority: f64,
}

/// Configuration for [`place_repelled_labels`].
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct LabelRepelConfig {
    /// Minimum padding kept between label boxes (`pt`).
    pub padding_pt: f64,
    /// Initial radial offset from `anchor_pt` (`pt`).
    pub anchor_offset_pt: f64,
    /// Minimum center-to-box distance before emitting a leader line (`pt`).
    pub leader_min_dist_pt: f64,
    /// Maximum iterative overlap-resolution passes.
    pub max_iters: usize,
}

impl Default for LabelRepelConfig {
    fn default() -> Self {
        Self { padding_pt: 2.0, anchor_offset_pt: 5.0, leader_min_dist_pt: 6.0, max_iters: 48 }
    }
}

/// Resolved non-overlapping label placement in scene coordinates.
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct RepelLabelPlacement {
    /// Text baseline anchor corresponding to `TextAnchor::Start` inside `box_rect`.
    pub text_anchor_pt: PointPt,
    /// Closest point on `box_rect` perimeter to `anchor_pt` when displaced beyond `leader_min_dist_pt`.
    pub leader_end_pt: Option<PointPt>,
}

/// Hard cap on labels participating in pairwise `O(k^2)` overlap repulsion.
#[doc(hidden)]
pub const MAX_REPELLED_LABELS: usize = 256;

/// Hard cap on point obstacles checked per label during repulsion (`CB-1156`).
#[doc(hidden)]
pub const MAX_REPELLED_OBSTACLES: usize = 128;

/// Place label boxes deterministically inside `plot_rect` without overlapping each other or
/// nearby `obstacles` (significant hit anchors), returning placements ordered identically to `inputs`.
#[doc(hidden)]
pub fn place_repelled_labels(
    plot_rect: RectPt,
    inputs: &[RepelLabelInput],
    obstacles: &[PointPt],
    cfg: LabelRepelConfig,
) -> Vec<RepelLabelPlacement> {
    let k = inputs.len();
    if k == 0 {
        return Vec::new();
    }
    let obstacles = obstacles.get(..obstacles.len().min(MAX_REPELLED_OBSTACLES)).unwrap_or(obstacles);

    let mut order: Vec<usize> = (0..k).collect();
    order.sort_by(|&a, &b| match (inputs.get(a), inputs.get(b)) {
        (Some(ia), Some(ib)) => ib
            .priority
            .total_cmp(&ia.priority)
            .then_with(|| ia.anchor_pt.y.total_cmp(&ib.anchor_pt.y))
            .then_with(|| ia.anchor_pt.x.total_cmp(&ib.anchor_pt.x))
            .then_with(|| a.cmp(&b)),
        _ => a.cmp(&b),
    });

    let pad = cfg.padding_pt.max(0.5);
    let off = cfg.anchor_offset_pt.max(2.0);
    let obs_r = 3.2_f64;

    let active_len = k.min(MAX_REPELLED_LABELS);
    let active_order = order.get(..active_len).unwrap_or(&order);
    let overflow_order = order.get(active_len..).unwrap_or_default();

    let mut boxes: Vec<RectPt> = vec![RectPt::new(0.0, 0.0, 0.0, 0.0); k];
    let mut placed_indices: Vec<usize> = Vec::with_capacity(active_len);

    let margin_x = 2.0_f64.min(plot_rect.width * 0.25).max(0.0);
    let margin_y = 2.0_f64.min(plot_rect.height * 0.25).max(0.0);
    let max_box_w = (plot_rect.width - 2.0 * margin_x).max(0.0);
    let max_box_h = (plot_rect.height - 2.0 * margin_y).max(0.0);

    // 0. Place any labels beyond `MAX_REPELLED_LABELS` in O(1) at their default NE anchor box.
    for &idx in overflow_order {
        let Some(inp) = inputs.get(idx) else { continue };
        let w = inp.width_pt.clamp_or_lo(6.0_f64.min(max_box_w), max_box_w);
        let h = inp.height_pt.clamp_or_lo(6.0_f64.min(max_box_h), max_box_h);
        if let Some(slot) = boxes.get_mut(idx) {
            *slot = clamp_rect_inside(RectPt::new(inp.anchor_pt.x + off, inp.anchor_pt.y - off - h, w, h), plot_rect);
        }
    }

    // 1. Greedy 8-direction initial quadrant placement in descending priority order.
    for &idx in active_order {
        let Some(inp) = inputs.get(idx) else { continue };
        let w = inp.width_pt.clamp_or_lo(6.0_f64.min(max_box_w), max_box_w);
        let h = inp.height_pt.clamp_or_lo(6.0_f64.min(max_box_h), max_box_h);
        let ax = inp.anchor_pt.x;
        let ay = inp.anchor_pt.y;

        let candidates = [
            (ax + off, ay - off - h),     // NE
            (ax - off - w, ay - off - h), // NW
            (ax - 0.5 * w, ay - off - h), // N
            (ax + off, ay - 0.5 * h),     // E
            (ax - off - w, ay - 0.5 * h), // W
            (ax + off, ay + off),         // SE
            (ax - off - w, ay + off),     // SW
            (ax - 0.5 * w, ay + off),     // S
        ];

        let mut best_rect = clamp_rect_inside(RectPt::new(candidates[0].0, candidates[0].1, w, h), plot_rect);
        let mut best_cost = f64::INFINITY;
        for (c_rank, &(cx0, cy0)) in candidates.iter().enumerate() {
            let r = clamp_rect_inside(RectPt::new(cx0, cy0, w, h), plot_rect);
            let mut cost = 0.0_f64;
            for &other_idx in &placed_indices {
                if let Some(&other_box) = boxes.get(other_idx) {
                    cost += 20.0 * padded_overlap_area(r, other_box, pad);
                }
            }
            for &obs in obstacles {
                if (obs.x - ax).abs() <= 1e-6 && (obs.y - ay).abs() <= 1e-6 {
                    continue;
                }
                let obs_rect = RectPt::new(obs.x - obs_r, obs.y - obs_r, obs_r * 2.0, obs_r * 2.0);
                cost += 6.0 * padded_overlap_area(r, obs_rect, 0.5);
            }
            let cx = r.x + 0.5 * r.width;
            let cy = r.y + 0.5 * r.height;
            let dist = (cx - ax).hypot(cy - ay);
            cost += 0.08 * dist + 0.01 * (c_rank as f64);
            if cost < best_cost {
                best_cost = cost;
                best_rect = r;
                if cost <= 0.6 {
                    break;
                }
            }
        }
        if let Some(slot) = boxes.get_mut(idx) {
            *slot = best_rect;
        }
        placed_indices.push(idx);
    }

    // 2. Bounded deterministic overlap resolution pass.
    let mut forces_x = vec![0.0_f64; k];
    let mut forces_y = vec![0.0_f64; k];
    for iter in 0..cfg.max_iters {
        forces_x.fill(0.0);
        forces_y.fill(0.0);
        let mut any_overlap = false;
        let step_scale = 0.55 * (1.0 - 0.35 * (iter as f64) / (cfg.max_iters.max(1) as f64));

        for (a_pos, &i) in active_order.iter().enumerate() {
            for &j in active_order.get((a_pos + 1)..).unwrap_or_default() {
                let (Some(&ra), Some(&rb)) = (boxes.get(i), boxes.get(j)) else { continue };
                let (ox, oy) = padded_overlap_axes(ra, rb, pad);
                if ox <= 0.0 || oy <= 0.0 {
                    continue;
                }
                any_overlap = true;
                let cax = ra.x + 0.5 * ra.width;
                let cay = ra.y + 0.5 * ra.height;
                let cbx = rb.x + 0.5 * rb.width;
                let cby = rb.y + 0.5 * rb.height;
                // Lower-priority label (`j`) yields 70%, higher-priority (`i`) yields 30%.
                if ox < oy * 0.85 {
                    let dir = if cbx >= cax { 1.0 } else { -1.0 };
                    add_at(&mut forces_x, i, -0.30 * dir * ox);
                    add_at(&mut forces_x, j, 0.70 * dir * ox);
                } else {
                    let dir = if cby >= cay { 1.0 } else { -1.0 };
                    add_at(&mut forces_y, i, -0.30 * dir * oy);
                    add_at(&mut forces_y, j, 0.70 * dir * oy);
                }
            }

            // Mild repulsion from nearby point anchors (excluding own anchor).
            let (Some(&ra), Some(inp)) = (boxes.get(i), inputs.get(i)) else { continue };
            for &obs in obstacles {
                if (obs.x - inp.anchor_pt.x).abs() <= 1e-6 && (obs.y - inp.anchor_pt.y).abs() <= 1e-6 {
                    continue;
                }
                let obs_rect = RectPt::new(obs.x - obs_r, obs.y - obs_r, obs_r * 2.0, obs_r * 2.0);
                let (ox, oy) = padded_overlap_axes(ra, obs_rect, 0.5);
                if ox > 0.0 && oy > 0.0 {
                    any_overlap = true;
                    let cax = ra.x + 0.5 * ra.width;
                    let cay = ra.y + 0.5 * ra.height;
                    if ox < oy {
                        let dir = if cax >= obs.x { 1.0 } else { -1.0 };
                        add_at(&mut forces_x, i, 0.5 * dir * ox);
                    } else {
                        let dir = if cay >= obs.y { 1.0 } else { -1.0 };
                        add_at(&mut forces_y, i, 0.5 * dir * oy);
                    }
                }
            }
        }

        if !any_overlap {
            break;
        }
        for &i in active_order {
            let (Some(box_rect), Some(inp), Some(&fx), Some(&fy)) = (boxes.get_mut(i), inputs.get(i), forces_x.get(i), forces_y.get(i)) else {
                continue;
            };
            let mut r = *box_rect;
            // Gentle spring pull toward ideal anchor vicinity so non-overlapping boxes don't drift away.
            let target_x = inp.anchor_pt.x + off;
            let target_y = inp.anchor_pt.y - off - r.height;
            let pull_x = (target_x - r.x) * 0.04;
            let pull_y = (target_y - r.y) * 0.04;
            r.x += (fx * step_scale + pull_x).clamp_or_lo(-24.0, 24.0);
            r.y += (fy * step_scale + pull_y).clamp_or_lo(-24.0, 24.0);
            *box_rect = clamp_rect_inside(r, plot_rect);
        }
    }

    boxes
        .iter()
        .zip(inputs)
        .map(|(&rect, inp)| {
            let anchor = inp.anchor_pt;
            let closest_x = anchor.x.clamp_or_lo(rect.x, rect.right());
            let closest_y = anchor.y.clamp_or_lo(rect.y, rect.bottom());
            let dist = (closest_x - anchor.x).hypot(closest_y - anchor.y);
            let leader_end_pt = (dist >= cfg.leader_min_dist_pt).then_some(PointPt::new(closest_x, closest_y));
            let text_anchor_pt = PointPt::new((rect.x + 1.0).min(rect.right()), (rect.y + rect.height - 1.5).clamp_or_lo(rect.y, rect.bottom()));
            RepelLabelPlacement { text_anchor_pt, leader_end_pt }
        })
        .collect()
}

fn add_at(slice: &mut [f64], idx: usize, delta: f64) {
    if let Some(slot) = slice.get_mut(idx) {
        *slot += delta;
    }
}

fn clamp_rect_inside(mut r: RectPt, bounds: RectPt) -> RectPt {
    let margin_x = 2.0_f64.min(bounds.width * 0.25).max(0.0);
    let margin_y = 2.0_f64.min(bounds.height * 0.25).max(0.0);
    let max_w = (bounds.width - 2.0 * margin_x).max(0.0);
    let max_h = (bounds.height - 2.0 * margin_y).max(0.0);
    r.width = r.width.clamp_or_lo(0.0, max_w);
    r.height = r.height.clamp_or_lo(0.0, max_h);
    let min_x = bounds.x + margin_x;
    let min_y = bounds.y + margin_y;
    let max_x = (bounds.right() - margin_x - r.width).max(min_x);
    let max_y = (bounds.bottom() - margin_y - r.height).max(min_y);
    r.x = r.x.clamp_or_lo(min_x, max_x);
    r.y = r.y.clamp_or_lo(min_y, max_y);
    r
}

fn padded_overlap_axes(a: RectPt, b: RectPt, pad: f64) -> (f64, f64) {
    let ox = (a.right() + pad).min(b.right() + pad) - (a.x - pad).max(b.x - pad);
    let oy = (a.bottom() + pad).min(b.bottom() + pad) - (a.y - pad).max(b.y - pad);
    (ox.max(0.0), oy.max(0.0))
}

fn padded_overlap_area(a: RectPt, b: RectPt, pad: f64) -> f64 {
    let (ox, oy) = padded_overlap_axes(a, b, pad);
    ox * oy
}
