use std::cell::RefCell;
use std::collections::VecDeque;

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{AnalysisKind, BootstrapCiSpec, EstimationEffectSize, GraphSheet, PairedTrimmedEstimand, ResultSheet, TwoGroupMethod};
use curvebook_math::dist::student_t_two_sided_isf;
use curvebook_math::sum::SummaryMoments;
use curvebook_math::{ConfidenceLevel, quantile_type6_sorted, scaled_pooled_sd, sorted_finite, varies_only_by_rounding};
use curvebook_palette::Rgba8;
use curvebook_stats::bootstrap::{BootstrapDensityCurve, BootstrapDistributionResult, bootstrap_two_group_effect_distribution};
use curvebook_stats::column::{exact_binomial_median_ci, summarize_trimmed_mean};
use curvebook_stats::common::{quartiles_hinge, welch_se_and_df_from_sds};
use curvebook_stats::two_group::{yuen_paired_test, yuen_unpaired_test};

use super::super::scatter_common::{diag_circle_marker, warn_hidden_marks_of};
use crate::PointOverrideIndex;
use crate::markers::emit_marker;
use crate::scene::{ChartScene, PlottedPointMeta, PointPt, RectPt, SourceCellId};
use crate::xy::{SegmentedAxis, format_point_value};

const BOOTSTRAP_CACHE_CAPACITY: usize = 64;

type BootstrapCacheEntry = (u64, Result<BootstrapDistributionResult, String>);

