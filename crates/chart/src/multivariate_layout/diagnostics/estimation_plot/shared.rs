use std::cell::RefCell;
use std::collections::VecDeque;

use curvebook_doc::{AnalysisKind, BootstrapCiSpec, EstimationEffectSize, GraphSheet, ResultSheet, TwoGroupMethod};
use curvebook_math::dist::student_t_two_sided_isf;
use curvebook_math::sum::SummaryMoments;
use curvebook_math::{ConfidenceLevel, SafeClamp, quantile_type6_sorted, sorted_finite};
use curvebook_stats::bootstrap::{BootstrapDensityCurve, BootstrapDistributionResult, bootstrap_two_group_effect_distribution};
use curvebook_stats::column::exact_binomial_median_ci;
use curvebook_stats::common::quartiles_hinge;

use crate::scene::SourceCellId;

const BOOTSTRAP_CACHE_CAPACITY: usize = 64;

type BootstrapCacheEntry = (u64, Result<BootstrapDistributionResult, String>);

thread_local! {
    static BOOTSTRAP_DIST_CACHE: RefCell<VecDeque<BootstrapCacheEntry>> =
        RefCell::new(VecDeque::with_capacity(BOOTSTRAP_CACHE_CAPACITY));
}

fn fnv1a_step(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn bootstrap_cache_key(
    paired: bool,
    effect: EstimationEffectSize,
    is_lognormal: bool,
    confidence: ConfidenceLevel,
    spec: BootstrapCiSpec,
    a: &[f64],
    b: &[f64],
) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    h = fnv1a_step(h, &[u8::from(paired), effect as u8, u8::from(is_lognormal), spec.method as u8]);
    h = fnv1a_step(h, &confidence.percent().to_bits().to_le_bytes());
    h = fnv1a_step(h, &spec.resamples.to_le_bytes());
    h = fnv1a_step(h, &spec.seed.to_le_bytes());
    h = fnv1a_step(h, &(a.len() as u64).to_le_bytes());
    for &v in a {
        h = fnv1a_step(h, &v.to_bits().to_le_bytes());
    }
    h = fnv1a_step(h, &(b.len() as u64).to_le_bytes());
    for &v in b {
        h = fnv1a_step(h, &v.to_bits().to_le_bytes());
    }
    h
}

fn lookup_cached_bootstrap(key: u64) -> Option<Result<BootstrapDistributionResult, String>> {
    BOOTSTRAP_DIST_CACHE.with(|cell| {
        let Ok(mut cache) = cell.try_borrow_mut() else {
            return None;
        };
        if let Some(pos) = cache.iter().position(|(k, _)| *k == key)
            && let Some(entry) = cache.remove(pos)
        {
            let cloned = entry.1.clone();
            cache.push_front(entry);
            return Some(cloned);
        }
        None
    })
}

fn store_cached_bootstrap(key: u64, val: Result<BootstrapDistributionResult, String>) {
    BOOTSTRAP_DIST_CACHE.with(|cell| {
        let Ok(mut cache) = cell.try_borrow_mut() else {
            return;
        };
        if cache.iter().any(|(k, _)| *k == key) {
            return;
        }
        if cache.len() >= BOOTSTRAP_CACHE_CAPACITY {
            let _ = cache.pop_back();
        }
        cache.push_front((key, val));
    });
}

fn metric_key_for_effect(effect: EstimationEffectSize, is_lognormal: bool) -> &'static str {
    match (effect, is_lognormal) {
        (EstimationEffectSize::MeanDifference, true) => "geom_ratio",
        (EstimationEffectSize::MeanDifference, false) => "mean_diff",
        (EstimationEffectSize::MedianDifference, _) => "median_diff",
        (EstimationEffectSize::HedgesG, _) => "hedges_g",
        (EstimationEffectSize::CliffsDelta, _) => "cliffs_delta",
    }
}

