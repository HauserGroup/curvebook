//! Pairwise post-hoc group comparison engines (Tukey–Kramer, Dunnett, Games–Howell, Tamhane T2,
//! Dunnett T3, Scheffé, Newman–Keuls, Duncan, Dunn rank-sum, and pooled-SE / FDR contrasts).
//!
//! # References
//!
//! - Duncan, D. B. (1955). Multiple range and multiple F tests. *Biometrics*, 11(1), 1-42.
//!   doi:10.2307/3001478.
//! - Dunn, O. J. (1964). Multiple comparisons using rank sums. *Technometrics*, 6(3), 241-252.
//! - Dunnett, C. W. (1955). A multiple comparison procedure for comparing several treatments with a
//!   control. *Journal of the American Statistical Association*, 50(272), 1096-1121.
//! - Dunnett, C. W. (1980). Pairwise multiple comparisons in the unequal variance case. *Journal of
//!   the American Statistical Association*, 75(372), 796-800. doi:10.1080/01621459.1980.10477552.
//! - Fisher, R. A. (1935). *The Design of Experiments*. Oliver & Boyd.
//! - Games, P. A., & Howell, J. F. (1976). Pairwise multiple comparison procedures with unequal n's
//!   and/or variances: a Monte Carlo study. *Journal of Educational Statistics*, 1(2), 113-125.
//! - Hsu, J. C. (1996). *Multiple Comparisons: Theory and Methods*. Chapman & Hall.
//! - Keuls, M. (1952). The use of the "studentized range" in connection with an analysis of
//!   variance. *Euphytica*, 1(2), 112-122. doi:10.1007/BF01908269.
//! - Kramer, C. Y. (1956). Extension of multiple range tests to group means with unequal numbers of
//!   replications. *Biometrics*, 12(3), 307-310. doi:10.2307/3001469.
//! - Newman, D. (1939). The distribution of range in samples from a normal population, expressed in
//!   terms of an independent estimate of standard deviation. *Biometrika*, 31(1-2), 20-30.
//!   doi:10.1093/biomet/31.1-2.20.
//! - Scheffé, H. (1953). A method for judging all contrasts in the analysis of variance.
//!   *Biometrika*, 40(1/2), 87-104. `doi:10.1093/biomet/40.1-2.87`.
//! - Tamhane, A. C. (1979). A comparison of procedures for multiple comparisons of means with
//!   unequal variances. *Journal of the American Statistical Association*, 74(366), 471-480.
//!   doi:10.1080/01621459.1979.10482541.
//! - Tukey, J. W. (1953). *The Problem of Multiple Comparisons*. Unpublished manuscript, Princeton
//!   University (reprinted in *The Collected Works of John W. Tukey*, Vol. VIII, 1994).
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{MultiplicityMethod, MultiplicitySpec};
use curvebook_math::SafeClamp;
use curvebook_math::dist::{
    StudentizedRangeCache, dunnett_loadings_from_sizes, dunnett_two_sided_crit_loadings, dunnett_two_sided_p_loadings, f_isf, f_sf, norm_two_sided_p,
    student_t_two_sided_isf, student_t_two_sided_p, studentized_range_sf,
};

use super::p_adjust::{adjust_p_values, sidak_single};
use super::types::{ContrastDetailFields, GroupComparisonInput, MultiplicityProcedure, PairwiseComparisonDetail};
use crate::common::{values_equal_within_rounding, welch_se_and_df_from_sds};
use crate::error::StatsError;

// ============================================================================
// Pairwise Group Comparison Engines (Pooled-Variance, Unequal-Variance, Rank)
// ============================================================================

/// Validated pairwise comparison family selection extracted from [`MultiplicitySpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultiplicityFamilySelection<'a> {
    /// All `k * (k - 1) / 2` distinct pairs.
    AllPairs,
    /// Many-to-one comparisons of every non-control group against the zero-based control index.
    ControlVsAll(usize),
    /// Explicit planned subset of `m = pairs.len()` distinct `(group_a, group_b)` pairs (Hsu 1996).
    SelectedPairs(&'a [(usize, usize)]),
}

/// Validate that `spec.control_column` and `spec.selected_pairs` are mutually exclusive,
/// compatible with `spec.method`, non-empty, free of self-pairs, and free of duplicate unordered
/// pairs, returning the active [`MultiplicityFamilySelection`].
pub fn validate_multiplicity_family_spec(spec: &MultiplicitySpec) -> Result<MultiplicityFamilySelection<'_>, StatsError> {
    if let Some(pairs) = spec.selected_pairs.as_deref() {
        if spec.effective_control_column().is_some() {
            return Err(StatsError::IncompatibleAnalysisSpec { expected: "either control_column (or Dunnett) or selected_pairs, not both" });
        }
        if !MultiplicitySpec::supports_selected_pairs(spec.method) {
            return Err(StatsError::IncompatibleAnalysisSpec {
                expected: "selected-pairs compatible multiplicity method (Bonferroni, Sidak, HolmSidak, DunnRankSum, FisherLsd, DunnettT3, TamhaneT2, or FDR)",
            });
        }
        if pairs.is_empty() {
            return Err(StatsError::EmptyInput);
        }
        let mut seen = BTreeSet::new();
        for &(a, b) in pairs {
            if a == b {
                return Err(StatsError::InvalidParameter { name: "selected_pairs", value: a as f64 });
            }
            let key = (a.min(b), a.max(b));
            if !seen.insert(key) {
                return Err(StatsError::InvalidParameter { name: "selected_pairs", value: a as f64 });
            }
        }
        return Ok(MultiplicityFamilySelection::SelectedPairs(pairs));
    }
    match validate_multiplicity_control_spec(spec)? {
        Some(ctrl) => Ok(MultiplicityFamilySelection::ControlVsAll(ctrl)),
        None => Ok(MultiplicityFamilySelection::AllPairs),
    }
}