thread_local! {
    static BOOTSTRAP_DIST_CACHE: RefCell<VecDeque<BootstrapCacheEntry>> =
        RefCell::new(VecDeque::with_capacity(BOOTSTRAP_CACHE_CAPACITY));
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
    use crate::scene::{FNV1A_64_OFFSET_BASIS, fnv1a_64_step};
    let mut h: u64 = FNV1A_64_OFFSET_BASIS;
    h = fnv1a_64_step(h, &[u8::from(paired), effect as u8, u8::from(is_lognormal), spec.method as u8]);
    h = fnv1a_64_step(h, &confidence.percent().to_bits().to_le_bytes());
    h = fnv1a_64_step(h, &spec.resamples.to_le_bytes());
    h = fnv1a_64_step(h, &spec.seed.to_le_bytes());
    h = fnv1a_64_step(h, &(a.len() as u64).to_le_bytes());
    for &v in a {
        h = fnv1a_64_step(h, &v.to_bits().to_le_bytes());
    }
    h = fnv1a_64_step(h, &(b.len() as u64).to_le_bytes());
    for &v in b {
        h = fnv1a_64_step(h, &v.to_bits().to_le_bytes());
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
    if !rs.is_computed_readable() {
        return None;
    }
    let AnalysisKind::TwoGroupComparison(tg) = &rs.analysis.kind else {
        return None;
    };
    let res_paired = tg.method.is_paired();
    let res_is_lognormal = matches!(tg.method, TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT | TwoGroupMethod::RatioPairedT);
    if res_paired != q.paired || res_is_lognormal != q.is_lognormal {
        return None;
    }

    let (raw_a, raw_b) = match rs.analysis.selected_data_sets.as_slice() {
        [a, b, ..] => (*a, *b),
        _ => (0, 1),
    };
    let (res_a, res_b) = if tg.effective_difference_direction().is_reversed() { (raw_b, raw_a) } else { (raw_a, raw_b) };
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

pub(super) fn linked_trimmed_bootstrap(result: &ResultSheet, label_a: &str, label_b: &str, col_a: usize, col_b: usize) -> Option<(f64, (f64, f64))> {
    let [pair] = result.pairwise_comparisons.as_slice() else { return None };
    let same_groups = |first: &str, second: &str, first_col: usize, second_col: usize| {
        pair.label_a == first && pair.label_b == second && (col_a == col_b || (pair.group_a == first_col && pair.group_b == second_col))
    };
    let scalar = |key| result.lookup_scalar(key, None);
    let est = scalar("BootstrapTrimmedDiffEstimate")?;
    let lo = scalar("BootstrapTrimmedDiffLower")?;
    let hi = scalar("BootstrapTrimmedDiffUpper")?;
    // The analysis stores A − B, while the plot displays its second group minus its first.
    if same_groups(label_a, label_b, col_a, col_b) {
        Some((-est, (-hi, -lo)))
    } else if same_groups(label_b, label_a, col_b, col_a) {
        Some((est, (lo, hi)))
    } else {
        None
    }
}

pub(super) struct TrimmedContrastQuery<'a> {
    pub(super) ctrl_label: &'a str,
    pub(super) test_label: &'a str,
    pub(super) ctrl_col: usize,
    pub(super) test_col: usize,
    pub(super) ctrl_center: f64,
    pub(super) test_center: f64,
    pub(super) vals_test: &'a [f64],
    pub(super) vals_ctrl: &'a [f64],
    pub(super) is_paired: bool,
    pub(super) trim_proportion: f64,
    pub(super) paired_estimand: PairedTrimmedEstimand,
    pub(super) confidence: ConfidenceLevel,
    pub(super) use_bootstrap: bool,
    pub(super) linked_res: Option<&'a ResultSheet>,
}

pub(super) fn resolve_trimmed_contrast(q: &TrimmedContrastQuery<'_>, warnings: &mut Vec<crate::scene::ChartWarning>) -> (f64, Option<(f64, f64)>) {
    let (mut est, mut ci) = if q.is_paired {
        match yuen_paired_test(q.vals_test, q.vals_ctrl, q.trim_proportion, q.paired_estimand, AlternativeHypothesis::TwoSided, q.confidence) {
            Ok(res) => (res.estimate, Some(res.ci)),
            Err(_) => {
                let fallback = match q.paired_estimand {
                    PairedTrimmedEstimand::WithinPairDifferences => {
                        let diffs: Vec<f64> = q.vals_test.iter().zip(q.vals_ctrl).map(|(&t, &c)| t - c).collect();
                        summarize_trimmed_mean(&diffs, q.trim_proportion, q.confidence).map_or(q.test_center - q.ctrl_center, |t| t.trimmed_mean)
                    }
                    PairedTrimmedEstimand::MarginalTrimmedMeans => q.test_center - q.ctrl_center,
                };
                (fallback, None)
            }
        }
    } else {
        match yuen_unpaired_test(q.vals_test, q.vals_ctrl, q.trim_proportion, AlternativeHypothesis::TwoSided, q.confidence) {
            Ok(res) => (res.difference, Some(res.ci)),
            Err(_) => (q.test_center - q.ctrl_center, None),
        }
    };
    if q.use_bootstrap {
        if let Some((b_est, b_ci)) = q.linked_res.and_then(|res| linked_trimmed_bootstrap(res, q.ctrl_label, q.test_label, q.ctrl_col, q.test_col)) {
            est = b_est;
            ci = Some(b_ci);
        } else {
            warnings.push(crate::scene::ChartWarning::new(
                "estimation_bootstrap_degenerate",
                "Linked studentized bootstrap-t interval unavailable for the plotted groups. Showing the analytic interval when available.",
            ));
        }
    }
    (est, ci)
}

pub(super) fn effective_paired_lines(graph: &GraphSheet) -> bool {
    graph.spec.estimation.paired_lines
}

pub(super) fn sanitize_ci_bounds(ci: Option<(f64, f64)>, require_positive: bool) -> Option<(f64, f64)> {
    ci.filter(|&(lo, hi)| lo.is_finite() && hi.is_finite() && lo < hi && (!require_positive || lo > 0.0))
}

pub(super) fn group_geom_mean_ci(vals: &[f64], confidence: ConfidenceLevel) -> Option<(f64, f64, f64)> {
    if vals.len() < 2 || vals.iter().any(|&v| !v.is_finite() || v <= 0.0) {
        return None;
    }
    let ln_vals: Vec<f64> = vals.iter().map(|v| v.ln()).collect();
    if varies_only_by_rounding(vals) {
        let gm = SummaryMoments::from_slice(&ln_vals).ok()?.mean.exp();
        return gm.is_finite().then_some((gm, gm, gm));
    }
    let (m_ln, lo_ln, hi_ln) = group_mean_ci(&ln_vals, confidence)?;
    let gm = m_ln.exp();
    if !gm.is_finite() {
        return None;
    }
    let lo = lo_ln.exp();
    let hi = hi_ln.exp();
    if lo.is_finite() && hi.is_finite() && lo < hi { Some((gm, lo, hi)) } else { Some((gm, gm, gm)) }
}

pub(super) fn group_median_ci(vals: &[f64], confidence: ConfidenceLevel) -> Option<(f64, f64, f64)> {
    let sorted = sorted_finite(vals);
    if sorted.len() < 2 {
        return None;
    }
    let med = quantile_type6_sorted(&sorted, 0.5)?;
    if varies_only_by_rounding(&sorted) {
        return Some((med, med, med));
    }
    let (lo, hi) = match exact_binomial_median_ci(vals, confidence) {
        Ok(mci) => (mci.lower, mci.upper),
        Err(_) => quartiles_hinge(&sorted).map_or((med, med), |(q1, _, q3)| (q1, q3)),
    };
    if lo.is_finite() && hi.is_finite() && lo < hi { Some((med, lo, hi)) } else { Some((med, med, med)) }
}

pub(super) fn group_mean_ci(vals: &[f64], confidence: ConfidenceLevel) -> Option<(f64, f64, f64)> {
    if vals.len() < 2 {
        return None;
    }
    let mom = SummaryMoments::from_slice(vals).ok()?;
    if varies_only_by_rounding(vals) {
        return Some((mom.mean, mom.mean, mom.mean));
    }
    let se = mom.sem().ok()?;
    let half = if se.is_finite() && se > 0.0 {
        let t_crit = student_t_two_sided_isf(confidence.alpha(), (vals.len() - 1) as f64).ok()?;
        t_crit * se
    } else {
        0.0
    };
    let lo = mom.mean - half;
    let hi = mom.mean + half;
    if half.is_finite() && half > 0.0 && lo.is_finite() && hi.is_finite() && lo < hi {
        Some((mom.mean, lo, hi))
    } else {
        Some((mom.mean, mom.mean, mom.mean))
    }
}

pub(super) fn unpaired_diff_ci(a: &[f64], b: &[f64], confidence: ConfidenceLevel, welch: bool) -> Option<(f64, Option<(f64, f64)>)> {
    if a.len() < 2 || b.len() < 2 {
        return None;
    }
    let ma = SummaryMoments::from_slice(a).ok()?;
    let mb = SummaryMoments::from_slice(b).ok()?;
    let diff = ma.mean - mb.mean;
    if !diff.is_finite() {
        return None;
    }
    let na = a.len() as f64;
    let nb = b.len() as f64;
    let df_a = na - 1.0;
    let df_b = nb - 1.0;
    let (sa, css_a) = if varies_only_by_rounding(a) { (1.0, 0.0) } else { ma.scaled_m2() };
    let (sb, css_b) = if varies_only_by_rounding(b) { (1.0, 0.0) } else { mb.scaled_m2() };
    if css_a <= 0.0 && css_b <= 0.0 {
        return Some((diff, None));
    }
    // Use exact power-of-two scaled moments so `1e-165` variances never underflow to 0 and
    // `1e160` / `1e308` variances never overflow intermediate squares.
    let ra = (css_a / df_a).sqrt();
    let rb = (css_b / df_b).sqrt();
    let raw_sd_a = sa * ra;
    let raw_sd_b = sb * rb;
    let (pre_scale, sd_a, sd_b) =
        if raw_sd_a.is_finite() && raw_sd_b.is_finite() { (1.0, raw_sd_a, raw_sd_b) } else { (4.0, (0.25 * sa) * ra, (0.25 * sb) * rb) };
    let (se_scaled, df) = if welch {
        let Some((se_w, df_w)) = welch_se_and_df_from_sds(sd_a, na, sd_b, nb) else {
            return Some((diff, None));
        };
        (se_w, df_w.max(1.0))
    } else {
        let sp = scaled_pooled_sd(&[(df_a, sd_a), (df_b, sd_b)]).ok()?;
        if sp <= 0.0 {
            return Some((diff, None));
        }
        (sp * (1.0 / na + 1.0 / nb).sqrt(), df_a + df_b)
    };
    let se = pre_scale * se_scaled;
    if !se.is_finite() || se <= 0.0 || !df.is_finite() {
        return Some((diff, None));
    }
    let t_crit = student_t_two_sided_isf(confidence.alpha(), df).ok()?;
    let half = t_crit * se;
    let ci = half.is_finite().then_some((diff - half, diff + half));
    Some((diff, sanitize_ci_bounds(ci, false)))
}

pub(super) struct EstimationObsStrip<'a> {
    pub graph: &'a GraphSheet,
    pub override_idx: &'a PointOverrideIndex<'a>,
    pub obs: &'a [ObsPoint],
    pub group_label: &'a str,
    pub val_axis: &'a SegmentedAxis,
    pub center_coord: f64,
    pub max_half_span: f64,
    pub clip: RectPt,
    pub color: Rgba8,
    pub dot_r: f64,
    pub stroke_width_pt: f64,
    pub legacy_spacing_mult: f64,
    pub paired: bool,
    pub is_horizontal: bool,
}

