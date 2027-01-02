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

/// Inverse golden ratio `1 / phi` for low-discrepancy deterministic spread when a dense cluster
/// saturates all non-overlapping beeswarm lanes (`F4.2`).
const GOLDEN_RATIO_CONJUGATE: f64 = 0.618_033_988_749_894_9;
/// Minimum visual clearance gap (in points) between outer silhouettes of adjacent beeswarm markers.
const BEESWARM_CLEAR_GAP_PT: f64 = 0.6;

struct BeeswarmState {
    lane_last_y: Vec<f64>,
    max_steps: isize,
    neighbor_span: isize,
    step: f64,
    min_dist: f64,
}

impl BeeswarmState {
    fn hits(&self, dx: f64, y: f64, lane: isize) -> bool {
        // Subtract a tiny relative epsilon so exact `2 * step == min_dist` lane pairs never suffer
        // 1-ULP false collisions from floating-point rounding.
        let min_dist_sq = self.min_dist * self.min_dist * (1.0 - 1e-12);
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
        false
    }
}

/// Low-discrepancy Kronecker sequence offset in `[-max_half_w, +max_half_w]` (`F4.2`).
#[inline]
fn kronecker_spread_offset(index: usize, max_half_w: f64) -> f64 {
    let u = (((index as f64) + 0.5) * GOLDEN_RATIO_CONJUGATE).fract();
    ((2.0 * u - 1.0) * max_half_w).clamp_or_lo(-max_half_w, max_half_w)
}

/// Compute deterministic `O(n)` quasi-random transverse offsets (in points) within `[-max_half_w, +max_half_w]`
/// using a low-discrepancy golden-ratio sequence (`F4.2`). Non-finite `y` values or invalid `max_half_w`
/// receive `0.0`.
#[must_use]
pub fn deterministic_jitter_offsets(ys: &[f64], max_half_w: f64) -> Vec<f64> {
    if ys.is_empty() {
        return Vec::new();
    }
    if !max_half_w.is_finite() || max_half_w <= 0.0 {
        return vec![0.0; ys.len()];
    }
    let mut out = Vec::with_capacity(ys.len());
    let mut rank: usize = 0;
    for &y in ys {
        if y.is_finite() {
            out.push(kronecker_spread_offset(rank, max_half_w));
            rank = rank.saturating_add(1);
        } else {
            out.push(0.0);
        }
    }
    out
}

/// Map `rank` in `0..count` to a center-out symmetric slot index in `0..count`.
///
/// Produces a bijection so evenly spaced slots on `[-max_half_w, +max_half_w]` fill symmetrically
/// from the center outward rather than forming a diagonal slash across `y`.
#[inline]
const fn center_out_slot(rank: usize, count: usize) -> usize {
    let mid = count / 2;
    if count % 2 == 1 {
        if rank == 0 {
            mid
        } else if rank % 2 == 1 {
            mid.saturating_sub(rank.div_ceil(2))
        } else {
            mid.saturating_add(rank / 2)
        }
    } else if rank % 2 == 0 {
        mid.saturating_sub(1 + rank / 2)
    } else {
        mid.saturating_add(rank / 2)
    }
}

/// Spread a saturated vertical band evenly and symmetrically across `[-max_half_w, +max_half_w]`,
/// subdividing tall bands into sub-rows of height `< min_dist` so multi-row clusters keep clean
/// spacing (`F4.2`).
fn spread_saturated_band(band: &[usize], ys: &[f64], min_dist: f64, max_half_w: f64, out: &mut [f64]) {
    let mut sub_start = 0usize;
    while sub_start < band.len() {
        let Some(&first_idx) = band.get(sub_start) else { break };
        let Some(&row_y0) = ys.get(first_idx) else {
            sub_start += 1;
            continue;
        };
        let mut sub_end = sub_start + 1;
        while let Some(&next_idx) = band.get(sub_end) {
            if ys.get(next_idx).is_some_and(|&ny| ny - row_y0 < min_dist) {
                sub_end += 1;
            } else {
                break;
            }
        }
        let count = sub_end - sub_start;
        for (rank, &idx) in band.get(sub_start..sub_end).unwrap_or_default().iter().enumerate() {
            let dx = if count <= 1 {
                0.0
            } else {
                let slot = center_out_slot(rank, count);
                let frac = (slot as f64) / ((count - 1) as f64);
                ((2.0 * frac - 1.0) * max_half_w).clamp_or_lo(-max_half_w, max_half_w)
            };
            if let Some(target) = out.get_mut(idx) {
                *target = dx;
            }
        }
        sub_start = sub_end;
    }
}

