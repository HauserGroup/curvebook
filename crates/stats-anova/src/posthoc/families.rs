use std::collections::{BTreeMap, HashMap};

use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, PValueFormat, ResultSheet};
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{
    StudentizedRangeCache, dunnett_two_sided_crit_loadings, dunnett_two_sided_p_loadings, f_isf, f_sf, student_t_two_sided_isf, student_t_two_sided_p,
};

use super::{ContrastEstimate, FactorialPostHocContext, NamedSliceContrast, dot_slice};
use crate::factorial::FactorialObservations;
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::multiplicity::{
    ContrastDetailFields, MultiplicityProcedure, PairwiseComparisonDetail, build_multiplicity_tab_with_spec, try_adjust_p_values, zero_se_stat_p,
};

pub(crate) fn push_pairwise_outputs_with_effective_method(
    out: &mut ResultSheet,
    details: &[PairwiseComparisonDetail],
    tab_meta: (&str, &str),
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
    effective_method_override: Option<MultiplicityMethod>,
    extra_footnote: Option<String>,
) {
    let (tab_id, title) = tab_meta;
    if details.is_empty() {
        return;
    }
    let mut effective_spec = effective_multiplicity_spec_for_tab(&out.analysis.kind);
    if let (Some(spec), Some(method_override)) = (effective_spec.as_mut(), effective_method_override) {
        spec.method = method_override;
    }
    let mut tab = build_multiplicity_tab_with_spec(details, title, p_fmt, confidence, out.analysis.show_significance_stars, effective_spec.as_ref());
    tab.id = tab_id.to_owned();
    if let Some(note) = extra_footnote {
        tab.footnotes.push(note);
    }
    out.tabs.push(tab);
    out.pairwise_comparisons.extend(details.iter().map(PairwiseComparisonDetail::to_record));
}

pub(crate) fn push_pairwise_outputs_with_footnote(
    out: &mut ResultSheet,
    details: &[PairwiseComparisonDetail],
    tab_id: &str,
    title: &str,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
    extra_footnote: Option<String>,
) {
    push_pairwise_outputs_with_effective_method(out, details, (tab_id, title), p_fmt, confidence, None, extra_footnote);
}

/// Resolve the multiplicity procedure that actually executes for a [`curvebook_doc::OneWayAnovaSpec`],
/// accounting for runtime fallbacks: Kruskal–Wallis rank-sum comparisons preserve unadjusted
/// (`None`/`FisherLsd` -> `None`), pairwise FWER/FDR adjustments (`Bonferroni`, `Sidak`,
/// `HolmBonferroni`, `Hochberg`, `Hommel`, `HolmSidak`, FDR), map `TamhaneT2` -> `Sidak`, and
/// map parametric range/Dunnett/trend methods to `DunnRankSum` (Dunn 1964); Friedman rank
/// comparisons preserve unadjusted, pairwise FWER/FDR adjustments, map `Dunnett` -> `DunnRankSum`,
/// and omit parametric/trend methods (`None`); Welch/Brown–Forsythe pooled-range -> Games–Howell
/// (Games & Howell 1976); and Yuen trimmed-means Studentized-range/Dunnett -> Dunnett's T3
/// Studentized maximum modulus (Yuen 1974; Dunnett 1980; Wilcox 2017).
#[must_use]
pub fn executed_one_way_multiplicity_method(spec: &curvebook_doc::OneWayAnovaSpec) -> MultiplicityMethod {
    let requested = spec.multiplicity.method;
    match spec.method {
        curvebook_doc::OneWayMethod::KruskalWallis => match requested {
            MultiplicityMethod::None | MultiplicityMethod::FisherLsd => MultiplicityMethod::None,
            MultiplicityMethod::TamhaneT2 => MultiplicityMethod::Sidak,
            m if m.is_pairwise_adjustment() => m,
            _ => MultiplicityMethod::DunnRankSum,
        },
        curvebook_doc::OneWayMethod::Friedman => match requested {
            MultiplicityMethod::None | MultiplicityMethod::FisherLsd => MultiplicityMethod::None,
            MultiplicityMethod::DunnRankSum | MultiplicityMethod::Dunnett { .. } => MultiplicityMethod::DunnRankSum,
            m if m.is_pairwise_adjustment() => m,
            _ => MultiplicityMethod::None,
        },
        m if m.uses_welch_unequal_variances()
            && matches!(requested, MultiplicityMethod::TukeyHsd | MultiplicityMethod::NewmanKeuls | MultiplicityMethod::Duncan) =>
        {
            MultiplicityMethod::GamesHowell
        }
        curvebook_doc::OneWayMethod::TrimmedMeansAnova
            if matches!(
                requested,
                MultiplicityMethod::TukeyHsd
                    | MultiplicityMethod::GamesHowell
                    | MultiplicityMethod::Dunnett { .. }
                    | MultiplicityMethod::NewmanKeuls
                    | MultiplicityMethod::Duncan
            ) =>
        {
            MultiplicityMethod::DunnettT3
        }
        _ => requested,
    }
}

fn effective_multiplicity_spec_for_tab(kind: &curvebook_doc::AnalysisKind) -> Option<MultiplicitySpec> {
    let mut spec = kind.multiplicity_spec()?.clone();
    if let curvebook_doc::AnalysisKind::OneWayAnova(a) = kind {
        spec.method = executed_one_way_multiplicity_method(a);
    }
    Some(spec)
}

/// Set `significant` on a pairwise comparison: true when the adjusted *p* (or FDR *q*) is finite and
/// at or below `threshold`.
pub(crate) fn mark_pair_significance(mut detail: PairwiseComparisonDetail, threshold: f64) -> PairwiseComparisonDetail {
    detail.significant = threshold.is_finite() && detail.adjusted_p_or_q.is_finite() && detail.adjusted_p_or_q <= threshold;
    detail
}

pub(crate) fn zero_se_pair(diff: f64, unsigned: bool) -> (f64, f64) {
    zero_se_stat_p(diff, !unsigned)
}

pub(super) fn slice_contrast_detail(
    e: &NamedSliceContrast<'_>,
    statistic: f64,
    raw_p: f64,
    adjusted_p_or_q: f64,
    is_fdr_q: bool,
    ci: Option<(f64, f64)>,
    threshold: f64,
) -> PairwiseComparisonDetail {
    PairwiseComparisonDetail::from_contrast(
        e.id_a,
        e.id_b,
        e.label_a,
        e.label_b,
        ContrastDetailFields { mean_diff: e.diff, se_diff: e.se, statistic, df: e.df, raw_p, adjusted_p_or_q, is_fdr_q, ci },
        threshold,
    )
}