/// Map a validated slice of external group-index pairs onto slice positions using `find_pos`,
/// rejecting any member absent from the analysed groups or collapsing onto the same position.
pub fn resolve_selected_pair_positions<F>(pairs: &[(usize, usize)], mut find_pos: F) -> Result<Vec<(usize, usize)>, StatsError>
where
    F: FnMut(usize) -> Option<usize>,
{
    let mut out = Vec::with_capacity(pairs.len());
    for &(a, b) in pairs {
        let pa = find_pos(a).ok_or(StatsError::InvalidParameter { name: "selected_pairs", value: a as f64 })?;
        let pb = find_pos(b).ok_or(StatsError::InvalidParameter { name: "selected_pairs", value: b as f64 })?;
        if pa == pb {
            return Err(StatsError::InvalidParameter { name: "selected_pairs", value: a as f64 });
        }
        out.push((pa, pb));
    }
    Ok(out)
}

/// Validate that `spec.control_column` is compatible with `spec.method` and return the effective
/// zero-based control index when a many-to-one control-versus-all family is requested.
pub fn validate_multiplicity_control_spec(spec: &MultiplicitySpec) -> Result<Option<usize>, StatsError> {
    match spec.method {
        MultiplicityMethod::Dunnett { control_column } => {
            if let Some(extra) = spec.control_column
                && extra != control_column
            {
                return Err(StatsError::InvalidParameter { name: "control_column", value: extra as f64 });
            }
            Ok(Some(control_column))
        }
        other => match spec.control_column {
            Some(ctrl) if MultiplicitySpec::supports_control_column(other) => Ok(Some(ctrl)),
            Some(_) => Err(StatsError::IncompatibleAnalysisSpec {
                expected: "control-vs-all compatible multiplicity method (Dunnett, Bonferroni, Sidak, HolmSidak, DunnRankSum, FisherLsd, DunnettT3, TamhaneT2, or FDR)",
            }),
            None => Ok(None),
        },
    }
}

fn resolve_pair_indices_by_pos<F>(k: usize, family: MultiplicityFamilySelection<'_>, find_pos: F) -> Result<Vec<(usize, usize)>, StatsError>
where
    F: Fn(usize) -> Option<usize>,
{
    match family {
        MultiplicityFamilySelection::ControlVsAll(ctrl) => {
            let ctrl_pos = find_pos(ctrl).ok_or(StatsError::InvalidParameter { name: "control_column", value: ctrl as f64 })?;
            Ok((0..k).filter(|&i| i != ctrl_pos).map(|i| (i, ctrl_pos)).collect())
        }
        MultiplicityFamilySelection::SelectedPairs(pairs) => resolve_selected_pair_positions(pairs, find_pos),
        MultiplicityFamilySelection::AllPairs => {
            let mut pairs = Vec::with_capacity(k * k.saturating_sub(1) / 2);
            for i in 0..k {
                for j in (i + 1)..k {
                    pairs.push((i, j));
                }
            }
            Ok(pairs)
        }
    }
}

fn resolve_group_pair_indices(groups: &[GroupComparisonInput], family: MultiplicityFamilySelection<'_>) -> Result<Vec<(usize, usize)>, StatsError> {
    resolve_pair_indices_by_pos(groups.len(), family, |idx| groups.iter().position(|g| g.index == idx))
}

fn group_pair_detail(ga: &GroupComparisonInput, gb: &GroupComparisonInput, stats: ContrastDetailFields, threshold: f64) -> PairwiseComparisonDetail {
    PairwiseComparisonDetail::from_contrast(ga.index, gb.index, ga.label.clone(), gb.label.clone(), stats, threshold)
}

/// Compute pairwise comparisons across `groups` using pooled `mse` and `df_error` (for parametric
/// equal-variance tests) or group SDs (for `GamesHowell`, `DunnettT3`, `TamhaneT2`).
pub fn compare_groups_pairwise(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    spec: &MultiplicitySpec,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let family = validate_multiplicity_family_spec(spec)?;
    compare_groups_impl(
        groups,
        mse,
        df_error,
        CompareGroupsOpts {
            procedure: spec.method.into(),
            family,
            threshold: spec.threshold,
            ci_alpha: spec.threshold,
            report_ci: spec.report_confidence_intervals,
        },
    )
}

/// Compute pairwise comparisons across `groups` using `confidence` (`ci_alpha = 1 - confidence`)
/// to construct confidence intervals. Per CB-084, FWER and unadjusted procedures tie significance
/// `alpha` to `confidence.alpha()` while FDR procedures keep `spec.threshold` (`Q`).
pub fn compare_groups_pairwise_with_confidence(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    spec: &MultiplicitySpec,
    confidence: curvebook_math::ConfidenceLevel,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let family = validate_multiplicity_family_spec(spec)?;
    let sig_alpha = spec.effective_significance_alpha(confidence.alpha());
    compare_groups_impl(
        groups,
        mse,
        df_error,
        CompareGroupsOpts {
            procedure: spec.method.into(),
            family,
            threshold: sig_alpha,
            ci_alpha: confidence.alpha(),
            report_ci: spec.report_confidence_intervals,
        },
    )
}

/// Compute pairwise comparisons with explicit [`MultiplicityProcedure`].
///
/// Pooled-variance procedures (`None`, `FisherLsd`, `Bonferroni`, `Sidak`, Holm variants, and the
/// FDR procedures) start from Student *t* statistics `(mean_a - mean_b) / sqrt(MSE (1/n_a + 1/n_b))`
/// on `df_error` and then adjust the *p*-values. `FisherLsd` is the unadjusted least significant
/// difference of Fisher (1935); this routine does not itself gate it on a significant omnibus *F*.
/// Procedure-specific sources are cited on each comparison engine. Non-pairwise procedures
/// (`DunnRankSum`, `LinearTrend`) return `StatsError::InvalidParameter`; use [`compare_dunn_ranks`]
/// or [`linear_trend_test`](super::linear_trend_test) instead.
pub fn compare_groups_with_procedure(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    procedure: MultiplicityProcedure,
    threshold: f64,
    report_ci: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let family = match procedure {
        MultiplicityProcedure::Dunnett { control_column } => MultiplicityFamilySelection::ControlVsAll(control_column),
        _ => MultiplicityFamilySelection::AllPairs,
    };
    compare_groups_impl(groups, mse, df_error, CompareGroupsOpts { procedure, family, threshold, ci_alpha: threshold, report_ci })
}

/// Compute pairwise comparisons with explicit [`MultiplicityProcedure`], constructing confidence
/// intervals at `confidence` (`ci_alpha = confidence.alpha()`) while testing significance against
/// `threshold`.
pub fn compare_groups_with_confidence(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    procedure: MultiplicityProcedure,
    threshold: f64,
    report_ci: bool,
    confidence: curvebook_math::ConfidenceLevel,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let family = match procedure {
        MultiplicityProcedure::Dunnett { control_column } => MultiplicityFamilySelection::ControlVsAll(control_column),
        _ => MultiplicityFamilySelection::AllPairs,
    };
    compare_groups_impl(groups, mse, df_error, CompareGroupsOpts { procedure, family, threshold, ci_alpha: confidence.alpha(), report_ci })
}

#[derive(Clone, Copy)]
struct CompareGroupsOpts<'a> {
    procedure: MultiplicityProcedure,
    family: MultiplicityFamilySelection<'a>,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
}

