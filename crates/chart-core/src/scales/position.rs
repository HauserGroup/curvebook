//! Shared position adjustments (`dodge`, `stack`, and deterministic `beeswarm`) across
//! column, grouped, contingency, histogram, estimation, and multivariate graphs (`F2.9`, `FD9`).

use curvebook_math::SafeClamp;

/// Canonical cluster fill fraction for interleaved grouped clusters (`F2.9`).
pub(crate) const INTERLEAVED_CLUSTER_FILL_RATIO: f64 = 0.76;
/// Canonical bar fill fraction within each dodged slot (`F2.9`).
pub(crate) const INTERLEAVED_BAR_FILL_RATIO: f64 = 0.88;

/// Resolved center position and bar width for one member of a dodged cluster.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DodgedSlot {
    pub center: f64,
    pub width: f64,
}

/// Compute dodged slot centers and widths for `count` items centered at `center` within a
/// category stride of `cluster_step`.
///
/// Enforces the `F2.9` Gestalt invariant: for `count >= 2`, the inter-cluster gap between
/// adjacent clusters is at least `2×` the intra-cluster gap between bars inside a cluster.
#[must_use]
pub fn dodge_cluster_slots(center: f64, cluster_step: f64, count: usize, cluster_fill_ratio: f64, bar_fill_ratio: f64) -> Vec<DodgedSlot> {
    if count == 0 {
        return Vec::new();
    }
    let step = if cluster_step.is_finite() && cluster_step > 0.0 { cluster_step } else { 1.0 };
    let bar_ratio = if bar_fill_ratio.is_finite() { bar_fill_ratio.clamp_or_lo(0.1, 1.0) } else { INTERLEAVED_BAR_FILL_RATIO };
    let raw_cluster_ratio = if cluster_fill_ratio.is_finite() { cluster_fill_ratio.clamp_or_lo(0.1, 0.98) } else { INTERLEAVED_CLUSTER_FILL_RATIO };

    // Enforce F2.9: inter_gap >= 2 * intra_gap.
    // With n = count, c = cluster_ratio, b = bar_ratio:
    //   intra_gap = (c / n) * (1 - b) * step
    //   inter_gap = (1 - c + (c / n) * (1 - b)) * step
    //   inter_gap >= 2 * intra_gap  <=>  1 >= c * (1 + (1 - b) / n)
    let eff_cluster_ratio = if count >= 2 {
        let max_c = 1.0 / (1.0 + (1.0 - bar_ratio) / (count as f64));
        raw_cluster_ratio.min(max_c)
    } else {
        raw_cluster_ratio
    };

    let cluster_w = step * eff_cluster_ratio;
    let slot_w = cluster_w / (count as f64);
    let bar_w = slot_w * bar_ratio;
    (0..count).map(|i| DodgedSlot { center: center - 0.5 * cluster_w + ((i as f64) + 0.5) * slot_w, width: bar_w }).collect()
}

/// Dodge one bar at `index` of `count` inside an explicit `[x0, x1]` span (used for side-by-side
/// histogram bins), preserving an outer edge pad of `edge_pad_fraction * span` on each side.
#[must_use]
pub fn dodge_span_interval(x0: f64, x1: f64, index: usize, count: usize, edge_pad_fraction: f64) -> (f64, f64) {
    let (lo, hi) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
    if count <= 1 {
        return (lo, hi);
    }
    // No minimum-width floor: a bin narrower than half a point must not be inflated past its own
    // edges into neighbouring bins (callers skip degenerate bins).
    let span = hi - lo;
    let pad = edge_pad_fraction.clamp_or_lo(0.0, 0.25) * span;
    let usable = (span - 2.0 * pad).max(0.0);
    let sub_w = usable / (count as f64);
    let start = lo + pad + (index as f64) * sub_w;
    (start, start + sub_w)
}