pub(super) fn eval_pair_detail(
    level_a: &(usize, String),
    level_b: &(usize, String),
    est: &ContrastEstimate,
    stats: (f64, f64, f64),
    ci: Option<(f64, f64)>,
    threshold: f64,
) -> PairwiseComparisonDetail {
    PairwiseComparisonDetail::from_contrast(
        level_a.0,
        level_b.0,
        level_a.1.as_str(),
        level_b.1.as_str(),
        ContrastDetailFields {
            mean_diff: est.diff,
            se_diff: est.se,
            statistic: stats.0,
            df: est.df,
            raw_p: stats.1,
            adjusted_p_or_q: stats.2,
            is_fdr_q: false,
            ci,
        },
        threshold,
    )
}

pub(super) fn sidak_slice_alpha(ci_alpha: f64, n_slices: usize) -> f64 {
    if n_slices > 1 { -((-ci_alpha.clamp_or_lo(1e-12, 0.9999)).ln_1p() / (n_slices as f64)).exp_m1() } else { ci_alpha }
}

pub(super) fn sidak_slice_adjust_p(p_slice: f64, n_slices: usize) -> f64 {
    if n_slices > 1 {
        let pc = p_slice.clamp_or_lo(0.0, 1.0);
        if pc >= 1.0 { 1.0 } else { (-((n_slices as f64) * (-pc).ln_1p()).exp_m1()).clamp_or_lo(pc, 1.0) }
    } else {
        p_slice
    }
}