pub(super) fn emit_estimation_obs_strip(scene: &mut ChartScene, strip: &EstimationObsStrip<'_>) {
    let mut mapped: Vec<(usize, f64, &ObsPoint)> = Vec::with_capacity(strip.obs.len());
    for (idx, obs) in strip.obs.iter().enumerate() {
        if let Some((_, pv)) = strip.val_axis.map_value(obs.value) {
            mapped.push((idx, pv, obs));
        }
    }
    warn_hidden_marks_of(scene, strip.obs.len() - mapped.len(), "point", &format!("in '{}'", strip.group_label));
    let offsets = if strip.paired {
        vec![0.0_f64; mapped.len()]
    } else {
        let ys: Vec<f64> = mapped.iter().map(|&(_, py, _)| py).collect();
        if strip.graph.spec.figure_style.profile == curvebook_doc::FigureStyleProfile::LegacyV1 {
            crate::scales::position::legacy_estimation_beeswarm_offsets(&ys, strip.dot_r * strip.legacy_spacing_mult, strip.max_half_span)
        } else {
            crate::scales::position::deterministic_beeswarm_offsets(&ys, strip.max_half_span, strip.dot_r)
        }
    };
    let base_marker = diag_circle_marker(&strip.graph.spec, strip.color.with_alpha(205), strip.dot_r * 2.0, strip.stroke_width_pt);
    for ((_, pv, obs), off) in mapped.into_iter().zip(offsets) {
        let Some(marker) =
            strip.override_idx.resolve_marker_for_col(&obs.source.sheet_id, obs.source.col, obs.source.row, Some(obs.source.subcol), base_marker)
        else {
            continue;
        };
        let center_pt = if strip.is_horizontal { PointPt::new(pv, strip.center_coord + off) } else { PointPt::new(strip.center_coord + off, pv) };
        emit_marker(&mut scene.primitives, center_pt, &marker, Some(strip.clip));
        scene.plotted_points.push(PlottedPointMeta {
            center_pt,
            radius_pt: (marker.size_pt * 0.5).max(3.0),
            source_cell: obs.source.clone(),
            series_label: strip.group_label.to_owned(),
            value_summary: format!("{} = {}", strip.group_label, format_point_value(obs.value)),
        });
    }
}