/// Compute `(x_left, drawn_width)` pairs for dodged contingency bars centered at `center_x`,
/// honoring per-series explicit width overrides while keeping inter-cluster spacing above `2×`
/// intra-cluster spacing (`F2.9`).
#[must_use]
pub fn dodge_contingency_bars(center_x: f64, slot_w: f64, count: usize, group_ratio: f64, width_overrides: &[Option<f64>]) -> Vec<(f64, f64)> {
    let n = count.max(1);
    let group_w = slot_w * group_ratio.clamp_or_lo(0.1, 0.95);
    let default_bar_w = (group_w / (n as f64)).min(32.0);
    let col_geoms: Vec<(f64, f64)> = (0..n)
        .map(|s_idx| match width_overrides.get(s_idx).copied().flatten() {
            Some(ov) => (ov, ov + 1.0),
            None => ((default_bar_w - 1.0).max(2.0), default_bar_w),
        })
        .collect();
    let total_w: f64 = col_geoms.iter().map(|&(_, step)| step).sum();
    let mut x_left = center_x - total_w * 0.5;
    let mut out = Vec::with_capacity(n);
    for (drawn_w, step_w) in col_geoms {
        out.push((x_left, drawn_w));
        x_left += step_w;
    }
    out
}

/// Accumulate signed stacked bar intervals (`(base, top)`) for a sequence of values:
/// non-negative values stack upward from `0.0` and negative values stack downward from `0.0`.
#[must_use]
pub fn stack_intervals(values: &[f64]) -> Vec<(f64, f64)> {
    let mut pos = 0.0_f64;
    let mut neg = 0.0_f64;
    let mut out = Vec::with_capacity(values.len());
    for &v in values {
        if !v.is_finite() {
            out.push((0.0, 0.0));
        } else if v >= 0.0 {
            let base = pos;
            pos += v;
            out.push((base, pos));
        } else {
            let base = neg;
            neg += v;
            out.push((base, neg));
        }
    }
    out
}

struct BeeswarmState {
    lane_last_y: Vec<f64>,
    fallback_last_y: [f64; 2],
    fallback_x: [f64; 2],
    max_steps: isize,
    neighbor_span: isize,
    step: f64,
    min_dist: f64,
}

impl BeeswarmState {
    fn hits(&self, dx: f64, y: f64, lane: isize) -> bool {
        let min_dist_sq = self.min_dist * self.min_dist;
        let lo = (lane - self.neighbor_span).max(-self.max_steps);
        let hi = (lane + self.neighbor_span).min(self.max_steps);
        for m in lo..=hi {
            let Some(&py) = self.lane_last_y.get((m + self.max_steps) as usize) else {
                continue;
            };
            let dy = y - py;
            if py.is_finite() && dy < self.min_dist {
                let ddx = dx - (m as f64) * self.step;
                if ddx * ddx + dy * dy < min_dist_sq {
                    return true;
                }
            }
        }
        self.fallback_x.iter().zip(self.fallback_last_y.iter()).any(|(&fx, &py)| {
            let dy = y - py;
            py.is_finite() && dy < self.min_dist && {
                let ddx = dx - fx;
                ddx * ddx + dy * dy < min_dist_sq
            }
        })
    }
}