fn compare_groups_impl(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    opts: CompareGroupsOpts<'_>,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let CompareGroupsOpts { procedure, family, threshold, ci_alpha, report_ci } = opts;
    let k = groups.len();
    if k < 2 {
        return Ok(Vec::new());
    }
    if !threshold.is_finite() || threshold <= 0.0 || threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: threshold });
    }
    if report_ci && (!ci_alpha.is_finite() || ci_alpha <= 0.0 || ci_alpha >= 1.0) {
        return Err(StatsError::InvalidParameter { name: "ci_alpha", value: ci_alpha });
    }
    let requires_group_variance =
        matches!(procedure, MultiplicityProcedure::GamesHowell | MultiplicityProcedure::TamhaneT2 | MultiplicityProcedure::DunnettT3);
    for g in groups {
        if !g.n.is_finite() || g.n <= 0.0 {
            return Err(StatsError::InvalidParameter { name: "group_n", value: g.n });
        }
        if requires_group_variance && g.n < 2.0 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let actual = g.n.floor().max(0.0) as usize;
            return Err(StatsError::InsufficientSampleSize { context: "unequal-variance pairwise comparison group", required: 2, actual });
        }
        if !g.mean.is_finite() {
            return Err(StatsError::InvalidParameter { name: "group_mean", value: g.mean });
        }
        if !g.sd.is_finite() || g.sd < 0.0 {
            return Err(StatsError::InvalidParameter { name: "group_sd", value: g.sd });
        }
    }
    if !matches!(
        procedure,
        MultiplicityProcedure::GamesHowell
            | MultiplicityProcedure::TamhaneT2
            | MultiplicityProcedure::DunnettT3
            | MultiplicityProcedure::DunnRankSum
            | MultiplicityProcedure::LinearTrend
    ) {
        if !mse.is_finite() || mse < 0.0 {
            return Err(StatsError::InvalidParameter { name: "mse", value: mse });
        }
        if !df_error.is_finite() || df_error <= 0.0 {
            return Err(StatsError::InvalidParameter { name: "df_error", value: df_error });
        }
    }
    match procedure {
        MultiplicityProcedure::Dunnett { control_column } => {
            if matches!(family, MultiplicityFamilySelection::SelectedPairs(_)) {
                return Err(StatsError::IncompatibleAnalysisSpec { expected: "control-vs-all Dunnett procedure without selected_pairs" });
            }
            compare_dunnett(groups, mse, df_error, control_column, threshold, ci_alpha, report_ci)
        }
        MultiplicityProcedure::TukeyKramer => {
            if !matches!(family, MultiplicityFamilySelection::AllPairs) {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "all-pairs Tukey-Kramer procedure without control_column or selected_pairs",
                });
            }
            compare_tukey_kramer(groups, mse, df_error, threshold, ci_alpha, report_ci)
        }
        MultiplicityProcedure::NewmanKeuls => {
            if !matches!(family, MultiplicityFamilySelection::AllPairs) {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "all-pairs Newman-Keuls procedure without control_column or selected_pairs",
                });
            }
            compare_newman_keuls(groups, mse, df_error, threshold)
        }
        MultiplicityProcedure::Duncan => {
            if !matches!(family, MultiplicityFamilySelection::AllPairs) {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "all-pairs Duncan multiple range procedure without control_column or selected_pairs",
                });
            }
            compare_duncan(groups, mse, df_error, threshold)
        }
        MultiplicityProcedure::Scheffe => compare_scheffe(groups, mse, df_error, family, threshold, ci_alpha, report_ci),
        MultiplicityProcedure::GamesHowell => {
            if !matches!(family, MultiplicityFamilySelection::AllPairs) {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "all-pairs Games-Howell procedure without control_column or selected_pairs",
                });
            }
            compare_games_howell(groups, threshold, ci_alpha, report_ci)
        }
        MultiplicityProcedure::TamhaneT2 => compare_tamhane_t2(groups, family, threshold, ci_alpha, report_ci),
        MultiplicityProcedure::DunnettT3 => compare_dunnett_t3(groups, family, threshold, ci_alpha, report_ci),
        MultiplicityProcedure::DunnRankSum => {
            Err(StatsError::InvalidParameter { name: "multiplicity_procedure_dunn_requires_kruskal_wallis", value: 0.0 })
        }
        MultiplicityProcedure::LinearTrend => {
            Err(StatsError::InvalidParameter { name: "multiplicity_procedure_linear_trend_requires_trend_test", value: 0.0 })
        }
        MultiplicityProcedure::None
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::FisherLsd
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => compare_pooled_or_fdr(groups, mse, df_error, opts),
    }
}

/// Degenerate zero-SE contrast statistic and *P* value (`(|diff| > 0) -> (Inf, 0)`, `0 -> (0, 1)`).
pub fn zero_se_stat_p(diff: f64, signed: bool) -> (f64, f64) {
    if diff != 0.0 {
        let stat = if signed { diff.signum() * f64::INFINITY } else { f64::INFINITY };
        (stat, 0.0)
    } else {
        (0.0, 1.0)
    }
}