pub(super) fn eval_tukey_contrast_entries(
    entries: &[NamedSliceContrast<'_>],
    n_slices: usize,
    k_means: usize,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
    crit_memo: &mut CriticalValueMemo,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let n_pairs = entries.len();
    let mut active_indices = Vec::with_capacity(n_pairs);
    let mut queries = Vec::with_capacity(n_pairs);
    let mut base_stats = Vec::with_capacity(n_pairs);
    for (idx, e) in entries.iter().enumerate() {
        let se_q = e.se * std::f64::consts::FRAC_1_SQRT_2;
        if se_q > 0.0 {
            let q = e.diff.abs() / se_q;
            let rp = student_t_two_sided_p(e.diff / e.se, e.df)?;
            active_indices.push(idx);
            queries.push((q, e.df));
            base_stats.push((q, rp, rp));
        } else {
            let (st, rp) = zero_se_pair(e.diff, true);
            base_stats.push((st, rp, rp));
        }
    }
    let batched_p = crit_memo.batch_max_sf(n_slices, k_means, &queries)?;
    for (&orig_idx, &ap) in active_indices.iter().zip(batched_p.iter()) {
        base_stats[orig_idx].2 = ap;
    }
    let mut out = Vec::with_capacity(n_pairs);
    for (idx, e) in entries.iter().enumerate() {
        let se_q = e.se * std::f64::consts::FRAC_1_SQRT_2;
        let (q_stat, raw_p, adj_p) = base_stats[idx];
        let ci = if report_ci {
            let qc = crit_memo.max_isf(ci_alpha, n_slices, k_means, e.df)?;
            Some((e.diff - qc * se_q, e.diff + qc * se_q))
        } else {
            None
        };
        out.push(slice_contrast_detail(e, q_stat, raw_p, adj_p, false, ci, threshold));
    }
    Ok(out)
}

pub(crate) fn eval_scheffe_contrast_entries(
    entries: &[NamedSliceContrast<'_>],
    n_slices: usize,
    k_means: usize,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let n_slices = n_slices.max(1);
    let df1 = k_means.saturating_sub(1).max(1) as f64;
    let slice_alpha = sidak_slice_alpha(ci_alpha, n_slices);
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        let (t_stat, raw_p, adj_p) = if e.se > 0.0 {
            let t = e.diff / e.se;
            let rp = student_t_two_sided_p(t, e.df)?;
            let ap_slice = f_sf((t * t) / df1, df1, e.df)?;
            (t, rp, sidak_slice_adjust_p(ap_slice, n_slices))
        } else {
            let (st, rp) = zero_se_pair(e.diff, false);
            (st, rp, rp)
        };
        let ci = if report_ci {
            let s_crit = (df1 * f_isf(slice_alpha.clamp_or_lo(1e-12, 0.9999), df1, e.df)?).max(0.0).sqrt();
            Some((e.diff - s_crit * e.se, e.diff + s_crit * e.se))
        } else {
            None
        };
        out.push(slice_contrast_detail(e, t_stat, raw_p, adj_p, false, ci, threshold));
    }
    Ok(out)
}

pub(crate) fn compare_independent_newman_keuls(
    entries: &[NamedSliceContrast<'_>],
    stats: &[f64],
    raw_p: &[f64],
    threshold: f64,
    crit_memo: &mut CriticalValueMemo,
    use_duncan: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let m = entries.len();
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|&a, &b| raw_p[a].total_cmp(&raw_p[b]).then_with(|| stats[b].abs().total_cmp(&stats[a].abs())));

    let mut adj_vec = vec![1.0_f64; m];
    let mut running_max = 0.0_f64;
    for (rank, &orig_idx) in order.iter().enumerate() {
        let e = &entries[orig_idx];
        let m_rem = m - rank;
        let cand = if e.se > 0.0 {
            let t_abs = (e.diff / e.se).abs();
            // Each independent 2-level slice spans `c = 2` means (`m_rem` remaining slices),
            // where Duncan's protection level `alpha_2 = alpha` coincides with step-down SNK
            // Studentized Maximum Modulus `max_sf(sqrt(2)*|t|, m_rem, 2, df)`.
            let p_rng = crit_memo.max_sf(std::f64::consts::SQRT_2 * t_abs, m_rem, 2, e.df)?;
            if use_duncan { curvebook_stats_core::multiplicity::duncan_range_adjusted_p(p_rng, 2) } else { p_rng }
        } else {
            raw_p[orig_idx]
        };
        running_max = running_max.max(cand).max(raw_p[orig_idx]).clamp_or_lo(0.0, 1.0);
        adj_vec[orig_idx] = running_max;
    }

    Ok(entries.iter().enumerate().map(|(idx, e)| slice_contrast_detail(e, stats[idx], raw_p[idx], adj_vec[idx], false, None, threshold)).collect())
}

pub(crate) fn compare_independent_contrast_family(
    entries: &[NamedSliceContrast<'_>],
    proc_req: MultiplicityProcedure,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    compare_independent_contrast_family_with_memo(entries, proc_req, threshold, ci_alpha, report_ci, &mut CriticalValueMemo::new())
}

pub(crate) fn compare_independent_contrast_family_with_memo(
    entries: &[NamedSliceContrast<'_>],
    proc_req: MultiplicityProcedure,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
    crit_memo: &mut CriticalValueMemo,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let m = entries.len();
    if matches!(proc_req, MultiplicityProcedure::DunnRankSum | MultiplicityProcedure::LinearTrend) {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "parametric pairwise or vs-control contrast multiplicity procedure (None, TukeyKramer, NewmanKeuls, Dunnett, GamesHowell, TamhaneT2, DunnettT3, Bonferroni, Sidak, HolmBonferroni, Hochberg, Hommel, HolmSidak, FisherLsd, or FDR)",
        });
    }
    if m == 0 {
        return Ok(Vec::new());
    }
    if !threshold.is_finite() || threshold <= 0.0 || threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: threshold });
    }
    if report_ci && (!ci_alpha.is_finite() || ci_alpha <= 0.0 || ci_alpha >= 1.0) {
        return Err(StatsError::InvalidParameter { name: "ci_alpha", value: ci_alpha });
    }
    let uses_q_stat = matches!(
        proc_req,
        MultiplicityProcedure::TukeyKramer | MultiplicityProcedure::NewmanKeuls | MultiplicityProcedure::Duncan | MultiplicityProcedure::GamesHowell
    );
    let mut raw_p = Vec::with_capacity(m);
    let mut stats = Vec::with_capacity(m);
    for e in entries {
        if !e.diff.is_finite() || !e.se.is_finite() || e.se < 0.0 || !e.df.is_finite() || e.df <= 0.0 {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "contrast_estimate", value: f64::NAN }));
        }
        if e.se > 0.0 {
            let t = e.diff / e.se;
            let rp = student_t_two_sided_p(t, e.df)?;
            if !rp.is_finite() {
                return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "contrast_p_value", value: rp }));
            }
            raw_p.push(rp);
            stats.push(if uses_q_stat { t.abs() * std::f64::consts::SQRT_2 } else { t });
        } else {
            let (st, rp) = zero_se_pair(e.diff, uses_q_stat);
            raw_p.push(rp);
            stats.push(st);
        }
    }

    if m == 1 || matches!(proc_req, MultiplicityProcedure::None | MultiplicityProcedure::FisherLsd) {
        let mut out = Vec::with_capacity(m);
        for (idx, e) in entries.iter().enumerate() {
            let ci = if report_ci && !matches!(proc_req, MultiplicityProcedure::NewmanKeuls | MultiplicityProcedure::Duncan) {
                let tc = student_t_two_sided_isf(ci_alpha.clamp_or_lo(1e-12, 0.9999), e.df)?;
                Some((e.diff - tc * e.se, e.diff + tc * e.se))
            } else {
                None
            };
            out.push(slice_contrast_detail(e, stats[idx], raw_p[idx], raw_p[idx], false, ci, threshold));
        }
        return Ok(out);
    }

    match proc_req {
        MultiplicityProcedure::NewmanKeuls => compare_independent_newman_keuls(entries, &stats, &raw_p, threshold, crit_memo, false),
        MultiplicityProcedure::Duncan => compare_independent_newman_keuls(entries, &stats, &raw_p, threshold, crit_memo, true),
        MultiplicityProcedure::TukeyKramer
        | MultiplicityProcedure::GamesHowell
        | MultiplicityProcedure::DunnettT3
        | MultiplicityProcedure::Dunnett { .. } => {
            let mut active_indices = Vec::with_capacity(m);
            let mut queries = Vec::with_capacity(m);
            for (idx, e) in entries.iter().enumerate() {
                if e.se > 0.0 {
                    let t_abs = (e.diff / e.se).abs();
                    active_indices.push(idx);
                    queries.push((std::f64::consts::SQRT_2 * t_abs, e.df));
                }
            }
            let batched_p = crit_memo.batch_max_sf(m, 2, &queries)?;
            let mut adj_ps = raw_p.clone();
            for (&orig_idx, &p_val) in active_indices.iter().zip(batched_p.iter()) {
                adj_ps[orig_idx] = p_val;
            }
            let mut out = Vec::with_capacity(m);
            for (idx, e) in entries.iter().enumerate() {
                let ci = if report_ci {
                    let crit = crit_memo.max_isf(ci_alpha, m, 2, e.df)? * std::f64::consts::FRAC_1_SQRT_2;
                    Some((e.diff - crit * e.se, e.diff + crit * e.se))
                } else {
                    None
                };
                out.push(slice_contrast_detail(e, stats[idx], raw_p[idx], adj_ps[idx], false, ci, threshold));
            }
            Ok(out)
        }
        _ => {
            let eff_proc = if matches!(proc_req, MultiplicityProcedure::TamhaneT2) { MultiplicityProcedure::Sidak } else { proc_req };
            let (adj_p, is_fdr) = try_adjust_p_values(&raw_p, eff_proc, threshold)?;
            let per_alpha = if report_ci {
                match eff_proc {
                    MultiplicityProcedure::Bonferroni => Some(ci_alpha / (m as f64)),
                    MultiplicityProcedure::Sidak => Some(-((-ci_alpha).ln_1p() / (m as f64)).exp_m1()),
                    _ => None,
                }
            } else {
                None
            };
            let mut out = Vec::with_capacity(m);
            for (idx, e) in entries.iter().enumerate() {
                let ci = match (report_ci, per_alpha) {
                    (true, Some(a)) => {
                        let tc = student_t_two_sided_isf(a.clamp_or_lo(1e-12, 0.9999), e.df)?;
                        Some((e.diff - tc * e.se, e.diff + tc * e.se))
                    }
                    _ => None,
                };
                out.push(slice_contrast_detail(e, stats[idx], raw_p[idx], adj_p[idx], is_fdr, ci, threshold));
            }
            Ok(out)
        }
    }
}