/// Compute deterministic symmetric beeswarm transverse offsets (in points) for points at
/// projected axis coordinates `ys`, keeping every marker within `±max_half_w` (`F2.9`, `F4.2`),
/// and report whether any vertical band saturated `±max_half_w` at full `dot_r` spacing.
#[must_use]
pub(crate) fn deterministic_beeswarm_offsets_with_saturation(ys: &[f64], max_half_w: f64, dot_r: f64) -> (Vec<f64>, bool) {
    if ys.is_empty() {
        return (Vec::new(), false);
    }
    if !max_half_w.is_finite() || max_half_w <= 0.0 {
        return (vec![0.0; ys.len()], false);
    }

    let mut order: Vec<usize> = ys.iter().enumerate().filter_map(|(i, y)| y.is_finite().then_some(i)).collect();
    order.sort_by(|&a, &b| match (ys.get(a), ys.get(b)) {
        (Some(ya), Some(yb)) => ya.total_cmp(yb).then_with(|| a.cmp(&b)),
        _ => a.cmp(&b),
    });

    let safe_r = if dot_r.is_finite() && dot_r > 0.0 { dot_r } else { 1.0 };
    let min_dist = (2.0 * safe_r + BEESWARM_CLEAR_GAP_PT).max(2.15 * safe_r).max(2.0);
    // Half-diameter lane step gives exact `1.0 * min_dist` spacing on the same row (lanes ±2)
    // and hexagonal close-packing on staggered rows (lanes ±1 at dy = sqrt(3)/2 * min_dist).
    let step = min_dist * 0.5;
    let max_steps = (max_half_w / step).floor().clamp_or_lo(0.0, 128.0) as isize;
    let mut state = BeeswarmState {
        lane_last_y: vec![f64::NEG_INFINITY; (max_steps * 2 + 1) as usize],
        max_steps,
        neighbor_span: (min_dist / step).ceil() as isize + 1,
        step,
        min_dist,
    };

    let mut out = vec![0.0; ys.len()];
    let mut any_saturated = false;
    let mut band_start = 0usize;

    while band_start < order.len() {
        let mut band_end = band_start + 1;
        while let (Some(&prev_idx), Some(&next_idx)) = (order.get(band_end - 1), order.get(band_end)) {
            if let (Some(&py), Some(&ny)) = (ys.get(prev_idx), ys.get(next_idx))
                && ny - py < min_dist
            {
                band_end += 1;
            } else {
                break;
            }
        }

        let band = order.get(band_start..band_end).unwrap_or_default();
        let mut band_saturated = false;
        for &idx in band {
            let Some(&y) = ys.get(idx) else { continue };
            let mut chosen_lane: Option<(isize, f64)> = None;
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
            if let Some((lane, dx)) = chosen_lane {
                if let Some(slot) = state.lane_last_y.get_mut((lane + state.max_steps) as usize) {
                    *slot = y;
                }
                if let Some(slot) = out.get_mut(idx) {
                    *slot = dx;
                }
            } else {
                band_saturated = true;
                break;
            }
        }

        if band_saturated {
            any_saturated = true;
            spread_saturated_band(band, ys, min_dist, max_half_w, &mut out);
        }
        band_start = band_end;
    }

    (out, any_saturated)
}

/// Compute deterministic symmetric beeswarm transverse offsets (in points) for points at
/// projected axis coordinates `ys`, keeping every marker within `±max_half_w` (`F2.9`, `F4.2`).
#[must_use]
pub fn deterministic_beeswarm_offsets(ys: &[f64], max_half_w: f64, dot_r: f64) -> Vec<f64> {
    deterministic_beeswarm_offsets_with_saturation(ys, max_half_w, dot_r).0
}