/// Zero-SE contrast helper that snaps 1-ULP mean rounding dust to zero before calling [`zero_se_stat_p`].
#[inline]
fn zero_se_pair_stat_p(a: f64, b: f64, signed: bool) -> (f64, f64) {
    let eff_diff = if values_equal_within_rounding(a, b) { 0.0 } else { a - b };
    zero_se_stat_p(eff_diff, signed)
}

fn compare_pooled_or_fdr(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    opts: CompareGroupsOpts<'_>,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let CompareGroupsOpts { procedure, family, threshold, ci_alpha, report_ci } = opts;
    let pair_indices = resolve_group_pair_indices(groups, family)?;
    let m = pair_indices.len();
    if m == 0 {
        return Ok(Vec::new());
    }
    let mut raw_p = Vec::with_capacity(m);
    let mut entries = Vec::with_capacity(m);

    let per_comp_alpha = match procedure {
        MultiplicityProcedure::Bonferroni => Some(ci_alpha / (m as f64)),
        MultiplicityProcedure::Sidak => Some(sidak_per_comparison_alpha(ci_alpha, m as f64)),
        MultiplicityProcedure::None | MultiplicityProcedure::FisherLsd => Some(ci_alpha),
        _ => None,
    };
    let t_crit_opt = match (report_ci, per_comp_alpha) {
        (true, Some(a)) => Some(student_t_two_sided_isf(a.clamp_or_lo(1e-12, 0.9999), df_error)?),
        _ => None,
    };

    for (i, j) in pair_indices {
        let ga = &groups[i];
        let gb = &groups[j];
        let diff = ga.mean - gb.mean;
        let se = (mse * (1.0 / ga.n + 1.0 / gb.n)).max(0.0).sqrt();
        let (t_stat, p_val) = if se > 0.0 {
            let t = diff / se;
            (t, student_t_two_sided_p(t, df_error)?)
        } else {
            zero_se_pair_stat_p(ga.mean, gb.mean, true)
        };
        raw_p.push(p_val);
        let ci = if se > 0.0 { t_crit_opt.map(|tc| (diff - tc * se, diff + tc * se)) } else { None };
        entries.push((ga, gb, diff, se, t_stat, p_val, ci));
    }

    let (adj, is_fdr) = adjust_p_values(&raw_p, procedure, threshold);
    let out = entries
        .into_iter()
        .zip(adj)
        .map(|((ga, gb, mean_diff, se_diff, statistic, raw_p, ci), adjusted_p_or_q)| {
            group_pair_detail(
                ga,
                gb,
                ContrastDetailFields { mean_diff, se_diff, statistic, df: df_error, raw_p, adjusted_p_or_q, is_fdr_q: is_fdr, ci },
                threshold,
            )
        })
        .collect();
    Ok(out)
}

/// Scheffé (1953) simultaneous multiple comparisons across all linear contrasts among `k` group
/// means under pooled `mse` and `df_error`.
///
/// For any contrast pair `(i, j)` with pooled `SE = sqrt(MSE * (1/n_i + 1/n_j))` and
/// `t = (mean_i - mean_j) / SE`, Scheffé's adjusted *p*-value is
/// `P(F_{k-1, df_error} >= t^2 / (k - 1))` and the simultaneous `(1 - alpha)` confidence interval
/// is `(mean_i - mean_j) +/- sqrt((k - 1) * F_{alpha, k-1, df_error}) * SE` (Scheffé 1953; Hsu 1996).
fn compare_scheffe(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    family: MultiplicityFamilySelection<'_>,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let pair_indices = resolve_group_pair_indices(groups, family)?;
    if pair_indices.is_empty() {
        return Ok(Vec::new());
    }
    let df1 = (groups.len() - 1) as f64;
    let s_crit = if report_ci { Some((df1 * f_isf(ci_alpha.clamp_or_lo(1e-12, 0.9999), df1, df_error)?).max(0.0).sqrt()) } else { None };
    let mut out = Vec::with_capacity(pair_indices.len());
    for (i, j) in pair_indices {
        let ga = &groups[i];
        let gb = &groups[j];
        let diff = ga.mean - gb.mean;
        let se = (mse * (1.0 / ga.n + 1.0 / gb.n)).max(0.0).sqrt();
        let (t_stat, raw_p, adj_p) = if se > 0.0 {
            let t = diff / se;
            let rp = student_t_two_sided_p(t, df_error)?;
            let f_stat = (t * t) / df1;
            let ap = f_sf(f_stat, df1, df_error)?;
            (t, rp, ap)
        } else {
            let (stat, p) = zero_se_pair_stat_p(ga.mean, gb.mean, true);
            (stat, p, p)
        };
        let ci = if se > 0.0 { s_crit.map(|sc| (diff - sc * se, diff + sc * se)) } else { None };
        out.push(group_pair_detail(
            ga,
            gb,
            ContrastDetailFields {
                mean_diff: diff,
                se_diff: se,
                statistic: t_stat,
                df: df_error,
                raw_p,
                adjusted_p_or_q: adj_p,
                is_fdr_q: false,
                ci,
            },
            threshold,
        ));
    }
    Ok(out)
}