/// Memo for simultaneous Studentized-range critical values and batched *p*-value caches.
///
/// Inverting the Studentized-range family takes a root search over nested quadrature, and
/// evaluating thousands of adjusted *p*-values per pair repeats outer chi-scale and inner Gaussian
/// range integrals. Sharing both the critical-value map and [`StudentizedRangeCache`] across every
/// pair under a pooled error term and across every slice of a simple-effects family keeps every
/// interval sharing `(alpha, r, c, df)` bit-identical to one another (and within `1e-11` relative
/// of uncached scalar quadrature) while reducing per-pair *p*-value work to microseconds.
pub(crate) struct CriticalValueMemo {
    cached: HashMap<(u64, usize, usize, u64), f64>,
    range_cache: StudentizedRangeCache,
}

impl CriticalValueMemo {
    pub(crate) fn new() -> Self {
        Self { cached: HashMap::new(), range_cache: StudentizedRangeCache::new() }
    }

    #[cfg(test)]
    pub(super) fn get(&mut self, r: usize, c: usize, df: f64, compute: impl FnOnce(f64) -> Result<f64, StatsError>) -> Result<f64, StatsError> {
        let key = (0_u64, r, c, df.to_bits());
        if let Some(&value) = self.cached.get(&key) {
            return Ok(value);
        }
        let value = compute(df)?;
        self.cached.insert(key, value);
        Ok(value)
    }

    pub(super) fn max_isf(&mut self, alpha: f64, r: usize, c: usize, df: f64) -> Result<f64, StatsError> {
        let key = (alpha.to_bits(), r, c, df.to_bits());
        if let Some(&value) = self.cached.get(&key) {
            return Ok(value);
        }
        let value = self.range_cache.max_isf(alpha, r, c, df)?;
        self.cached.insert(key, value);
        Ok(value)
    }

    fn max_sf(&mut self, q: f64, r: usize, c: usize, df: f64) -> Result<f64, StatsError> {
        Ok(self.range_cache.max_sf(q, r, c, df)?)
    }

    fn batch_max_sf(&mut self, r: usize, c: usize, queries: &[(f64, f64)]) -> Result<Vec<f64>, StatsError> {
        if queries.is_empty() {
            return Ok(Vec::new());
        }
        let first_df = queries[0].1;
        let first_bits = first_df.to_bits();
        if queries.iter().all(|&(_, df)| df.to_bits() == first_bits) {
            let qs: Vec<f64> = queries.iter().map(|&(q, _)| q).collect();
            return Ok(self.range_cache.max_sf_batch(&qs, r, c, first_df)?);
        }
        let mut by_df: BTreeMap<u64, Vec<(usize, f64)>> = BTreeMap::new();
        for (idx, &(q, df)) in queries.iter().enumerate() {
            by_df.entry(df.to_bits()).or_default().push((idx, q));
        }
        let mut out = vec![0.0_f64; queries.len()];
        for (df_bits, group) in by_df {
            let df = f64::from_bits(df_bits);
            let qs: Vec<f64> = group.iter().map(|&(_, q)| q).collect();
            let ps = self.range_cache.max_sf_batch(&qs, r, c, df)?;
            for (&(orig_idx, _), &p) in group.iter().zip(ps.iter()) {
                out[orig_idx] = p;
            }
        }
        Ok(out)
    }
}

pub(crate) struct ContrastFamilyEval<'a> {
    pub(crate) levels: &'a [(usize, String)],
    pub(crate) level_means: &'a [Option<f64>],
    pub(crate) mult_spec: &'a MultiplicitySpec,
    pub(crate) confidence: ConfidenceLevel,
    pub(crate) n_slices: usize,
    pub(crate) pairs: Vec<(usize, usize, ContrastEstimate)>,
}

pub(crate) type ContrastFamilyOutcome = (Vec<PairwiseComparisonDetail>, Option<String>);

pub(crate) fn compare_contrast_family(eval: ContrastFamilyEval<'_>) -> Result<ContrastFamilyOutcome, StatsError> {
    compare_contrast_family_with_memo(eval, &mut CriticalValueMemo::new())
}

/// [`compare_contrast_family`] sharing critical values and Studentized-range quadrature caches
/// with other families at the same confidence level (the slices of one simple-effects family).
pub(crate) fn compare_contrast_family_with_memo(
    eval: ContrastFamilyEval<'_>,
    crit_memo: &mut CriticalValueMemo,
) -> Result<ContrastFamilyOutcome, StatsError> {
    let k = eval.levels.len();
    let proc_req = MultiplicityProcedure::from(eval.mult_spec.method);
    let ci_alpha = eval.confidence.alpha();
    let threshold = eval.mult_spec.effective_significance_alpha(ci_alpha);
    let report_ci = eval.mult_spec.report_confidence_intervals;
    let n_slices = eval.n_slices.max(1);
    if !threshold.is_finite() || threshold <= 0.0 || threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: threshold });
    }
    if eval.pairs.is_empty() {
        return Ok((Vec::new(), None));
    }

    let mut used = vec![false; k];
    for &(i, j, _) in &eval.pairs {
        used[i] = true;
        used[j] = true;
    }
    let k_eff = used.iter().filter(|&&u| u).count().max(2);

    let as_slice_entries = || -> Vec<NamedSliceContrast<'_>> {
        eval.pairs
            .iter()
            .map(|&(i, j, ref est)| NamedSliceContrast {
                id_a: eval.levels[i].0,
                id_b: eval.levels[j].0,
                label_a: eval.levels[i].1.as_str(),
                label_b: eval.levels[j].1.as_str(),
                diff: est.diff,
                se: est.se,
                df: est.df,
            })
            .collect()
    };

    match proc_req {
        MultiplicityProcedure::Dunnett { .. } => compare_contrast_dunnett(&eval, threshold, ci_alpha, report_ci, crit_memo),
        MultiplicityProcedure::TukeyKramer | MultiplicityProcedure::GamesHowell => {
            let entries = as_slice_entries();
            Ok((eval_tukey_contrast_entries(&entries, n_slices, k_eff, threshold, ci_alpha, report_ci, crit_memo)?, None))
        }
        MultiplicityProcedure::NewmanKeuls => Ok((compare_contrast_newman_keuls(&eval, threshold, crit_memo, false)?, None)),
        MultiplicityProcedure::Duncan => Ok((compare_contrast_newman_keuls(&eval, threshold, crit_memo, true)?, None)),
        MultiplicityProcedure::Scheffe => {
            let entries = as_slice_entries();
            Ok((eval_scheffe_contrast_entries(&entries, n_slices, k, threshold, ci_alpha, report_ci)?, None))
        }
        _ => {
            let entries = as_slice_entries();
            let details = compare_independent_contrast_family_with_memo(&entries, proc_req, threshold, ci_alpha, report_ci, crit_memo)?;
            Ok((details, None))
        }
    }
}