#[cfg(test)]
mod tests {
    use curvebook_math::ConfidenceLevel;

    use super::{group_geom_mean_ci, group_mean_ci, unpaired_diff_ci};

    #[test]
    fn group_ci_collapses_rounding_noise_and_handles_extreme_scales() {
        let conf = ConfidenceLevel::DEFAULT_95;
        let (m, lo, hi) = group_mean_ci(&[0.3, 0.1 + 0.2, 0.3, 0.3], conf).expect("1-ulp constant");
        assert!((m - 0.3).abs() <= 1e-15);
        assert_eq!(lo, hi, "1-ULP rounding noise must not produce a non-zero group CI: ({lo}, {hi})");

        let (gm, glo, ghi) = group_geom_mean_ci(&[1.0, 1.0 + f64::EPSILON, 1.0, 1.0], conf).expect("1-ulp geom");
        assert!((gm - 1.0).abs() <= 1e-15);
        assert_eq!(glo, ghi, "1-ULP rounding noise near 1.0 must not produce a non-zero geom CI: ({glo}, {ghi})");

        let (m_tiny, lo_tiny, hi_tiny) = group_mean_ci(&[1e-165, 2e-165, 3e-165], conf).expect("tiny");
        assert!(m_tiny.is_finite() && lo_tiny.is_finite() && hi_tiny.is_finite() && lo_tiny < m_tiny && m_tiny < hi_tiny);

        let (m_huge, lo_huge, hi_huge) = group_mean_ci(&[1e160, 2e160, 3e160], conf).expect("huge");
        assert!(m_huge.is_finite() && lo_huge.is_finite() && hi_huge.is_finite() && lo_huge < m_huge && m_huge < hi_huge);
    }