fn lookup_result_sheet_bootstrap(q: &BootstrapQuery<'_>) -> Option<BootstrapDistributionResult> {
    let rs = q.linked_res?;
    if !rs.is_computed_up_to_date() {
        return None;
    }
    let AnalysisKind::TwoGroupComparison(tg) = &rs.analysis.kind else {
        return None;
    };
    let res_paired = matches!(
        tg.method,
        TwoGroupMethod::PairedT
            | TwoGroupMethod::RatioPairedT
            | TwoGroupMethod::WilcoxonSignedRank
            | TwoGroupMethod::PairedSignTest
            | TwoGroupMethod::PairedYuenT
    );
    let res_is_lognormal = matches!(tg.method, TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT | TwoGroupMethod::RatioPairedT);
    if res_paired != q.paired || res_is_lognormal != q.is_lognormal {
        return None;
    }

    let (res_a, res_b) = match rs.analysis.selected_data_sets.as_slice() {
        [a, b, ..] => (*a, *b),
        _ => (0, 1),
    };
    let negate = match (q.ctrl_col, q.test_col) {
        (Some(c), Some(t)) if (t, c) == (res_a, res_b) => false,
        (Some(c), Some(t)) if (c, t) == (res_a, res_b) => true,
        _ => return None,
    };

    let exponentiate_negated_log = negate && q.is_lognormal && q.effect == EstimationEffectSize::MeanDifference;
    let key = if exponentiate_negated_log { "mean_diff" } else { metric_key_for_effect(q.effect, q.is_lognormal) };
    let rec = rs.bootstrap_distributions.iter().find(|d| {
        d.metric == key
            && d.method == q.spec.method
            && d.resamples == q.spec.resamples
            && d.seed == q.spec.seed
            && (d.confidence_percent - q.confidence.percent()).abs() <= 1e-9
    })?;

    let (estimate, lower, upper, density_points, support_min, support_max) = if negate {
        let mut pts: Vec<(f64, f64)> = rec.density_points.iter().rev().map(|&(x, d)| (-x, d)).collect();
        let (mut est, mut lo, mut hi, mut smin, mut smax) = (-rec.estimate, -rec.upper, -rec.lower, -rec.support_max, -rec.support_min);
        if exponentiate_negated_log {
            est = est.exp();
            lo = lo.exp();
            hi = hi.exp();
            smin = smin.exp();
            smax = smax.exp();
            for pt in &mut pts {
                pt.0 = pt.0.exp();
            }
        }
        (est, lo, hi, pts, smin, smax)
    } else {
        (rec.estimate, rec.lower, rec.upper, rec.density_points.clone(), rec.support_min, rec.support_max)
    };

    let ci = curvebook_stats::bootstrap::BootstrapCiResult {
        estimate,
        lower,
        upper,
        bootstrap_se: rec.bootstrap_se,
        method: rec.method,
        resamples: rec.resamples,
        dropped_resamples: 0,
        seed: rec.seed,
        confidence_percent: rec.confidence_percent,
        bias_correction_z0: None,
        acceleration_a: None,
    };
    let density = (density_points.len() >= 2).then_some(BootstrapDensityCurve { points: density_points, bandwidth: 0.0, support_min, support_max });
    Some(BootstrapDistributionResult { ci, density })
}

pub(super) struct BootstrapQuery<'a> {
    pub(super) linked_res: Option<&'a ResultSheet>,
    pub(super) ctrl_col: Option<usize>,
    pub(super) test_col: Option<usize>,
    pub(super) a: &'a [f64],
    pub(super) b: &'a [f64],
    pub(super) paired: bool,
    pub(super) effect: EstimationEffectSize,
    pub(super) is_lognormal: bool,
    pub(super) confidence: ConfidenceLevel,
    pub(super) spec: BootstrapCiSpec,
}