pub(crate) fn factor_loadings_from_cov_vectors(pairs: &[(usize, usize, ContrastEstimate)]) -> Option<Vec<f64>> {
    let m = pairs.len();
    if m <= 1 {
        return Some(vec![std::f64::consts::FRAC_1_SQRT_2; m]);
    }
    if pairs.iter().all(|(_, _, e)| e.se <= 0.0) {
        return Some(vec![std::f64::consts::FRAC_1_SQRT_2; m]);
    }
    if !pairs.iter().all(|(_, _, e)| e.se > 0.0 && e.cov_vectors.is_some()) {
        return None;
    }
    let mut sds = Vec::with_capacity(m);
    for a in 0..m {
        let (la, cov_la) = pairs[a].2.cov_vectors.as_ref()?;
        let va = dot_slice(la, cov_la);
        if !va.is_finite() || va <= 0.0 {
            return None;
        }
        sds.push(va.sqrt());
    }
    let mut rhos = vec![vec![0.0_f64; m]; m];
    let mut max_abs_rho = 0.0_f64;
    for a in 0..m {
        let (la, _) = pairs[a].2.cov_vectors.as_ref()?;
        for b in (a + 1)..m {
            let (_, cov_lb) = pairs[b].2.cov_vectors.as_ref()?;
            let r = (dot_slice(la, cov_lb) / sds[a]) / sds[b];
            if !r.is_finite() {
                return None;
            }
            max_abs_rho = max_abs_rho.max(r.abs());
            rhos[a][b] = r;
            rhos[b][a] = r;
        }
    }
    if max_abs_rho <= 1e-12 {
        return Some(vec![0.0; m]);
    }
    if m == 2 {
        let r01 = rhos[0][1];
        if (0.0..0.999_999).contains(&r01) {
            let lam = r01.sqrt();
            return Some(vec![lam, lam]);
        }
        return None;
    }
    let mut log_row_sums = vec![0.0_f64; m];
    for a in 0..m {
        for (b, &r) in rhos[a].iter().enumerate() {
            if a == b {
                continue;
            }
            if !(1e-12..0.999_999).contains(&r) {
                return None;
            }
            log_row_sums[a] += r.ln();
        }
    }
    let sum_s: f64 = log_row_sums.iter().sum();
    let offset = sum_s / (2.0 * ((m - 1) as f64));
    let denom_m = (m - 2) as f64;
    let loadings: Vec<f64> = log_row_sums.iter().map(|&sa| ((sa - offset) / denom_m).exp().clamp_or_lo(0.0, 0.999_999)).collect();
    for a in 0..m {
        for b in (a + 1)..m {
            if (rhos[a][b] - loadings[a] * loadings[b]).abs() > 1e-4 {
                return None;
            }
        }
    }
    Some(loadings)
}

pub(crate) fn resolve_dunnett_loadings(pairs: &[(usize, usize, ContrastEstimate)]) -> Option<Vec<f64>> {
    if pairs.len() > 1 && pairs.iter().all(|(_, _, e)| e.se > 0.0 && e.cov_vectors.is_some()) {
        return factor_loadings_from_cov_vectors(pairs);
    }
    if let Some(loadings) = factor_loadings_from_cov_vectors(pairs) {
        return Some(loadings);
    }
    let first_vc = pairs.first().and_then(|(_, _, e)| e.ctrl_var_pair.map(|(_, vc)| vc))?;
    if pairs
        .iter()
        .all(|(_, _, e)| matches!(e.ctrl_var_pair, Some((vt, vc)) if vt + vc > 0.0 && (vc - first_vc).abs() <= 1e-9 * first_vc.abs().max(vc.abs())))
    {
        return Some(
            pairs
                .iter()
                .map(|(_, _, e)| match e.ctrl_var_pair {
                    Some((v_tr, v_ctrl)) if v_tr + v_ctrl > 0.0 => (v_ctrl / (v_tr + v_ctrl)).sqrt().clamp_or_lo(0.0, 0.999_999),
                    _ => 0.0,
                })
                .collect(),
        );
    }
    None
}

pub(crate) fn compare_contrast_dunnett(
    eval: &ContrastFamilyEval<'_>,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
    crit_memo: &mut CriticalValueMemo,
) -> Result<ContrastFamilyOutcome, StatsError> {
    let m = eval.pairs.len();
    let n_slices = eval.n_slices.max(1);
    let Some(loadings) = resolve_dunnett_loadings(&eval.pairs) else {
        let m_tot = (m * n_slices).max(1);
        let mut active_indices = Vec::with_capacity(m);
        let mut queries = Vec::with_capacity(m);
        let mut base_stats = Vec::with_capacity(m);
        for (idx, (_, _, est)) in eval.pairs.iter().enumerate() {
            if est.se > 0.0 {
                let t = est.diff / est.se;
                let rp = student_t_two_sided_p(t, est.df)?;
                active_indices.push(idx);
                queries.push((std::f64::consts::SQRT_2 * t.abs(), est.df));
                base_stats.push((t, rp, rp));
            } else {
                let (st, rp) = zero_se_pair(est.diff, false);
                base_stats.push((st, rp, rp));
            }
        }
        let batched_p = crit_memo.batch_max_sf(m_tot, 2, &queries)?;
        for (&orig_idx, &ap) in active_indices.iter().zip(batched_p.iter()) {
            base_stats[orig_idx].2 = ap;
        }
        let mut out = Vec::with_capacity(m);
        for (idx, &(i, j, ref est)) in eval.pairs.iter().enumerate() {
            let (t_stat, raw_p, adj_p) = base_stats[idx];
            let ci = if report_ci {
                let crit = crit_memo.max_isf(ci_alpha, m_tot, 2, est.df)? * std::f64::consts::FRAC_1_SQRT_2;
                Some((est.diff - crit * est.se, est.diff + crit * est.se))
            } else {
                None
            };
            out.push(eval_pair_detail(&eval.levels[i], &eval.levels[j], est, (t_stat, raw_p, adj_p), ci, threshold));
        }
        let note = String::from(
            "Contrast correlation structure is non-estimable in single-factor Dunnett form; conservative Studentized Maximum Modulus adjustment applied.",
        );
        return Ok((out, Some(note)));
    };

    let df_joint = eval.pairs.iter().map(|(_, _, e)| e.df).fold(f64::INFINITY, f64::min).max(1.0);
    let slice_ci_alpha = sidak_slice_alpha(ci_alpha, n_slices);
    let d_crit = if report_ci {
        Some(if m == 1 {
            student_t_two_sided_isf(slice_ci_alpha.clamp_or_lo(1e-12, 0.9999), df_joint)?
        } else {
            dunnett_two_sided_crit_loadings(slice_ci_alpha.clamp_or_lo(1e-12, 0.9999), df_joint, &loadings)?
        })
    } else {
        None
    };

    let mut out = Vec::with_capacity(m);
    for &(i, j, ref est) in &eval.pairs {
        let (t_stat, raw_p, adj_p) = if est.se > 0.0 {
            let t = est.diff / est.se;
            let rp = student_t_two_sided_p(t, est.df)?;
            let ap_slice = if m == 1 { rp } else { dunnett_two_sided_p_loadings(t.abs(), df_joint, &loadings)? };
            (t, rp, sidak_slice_adjust_p(ap_slice, n_slices))
        } else {
            let (st, rp) = zero_se_pair(est.diff, false);
            (st, rp, rp)
        };
        let ci = d_crit.map(|dc| (est.diff - dc * est.se, est.diff + dc * est.se));
        out.push(eval_pair_detail(&eval.levels[i], &eval.levels[j], est, (t_stat, raw_p, adj_p), ci, threshold));
    }
    Ok((out, None))
}