/// Tukey (1953) honestly-significant-difference comparisons with the Kramer (1956) unequal-`n`
/// standard error: `q = |mean_a - mean_b| / sqrt((MSE / 2) (1/n_a + 1/n_b))` referred to the
/// studentized range distribution with `k` means and `df_error` df.
fn compare_tukey_kramer(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let k = groups.len();
    let n_pairs = k * (k - 1) / 2;
    let mut cache = StudentizedRangeCache::new();
    let q_crit = if report_ci { Some(cache.isf(ci_alpha, k, df_error)?) } else { None };
    let mut active_indices = Vec::with_capacity(n_pairs);
    let mut qs = Vec::with_capacity(n_pairs);
    let mut staged = Vec::with_capacity(n_pairs);
    for i in 0..k {
        for j in (i + 1)..k {
            let ga = &groups[i];
            let gb = &groups[j];
            let diff = ga.mean - gb.mean;
            let se_tukey = (0.5 * mse * (1.0 / ga.n + 1.0 / gb.n)).max(0.0).sqrt();
            let se_diff = se_tukey * std::f64::consts::SQRT_2;
            let (q_stat, raw_p, fallback_p) = if se_tukey > 0.0 {
                let q = diff.abs() / se_tukey;
                let rp = student_t_two_sided_p(diff / se_diff, df_error)?;
                active_indices.push(staged.len());
                qs.push(q);
                (q, rp, rp)
            } else {
                let (stat, p) = zero_se_pair_stat_p(ga.mean, gb.mean, false);
                (stat, p, p)
            };
            staged.push((ga, gb, diff, se_tukey, se_diff, q_stat, raw_p, fallback_p));
        }
    }
    let batched_p = cache.sf_batch(&qs, k, df_error)?;
    for (&idx, &ap) in active_indices.iter().zip(batched_p.iter()) {
        staged[idx].7 = ap;
    }
    let out = staged
        .into_iter()
        .map(|(ga, gb, mean_diff, se_tukey, se_diff, statistic, raw_p, adjusted_p_or_q)| {
            let ci = if se_tukey > 0.0 { q_crit.map(|qc| (mean_diff - qc * se_tukey, mean_diff + qc * se_tukey)) } else { None };
            group_pair_detail(
                ga,
                gb,
                ContrastDetailFields { mean_diff, se_diff, statistic, df: df_error, raw_p, adjusted_p_or_q, is_fdr_q: false, ci },
                threshold,
            )
        })
        .collect();
    Ok(out)
}

/// Transform a Studentized range upper-tail probability `p_range = P(Q_{span, df} >= q)` into
/// Duncan's (1955) nominal significance level corresponding to protection level
/// `alpha_p = 1 - (1 - alpha)^(span - 1)`:
/// `p_duncan = 1 - (1 - p_range)^(1 / (span - 1))`.
///
/// Satisfies `p_duncan <= alpha` if and only if `p_range <= 1 - (1 - alpha)^(span - 1)` for every
/// `alpha in (0, 1)` and `span >= 2`.
#[must_use]
pub fn duncan_range_adjusted_p(p_range: f64, span: usize) -> f64 {
    if !p_range.is_finite() {
        return f64::NAN;
    }
    let clamped = p_range.clamp_or_lo(0.0, 1.0);
    if span <= 2 || clamped == 0.0 || clamped == 1.0 {
        return clamped;
    }
    let exp = 1.0 / ((span - 1) as f64);
    (-((-clamped).ln_1p() * exp).exp_m1()).clamp_or_lo(0.0, 1.0)
}

/// Shared step-down Studentized multiple-range engine for Student–Newman–Keuls (Newman 1939;
/// Keuls 1952) and Duncan's (1955) new multiple range test, with Kramer (1956) unequal-`n`
/// standard errors.
///
/// Each pair of means spanning `p = hi - lo + 1` ordered means is referred to the Studentized
/// range distribution with `p` means and `df_error` df (applying Duncan's protection-level map
/// `1 - (1 - P(Q_{p, df} >= q))^(1 / (p - 1))` when `use_duncan` is true), with step-down
/// superset monotonicity enforced (`adj_p[lo][hi] = max(raw_p[lo][hi], adj_p[lo-1][hi],
/// adj_p[lo][hi+1])`). Neither procedure reports simultaneous confidence intervals or strongly
/// controls FWER for `k > 3` (Hsu 1996).
fn compare_multiple_range(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    threshold: f64,
    use_duncan: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let k = groups.len();
    let mut sorted_idx: Vec<usize> = (0..k).collect();
    sorted_idx.sort_by(|&a, &b| groups[a].mean.total_cmp(&groups[b].mean));

    let mut cache = StudentizedRangeCache::new();
    let mut p_mat = vec![vec![1.0_f64; k]; k];
    for span in (2..=k).rev() {
        let count = k - span + 1;
        let mut row_raw_p = vec![0.0_f64; count];
        let mut active_lo = Vec::with_capacity(count);
        let mut qs = Vec::with_capacity(count);
        for lo in 0..count {
            let hi = lo + span - 1;
            let ga = &groups[sorted_idx[lo]];
            let gb = &groups[sorted_idx[hi]];
            let diff_span = gb.mean - ga.mean;
            let se_q = (0.5 * mse * (1.0 / ga.n + 1.0 / gb.n)).max(0.0).sqrt();
            if se_q > 0.0 {
                active_lo.push(lo);
                qs.push(diff_span.abs() / se_q);
            } else {
                row_raw_p[lo] = zero_se_pair_stat_p(gb.mean, ga.mean, false).1;
            }
        }
        let batched_p = cache.sf_batch(&qs, span, df_error)?;
        for (&lo, &p_val) in active_lo.iter().zip(batched_p.iter()) {
            row_raw_p[lo] = if use_duncan { duncan_range_adjusted_p(p_val, span) } else { p_val };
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

    let mut pos_of = vec![0_usize; k];
    for (pos, &orig) in sorted_idx.iter().enumerate() {
        pos_of[orig] = pos;
    }

    let mut out = Vec::with_capacity(k * (k - 1) / 2);
    for i in 0..k {
        for j in (i + 1)..k {
            let ga = &groups[i];
            let gb = &groups[j];
            let diff = ga.mean - gb.mean;
            let se_q = (0.5 * mse * (1.0 / ga.n + 1.0 / gb.n)).max(0.0).sqrt();
            let (q_stat, raw_p) = if se_q > 0.0 {
                let q = diff.abs() / se_q;
                (q, studentized_range_sf(q, 2, df_error)?)
            } else {
                zero_se_pair_stat_p(ga.mean, gb.mean, false)
            };
            let (p_lo, p_hi) = (pos_of[i].min(pos_of[j]), pos_of[i].max(pos_of[j]));
            out.push(group_pair_detail(
                ga,
                gb,
                ContrastDetailFields {
                    mean_diff: diff,
                    se_diff: se_q * std::f64::consts::SQRT_2,
                    statistic: q_stat,
                    df: df_error,
                    raw_p,
                    adjusted_p_or_q: p_mat[p_lo][p_hi],
                    is_fdr_q: false,
                    ci: None,
                },
                threshold,
            ));
        }
    }
    Ok(out)
}

/// Student–Newman–Keuls multiple-range comparisons (Newman 1939; Keuls 1952), with Kramer (1956)
/// unequal-`n` standard errors.
fn compare_newman_keuls(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    threshold: f64,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    compare_multiple_range(groups, mse, df_error, threshold, false)
}

/// Duncan's (1955) new multiple range test with Kramer (1956) unequal-`n` standard errors.
fn compare_duncan(groups: &[GroupComparisonInput], mse: f64, df_error: f64, threshold: f64) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    compare_multiple_range(groups, mse, df_error, threshold, true)
}

/// Dunnett (1955) many-to-one comparisons of each treatment against a control: pooled-variance
/// *t* statistics referred to the exact multivariate *t* distribution with correlations
/// `rho_ij = lambda_i lambda_j`, `lambda_i = sqrt(n_i / (n_i + n_0))` (unequal `n` supported).
/// Returns `StatsError::InvalidParameter` when `control_column` matches no group.
fn compare_dunnett(
    groups: &[GroupComparisonInput],
    mse: f64,
    df_error: f64,
    control_column: usize,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let ctrl_pos = groups
        .iter()
        .position(|g| g.index == control_column)
        .ok_or(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })?;
    let ctrl = &groups[ctrl_pos];
    let treatments: Vec<&GroupComparisonInput> = groups.iter().enumerate().filter(|&(i, _)| i != ctrl_pos).map(|(_, g)| g).collect();
    if treatments.is_empty() {
        return Ok(Vec::new());
    }
    let treat_sizes: Vec<f64> = treatments.iter().map(|g| g.n).collect();
    let loadings = dunnett_loadings_from_sizes(ctrl.n, &treat_sizes)?;
    let d_crit = if report_ci { Some(dunnett_two_sided_crit_loadings(ci_alpha, df_error, &loadings)?) } else { None };

    let mut out = Vec::with_capacity(treatments.len());
    for tr in treatments {
        let diff = tr.mean - ctrl.mean;
        let se = (mse * (1.0 / tr.n + 1.0 / ctrl.n)).max(0.0).sqrt();
        let (t_stat, raw_p, adj_p) = if se > 0.0 {
            let t = diff / se;
            let rp = student_t_two_sided_p(t, df_error)?;
            // Exact Dunnett multivariate-t p-value for this comparison against all m loadings.
            let ap = if loadings.len() == 1 { rp } else { dunnett_two_sided_p_loadings(t.abs(), df_error, &loadings)? };
            (t, rp, ap)
        } else {
            let (stat, p) = zero_se_pair_stat_p(tr.mean, ctrl.mean, true);
            (stat, p, p)
        };
        let ci = if se > 0.0 { d_crit.map(|dc| (diff - dc * se, diff + dc * se)) } else { None };
        out.push(group_pair_detail(
            tr,
            ctrl,
            ContrastDetailFields {
                mean_diff: diff,
                se_diff: se,
                statistic: t_stat,
                df: df_error,
                raw_p,
                adjusted_p_or_q: adj_p,
                is_fdr_q: false,
                ci,
            },
            threshold,
        ));
    }
    Ok(out)
}