pub(super) fn resolve_bootstrap_distribution(q: &BootstrapQuery<'_>) -> Result<BootstrapDistributionResult, String> {
    if let Some(found) = lookup_result_sheet_bootstrap(q) {
        return Ok(found);
    }
    let key = bootstrap_cache_key(q.paired, q.effect, q.is_lognormal, q.confidence, q.spec, q.a, q.b);
    if let Some(hit) = lookup_cached_bootstrap(key) {
        return hit;
    }

    let computed = if q.is_lognormal && matches!(q.effect, EstimationEffectSize::MeanDifference | EstimationEffectSize::MedianDifference) {
        if q.a.iter().any(|&v| v <= 0.0) || q.b.iter().any(|&v| v <= 0.0) {
            Err(String::from("lognormal bootstrap requires strictly positive values"))
        } else {
            let la: Vec<f64> = q.a.iter().map(|v| v.ln()).collect();
            let lb: Vec<f64> = q.b.iter().map(|v| v.ln()).collect();
            bootstrap_two_group_effect_distribution(&la, &lb, q.paired, q.effect, q.confidence, q.spec)
                .map(|mut dist| {
                    dist.ci.estimate = dist.ci.estimate.exp();
                    dist.ci.lower = dist.ci.lower.exp();
                    dist.ci.upper = dist.ci.upper.exp();
                    if let Some(ref mut d) = dist.density {
                        d.support_min = d.support_min.exp();
                        d.support_max = d.support_max.exp();
                        for pt in &mut d.points {
                            pt.0 = pt.0.exp();
                        }
                    }
                    dist
                })
                .map_err(|e| e.to_string())
        }
    } else {
        bootstrap_two_group_effect_distribution(q.a, q.b, q.paired, q.effect, q.confidence, q.spec).map_err(|e| e.to_string())
    };
    store_cached_bootstrap(key, computed.clone());
    computed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EffectMode {
    ArithmeticMeanDiff,
    GeometricMeanRatio,
    SampleMedianDiff,
    HodgesLehmannMedianDiff,
    TrimmedMeanDiff,
}

#[derive(Clone)]
pub(super) struct ObsPoint {
    pub(super) value: f64,
    pub(super) source: SourceCellId,
}

pub(super) fn effective_paired_lines(graph: &GraphSheet) -> bool {
    graph.spec.estimation.paired_lines || graph.spec.estimation_paired_lines
}

struct EstBeeswarmState {
    lane_last_y: Vec<f64>,
    fallback_last_y: [f64; 2],
    fallback_x: [f64; 2],
    max_steps: isize,
    neighbor_span: isize,
    step: f64,
    min_dist: f64,
}

impl EstBeeswarmState {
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

pub(super) fn compute_beeswarm_x_offsets(mapped: &[(usize, f64, &ObsPoint)], min_sep_pt: f64, max_half_w: f64) -> Vec<f64> {
    let n = mapped.len();
    if n == 0 {
        return Vec::new();
    }
    if !max_half_w.is_finite() || max_half_w <= 0.0 {
        return vec![0.0_f64; n];
    }

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| match (mapped.get(a), mapped.get(b)) {
        (Some(ma), Some(mb)) => ma.1.total_cmp(&mb.1).then_with(|| a.cmp(&b)),
        _ => a.cmp(&b),
    });

    let min_dist = if min_sep_pt.is_finite() && min_sep_pt > 0.0 { min_sep_pt } else { 2.0 };
    let step = (min_dist * 0.65).max(1.5);
    #[allow(clippy::cast_possible_truncation)]
    let max_steps = ((max_half_w / step).floor() as isize).clamp_or_lo(1, 32);
    #[allow(clippy::cast_possible_truncation)]
    let neighbor_span = (min_dist / step).ceil() as isize + 1;

    let mut state = EstBeeswarmState {
        lane_last_y: vec![f64::NEG_INFINITY; (max_steps * 2 + 1) as usize],
        fallback_last_y: [f64::NEG_INFINITY; 2],
        fallback_x: [max_half_w, -max_half_w],
        max_steps,
        neighbor_span,
        step,
        min_dist,
    };

    let mut offsets = vec![0.0_f64; n];
    let mut last_saturated_y: Option<f64> = None;

    for idx in order {
        let Some(&(_, py, _)) = mapped.get(idx) else { continue };
        let mut chosen_lane: Option<(isize, f64)> = None;

        if last_saturated_y != Some(py) {
            'search: for ring in 0..=state.max_steps {
                let candidates_arr: [isize; 2];
                let candidates: &[isize] = if ring == 0 {
                    &[0]
                } else {
                    candidates_arr = if idx.is_multiple_of(2) { [ring, -ring] } else { [-ring, ring] };
                    &candidates_arr
                };
                for &lane in candidates {
                    let dx = (lane as f64) * state.step;
                    if dx.abs() <= max_half_w + 1e-6 && !state.hits(dx, py, lane) {
                        chosen_lane = Some((lane, dx));
                        break 'search;
                    }
                }
            }
        }

        let chosen = if let Some((lane, dx)) = chosen_lane {
            if let Some(slot) = state.lane_last_y.get_mut((lane + state.max_steps) as usize) {
                *slot = py;
            }
            dx
        } else {
            last_saturated_y = Some(py);
            let [fb0, fb1] = &mut state.fallback_last_y;
            let [fx0, fx1] = state.fallback_x;
            if idx.is_multiple_of(2) {
                *fb0 = py;
                fx0
            } else {
                *fb1 = py;
                fx1
            }
        };
        if let Some(slot) = offsets.get_mut(idx) {
            *slot = chosen;
        }
    }
    offsets
}