pub(crate) fn resolve_level_order_for_nk(k: usize, eval: &ContrastFamilyEval<'_>) -> Vec<usize> {
    let mut means = vec![None; k];
    for (idx, m) in means.iter_mut().enumerate() {
        *m = eval.level_means.get(idx).copied().flatten();
    }
    let mut part: Vec<usize> = Vec::new();
    for i in 0..k {
        if eval.pairs.iter().any(|&(a, b, _)| a == i || b == i) {
            part.push(i);
        }
    }
    let propagate = |means: &mut [Option<f64>]| {
        for _ in 0..part.len() {
            let mut changed = false;
            for &(a, b, ref est) in &eval.pairs {
                if let (Some(ma), None) = (means[a], means[b]) {
                    means[b] = Some(ma - est.diff);
                    changed = true;
                } else if let (None, Some(mb)) = (means[a], means[b]) {
                    means[a] = Some(mb + est.diff);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    };
    propagate(&mut means);
    while let Some(&seed) = part.iter().find(|&&idx| means[idx].is_none()) {
        means[seed] = Some(0.0);
        propagate(&mut means);
    }
    part.sort_by(|&a, &b| means[a].unwrap_or(0.0).total_cmp(&means[b].unwrap_or(0.0)));
    part
}

pub(crate) fn compare_contrast_newman_keuls(
    eval: &ContrastFamilyEval<'_>,
    threshold: f64,
    crit_memo: &mut CriticalValueMemo,
    use_duncan: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let k_total = eval.levels.len();
    let n_slices = eval.n_slices.max(1);
    let sorted_idx = resolve_level_order_for_nk(k_total, eval);
    let k = sorted_idx.len();
    if k < 2 {
        return Ok(Vec::new());
    }
    let mut pair_map: BTreeMap<(usize, usize), &ContrastEstimate> = BTreeMap::new();
    for &(i, j, ref est) in &eval.pairs {
        pair_map.insert((i.min(j), i.max(j)), est);
    }

    let mut p_mat = vec![vec![1.0_f64; k]; k];
    for span in (2..=k).rev() {
        let count = k - span + 1;
        let mut row_raw_p = vec![0.0_f64; count];
        let mut active_lo = Vec::with_capacity(count);
        let mut queries = Vec::with_capacity(count);
        for lo in 0..count {
            let hi = lo + span - 1;
            let u = sorted_idx[lo];
            let v = sorted_idx[hi];
            if let Some(&est) = pair_map.get(&(u.min(v), u.max(v))) {
                let se_q = est.se * std::f64::consts::FRAC_1_SQRT_2;
                if se_q > 0.0 {
                    active_lo.push(lo);
                    queries.push((est.diff.abs() / se_q, est.df));
                } else {
                    row_raw_p[lo] = zero_se_pair(est.diff, true).1;
                }
            }
        }
        let batched_p = crit_memo.batch_max_sf(n_slices, span, &queries)?;
        for (&lo, &p_val) in active_lo.iter().zip(batched_p.iter()) {
            row_raw_p[lo] = if use_duncan { curvebook_stats_core::multiplicity::duncan_range_adjusted_p(p_val, span) } else { p_val };
        }
        for lo in 0..count {
            let hi = lo + span - 1;
            let mut adj = row_raw_p[lo];
            if lo > 0 {
                adj = adj.max(p_mat[lo - 1][hi]);
            }
            if hi + 1 < k {
                adj = adj.max(p_mat[lo][hi + 1]);
            }
            p_mat[lo][hi] = adj.clamp_or_lo(0.0, 1.0);
        }
    }

    let mut pos_of = vec![0_usize; k_total];
    for (pos, &orig) in sorted_idx.iter().enumerate() {
        pos_of[orig] = pos;
    }

    let mut out = Vec::with_capacity(eval.pairs.len());
    for &(i, j, ref est) in &eval.pairs {
        let se_q = est.se * std::f64::consts::FRAC_1_SQRT_2;
        let (q_stat, raw_p) =
            if se_q > 0.0 { (est.diff.abs() / se_q, student_t_two_sided_p(est.diff / est.se, est.df)?) } else { zero_se_pair(est.diff, true) };
        let (p_lo, p_hi) = (pos_of[i].min(pos_of[j]), pos_of[i].max(pos_of[j]));
        out.push(eval_pair_detail(&eval.levels[i], &eval.levels[j], est, (q_stat, raw_p, p_mat[p_lo][p_hi]), None, threshold));
    }
    Ok(out)
}

pub(crate) struct SimpleEffectsSpec<'a> {
    pub(crate) cond_factor: usize,
    pub(crate) target_factor: usize,
    pub(crate) mult_spec: &'a MultiplicitySpec,
    pub(crate) tab_id: &'a str,
    pub(crate) title: &'a str,
    pub(crate) p_fmt: PValueFormat,
    pub(crate) confidence: ConfidenceLevel,
}

/// Resolved single-factor target for either a control-versus-all or selected-pairs factorial family.
pub(crate) enum FactorialFamilyTarget {
    Control { factor: usize, control: usize },
    SelectedPairs { factor: usize, pairs: Vec<(usize, usize)> },
}

impl FactorialFamilyTarget {
    pub(super) const fn factor(&self) -> usize {
        match self {
            Self::Control { factor, .. } | Self::SelectedPairs { factor, .. } => *factor,
        }
    }

    pub(super) fn pair_indices(&self, k_var: usize) -> Vec<(usize, usize)> {
        match self {
            Self::Control { control, .. } => (0..k_var).filter(|&tr| tr != *control).map(|tr| (tr, *control)).collect(),
            Self::SelectedPairs { pairs, .. } => pairs.clone(),
        }
    }
}

pub(crate) fn validate_dunnett_ctrl(mult_spec: &MultiplicitySpec, n_levels: usize) -> Result<(), StatsError> {
    match curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult_spec)? {
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => {}
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
            if control_column >= n_levels {
                return Err(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 });
            }
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            for &(a, b) in pairs {
                if a >= n_levels {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: a as f64 });
                }
                if b >= n_levels {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: b as f64 });
                }
            }
        }
    }
    Ok(())
}