/// Welch standard error `sqrt(s_a^2/n_a + s_b^2/n_b)` and Welch–Satterthwaite df for one pair,
/// as used by the Games & Howell (1976), Tamhane (1979) T2 and Dunnett (1980) T3 procedures.
///
/// Scales group standard deviations by `s_max = max(s_a, s_b)` (and variance terms by their
/// maximum) before squaring so neither `se` nor `df` can overflow or underflow to `NaN` across
/// the full finite `f64` range. Returns `(NaN, NaN)` if either group has `n <= 1.0` or invalid SD.
pub fn welch_pair_se_df(ga: &GroupComparisonInput, gb: &GroupComparisonInput) -> (f64, f64) {
    if !ga.n.is_finite() || !gb.n.is_finite() || ga.n <= 1.0 || gb.n <= 1.0 || !ga.sd.is_finite() || !gb.sd.is_finite() || ga.sd < 0.0 || gb.sd < 0.0
    {
        return (f64::NAN, f64::NAN);
    }
    match welch_se_and_df_from_sds(ga.sd, ga.n, gb.sd, gb.n) {
        Some((se, df)) => (se, df.max(1.0)),
        None => (0.0, (ga.n + gb.n - 2.0).max(1.0)),
    }
}

/// Games & Howell (1976) unequal-variance pairwise comparisons: per-pair Welch standard error and
/// df, with `q = |diff| / (SE / sqrt(2))` referred to the studentized range with `k` means.
fn compare_games_howell(
    groups: &[GroupComparisonInput],
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let k = groups.len();
    let n_pairs = k * (k - 1) / 2;
    let mut cache = StudentizedRangeCache::new();
    let mut crit_by_df: BTreeMap<u64, f64> = BTreeMap::new();
    let mut out = Vec::with_capacity(n_pairs);
    for i in 0..k {
        for j in (i + 1)..k {
            let ga = &groups[i];
            let gb = &groups[j];
            let diff = ga.mean - gb.mean;
            let (se, df) = welch_pair_se_df(ga, gb);
            let se_q = se * std::f64::consts::FRAC_1_SQRT_2;
            let (q_stat, raw_p, adj_p) = if se_q > 0.0 {
                let q = diff.abs() / se_q;
                let rp = student_t_two_sided_p(diff / se, df)?;
                (q, rp, cache.sf(q, k, df)?)
            } else {
                let (stat, p) = zero_se_pair_stat_p(ga.mean, gb.mean, false);
                (stat, p, p)
            };
            let ci = if report_ci && se_q > 0.0 {
                let qc = match crit_by_df.entry(df.to_bits()) {
                    Entry::Occupied(e) => *e.get(),
                    Entry::Vacant(e) => *e.insert(cache.isf(ci_alpha, k, df)?),
                };
                Some((diff - qc * se_q, diff + qc * se_q))
            } else {
                None
            };
            out.push(group_pair_detail(
                ga,
                gb,
                ContrastDetailFields { mean_diff: diff, se_diff: se, statistic: q_stat, df, raw_p, adjusted_p_or_q: adj_p, is_fdr_q: false, ci },
                threshold,
            ));
        }
    }
    Ok(out)
}