pub(super) fn group_geom_mean_ci(vals: &[f64], confidence: ConfidenceLevel) -> Option<(f64, f64, f64)> {
    if vals.len() < 2 || vals.iter().any(|&v| !v.is_finite() || v <= 0.0) {
        return None;
    }
    let ln_vals: Vec<f64> = vals.iter().map(|v| v.ln()).collect();
    let (m_ln, lo_ln, hi_ln) = group_mean_ci(&ln_vals, confidence)?;
    Some((m_ln.exp(), lo_ln.exp(), hi_ln.exp()))
}

pub(super) fn group_median_ci(vals: &[f64], confidence: ConfidenceLevel) -> Option<(f64, f64, f64)> {
    let sorted = sorted_finite(vals);
    if sorted.len() < 2 {
        return None;
    }
    let med = quantile_type6_sorted(&sorted, 0.5)?;
    let (lo, hi) = match exact_binomial_median_ci(vals, confidence) {
        Ok(mci) => (mci.lower, mci.upper),
        Err(_) => quartiles_hinge(&sorted).map_or((med, med), |(q1, _, q3)| (q1, q3)),
    };
    Some((med, lo, hi))
}

pub(super) fn group_mean_ci(vals: &[f64], confidence: ConfidenceLevel) -> Option<(f64, f64, f64)> {
    if vals.len() < 2 {
        return None;
    }
    let mom = SummaryMoments::from_slice(vals).ok()?;
    let sd = mom.sample_sd().unwrap_or(0.0);
    let n = vals.len() as f64;
    let se = sd / n.sqrt();
    let half = if se > 0.0 {
        let t_crit = student_t_two_sided_isf(confidence.alpha(), n - 1.0).ok()?;
        t_crit * se
    } else {
        0.0
    };
    Some((mom.mean, mom.mean - half, mom.mean + half))
}

pub(super) fn unpaired_diff_ci(a: &[f64], b: &[f64], confidence: ConfidenceLevel, welch: bool) -> Option<(f64, Option<(f64, f64)>)> {
    if a.len() < 2 || b.len() < 2 {
        return None;
    }
    let ma = SummaryMoments::from_slice(a).ok()?;
    let mb = SummaryMoments::from_slice(b).ok()?;
    let na = a.len() as f64;
    let nb = b.len() as f64;
    let va = ma.sample_variance().unwrap_or(0.0);
    let vb = mb.sample_variance().unwrap_or(0.0);
    let diff = ma.mean - mb.mean;
    let (se, df) = if welch {
        let se2 = va / na + vb / nb;
        if se2 <= 0.0 {
            return Some((diff, None));
        }
        let qa = va / na;
        let qb = vb / nb;
        let denom = (qa * qa) / (na - 1.0) + (qb * qb) / (nb - 1.0);
        let df_w = if denom > 0.0 { (se2 * se2) / denom } else { na + nb - 2.0 };
        (se2.sqrt(), df_w.max(1.0))
    } else {
        let df_p = na + nb - 2.0;
        let sp2 = ((na - 1.0) * va + (nb - 1.0) * vb) / df_p;
        let se2 = sp2 * (1.0 / na + 1.0 / nb);
        if se2 <= 0.0 {
            return Some((diff, None));
        }
        (se2.sqrt(), df_p)
    };
    let t_crit = student_t_two_sided_isf(confidence.alpha(), df).ok()?;
    let half = t_crit * se;
    Some((diff, Some((diff - half, diff + half))))
}