#[cfg(test)]
mod tests {
    use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};

    use super::{deterministic_beeswarm_offsets, deterministic_jitter_offsets};
    use crate::markers::marker_outer_radius_pt;

    #[test]
    fn beeswarm_separates_shapes_at_n5_and_n8_without_overlap() {
        let shapes = [MarkerShape::Circle, MarkerShape::Square, MarkerShape::Diamond, MarkerShape::TriangleUp];
        // Tight ANOVA/Efficacy-style vertical clusters (n = 5 and n = 8) where slot width permits
        // non-overlapping packing for every shape including triangles (outer_r ~ 4.65 pt).
        let clusters: [&[f64]; 2] = [&[100.0, 100.5, 101.2, 102.0, 102.8], &[100.0, 101.5, 103.0, 104.5, 106.0, 108.0, 110.5, 113.0]];
        let max_half_w = 32.0;
        for shape in shapes {
            let style = MarkerStyle {
                shape,
                fill_mode: MarkerFillMode::Filled,
                size_pt: 5.5,
                fill_color: Rgba8::rgb(0, 114, 178),
                stroke_color: Rgba8::WHITE,
                stroke_width_pt: 0.75,
            };
            let outer_r = marker_outer_radius_pt(&style);
            for ys in clusters {
                let offsets = deterministic_beeswarm_offsets(ys, max_half_w, outer_r);
                assert_eq!(offsets.len(), ys.len());
                for (i, &dx_i) in offsets.iter().enumerate() {
                    assert!(dx_i.abs() <= max_half_w + 1e-6, "{shape:?} n={}: offset {dx_i} exceeded max_half_w", ys.len());
                    for (j, &dx_j) in offsets.iter().enumerate().skip(i + 1) {
                        let dist = (dx_i - dx_j).hypot(ys[i] - ys[j]);
                        assert!(
                            dist >= 2.0 * outer_r,
                            "{shape:?} n={}: pair ({i}, {j}) overlapped (dist={dist:.3} < 2*outer_r={:.3})",
                            ys.len(),
                            2.0 * outer_r
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn saturated_beeswarm_spreads_evenly_across_span_deterministically() {
        let ys = vec![50.0; 24];
        let max_half_w = 10.0;
        let a = deterministic_beeswarm_offsets(&ys, max_half_w, 3.0);
        let b = deterministic_beeswarm_offsets(&ys, max_half_w, 3.0);
        assert_eq!(a, b, "saturated beeswarm must be deterministic");
        assert!(a.iter().all(|&dx| dx.is_finite() && dx.abs() <= max_half_w + 1e-6));

        // Count distinct quantized x positions — must spread across many positions, not 2 rails.
        let mut distinct: Vec<i64> = a.iter().map(|&dx| (dx * 100.0).round() as i64).collect();
        distinct.sort_unstable();
        distinct.dedup();
        assert!(distinct.len() >= 12, "expected even spread across span, got only {} distinct x positions", distinct.len());
        // Verify coverage on both sides of 0.
        assert!(a.iter().any(|&dx| dx < -max_half_w * 0.5));
        assert!(a.iter().any(|&dx| dx > max_half_w * 0.5));

        // Saturated tight n=5 cluster compresses evenly and symmetrically across [-max_half_w, +max_half_w].
        let mut tight = deterministic_beeswarm_offsets(&[50.0; 5], 10.0, 4.0);
        tight.sort_by(f64::total_cmp);
        for (got, expected) in tight.iter().zip([-10.0, -5.0, 0.0, 5.0, 10.0]) {
            assert!((got - expected).abs() < 1e-9, "expected even symmetric slot {expected}, got {got}");
        }
    }

    #[test]
    fn deterministic_jitter_is_bounded_even_and_handles_invalid_inputs() {
        assert!(deterministic_jitter_offsets(&[], 10.0).is_empty());
        assert_eq!(deterministic_jitter_offsets(&[1.0, 2.0], 0.0), vec![0.0, 0.0]);
        assert_eq!(deterministic_jitter_offsets(&[1.0, 2.0], f64::NAN), vec![0.0, 0.0]);

        let ys = [10.0, f64::NAN, 10.0, f64::INFINITY, 10.0, 10.0, 10.0, 10.0];
        let j1 = deterministic_jitter_offsets(&ys, 8.0);
        let j2 = deterministic_jitter_offsets(&ys, 8.0);
        assert_eq!(j1, j2, "deterministic_jitter_offsets must be F4.2 deterministic");
        assert_eq!(j1[1], 0.0, "NaN y must map to 0.0");
        assert_eq!(j1[3], 0.0, "Inf y must map to 0.0");
        assert!(j1.iter().all(|&dx| dx.is_finite() && dx.abs() <= 8.0));

        let finite_offsets: Vec<f64> = j1.iter().enumerate().filter(|(i, _)| ys[*i].is_finite()).map(|(_, &v)| v).collect();
        let mut distinct: Vec<i64> = finite_offsets.iter().map(|&dx| (dx * 1000.0).round() as i64).collect();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(distinct.len(), finite_offsets.len(), "each finite point should get a distinct jitter position");
    }
}