/// Resolve the single factorial factor targeted by a control-versus-all or selected-pairs post-hoc
/// comparison.
///
/// When `control_factor` is `Some(f)`, validates that factor `f` exists, has at least 2 levels,
/// and contains `control_column` or every pair member in `selected_pairs`. Otherwise selects the
/// first factor with at least 2 levels whose level count contains the requested indices.
pub(crate) fn resolve_factorial_family_target(
    obs: &FactorialObservations,
    mult_spec: &MultiplicitySpec,
    control_factor: Option<usize>,
) -> Result<Option<FactorialFamilyTarget>, StatsError> {
    match curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult_spec)? {
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => Ok(None),
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
            let target_f = match control_factor {
                Some(f) => {
                    let Some(levels) = obs.factor_levels.get(f) else {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    };
                    if levels.len() < 2 {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    }
                    if control_column >= levels.len() {
                        return Err(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 });
                    }
                    f
                }
                None => resolve_factorial_dunnett_target(obs, control_column)?,
            };
            Ok(Some(FactorialFamilyTarget::Control { factor: target_f, control: control_column }))
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            let max_idx = pairs.iter().map(|&(a, b)| a.max(b)).max().unwrap_or(0);
            let target_f = match control_factor {
                Some(f) => {
                    let Some(levels) = obs.factor_levels.get(f) else {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    };
                    if levels.len() < 2 {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    }
                    if max_idx >= levels.len() {
                        return Err(StatsError::InvalidParameter { name: "selected_pairs", value: max_idx as f64 });
                    }
                    f
                }
                None => obs
                    .factor_levels
                    .iter()
                    .enumerate()
                    .find_map(|(f_idx, levels)| (levels.len() >= 2 && max_idx < levels.len()).then_some(f_idx))
                    .ok_or(StatsError::InvalidParameter { name: "selected_pairs", value: max_idx as f64 })?,
            };
            Ok(Some(FactorialFamilyTarget::SelectedPairs { factor: target_f, pairs: pairs.to_vec() }))
        }
    }
}

/// Resolve the single factorial factor targeted by `MultiplicityMethod::Dunnett { control_column }`.
///
/// Prefers primary factor `0` when `control_column` is in bounds there, otherwise falls back to the
/// first factor with at least 2 levels where `control_column < levels.len()`, returning
/// `StatsError::InvalidParameter` when `control_column` is out of bounds for every factor.
pub(crate) fn resolve_factorial_dunnett_target(obs: &FactorialObservations, control_column: usize) -> Result<usize, StatsError> {
    for (f_idx, levels) in obs.factor_levels.iter().enumerate() {
        if levels.len() >= 2 && control_column < levels.len() {
            return Ok(f_idx);
        }
    }
    Err(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })
}

pub(crate) fn is_unequal_variance_method(method: MultiplicityMethod) -> bool {
    matches!(method, MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3)
}

pub(crate) fn is_contrast_count_multiplicity_method(method: MultiplicityMethod) -> bool {
    matches!(
        method,
        MultiplicityMethod::None
            | MultiplicityMethod::FisherLsd
            | MultiplicityMethod::Bonferroni
            | MultiplicityMethod::Sidak
            | MultiplicityMethod::HolmSidak
            | MultiplicityMethod::HolmBonferroni
            | MultiplicityMethod::Hochberg
            | MultiplicityMethod::Hommel
            | MultiplicityMethod::TamhaneT2
            | MultiplicityMethod::DunnettT3
            | MultiplicityMethod::BenjaminiHochbergFdr
            | MultiplicityMethod::BenjaminiYekutieliFdr
            | MultiplicityMethod::TwoStageBkyFdr
    )
}

pub(crate) fn collect_factor_pairs<F>(
    n_levels: usize,
    mult_spec: &MultiplicitySpec,
    mut eval_pair: F,
) -> Result<Vec<(usize, usize, ContrastEstimate)>, StatsError>
where
    F: FnMut(usize, usize) -> Result<Option<ContrastEstimate>, StatsError>,
{
    let mut pairs = Vec::new();
    match curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult_spec)? {
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(chosen) => {
            for &(i, j) in chosen {
                if i >= n_levels {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: i as f64 });
                }
                if j >= n_levels {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: j as f64 });
                }
                if let Some(est) = eval_pair(i, j)? {
                    pairs.push((i, j, est));
                }
            }
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
            for tr in 0..n_levels {
                if tr == control_column {
                    continue;
                }
                if let Some(est) = eval_pair(tr, control_column)? {
                    pairs.push((tr, control_column, est));
                }
            }
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => {
            for i in 0..n_levels {
                for j in (i + 1)..n_levels {
                    if let Some(est) = eval_pair(i, j)? {
                        pairs.push((i, j, est));
                    }
                }
            }
        }
    }
    Ok(pairs)
}