/// Cancellation-free Šidák (1967) per-comparison significance level `1 - (1 - alpha)^(1/m)`.
#[inline]
fn sidak_per_comparison_alpha(alpha: f64, m: f64) -> f64 {
    if !alpha.is_finite() || !m.is_finite() || m <= 0.0 {
        return alpha;
    }
    if alpha <= 0.0 {
        return 0.0;
    }
    if alpha >= 1.0 {
        return 1.0;
    }
    -((-alpha).ln_1p() / m).exp_m1()
}

/// Tamhane (1979) T2 unequal-variance pairwise comparisons: per-pair Welch *t* tests with a Šidák
/// adjustment over the `m` comparisons (`m = k(k-1)/2` for all-pairs, `m = k - 1` when
/// `control_column` is specified, or `m = selected_pairs.len()` for planned comparisons;
/// Šidák-adjusted Welch critical values for CIs).
fn compare_tamhane_t2(
    groups: &[GroupComparisonInput],
    family: MultiplicityFamilySelection<'_>,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let pair_indices = resolve_group_pair_indices(groups, family)?;
    if pair_indices.is_empty() {
        return Ok(Vec::new());
    }
    let m = pair_indices.len() as f64;
    let alpha_sidak = sidak_per_comparison_alpha(ci_alpha, m);
    let mut out = Vec::with_capacity(pair_indices.len());
    for (i, j) in pair_indices {
        let ga = &groups[i];
        let gb = &groups[j];
        let diff = ga.mean - gb.mean;
        let (se, df) = welch_pair_se_df(ga, gb);
        let (t_stat, raw_p) = if se > 0.0 {
            let t = diff / se;
            (t, student_t_two_sided_p(t, df)?)
        } else {
            zero_se_pair_stat_p(ga.mean, gb.mean, true)
        };
        let adj_p = sidak_single(raw_p, m);
        let ci = if report_ci && se > 0.0 {
            let tc = student_t_two_sided_isf(alpha_sidak.clamp_or_lo(1e-12, 0.9999), df)?;
            Some((diff - tc * se, diff + tc * se))
        } else {
            None
        };
        out.push(group_pair_detail(
            ga,
            gb,
            ContrastDetailFields { mean_diff: diff, se_diff: se, statistic: t_stat, df, raw_p, adjusted_p_or_q: adj_p, is_fdr_q: false, ci },
            threshold,
        ));
    }
    Ok(out)
}

/// Studentized Maximum Modulus survival probability `P(max_{1..m} |T_l| > t)` with Welch df `nu`,
/// used for Dunnett's T3 unequal-variance pairwise comparisons.
///
/// Uses the identity between Studentized Maximum Modulus `M(m, nu)` and the maximum of `m`
/// independent 2-group Studentized ranges scaled by `1 / sqrt(2)`.
fn studentized_max_modulus_sf(cache: &mut StudentizedRangeCache, t_abs: f64, m: usize, df: f64) -> Result<f64, StatsError> {
    if t_abs <= 0.0 {
        return Ok(1.0);
    }
    Ok(cache.max_sf(std::f64::consts::SQRT_2 * t_abs, m.max(1), 2, df)?)
}

fn studentized_max_modulus_crit(cache: &mut StudentizedRangeCache, alpha: f64, m: usize, df: f64) -> Result<f64, StatsError> {
    Ok(cache.max_isf(alpha, m.max(1), 2, df)? * std::f64::consts::FRAC_1_SQRT_2)
}

/// Dunnett (1980) T3 unequal-variance pairwise comparisons: per-pair Welch *t* statistics referred
/// to the studentized maximum modulus with `m` comparisons (`m = k(k-1)/2` for all-pairs,
/// `m = k - 1` when `control_column` is specified, or `m = selected_pairs.len()` for planned
/// comparisons) and the pair's Welch df. `raw_p` reports the unadjusted two-sided Welch *t*
/// *p*-value on Welch df, and `adjusted_p_or_q` reports the Dunnett T3 adjusted *p*-value.
fn compare_dunnett_t3(
    groups: &[GroupComparisonInput],
    family: MultiplicityFamilySelection<'_>,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let pair_indices = resolve_group_pair_indices(groups, family)?;
    let m = pair_indices.len();
    if m == 0 {
        return Ok(Vec::new());
    }
    let mut cache = StudentizedRangeCache::new();
    let mut crit_by_df: BTreeMap<u64, f64> = BTreeMap::new();
    let mut out = Vec::with_capacity(m);
    for (i, j) in pair_indices {
        let ga = &groups[i];
        let gb = &groups[j];
        let diff = ga.mean - gb.mean;
        let (se, df) = welch_pair_se_df(ga, gb);
        let (t_stat, raw_p, adj_p) = if se > 0.0 {
            let t = diff / se;
            let rp = student_t_two_sided_p(t, df)?;
            let ap = if m == 1 { rp } else { studentized_max_modulus_sf(&mut cache, t.abs(), m, df)? };
            (t, rp, ap)
        } else {
            let (stat, p) = zero_se_pair_stat_p(ga.mean, gb.mean, true);
            (stat, p, p)
        };
        let ci = if report_ci && se > 0.0 {
            let crit = if m == 1 {
                student_t_two_sided_isf(ci_alpha.clamp_or_lo(1e-12, 0.9999), df)?
            } else {
                match crit_by_df.entry(df.to_bits()) {
                    Entry::Occupied(e) => *e.get(),
                    Entry::Vacant(e) => *e.insert(studentized_max_modulus_crit(&mut cache, ci_alpha, m, df)?),
                }
            };
            Some((diff - crit * se, diff + crit * se))
        } else {
            None
        };
        out.push(group_pair_detail(
            ga,
            gb,
            ContrastDetailFields { mean_diff: diff, se_diff: se, statistic: t_stat, df, raw_p, adjusted_p_or_q: adj_p, is_fdr_q: false, ci },
            threshold,
        ));
    }
    Ok(out)
}