/// Compute deterministic symmetric beeswarm transverse offsets (in points) for points at
/// projected axis coordinates `ys`, keeping every marker within `±max_half_w` (`F2.9`, `F4.2`).
#[must_use]
pub fn deterministic_beeswarm_offsets(ys: &[f64], max_half_w: f64, dot_r: f64) -> Vec<f64> {
    if ys.is_empty() {
        return Vec::new();
    }
    if !max_half_w.is_finite() || max_half_w <= 0.0 {
        return vec![0.0; ys.len()];
    }

    let mut order: Vec<usize> = ys.iter().enumerate().filter_map(|(i, y)| y.is_finite().then_some(i)).collect();
    order.sort_by(|&a, &b| match (ys.get(a), ys.get(b)) {
        (Some(ya), Some(yb)) => ya.total_cmp(yb).then_with(|| a.cmp(&b)),
        _ => a.cmp(&b),
    });

    let safe_r = if dot_r.is_finite() && dot_r > 0.0 { dot_r } else { 1.0 };
    let min_dist = (2.15 * safe_r).max(2.0);
    let step = min_dist * 0.85;
    let max_steps = ((max_half_w / step).floor() as isize).clamp_or_lo(1, 128);
    let mut state = BeeswarmState {
        lane_last_y: vec![f64::NEG_INFINITY; (max_steps * 2 + 1) as usize],
        fallback_last_y: [f64::NEG_INFINITY; 2],
        fallback_x: [max_half_w * 0.75, -max_half_w * 0.75],
        max_steps,
        neighbor_span: (min_dist / step).ceil() as isize + 1,
        step,
        min_dist,
    };

    let mut out = vec![0.0; ys.len()];
    let mut last_saturated_y: Option<f64> = None;

    for (placed_count, idx) in order.into_iter().enumerate() {
        let Some(&y) = ys.get(idx) else { continue };
        let mut chosen_lane: Option<(isize, f64)> = None;

        if last_saturated_y != Some(y) {
            'search: for k in 0..=state.max_steps {
                let candidates: &[isize] = if k == 0 { &[0] } else { &[-k, k] };
                for &lane in candidates {
                    let dx = (lane as f64) * state.step;
                    if dx.abs() <= max_half_w + 1e-6 && !state.hits(dx, y, lane) {
                        chosen_lane = Some((lane, dx));
                        break 'search;
                    }
                }
            }
        }

        let chosen_dx = if let Some((lane, dx)) = chosen_lane {
            if let Some(slot) = state.lane_last_y.get_mut((lane + state.max_steps) as usize) {
                *slot = y;
            }
            dx
        } else {
            last_saturated_y = Some(y);
            let [fb0, fb1] = &mut state.fallback_last_y;
            let [fx0, fx1] = state.fallback_x;
            if placed_count.is_multiple_of(2) {
                *fb0 = y;
                fx0
            } else {
                *fb1 = y;
                fx1
            }
        };
        if let Some(slot) = out.get_mut(idx) {
            *slot = chosen_dx;
        }
    }
    out
}

/// Frozen pre-`R24.5` estimation-plot beeswarm offset routine preserved solely for `LegacyV1`
/// scene equivalence (`F2.11`). New `UnifiedV1` estimation plots use
/// [`deterministic_beeswarm_offsets`].
#[doc(hidden)]
#[must_use]
pub fn legacy_estimation_beeswarm_offsets(ys: &[f64], min_sep_pt: f64, max_half_w: f64) -> Vec<f64> {
    let n = ys.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| match (ys.get(a), ys.get(b)) {
        (Some(ya), Some(yb)) => ya.total_cmp(yb).then_with(|| a.cmp(&b)),
        _ => a.cmp(&b),
    });
    let mut offsets = vec![0.0_f64; n];
    let mut placed: Vec<(f64, f64)> = Vec::with_capacity(n);
    let mut active_start = 0_usize;
    let step = (min_sep_pt * 0.65).max(1.5);
    let sep2 = min_sep_pt * min_sep_pt;

    for idx in order {
        let Some(&py) = ys.get(idx) else { continue };
        if min_sep_pt > 0.0 {
            while let Some(&(_, oy)) = placed.get(active_start) {
                if py - oy >= min_sep_pt {
                    active_start += 1;
                } else {
                    break;
                }
            }
        }
        let active_placed = placed.get(active_start..).unwrap_or(&[]);
        let mut chosen = 0.0_f64;
        let mut ring = 0_usize;
        loop {
            let candidates_arr: [f64; 2];
            let candidates: &[f64] = if ring == 0 {
                &[0.0]
            } else {
                let mag = (ring as f64) * step;
                if mag > max_half_w {
                    chosen = if idx % 2 == 0 { max_half_w } else { -max_half_w };
                    break;
                }
                candidates_arr = if idx % 2 == 0 { [mag, -mag] } else { [-mag, mag] };
                &candidates_arr
            };
            let mut found = false;
            for &cand in candidates {
                let collides = active_placed.iter().any(|&(ox, oy)| {
                    let dx = cand - ox;
                    let dy = py - oy;
                    dx * dx + dy * dy < sep2
                });
                if !collides {
                    chosen = cand;
                    found = true;
                    break;
                }
            }
            if found {
                break;
            }
            ring += 1;
            if ring > 32 {
                chosen = crate::clamp_f64_safe(if idx % 2 == 0 { max_half_w } else { -max_half_w }, -max_half_w, max_half_w);
                break;
            }
        }
        if let Some(slot) = offsets.get_mut(idx) {
            *slot = chosen;
        }
        placed.push((chosen, py));
    }
    offsets
}