    #[test]
    fn unpaired_diff_ci_is_scale_invariant_at_1e_minus_165_and_1e160_and_rejects_overflow() {
        let conf = ConfidenceLevel::DEFAULT_95;
        let base_a = [4.0, 5.0, 6.0];
        let base_b = [1.0, 2.0, 3.0];

        for welch in [false, true] {
            let (d0, ci0) = unpaired_diff_ci(&base_a, &base_b, conf, welch).expect("unit scale");
            let (lo0, hi0) = ci0.expect("unit CI");
            for scale in [1e-165_f64, 1e160_f64] {
                let a: Vec<f64> = base_a.iter().map(|v| v * scale).collect();
                let b: Vec<f64> = base_b.iter().map(|v| v * scale).collect();
                let (d, ci) = unpaired_diff_ci(&a, &b, conf, welch).expect("scaled");
                let (lo, hi) = ci.unwrap_or_else(|| panic!("scale={scale:e} welch={welch} must produce finite CI"));
                assert!(d.is_finite() && lo.is_finite() && hi.is_finite() && lo < d && d < hi, "scale={scale:e} welch={welch}: ({d}, {lo}, {hi})");
                assert!((d / scale - d0).abs() <= 1e-12 * d0.abs().max(1.0), "scale={scale:e} diff mismatch");
                assert!((lo / scale - lo0).abs() <= 1e-12 * lo0.abs().max(1.0), "scale={scale:e} lo mismatch");
                assert!((hi / scale - hi0).abs() <= 1e-12 * hi0.abs().max(1.0), "scale={scale:e} hi mismatch");
            }

            // Genuine f64 overflow in CI half-width must return None rather than Some((-inf, +inf)).
            let (d_ovf, ci_ovf) = unpaired_diff_ci(&[-1.5e308, 1.5e308], &[0.0, 0.0], conf, welch).expect("overflow");
            assert!(d_ovf.is_finite());
            assert!(ci_ovf.is_none(), "overflowing half-width must yield None CI, got {ci_ovf:?}");
        }
    }
}