/// Dunn's nonparametric rank-sum pairwise comparison with tie correction and configurable
/// post-adjustment (Bonferroni, Šídák, Holm, or BH/BY/BKY FDR; `DunnRankSum` and parametric FWER
/// defaults map to Dunn–Bonferroni or Šídák, while explicit `None` or `FisherLsd` stays unadjusted).
///
/// Dunn (1964): `z = (Rbar_i - Rbar_j) / sqrt([N(N+1)/12 - sum(t^3 - t) / (12(N - 1))] (1/n_i + 1/n_j))`
/// on mean ranks from the pooled ranking, with the Kruskal–Wallis tie correction as presented in
/// Zar (2010); Dunn's original proposal uses the Bonferroni adjustment (selected here by `DunnRankSum`).
pub fn compare_dunn_ranks(
    group_labels: &[(usize, String)],
    group_n: &[usize],
    mean_ranks: &[f64],
    total_n: usize,
    tie_sum_t3_minus_t: f64,
    spec: &MultiplicitySpec,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    compare_dunn_ranks_at_alpha(group_labels, group_n, mean_ranks, total_n, tie_sum_t3_minus_t, spec, spec.threshold)
}

/// Dunn's nonparametric rank-sum pairwise comparison tied to `confidence` for FWER/unadjusted
/// procedures and `spec.threshold` (`Q`) for FDR procedures (`CB-084`).
pub fn compare_dunn_ranks_with_confidence(
    group_labels: &[(usize, String)],
    group_n: &[usize],
    mean_ranks: &[f64],
    total_n: usize,
    tie_sum_t3_minus_t: f64,
    spec: &MultiplicitySpec,
    confidence: curvebook_math::ConfidenceLevel,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let sig_alpha = spec.effective_significance_alpha(confidence.alpha());
    compare_dunn_ranks_at_alpha(group_labels, group_n, mean_ranks, total_n, tie_sum_t3_minus_t, spec, sig_alpha)
}

fn compare_dunn_ranks_at_alpha(
    group_labels: &[(usize, String)],
    group_n: &[usize],
    mean_ranks: &[f64],
    total_n: usize,
    tie_sum_t3_minus_t: f64,
    spec: &MultiplicitySpec,
    sig_alpha: f64,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let k = group_labels.len();
    if k < 2 || total_n < 2 {
        return Ok(Vec::new());
    }
    if group_n.len() != k || mean_ranks.len() != k {
        return Err(StatsError::DimensionMismatch { expected: k, actual: group_n.len().min(mean_ranks.len()) });
    }
    if !spec.threshold.is_finite() || spec.threshold <= 0.0 || spec.threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: spec.threshold });
    }
    if !sig_alpha.is_finite() || sig_alpha <= 0.0 || sig_alpha >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: sig_alpha });
    }
    if !tie_sum_t3_minus_t.is_finite() || tie_sum_t3_minus_t < 0.0 {
        return Err(StatsError::InvalidParameter { name: "tie_sum_t3_minus_t", value: tie_sum_t3_minus_t });
    }
    for (&n_i, &mr) in group_n.iter().zip(mean_ranks.iter()) {
        if n_i == 0 {
            return Err(StatsError::InvalidParameter { name: "group_n", value: 0.0 });
        }
        if !mr.is_finite() {
            return Err(StatsError::InvalidParameter { name: "mean_rank", value: mr });
        }
    }
    let family = validate_multiplicity_family_spec(spec)?;
    let proc_req = MultiplicityProcedure::from(spec.method);
    let pair_indices = resolve_pair_indices_by_pos(k, family, |target| group_labels.iter().position(|(idx, _)| *idx == target))?;

    let nf = total_n as f64;
    let tie_factor = (nf * (nf + 1.0) / 12.0 - tie_sum_t3_minus_t / (12.0 * (nf - 1.0))).max(0.0);
    let m = pair_indices.len();
    let mut raw_p = Vec::with_capacity(m);
    let mut entries = Vec::with_capacity(m);

    for &(i, j) in &pair_indices {
        let ni = group_n[i] as f64;
        let nj = group_n[j] as f64;
        let diff = mean_ranks[i] - mean_ranks[j];
        let se = (tie_factor * (1.0 / ni + 1.0 / nj)).sqrt();
        let (z_stat, p_val) = if se > 0.0 {
            let z = diff / se;
            (z, norm_two_sided_p(z.abs()))
        } else {
            zero_se_pair_stat_p(mean_ranks[i], mean_ranks[j], true)
        };
        raw_p.push(p_val);
        entries.push((&group_labels[i], &group_labels[j], diff, se, z_stat, p_val));
    }

    let proc_eff = match proc_req {
        MultiplicityProcedure::None | MultiplicityProcedure::FisherLsd => MultiplicityProcedure::None,
        MultiplicityProcedure::DunnRankSum
        | MultiplicityProcedure::LinearTrend
        | MultiplicityProcedure::TukeyKramer
        | MultiplicityProcedure::NewmanKeuls
        | MultiplicityProcedure::Duncan
        | MultiplicityProcedure::Scheffe
        | MultiplicityProcedure::GamesHowell
        | MultiplicityProcedure::DunnettT3
        | MultiplicityProcedure::Dunnett { .. } => MultiplicityProcedure::Bonferroni,
        MultiplicityProcedure::TamhaneT2 => MultiplicityProcedure::Sidak,
        MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => proc_req,
    };
    let (adj, is_fdr) = adjust_p_values(&raw_p, proc_eff, sig_alpha);
    let out = entries
        .into_iter()
        .zip(adj)
        .map(|(((idx_a, lbl_a), (idx_b, lbl_b), mean_diff, se_diff, statistic, raw_p), adjusted_p_or_q)| {
            PairwiseComparisonDetail::from_contrast(
                *idx_a,
                *idx_b,
                lbl_a.clone(),
                lbl_b.clone(),
                ContrastDetailFields { mean_diff, se_diff, statistic, df: f64::INFINITY, raw_p, adjusted_p_or_q, is_fdr_q: is_fdr, ci: None },
                sig_alpha,
            )
        })
        .collect();
    Ok(out)
}