pub(crate) fn run_simple_effects_for_pair(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    cfg: &SimpleEffectsSpec<'_>,
    next_group_id: &mut usize,
    crit_memo: &mut CriticalValueMemo,
) -> Result<(), StatsError> {
    let cond_levels = &obs.factor_levels[cfg.cond_factor];
    let target_levels = &obs.factor_levels[cfg.target_factor];
    let k_t = target_levels.len();
    if k_t < 2 {
        return Ok(());
    }
    validate_dunnett_ctrl(cfg.mult_spec, k_t)?;
    let unequal = is_unequal_variance_method(cfg.mult_spec.method);
    let ci_alpha = cfg.confidence.alpha();

    if k_t == 2 {
        let (idx_a, idx_b) = if let Some(pairs) = cfg.mult_spec.selected_pairs.as_deref()
            && let Some(&(a, b)) = pairs.first()
        {
            (a, b)
        } else {
            match cfg.mult_spec.effective_control_column() {
                Some(0) => (1, 0),
                _ => (0, 1),
            }
        };
        struct TwoLvlItem {
            id_a: usize,
            id_b: usize,
            lbl_a: String,
            lbl_b: String,
            est: ContrastEstimate,
        }
        let mut items = Vec::with_capacity(cond_levels.len());
        for (c_idx, cond_label) in cond_levels.iter().enumerate() {
            if let Some(est) = post_hoc.eval_simple_pair(cfg.cond_factor, c_idx, cfg.target_factor, idx_a, idx_b, unequal)? {
                let id_a = *next_group_id;
                let id_b = *next_group_id + 1;
                *next_group_id += 2;
                items.push(TwoLvlItem {
                    id_a,
                    id_b,
                    lbl_a: format!("{cond_label} | {}", target_levels[idx_a]),
                    lbl_b: format!("{cond_label} | {}", target_levels[idx_b]),
                    est,
                });
            }
        }
        let slice_refs: Vec<NamedSliceContrast<'_>> = items
            .iter()
            .map(|it| NamedSliceContrast {
                id_a: it.id_a,
                id_b: it.id_b,
                label_a: it.lbl_a.as_str(),
                label_b: it.lbl_b.as_str(),
                diff: it.est.diff,
                se: it.est.se,
                df: it.est.df,
            })
            .collect();
        let scheffe_replaced_with_sidak = cfg.mult_spec.method == MultiplicityMethod::Scheffe;
        let eff_proc = if scheffe_replaced_with_sidak { MultiplicityProcedure::Sidak } else { MultiplicityProcedure::from(cfg.mult_spec.method) };
        let sig_alpha = cfg.mult_spec.effective_significance_alpha(ci_alpha);
        let combined = compare_independent_contrast_family_with_memo(
            &slice_refs,
            eff_proc,
            sig_alpha,
            ci_alpha,
            cfg.mult_spec.report_confidence_intervals,
            crit_memo,
        )?;
        let note = if scheffe_replaced_with_sidak {
            Some(format!(
                "Scheffe correction was replaced with Sidak for 2-level simple effects (1 df per slice), adjusted across all {} simple-effect comparisons.",
                combined.len()
            ))
        } else if combined.len() >= 2 && !matches!(cfg.mult_spec.method, MultiplicityMethod::None | MultiplicityMethod::FisherLsd) {
            Some(format!("Multiplicity adjusted across all {} simple-effect comparisons.", combined.len()))
        } else {
            None
        };
        let method_override = scheffe_replaced_with_sidak.then_some(MultiplicityMethod::Sidak);
        push_pairwise_outputs_with_effective_method(out, &combined, (cfg.tab_id, cfg.title), cfg.p_fmt, cfg.confidence, method_override, note);
        return Ok(());
    }

    let mut slice_groups = Vec::with_capacity(cond_levels.len());
    for (c_idx, cond_label) in cond_levels.iter().enumerate() {
        let base_id = *next_group_id;
        *next_group_id += k_t;
        let slice_levels: Vec<(usize, String)> =
            target_levels.iter().enumerate().map(|(i, l)| (base_id + i, format!("{cond_label} | {l}"))).collect();
        let pairs =
            collect_factor_pairs(k_t, cfg.mult_spec, |i, j| post_hoc.eval_simple_pair(cfg.cond_factor, c_idx, cfg.target_factor, i, j, unequal))?;
        if !pairs.is_empty() {
            slice_groups.push((slice_levels, pairs));
        }
    }
    if slice_groups.is_empty() {
        return Ok(());
    }

    let n_slices = slice_groups.len();
    let mut dunnett_fallback_note: Option<String> = None;
    let combined = if is_contrast_count_multiplicity_method(cfg.mult_spec.method) {
        let mut flat_refs = Vec::new();
        for (slice_levels, pairs) in &slice_groups {
            for &(i, j, ref est) in pairs {
                flat_refs.push(NamedSliceContrast {
                    id_a: slice_levels[i].0,
                    id_b: slice_levels[j].0,
                    label_a: slice_levels[i].1.as_str(),
                    label_b: slice_levels[j].1.as_str(),
                    diff: est.diff,
                    se: est.se,
                    df: est.df,
                });
            }
        }
        let sig_alpha = cfg.mult_spec.effective_significance_alpha(ci_alpha);
        compare_independent_contrast_family_with_memo(
            &flat_refs,
            cfg.mult_spec.method.into(),
            sig_alpha,
            ci_alpha,
            cfg.mult_spec.report_confidence_intervals,
            crit_memo,
        )?
    } else {
        let level_means: Vec<Option<f64>> = vec![None; k_t];
        let mut all_details = Vec::new();
        for (slice_levels, pairs) in slice_groups {
            let (details, note_opt) = compare_contrast_family_with_memo(
                ContrastFamilyEval {
                    levels: &slice_levels,
                    level_means: &level_means,
                    mult_spec: cfg.mult_spec,
                    confidence: cfg.confidence,
                    n_slices,
                    pairs,
                },
                crit_memo,
            )?;
            if dunnett_fallback_note.is_none() {
                dunnett_fallback_note = note_opt;
            }
            all_details.extend(details);
        }
        all_details
    };

    let mut notes = Vec::new();
    if combined.len() >= 2 && !matches!(cfg.mult_spec.method, MultiplicityMethod::None | MultiplicityMethod::FisherLsd) {
        notes.push(format!("Multiplicity adjusted across all {} simple-effect comparisons.", combined.len()));
    }
    if let Some(dn) = dunnett_fallback_note {
        notes.push(dn);
    }
    let merged_note = if notes.is_empty() { None } else { Some(notes.join(" ")) };
    push_pairwise_outputs_with_footnote(out, &combined, cfg.tab_id, cfg.title, cfg.p_fmt, cfg.confidence, merged_note);
    Ok(())
}
