//! Receiver Operating Characteristic (ROC) curve analysis: empirical ROC thresholds,
//! trapezoidal AUC, DeLong (1988) exact structural-components SE/CI and two-curve comparison
//! (correlated & uncorrelated), Hanley–McNeil SE, Newcombe (2006) score-type CI, Youden's *J*
//! optimal cutoff, PPV/NPV/LR+, and `ResultSheet` builders.
//!
//! References:
//! - DeLong, E. R., DeLong, D. M., & Clarke-Pearson, D. L. (1988). Comparing the areas under two
//!   or more correlated receiver operating characteristic curves: A nonparametric approach.
//!   *Biometrics*, 44(3), 837-845. `doi:10.2307/2531595`.
//! - Hanley, J. A., & McNeil, B. J. (1982). The meaning and use of the area under a receiver
//!   operating characteristic (ROC) curve. *Radiology*, 143(1), 29-36.
//!   `doi:10.1148/radiology.143.1.7063747`.
//! - Newcombe, R. G. (2006). Confidence intervals for an effect size measure based on the
//!   Mann–Whitney statistic. Part 2: Asymptotic methods and evaluation. *Statistics in Medicine*,
//!   25(4), 559-573. `doi:10.1002/sim.2324`.
//! - Sun, X., & Xu, W. (2014). Fast implementation of DeLong's algorithm for comparing the areas
//!   under correlated receiver operating characteristic curves. *IEEE Signal Processing Letters*,
//!   21(11), 1389-1393. `doi:10.1109/LSP.2014.2337313`.
//! - Youden, W. J. (1950). Index for rating diagnostic tests. *Cancer*, 3(1), 32-35.
//!   `doi:10.1002/1097-0142(1950)3:1<32::aid-cncr2820030106>3.0.co;2-3`.
//! - Ewald, B. (2006). Post hoc choice of cut points introduced bias to diagnostic research.
//!   *Journal of Clinical Epidemiology*, 59(8), 798-801. `doi:10.1016/j.jclinepi.2005.11.025`.
//! - Wilson, E. B. (1927). Probable inference, the law of succession, and statistical inference.
//!   *Journal of the American Statistical Association*, 22(158), 209-212. `doi:10.2307/2276774`.
//! - Chen, W., Samuelson, F. W., Gallas, B. D., Kang, L., Sahiner, B., & Petrick, N. (2013).
//!   On the assessment of the added value of new predictive biomarkers. *BMC Medical Research
//!   Methodology*, 13, 98. `doi:10.1186/1471-2288-13-98`.

pub use curvebook_doc::RocCiMethod;
#[path = "roc_oriented.rs"]
mod roc_oriented;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistStatus, CurveSamplePoint, DataSheet, FittedCurveOverlay, ResultSheet, ResultTabKind, RocSpec,
    TableArchetype, VariableRole,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{norm_two_sided_isf, norm_two_sided_p};
use curvebook_math::format_adaptive_scalar;
use curvebook_math::roots::{RootOptions, brent_root};
use serde::{Deserialize, Serialize};

use curvebook_stats_core::common::{
    append_ignored_text_checklist_and_footnote, build_tab, checklist_item, ci_cell, enforce_summary_mode_matrix, extract_numeric_columns,
    init_result_sheet, num_cell, opt_num_cell, p_cell_at_alpha, push_scalar, sanitize_result_sheet_floats, text_cell, try_resolve_selected_indices,
    unpaired_observation_accounting, validate_finite_slice, values_equal_within_rounding,
};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::exact_min_p;
use curvebook_stats_core::primitives::mann_whitney_two_sided_p;

// ============================================================================
// Typed Outputs
// ============================================================================

/// Single threshold operating point on an empirical ROC curve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RocOperatingPoint {
    /// Classification threshold `t` (observations with test score `>= t` are predicted positive; initial sentinel uses `max + 1`).
    pub cutoff: f64,
    /// True-positive fraction `TP / n_cases` in `[0, 1]`.
    pub sensitivity: f64,
    /// True-negative fraction `TN / n_controls` in `[0, 1]`.
    pub specificity: f64,
    /// False-positive fraction `1 - specificity = FP / n_controls` in `[0, 1]`.
    pub one_minus_specificity: f64,
    /// Youden's *J* index `sensitivity + specificity - 1` in `[-1, 1]` (Youden 1950).
    pub youden_j: f64,
    /// Positive predictive value `TP / (TP + FP)` in `[0, 1]` at the sample prevalence (`1.0` when `TP + FP == 0`).
    pub ppv: f64,
    /// Negative predictive value `TN / (TN + FN)` in `[0, 1]` at the sample prevalence (`1.0` when `TN + FN == 0`).
    pub npv: f64,
    /// Positive likelihood ratio `sensitivity / (1 - specificity)` (`None` when `specificity == 1.0`).
    pub likelihood_ratio_pos: Option<f64>,
    /// Negative likelihood ratio `(1 - sensitivity) / specificity` (`None` when `specificity == 0.0`).
    pub likelihood_ratio_neg: Option<f64>,
}

/// Statistical test used to compute `RocResult::p_value_vs_05` against $H_0: \text{AUC} = 0.5$.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RocPValueMethod {
    /// Two-sided normal *z*-test using the DeLong (1988) structural-components SE at the observed AUC.
    DeLongZTest,
    /// Two-sided normal *z*-test using the Hanley & McNeil (1982) SE at the observed AUC.
    HanleyMcNeilZTest,
    /// Two-sided Newcombe (2006) score test inverting the score variance at null $\text{AUC} = 0.5$.
    NewcombeScoreTest,
    /// Exact two-sided Mann–Whitney / Wilcoxon rank-sum permutation test (used for single-subject groups or degenerate zero-SE curves within the exact budget).
    ExactMannWhitneyRankTest,
    /// Tie-corrected asymptotic Mann–Whitney normal approximation (used for non-singleton zero-SE curves exceeding the exact permutation budget).
    AsymptoticMannWhitneyRankTest,
}

impl RocPValueMethod {
    /// Human-readable label identifying the significance test used for `P value (vs. 0.5)`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::DeLongZTest => "DeLong z-test",
            Self::HanleyMcNeilZTest => "Hanley-McNeil z-test",
            Self::NewcombeScoreTest => "Newcombe score test at AUC = 0.5",
            Self::ExactMannWhitneyRankTest => "Exact Mann-Whitney rank test",
            Self::AsymptoticMannWhitneyRankTest => "Asymptotic Mann-Whitney rank test",
        }
    }
}

/// Evaluation provenance of scores supplied to an ROC curve analysis (`SC-A1.10`, Chen et al. 2013).
///
/// Conventional DeLong (1988), Hanley–McNeil (1982), and Newcombe (2006) inference applies only to
/// independent external evaluation cohorts or pre-specified predictors not fit on the same
/// outcomes. Scores produced by fitting a model to the same outcomes (`ApparentInSample`) carry
/// optimism bias and omit inferential SE, CI, and `AUC = 0.5` *P*-values. Unspecified provenance
/// (`Unspecified`) suppresses inference conservatively rather than guessing validation from data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RocEvaluationProvenance {
    /// Provenance was not supplied; treat conservatively and omit inferential SE, CI, and *P*-value.
    #[default]
    Unspecified,
    /// Scores are fitted in-sample predictions evaluated on the same training outcomes that fit the model.
    ApparentInSample,
    /// Scores are independent/external evaluation scores (or fixed pre-specified predictors not fit on these outcomes).
    ExternalIndependent,
}

/// Typed `SP10.3` reason inferential ROC statistics (SE, CI, and *P*-value vs. 0.5) were omitted (`SC-A1.10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RocInferenceOmissionReason {
    /// Apparent in-sample evaluation on the training outcomes that fit the model (Chen et al. 2013).
    ApparentInSampleOptimism,
    /// Evaluation provenance was not specified; independence cannot be inferred from numeric scores.
    MissingProvenance,
    /// All canonicalized scores are equal (zero variance); inferential AUC variance is undefined.
    ConstantPredictions,
    /// Fewer than 2 observations in at least one group; nonparametric DeLong variance is undefined.
    InsufficientGroupSize,
    /// Complete separation (`AUC` is 0 or 1); nonparametric DeLong variance is zero.
    PerfectSeparation,
}

impl RocInferenceOmissionReason {
    /// Plain-language `SP10.3` explanation describing why inferential SE, CI, and *P*-value are omitted.
    #[must_use]
    pub const fn explanation(self) -> &'static str {
        match self {
            Self::ApparentInSampleOptimism => {
                "Apparent (in-sample) AUC — optimistic on training data; evaluate on independent data for valid inference (Chen et al., 2013). Inferential SE, CI, and AUC = 0.5 P-value are omitted."
            }
            Self::MissingProvenance => {
                "ROC evaluation provenance was not specified; inferential SE, CI, and AUC = 0.5 P-value are omitted rather than assuming external validation."
            }
            Self::ConstantPredictions => {
                "Undefined: zero variance in predicted probabilities (constant predictions). Inferential SE, CI, and AUC = 0.5 P-value are omitted."
            }
            Self::InsufficientGroupSize => {
                "Inferential SE, CI, and AUC = 0.5 P-value are omitted because fewer than 2 observations are present in at least one group."
            }
            Self::PerfectSeparation => "Perfect separation: nonparametric variance is zero. Inferential SE, CI, and AUC = 0.5 P-value are omitted.",
        }
    }
}

/// Provenance-aware ROC curve result that represents suppressed inference explicitly (`None` +
/// [`RocInferenceOmissionReason`]) rather than emitting invalid apparent CIs or Wilson fallbacks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RocCurveReport {
    /// Declared provenance of the evaluated scores.
    pub provenance: RocEvaluationProvenance,
    /// Number of reference negative (`control`) observations.
    pub n_controls: usize,
    /// Number of positive (`case`) observations.
    pub n_cases: usize,
    /// Empirical trapezoidal area under the ROC curve in `[0, 1]`.
    pub auc: f64,
    /// Standard error of `auc` (`None` when suppressed by provenance or degeneracy).
    pub se: Option<f64>,
    /// Two-sided confidence interval `(lower, upper)` in `[0, 1]` (`None` when suppressed).
    pub ci: Option<(f64, f64)>,
    /// Two-sided *P*-value testing `H0: AUC = 0.5` (`None` when suppressed).
    pub p_value_vs_05: Option<f64>,
    /// Significance test used for `p_value_vs_05` (`None` when suppressed).
    pub p_value_method: Option<RocPValueMethod>,
    /// Reason inferential SE, CI, and *P*-value were omitted (`None` when valid external inference is reported).
    pub inference_omission: Option<RocInferenceOmissionReason>,
    /// Operating point maximizing Youden's *J* index across candidate thresholds.
    pub optimal_cutoff: RocOperatingPoint,
    /// Full empirical staircase operating points ordered descending in `cutoff`.
    pub points: Vec<RocOperatingPoint>,
    /// DeLong (1988) structural placement vector `V_{10}` indexed over `cases`.
    pub delong_v10: Vec<f64>,
    /// DeLong (1988) structural placement vector `V_{01}` indexed over `controls`.
    pub delong_v01: Vec<f64>,
}

/// Complete ROC curve analysis for `cases` vs. `controls`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RocResult {
    /// Number of reference negative (`control`) observations.
    pub n_controls: usize,
    /// Number of positive (`case`) observations.
    pub n_cases: usize,
    /// Empirical trapezoidal area under the ROC curve in `[0, 1]` (equivalent to the Mann–Whitney *U* concordance statistic).
    pub auc: f64,
    /// Standard error of `auc` via DeLong, DeLong & Clarke-Pearson (1988), Hanley & McNeil (1982), or Newcombe (2006) as selected.
    pub se: f64,
    /// Two-sided confidence interval `(lower, upper)` in `[0, 1]` at configured `ConfidenceLevel`.
    pub ci: (f64, f64),
    /// Two-sided *P* value testing $H_0: \text{AUC} = 0.5$ via the test identified by `p_value_method`.
    pub p_value_vs_05: f64,
    /// Significance test used to compute `p_value_vs_05`.
    pub p_value_method: RocPValueMethod,
    /// Operating point maximizing Youden's *J* index (`sensitivity + specificity - 1`) across candidate thresholds.
    pub optimal_cutoff: RocOperatingPoint,
    /// Full empirical staircase operating points ordered descending in `cutoff` from `(0, 0)` to `(1, 1)`.
    pub points: Vec<RocOperatingPoint>,
    /// DeLong (1988) structural placement vector `V_{10}` indexed 1-to-1 over `cases` for paired curve comparison.
    pub delong_v10: Vec<f64>,
    /// DeLong (1988) structural placement vector `V_{01}` indexed 1-to-1 over `controls` for paired curve comparison.
    pub delong_v01: Vec<f64>,
}

/// DeLong two-curve AUC comparison result (DeLong, DeLong & Clarke-Pearson 1988).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RocComparisonResult {
    /// Trapezoidal AUC of the first ROC curve (`roc_a`) in `[0, 1]`.
    pub auc_a: f64,
    /// Trapezoidal AUC of the second ROC curve (`roc_b`) in `[0, 1]`.
    pub auc_b: f64,
    /// Signed difference `auc_a - auc_b` in `[-1, 1]`.
    pub auc_diff: f64,
    /// Standard error of `auc_a - auc_b` accounting for paired covariance when `correlated == true`, or pooled independent variance when `false`.
    pub se_diff: f64,
    /// Standard normal *z*-statistic `(auc_a - auc_b) / se_diff` (`0.0` when `se_diff == 0`).
    pub z_statistic: f64,
    /// Two-sided normal *P* value testing $H_0: \text{AUC}_A = \text{AUC}_B$.
    pub p_value: f64,
    /// True for correlated paired DeLong comparisons sharing identical case/control cohorts; false for independent unpaired comparison.
    pub correlated: bool,
}

// ============================================================================
// Core Empirical ROC & DeLong (1988) Structural Components
// ============================================================================

/// Newcombe (2006, Part 2, Method 5) symmetric variance multiplier
/// `K(theta) = 1 + n* * ((1 - theta) / (2 - theta) + theta / (1 + theta))`
/// with `n* = (n0 + n1) / 2 - 1`.
#[inline]
fn newcombe_k(theta: f64, n_star: f64) -> f64 {
    1.0 + n_star * ((1.0 - theta) / (2.0 - theta) + theta / (1.0 + theta))
}

/// Newcombe (2006, Part 2, Method 5) variance function
/// `V(theta) = theta * (1 - theta) / (n0 * n1) * K(theta)`.
#[inline]
fn newcombe_variance(theta: f64, n0: f64, n1: f64) -> f64 {
    let n_star = 0.5 * (n0 + n1) - 1.0;
    (theta * (1.0 - theta) / (n0 * n1)) * newcombe_k(theta, n_star)
}

/// Solve Newcombe (2006, Part 2, Method 5) score-type confidence interval
/// `(auc - theta)^2 = z^2 * V(theta)` on `[0, auc]` and `[auc, 1]` using Brent's method.
///
/// For `auc == 1.0` and `auc == 0.0`, the boundary factor `(1 - theta)` or `theta` is cancelled
/// analytically so the non-trivial endpoint is solved strictly inside `(0, 1)` without a Wilson
/// fallback.
fn newcombe_score_ci(auc: f64, n0: f64, n1: f64, z_crit: f64) -> Result<(f64, f64), StatsError> {
    let n_star = 0.5 * (n0 + n1) - 1.0;
    let c = (z_crit * z_crit) / (n0 * n1);
    let opts = RootOptions::default();

    if auc <= 0.0 {
        let hi = brent_root(|theta| theta - c * (1.0 - theta) * newcombe_k(theta, n_star), 0.0, 1.0, opts)?;
        return Ok((0.0, hi.clamp_or_lo(0.0, 1.0)));
    }
    if auc >= 1.0 {
        let lo = brent_root(|theta| (1.0 - theta) - c * theta * newcombe_k(theta, n_star), 0.0, 1.0, opts)?;
        return Ok((lo.clamp_or_lo(0.0, 1.0), 1.0));
    }

    let score_fn = |theta: f64| {
        let diff = auc - theta;
        diff * diff - c * theta * (1.0 - theta) * newcombe_k(theta, n_star)
    };
    let lo = brent_root(score_fn, 0.0, auc, opts)?;
    let hi = brent_root(score_fn, auc, 1.0, opts)?;
    Ok((lo.clamp_or_lo(0.0, 1.0), hi.clamp_or_lo(0.0, 1.0)))
}

/// Exact two-sided Mann–Whitney *U* / Wilcoxon rank-sum *P* value when one group has size 1
/// (`n0 == 1` or `n1 == 1`).
///
/// Under the conditional permutation null over all `N = n0 + n1` pooled observations, each
/// observation `y` has exact doubled midrank `2 * R(y) - 1 = a + b + 1` where `[a, b]` is its
/// 0-based sorted tie-group interval. Uses `O(N)` selection (`select_nth_unstable_by`) with zero
/// permutation table and handles arbitrary ties and any `N >= 2`.
fn exact_singleton_mw_p_value(controls: &[f64], cases: &[f64]) -> Result<f64, StatsError> {
    let n0 = controls.len();
    let n1 = cases.len();
    if n0 != 1 && n1 != 1 {
        return Err(StatsError::InvalidParameter { name: "singleton_group_size", value: n0.min(n1) as f64 });
    }
    let n = n0 + n1;
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "singleton ROC exact P value", required: 2, actual: n });
    }
    let normalize = |v: f64| if v == 0.0 { 0.0 } else { v };
    let single_raw = if n1 == 1 { cases.first() } else { controls.first() };
    let x_single = normalize(*single_raw.ok_or(StatsError::EmptyInput)?);
    let mut pooled: Vec<f64> = controls.iter().chain(cases.iter()).map(|&v| normalize(v)).collect();

    let count_tie_bounds = |vals: &[f64], pivot: f64| -> (usize, usize, usize) {
        let mut lt = 0_usize;
        let mut eq = 0_usize;
        for &v in vals {
            match v.total_cmp(&pivot) {
                std::cmp::Ordering::Less => lt += 1,
                std::cmp::Ordering::Equal => eq += 1,
                std::cmp::Ordering::Greater => {}
            }
        }
        (lt, eq, vals.len() - lt - eq)
    };

    let (lt_s, _, gt_s) = count_tie_bounds(&pooled, x_single);
    let target = lt_s.abs_diff(gt_s);
    if target == 0 {
        return Ok(1.0);
    }

    let t_lo = n - target;
    let k_lo = t_lo / 2;
    let (_, pivot_lo, _) = pooled.select_nth_unstable_by(k_lo, f64::total_cmp);
    let v_lo = *pivot_lo;
    let (a_lo, eq_lo, _) = count_tie_bounds(&pooled, v_lo);
    let lower_count = if 2 * a_lo + eq_lo <= t_lo { a_lo + eq_lo } else { a_lo };

    let t_hi = n + target;
    let k_hi = (t_hi - 1) / 2;
    let (_, pivot_hi, _) = pooled.select_nth_unstable_by(k_hi, f64::total_cmp);
    let v_hi = *pivot_hi;
    let (a_hi, eq_hi, gt_hi) = count_tie_bounds(&pooled, v_hi);
    let upper_count = if 2 * a_hi + eq_hi >= t_hi { gt_hi + eq_hi } else { gt_hi };

    let total_extreme = lower_count + upper_count;
    Ok(((total_extreme as f64) / (n as f64)).clamp_or_lo(0.0, 1.0))
}

/// Compute DeLong (1988) structural placement vectors `V_10` (indexed by original case order) and
/// `V_01` (indexed by original control order) in `O(n_0 + n_1)` time from pre-sorted ascending
/// `(value, original_index)` slices via midrank grouping (Sun & Xu 2014).
fn compute_delong_placements(cases_sorted: &[(f64, usize)], controls_sorted: &[(f64, usize)]) -> (Vec<f64>, Vec<f64>) {
    let n1 = cases_sorted.len();
    let n0 = controls_sorted.len();
    let n1f = n1 as f64;
    let n0f = n0 as f64;
    let mut v10 = vec![0.0_f64; n1];
    let mut v01 = vec![0.0_f64; n0];
    let mut ci = 0_usize;
    let mut ki = 0_usize;
    while ci < n1 || ki < n0 {
        let v = match (ci < n1, ki < n0) {
            (true, true) => cases_sorted[ci].0.min(controls_sorted[ki].0),
            (true, false) => cases_sorted[ci].0,
            (false, true) => controls_sorted[ki].0,
            (false, false) => break,
        };
        let ci_start = ci;
        while ci < n1 && cases_sorted[ci].0 == v {
            ci += 1;
        }
        let ki_start = ki;
        while ki < n0 && controls_sorted[ki].0 == v {
            ki += 1;
        }
        let c_eq = (ci - ci_start) as f64;
        let k_eq = (ki - ki_start) as f64;
        if ci > ci_start {
            let placement_case = (ki_start as f64 + 0.5 * k_eq) / n0f;
            for &(_, orig_i) in &cases_sorted[ci_start..ci] {
                v10[orig_i] = placement_case;
            }
        }
        if ki > ki_start {
            let placement_ctrl = ((n1 - ci) as f64 + 0.5 * c_eq) / n1f;
            for &(_, orig_j) in &controls_sorted[ki_start..ki] {
                v01[orig_j] = placement_ctrl;
            }
        }
    }
    (v10, v01)
}

/// Canonicalize sorted `(score, orig_index)` pairs across cases and controls so values equal
/// within floating-point rounding (`16 * f64::EPSILON * max(|a|, |b|)`) share a single exact
/// representative without telescoping across distinct scores.
fn canonicalize_roc_scores(cases_sorted: &mut [(f64, usize)], controls_sorted: &mut [(f64, usize)]) {
    let mut ci = 0_usize;
    let mut ki = 0_usize;
    let mut anchor: Option<f64> = None;
    while ci < cases_sorted.len() || ki < controls_sorted.len() {
        let take_case = match (ci < cases_sorted.len(), ki < controls_sorted.len()) {
            (true, true) => cases_sorted[ci].0 <= controls_sorted[ki].0,
            (true, false) => true,
            (false, true) => false,
            (false, false) => break,
        };
        let slot = if take_case {
            let s = &mut cases_sorted[ci].0;
            ci += 1;
            s
        } else {
            let s = &mut controls_sorted[ki].0;
            ki += 1;
            s
        };
        if let Some(a) = anchor {
            if values_equal_within_rounding(*slot, a) {
                *slot = a;
            } else {
                anchor = Some(*slot);
            }
        } else {
            anchor = Some(*slot);
        }
    }
}

struct EmpiricalRocBundle {
    controls_clean: Vec<f64>,
    cases_clean: Vec<f64>,
    all_constant: bool,
    points: Vec<RocOperatingPoint>,
    auc: f64,
    v10: Vec<f64>,
    v01: Vec<f64>,
    optimal_cutoff: RocOperatingPoint,
}

fn empirical_roc_and_placements(controls: &[f64], cases: &[f64]) -> Result<EmpiricalRocBundle, StatsError> {
    let n0 = controls.len();
    let n1 = cases.len();
    if n0 == 0 || n1 == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "ROC curve groups", required: 1, actual: n0.min(n1) });
    }
    validate_finite_slice(controls)?;
    validate_finite_slice(cases)?;
    let n0f = n0 as f64;
    let n1f = n1 as f64;

    // Sort cases and controls once in ascending order (normalizing -0.0 to 0.0 so IEEE == ties
    // are always contiguous), then compute both empirical ROC operating points and DeLong
    // structural components in O(N log N) total time (Sun & Xu 2014).
    let mut cases_sorted: Vec<(f64, usize)> = cases.iter().enumerate().map(|(i, &x)| (if x == 0.0 { 0.0 } else { x }, i)).collect();
    let mut controls_sorted: Vec<(f64, usize)> = controls.iter().enumerate().map(|(j, &y)| (if y == 0.0 { 0.0 } else { y }, j)).collect();
    cases_sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    controls_sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    canonicalize_roc_scores(&mut cases_sorted, &mut controls_sorted);
    let controls_clean: Vec<f64> = controls_sorted.iter().map(|&(v, _)| v).collect();
    let cases_clean: Vec<f64> = cases_sorted.iter().map(|&(v, _)| v).collect();
    let min_val = cases_sorted[0].0.min(controls_sorted[0].0);
    let max_val = cases_sorted[n1 - 1].0.max(controls_sorted[n0 - 1].0);
    let all_constant = min_val == max_val;

    let step = 1.0_f64.max(max_val.abs() * 1e-12);
    let sentinel = max_val + step;
    let sentinel_cutoff = if sentinel.is_finite() { sentinel } else { f64::MAX };
    let mut points = Vec::with_capacity(n0 + n1 + 1);
    points.push(RocOperatingPoint {
        cutoff: sentinel_cutoff,
        sensitivity: 0.0,
        specificity: 1.0,
        one_minus_specificity: 0.0,
        youden_j: 0.0,
        ppv: 1.0,
        npv: n0f / (n0f + n1f),
        likelihood_ratio_pos: None,
        likelihood_ratio_neg: Some(1.0),
    });

    // Descending two-pointer scan over sorted cases and controls so curve traces (0, 0) -> (1, 1).
    let mut ci = n1;
    let mut ki = n0;
    while ci > 0 || ki > 0 {
        let t = match (ci > 0, ki > 0) {
            (true, true) => cases_sorted[ci - 1].0.max(controls_sorted[ki - 1].0),
            (true, false) => cases_sorted[ci - 1].0,
            (false, true) => controls_sorted[ki - 1].0,
            (false, false) => break,
        };
        while ci > 0 && cases_sorted[ci - 1].0 == t {
            ci -= 1;
        }
        while ki > 0 && controls_sorted[ki - 1].0 == t {
            ki -= 1;
        }
        let tp = (n1 - ci) as f64;
        let fp = (n0 - ki) as f64;
        let tn = n0f - fp;
        let fn_cnt = n1f - tp;
        let sens = tp / n1f;
        let spec = tn / n0f;
        let fpr = 1.0 - spec;
        let ppv = if tp + fp > 0.0 { tp / (tp + fp) } else { 1.0 };
        let npv = if tn + fn_cnt > 0.0 { tn / (tn + fn_cnt) } else { 1.0 };
        let lr_pos = if fpr > 0.0 { Some(sens / fpr) } else { None };
        let lr_neg = if spec > 0.0 { Some((1.0 - sens) / spec) } else { None };
        points.push(RocOperatingPoint {
            cutoff: t,
            sensitivity: sens,
            specificity: spec,
            one_minus_specificity: fpr,
            youden_j: sens + spec - 1.0,
            ppv,
            npv,
            likelihood_ratio_pos: lr_pos,
            likelihood_ratio_neg: lr_neg,
        });
    }

    let mut auc = 0.0_f64;
    for w in points.windows(2) {
        let dx = w[1].one_minus_specificity - w[0].one_minus_specificity;
        let avg_y = 0.5 * (w[1].sensitivity + w[0].sensitivity);
        auc += dx * avg_y;
    }
    auc = if all_constant { 0.5 } else { auc.clamp_or_lo(0.0, 1.0) };
    let (v10, v01) = compute_delong_placements(&cases_sorted, &controls_sorted);
    let optimal_cutoff = points.iter().skip(1).max_by(|a, b| a.youden_j.total_cmp(&b.youden_j)).cloned().unwrap_or_else(|| points[0].clone());
    Ok(EmpiricalRocBundle { controls_clean, cases_clean, all_constant, points, auc, v10, v01, optimal_cutoff })
}

/// Compute a provenance-aware empirical ROC report (`SC-A1.10`, Chen et al. 2013).
///
/// Identical numeric scores produce different inferential outputs depending on `provenance`:
/// - [`RocEvaluationProvenance::ApparentInSample`]: reports apparent AUC and operating points,
///   omits SE/CI/`P`, and sets [`RocInferenceOmissionReason::ApparentInSampleOptimism`] (or
///   [`RocInferenceOmissionReason::ConstantPredictions`] when scores are constant).
/// - [`RocEvaluationProvenance::Unspecified`]: suppresses SE/CI/`P` conservatively with
///   [`RocInferenceOmissionReason::MissingProvenance`] (or `ConstantPredictions`).
/// - [`RocEvaluationProvenance::ExternalIndependent`]: omits SE/CI/`P` on constant predictions
///   (never emits a Wilson fallback or `[0.5, 0.5]`), and under `RocCiMethod::DeLong` also omits
///   SE/CI/`P` for `n < 2` or perfect separation (`AUC` in `{0, 1}`); otherwise delegates to
///   [`roc_curve_analysis`] for valid external inference.
pub fn roc_curve_analysis_with_provenance(
    controls: &[f64],
    cases: &[f64],
    ci_method: RocCiMethod,
    confidence: ConfidenceLevel,
    provenance: RocEvaluationProvenance,
) -> Result<RocCurveReport, StatsError> {
    let emp = empirical_roc_and_placements(controls, cases)?;
    let n_controls = controls.len();
    let n_cases = cases.len();
    let omit = |reason: RocInferenceOmissionReason| RocCurveReport {
        provenance,
        n_controls,
        n_cases,
        auc: emp.auc,
        se: None,
        ci: None,
        p_value_vs_05: None,
        p_value_method: None,
        inference_omission: Some(reason),
        optimal_cutoff: emp.optimal_cutoff.clone(),
        points: emp.points.clone(),
        delong_v10: emp.v10.clone(),
        delong_v01: emp.v01.clone(),
    };
    if emp.all_constant {
        return Ok(omit(RocInferenceOmissionReason::ConstantPredictions));
    }
    match provenance {
        RocEvaluationProvenance::ApparentInSample => return Ok(omit(RocInferenceOmissionReason::ApparentInSampleOptimism)),
        RocEvaluationProvenance::Unspecified => return Ok(omit(RocInferenceOmissionReason::MissingProvenance)),
        RocEvaluationProvenance::ExternalIndependent => {}
    }
    if matches!(ci_method, RocCiMethod::DeLong) {
        if n_controls < 2 || n_cases < 2 {
            return Ok(omit(RocInferenceOmissionReason::InsufficientGroupSize));
        }
        if emp.auc <= 0.0 || emp.auc >= 1.0 {
            return Ok(omit(RocInferenceOmissionReason::PerfectSeparation));
        }
    }
    let res = roc_curve_analysis(controls, cases, ci_method, confidence)?;
    if matches!(ci_method, RocCiMethod::DeLong) && (!res.se.is_finite() || res.se <= 0.0) {
        return Ok(omit(RocInferenceOmissionReason::PerfectSeparation));
    }
    Ok(RocCurveReport {
        provenance,
        n_controls: res.n_controls,
        n_cases: res.n_cases,
        auc: res.auc,
        se: Some(res.se),
        ci: Some(res.ci),
        p_value_vs_05: Some(res.p_value_vs_05),
        p_value_method: Some(res.p_value_method),
        inference_omission: None,
        optimal_cutoff: res.optimal_cutoff,
        points: res.points,
        delong_v10: res.delong_v10,
        delong_v01: res.delong_v01,
    })
}

/// Compute empirical ROC curve, trapezoidal AUC, DeLong (1988) exact SE/CI, Hanley–McNeil SE/CI,
/// or Newcombe (2006, Method 5) score-type CI, and optimal Youden *J* cutoff assuming higher test
/// values indicate `cases`.
///
/// DeLong's structural-components variance (`RocCiMethod::DeLong`) requires `controls.len() >= 2`
/// and `cases.len() >= 2` because the component sample variances divide by `n - 1` (DeLong et al.
/// 1988); single-subject groups return [`StatsError::InsufficientSampleSize`]. Under
/// `RocCiMethod::HanleyMcNeil`, single-subject groups use the Hanley & McNeil (1982) SE together
/// with a boundary-aware Wilson score CI and exact Mann–Whitney *U* rank-sum *P* value. Under
/// `RocCiMethod::Newcombe`, empty groups return [`StatsError::InsufficientSampleSize`] while
/// single-subject groups (`n0 == 1` or `n1 == 1`) and boundary AUCs (`0.0` or `1.0`) are supported
/// natively by the Newcombe (2006) score equation.
pub fn roc_curve_analysis(controls: &[f64], cases: &[f64], ci_method: RocCiMethod, confidence: ConfidenceLevel) -> Result<RocResult, StatsError> {
    let n0 = controls.len();
    let n1 = cases.len();
    if matches!(ci_method, RocCiMethod::DeLong) && (n0 < 2 || n1 < 2) {
        return Err(StatsError::InsufficientSampleSize { context: "DeLong ROC variance", required: 2, actual: n0.min(n1) });
    }
    let EmpiricalRocBundle { controls_clean, cases_clean, points, auc, v10, v01, optimal_cutoff, .. } =
        empirical_roc_and_placements(controls, cases)?;
    let n0f = n0 as f64;
    let n1f = n1 as f64;

    let se = match ci_method {
        RocCiMethod::DeLong => {
            let s10 = v10.iter().map(|&v| (v - auc).powi(2)).sum::<f64>() / ((n1 - 1) as f64);
            let s01 = v01.iter().map(|&v| (v - auc).powi(2)).sum::<f64>() / ((n0 - 1) as f64);
            ((s10 / n1f) + (s01 / n0f)).max(0.0).sqrt()
        }
        RocCiMethod::HanleyMcNeil => {
            let q1 = auc / (2.0 - auc);
            let q2 = (2.0 * auc * auc) / (1.0 + auc);
            let num = auc * (1.0 - auc) + (n1f - 1.0) * (q1 - auc * auc) + (n0f - 1.0) * (q2 - auc * auc);
            (num / (n1f * n0f)).max(0.0).sqrt()
        }
        RocCiMethod::Newcombe => newcombe_variance(auc, n0f, n1f).max(0.0).sqrt(),
    };

    let single_subject_group = n0 < 2 || n1 < 2;
    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let ci = if matches!(ci_method, RocCiMethod::Newcombe) {
        newcombe_score_ci(auc, n0f, n1f, z_crit)?
    } else if se > 0.0 && !single_subject_group {
        ((auc - z_crit * se).clamp_or_lo(0.0, 1.0), (auc + z_crit * se).clamp_or_lo(0.0, 1.0))
    } else {
        // Complete separation, degenerate zero-variance ROC curve, or n == 1 small-sample group:
        // avoid collapsing CI or invalid normal Wald on n == 1 by using a boundary-aware Wilson score interval.
        let n_eff = (n0.min(n1) as f64).max(1.0);
        let z2 = z_crit * z_crit;
        let denom = 1.0 + z2 / n_eff;
        let center = (auc + z2 / (2.0 * n_eff)) / denom;
        let half = (z_crit / denom) * ((auc * (1.0 - auc) / n_eff) + z2 / (4.0 * n_eff * n_eff)).sqrt();
        ((center - half).clamp_or_lo(0.0, 1.0), (center + half).clamp_or_lo(0.0, 1.0))
    };
    let (p_value_vs_05, p_value_method) = if single_subject_group {
        (exact_singleton_mw_p_value(&controls_clean, &cases_clean)?, RocPValueMethod::ExactMannWhitneyRankTest)
    } else if matches!(ci_method, RocCiMethod::Newcombe) {
        // Invert the same Newcombe (2006) score variance at null AUC = 0.5 so score CI and P-value agree.
        let se_05 = newcombe_variance(0.5, n0f, n1f).max(0.0).sqrt();
        let p = if (auc - 0.5).abs() <= 1e-12 || se_05 <= 0.0 { 1.0 } else { norm_two_sided_p((auc - 0.5) / se_05) };
        (p, RocPValueMethod::NewcombeScoreTest)
    } else if se > 0.0 {
        let method = match ci_method {
            RocCiMethod::DeLong => RocPValueMethod::DeLongZTest,
            RocCiMethod::HanleyMcNeil => RocPValueMethod::HanleyMcNeilZTest,
            RocCiMethod::Newcombe => RocPValueMethod::NewcombeScoreTest,
        };
        (norm_two_sided_p((auc - 0.5) / se), method)
    } else if (auc - 0.5).abs() <= 1e-12 {
        let first_val = controls_clean.first().copied().unwrap_or(0.0);
        let all_equal = controls_clean.iter().chain(cases_clean.iter()).all(|&v| v == first_val);
        let method =
            if all_equal || n0 + n1 <= 250 { RocPValueMethod::ExactMannWhitneyRankTest } else { RocPValueMethod::AsymptoticMannWhitneyRankTest };
        (1.0, method)
    } else {
        // Exact / tie-adjusted two-sided Mann-Whitney P against H0: AUC = 0.5 under separation.
        let (p_val, exact_p_used) = mann_whitney_two_sided_p(&controls_clean, &cases_clean)?;
        (p_val, if exact_p_used { RocPValueMethod::ExactMannWhitneyRankTest } else { RocPValueMethod::AsymptoticMannWhitneyRankTest })
    };

    Ok(RocResult {
        n_controls: n0,
        n_cases: n1,
        auc,
        se,
        ci,
        p_value_vs_05,
        p_value_method,
        optimal_cutoff,
        points,
        delong_v10: v10,
        delong_v01: v01,
    })
}

/// Compare two correlated ROC curves evaluated on the **same** controls and cases (DeLong, DeLong
/// & Clarke-Pearson 1988, *Biometrics* 44:837-845).
pub fn compare_roc_delong_paired(roc_a: &RocResult, roc_b: &RocResult) -> Result<RocComparisonResult, StatsError> {
    if roc_a.n_cases < 2 || roc_a.n_controls < 2 || roc_b.n_cases < 2 || roc_b.n_controls < 2 {
        return Err(StatsError::InsufficientSampleSize {
            context: "DeLong paired ROC comparison",
            required: 2,
            actual: roc_a.n_cases.min(roc_a.n_controls).min(roc_b.n_cases).min(roc_b.n_controls),
        });
    }
    if roc_a.n_cases != roc_b.n_cases {
        return Err(StatsError::DimensionMismatch { expected: roc_a.n_cases, actual: roc_b.n_cases });
    }
    if roc_a.n_controls != roc_b.n_controls {
        return Err(StatsError::DimensionMismatch { expected: roc_a.n_controls, actual: roc_b.n_controls });
    }
    if roc_a.delong_v10.len() != roc_a.n_cases {
        return Err(StatsError::DimensionMismatch { expected: roc_a.n_cases, actual: roc_a.delong_v10.len() });
    }
    if roc_b.delong_v10.len() != roc_b.n_cases {
        return Err(StatsError::DimensionMismatch { expected: roc_b.n_cases, actual: roc_b.delong_v10.len() });
    }
    if roc_a.delong_v01.len() != roc_a.n_controls {
        return Err(StatsError::DimensionMismatch { expected: roc_a.n_controls, actual: roc_a.delong_v01.len() });
    }
    if roc_b.delong_v01.len() != roc_b.n_controls {
        return Err(StatsError::DimensionMismatch { expected: roc_b.n_controls, actual: roc_b.delong_v01.len() });
    }
    if !roc_a.auc.is_finite() || !roc_b.auc.is_finite() {
        let bad = if !roc_a.auc.is_finite() { roc_a.auc } else { roc_b.auc };
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "roc_auc", value: bad }));
    }

    let n1 = roc_a.n_cases as f64;
    let n0 = roc_a.n_controls as f64;

    let mut cov10 = 0.0_f64;
    for i in 0..roc_a.n_cases {
        let va = *roc_a.delong_v10.get(i).ok_or(StatsError::DimensionMismatch { expected: roc_a.n_cases, actual: roc_a.delong_v10.len() })?;
        let vb = *roc_b.delong_v10.get(i).ok_or(StatsError::DimensionMismatch { expected: roc_b.n_cases, actual: roc_b.delong_v10.len() })?;
        if !va.is_finite() || !vb.is_finite() {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError {
                name: "delong_v10",
                value: if !va.is_finite() { va } else { vb },
            }));
        }
        let da = va - roc_a.auc;
        let db = vb - roc_b.auc;
        cov10 += (da - db) * (da - db);
    }
    cov10 /= n1 - 1.0;

    let mut cov01 = 0.0_f64;
    for j in 0..roc_a.n_controls {
        let va = *roc_a.delong_v01.get(j).ok_or(StatsError::DimensionMismatch { expected: roc_a.n_controls, actual: roc_a.delong_v01.len() })?;
        let vb = *roc_b.delong_v01.get(j).ok_or(StatsError::DimensionMismatch { expected: roc_b.n_controls, actual: roc_b.delong_v01.len() })?;
        if !va.is_finite() || !vb.is_finite() {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError {
                name: "delong_v01",
                value: if !va.is_finite() { va } else { vb },
            }));
        }
        let da = va - roc_a.auc;
        let db = vb - roc_b.auc;
        cov01 += (da - db) * (da - db);
    }
    cov01 /= n0 - 1.0;

    let se_diff = ((cov10 / n1) + (cov01 / n0)).max(0.0).sqrt();
    let auc_diff = roc_a.auc - roc_b.auc;
    let z = roc_z_statistic(auc_diff, se_diff);
    let p = norm_two_sided_p(z);

    Ok(RocComparisonResult { auc_a: roc_a.auc, auc_b: roc_b.auc, auc_diff, se_diff, z_statistic: z, p_value: p, correlated: true })
}

/// Wald `z = auc_diff / se_diff`; a zero SE yields `0` for a zero difference and `±Inf` (`p = 0`) otherwise.
fn roc_z_statistic(auc_diff: f64, se_diff: f64) -> f64 {
    if se_diff > 0.0 {
        auc_diff / se_diff
    } else if auc_diff.abs() <= 1e-15 {
        0.0
    } else {
        auc_diff.signum() * f64::INFINITY
    }
}

/// Compare two independent (unpaired) ROC curves using DeLong / Hanley–McNeil SEs.
#[must_use]
pub fn compare_roc_unpaired(roc_a: &RocResult, roc_b: &RocResult) -> RocComparisonResult {
    let se_diff = roc_a.se.hypot(roc_b.se);
    let auc_diff = roc_a.auc - roc_b.auc;
    let z = roc_z_statistic(auc_diff, se_diff);
    let p = norm_two_sided_p(z);
    RocComparisonResult { auc_a: roc_a.auc, auc_b: roc_b.auc, auc_diff, se_diff, z_statistic: z, p_value: p, correlated: false }
}

/// Confirmatory operating characteristics evaluated at a user-supplied pre-specified cutpoint
/// (`value >= cutpoint` classified as positive), with Wilson (1927) score confidence intervals (`SP3.2`, `R33.16`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RocPrespecifiedCutpointEval {
    /// Pre-specified classification threshold (`value >= cutpoint` classified as positive).
    pub cutpoint: f64,
    /// True positives (cases with `value >= cutpoint`).
    pub tp: usize,
    /// False negatives (cases with `value < cutpoint`).
    pub fn_count: usize,
    /// True negatives (controls with `value < cutpoint`).
    pub tn: usize,
    /// False positives (controls with `value >= cutpoint`).
    pub fp: usize,
    /// Observed sensitivity (`tp / n_cases`).
    pub sensitivity: f64,
    /// Wilson (1927) score confidence interval `(lower, upper)` for sensitivity.
    pub sensitivity_ci: (f64, f64),
    /// Observed specificity (`tn / n_controls`).
    pub specificity: f64,
    /// Wilson (1927) score confidence interval `(lower, upper)` for specificity.
    pub specificity_ci: (f64, f64),
    /// Youden's *J* index (`sensitivity + specificity - 1`) at the pre-specified cutpoint.
    pub youden_j: f64,
}

/// Evaluate confirmatory sensitivity, specificity, and Wilson (1927) score confidence intervals
/// at an externally pre-specified classification cutpoint (`value >= cutpoint` = positive; `SP3.2`).
pub fn evaluate_roc_prespecified_cutpoint(
    controls: &[f64],
    cases: &[f64],
    cutpoint: f64,
    confidence: ConfidenceLevel,
) -> Result<RocPrespecifiedCutpointEval, StatsError> {
    if !cutpoint.is_finite() {
        return Err(StatsError::InvalidParameter { name: "prespecified_cutpoint", value: cutpoint });
    }
    if controls.is_empty() || cases.is_empty() {
        return Err(StatsError::InsufficientSampleSize {
            context: "ROC pre-specified cutpoint",
            required: 1,
            actual: controls.len().min(cases.len()),
        });
    }
    validate_finite_slice(controls)?;
    validate_finite_slice(cases)?;
    let tp = cases.iter().filter(|&&v| v >= cutpoint).count();
    let fn_count = cases.len().saturating_sub(tp);
    let tn = controls.iter().filter(|&&v| v < cutpoint).count();
    let fp = controls.len().saturating_sub(tn);
    let sensitivity = tp as f64 / cases.len() as f64;
    let specificity = tn as f64 / controls.len() as f64;
    let sensitivity_ci = crate::categorical::wilson_score_ci(tp as u64, cases.len() as u64, confidence);
    let specificity_ci = crate::categorical::wilson_score_ci(tn as u64, controls.len() as u64, confidence);
    Ok(RocPrespecifiedCutpointEval {
        cutpoint,
        tp,
        fn_count,
        tn,
        fp,
        sensitivity,
        sensitivity_ci,
        specificity,
        specificity_ci,
        youden_j: sensitivity + specificity - 1.0,
    })
}

/// Minimum smaller-group size below or at which data-driven Youden *J* cutpoints carry a notable
/// in-sample optimism-bias note (Ewald, 2006; `SP3.2`, `R33.16`).
pub const ROC_YOUDEN_OPTIMISM_MIN_N: usize = 50;

// ============================================================================
// ResultSheet Builder
// ============================================================================

/// Execute a [`RocSpec`] against a 2-column `Column` or `MultipleVariables` [`DataSheet`]
/// (column 0 = Controls / Negatives, column 1 = Cases / Positives).
pub fn run_roc_analysis(sheet: &DataSheet, spec: &AnalysisSpec, roc_spec: &RocSpec) -> Result<ResultSheet, StatsError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::RocCurve(*roc_spec))?;
    let mut out = init_result_sheet(spec)?;
    let confidence = spec.confidence_level;
    let p_fmt = spec.p_value_format;

    let cols = match &sheet.archetype {
        TableArchetype::Column(_) => {
            let extracted = extract_numeric_columns(sheet, &spec.selected_data_sets)?;
            if !spec.selected_data_sets.is_empty() && extracted.len() != 2 {
                return Err(StatsError::InvalidParameter { name: "selected_data_sets", value: extracted.len() as f64 });
            }
            extracted
        }
        TableArchetype::MultipleVariables(mv) => {
            let indices = try_resolve_selected_indices(&spec.selected_data_sets, mv.variables.len())?;
            let numeric_indices: Vec<usize> =
                indices.into_iter().filter(|&i| !matches!(mv.variables[i].role, VariableRole::Categorical | VariableRole::Label)).collect();
            if !spec.selected_data_sets.is_empty() && numeric_indices.len() != 2 {
                return Err(StatsError::InvalidParameter { name: "selected_data_sets", value: numeric_indices.len() as f64 });
            }
            if numeric_indices.len() < 2 {
                return Err(StatsError::InsufficientSampleSize { context: "ROC groups", required: 2, actual: numeric_indices.len() });
            }
            extract_numeric_columns(sheet, &numeric_indices[..2])?
        }
        other => return Err(StatsError::IncompatibleTable { analysis: "ROC curve", actual: other.kind() }),
    };
    if cols.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "ROC groups", required: 2, actual: cols.len() });
    }
    let controls = &cols[0];
    let cases = &cols[1];
    let lower_is_pos = matches!(roc_spec.abnormal_direction, curvebook_doc::RocAbnormalDirection::LowerIsPositive);
    let roc_oriented::OrientedRocOutcome { auc, n_controls, n_cases, optimal_cutoff, points, infer, omit_reason, prespecified_eval } =
        roc_oriented::eval_oriented_roc(&controls.values, &cases.values, roc_spec, confidence)?;

    push_scalar(&mut out, "Area under ROC curve (AUC)", None, auc);
    if let Some(inf) = &infer {
        push_scalar(&mut out, "AUC Std. Error", None, inf.se);
        push_scalar(&mut out, "P value (vs. 0.5)", None, inf.p_val);
    }
    if let Some(ev) = prespecified_eval {
        push_scalar(&mut out, "Pre-specified cutpoint", None, ev.cutpoint);
        push_scalar(&mut out, "Pre-specified sensitivity", None, ev.sensitivity);
        push_scalar(&mut out, "Pre-specified specificity", None, ev.specificity);
    }
    push_scalar(&mut out, "Optimal cutoff (Youden J)", None, optimal_cutoff.cutoff);
    push_scalar(&mut out, "Max Youden J", None, optimal_cutoff.youden_j);

    let wilson_ci_fallback =
        infer.as_ref().is_some_and(|i| !matches!(roc_spec.ci_method, RocCiMethod::Newcombe) && (n_controls < 2 || n_cases < 2 || i.se <= 0.0));
    let ci_method_label = if let Some(reason) = omit_reason {
        reason
    } else if wilson_ci_fallback {
        "Wilson score"
    } else {
        match roc_spec.ci_method {
            RocCiMethod::DeLong => "DeLong (1988)",
            RocCiMethod::HanleyMcNeil => "Hanley-McNeil (1982)",
            RocCiMethod::Newcombe => "Newcombe (2006) score",
        }
    };
    let dir_note = if lower_is_pos { "lower values indicate positive/abnormal" } else { "higher values indicate positive/abnormal" };
    let (se_cell, ci_bounds_cell, p_val_cell, p_label) = match &infer {
        Some(i) => (num_cell(i.se), ci_cell(i.ci.0, i.ci.1), p_cell_at_alpha(i.p_val, p_fmt, confidence.alpha()), i.p_method.label()),
        None => {
            let r = omit_reason.unwrap_or("Undefined: inference omitted");
            (text_cell(r), text_cell(r), text_cell(r), "Omitted")
        }
    };
    let summary_headers = vec![
        String::from("AUC"),
        String::from("SE"),
        format!("{}% CI", confidence.percent()),
        String::from("P value (vs. 0.5)"),
        String::from("Optimal cutoff (Youden J, exploratory)"),
        String::from("Sensitivity (exploratory)"),
        String::from("Specificity (exploratory)"),
        String::from("Youden J (exploratory)"),
        String::from("CI method"),
        String::from("P-value method"),
    ];
    let summary_row = vec![
        num_cell(auc),
        se_cell,
        ci_bounds_cell,
        p_val_cell,
        num_cell(optimal_cutoff.cutoff),
        num_cell(optimal_cutoff.sensitivity),
        num_cell(optimal_cutoff.specificity),
        num_cell(optimal_cutoff.youden_j),
        text_cell(ci_method_label),
        text_cell(p_label),
    ];
    let mut summary_tab = build_tab(
        "roc-summary",
        "ROC curve summary",
        ResultTabKind::MainSummary,
        summary_headers,
        vec![format!("{} vs. {}", cases.label, controls.label)],
        vec![summary_row],
    );
    summary_tab.footnotes.push(format!("CI estimator: {ci_method_label}; P value (vs. 0.5): {p_label}; prespecified direction: {dir_note}."));
    if infer.is_some() {
        summary_tab.footnotes.push(String::from(
            "Inferential SE, CI, and P value assume scores come from independent or external observations not fitted to these outcomes.",
        ));
    }
    if let Some(inf) = &infer
        && inf.p_method == RocPValueMethod::ExactMannWhitneyRankTest
        && let Some(p_min) = exact_min_p::exact_min_p_mann_whitney(n_controls, n_cases, curvebook_doc::analysis::AlternativeHypothesis::TwoSided)
        && let Some((footnote, item)) = exact_min_p::build_unreachable_alpha_note(p_min, confidence.alpha())
    {
        summary_tab.footnotes.push(footnote);
        out.checklist.push(item);
    }
    let min_group_n = n_controls.min(n_cases);
    if min_group_n <= ROC_YOUDEN_OPTIMISM_MIN_N {
        summary_tab.footnotes.push(format!(
            "Optimal cutoff (Youden J) is data-driven (exploratory / post-selection); with min(n_cases, n_controls) = {min_group_n} <= {ROC_YOUDEN_OPTIMISM_MIN_N}, in-sample sensitivity and specificity are subject to optimism bias (Ewald 2006)."
        ));
    } else {
        summary_tab.footnotes.push(String::from(
            "Optimal cutoff (Youden J) is data-driven (exploratory / post-selection); validate externally or evaluate a pre-specified cutpoint for confirmatory accuracy.",
        ));
    }
    out.tabs.push(summary_tab);
    if let Some(ev) = prespecified_eval {
        let pct = confidence.percent();
        let mut pre_tab = build_tab(
            "roc-prespecified-cutpoint",
            "Pre-specified cutpoint performance",
            ResultTabKind::MainSummary,
            vec![
                format!("Cutpoint ({} positive)", if lower_is_pos { "<=" } else { ">=" }),
                String::from("Sensitivity"),
                format!("Sensitivity {pct}% CI (Wilson)"),
                String::from("Specificity"),
                format!("Specificity {pct}% CI (Wilson)"),
                String::from("Youden J"),
                String::from("TP / Cases"),
                String::from("TN / Controls"),
            ],
            vec![format!("{} vs. {}", cases.label, controls.label)],
            vec![vec![
                num_cell(ev.cutpoint),
                num_cell(ev.sensitivity),
                ci_cell(ev.sensitivity_ci.0, ev.sensitivity_ci.1),
                num_cell(ev.specificity),
                ci_cell(ev.specificity_ci.0, ev.specificity_ci.1),
                num_cell(ev.youden_j),
                text_cell(format!("{} / {}", ev.tp, n_cases)),
                text_cell(format!("{} / {}", ev.tn, n_controls)),
            ]],
        );
        pre_tab.footnotes.push(format!(
            "Confirmatory classification at pre-specified cutpoint {} {}; sensitivity and specificity confidence intervals use Wilson (1927) score bounds.",
            if lower_is_pos { "<=" } else { ">=" },
            ev.cutpoint
        ));
        out.tabs.push(pre_tab);
    }
    out.p_value_method = infer.as_ref().map(|i| match i.p_method {
        RocPValueMethod::DeLongZTest => curvebook_doc::RuntimePValueMethod::DeLongZ,
        RocPValueMethod::HanleyMcNeilZTest => curvebook_doc::RuntimePValueMethod::HanleyMcNeilZ,
        RocPValueMethod::NewcombeScoreTest => curvebook_doc::RuntimePValueMethod::NewcombeScore,
        RocPValueMethod::ExactMannWhitneyRankTest => curvebook_doc::RuntimePValueMethod::ExactMannWhitneyRank,
        RocPValueMethod::AsymptoticMannWhitneyRankTest => curvebook_doc::RuntimePValueMethod::AsymptoticMannWhitneyRank,
    });

    let coord_headers = vec![
        String::from("Cutoff"),
        String::from("Sensitivity"),
        String::from("Specificity"),
        String::from("1 - Specificity"),
        String::from("Youden J"),
        String::from("PPV"),
        String::from("NPV"),
        String::from("LR+"),
    ];
    let mut coord_labels = Vec::with_capacity(points.len());
    let mut coord_rows = Vec::with_capacity(points.len());
    let mut curve_pts = Vec::with_capacity(points.len());
    for (idx, pt) in points.iter().enumerate() {
        coord_labels.push(format!("Pt {}", idx + 1));
        coord_rows.push(vec![
            num_cell(pt.cutoff),
            num_cell(pt.sensitivity),
            num_cell(pt.specificity),
            num_cell(pt.one_minus_specificity),
            num_cell(pt.youden_j),
            num_cell(pt.ppv),
            num_cell(pt.npv),
            opt_num_cell(pt.likelihood_ratio_pos),
        ]);
        curve_pts.push(CurveSamplePoint {
            x: pt.one_minus_specificity,
            y: pt.sensitivity,
            ci_lower: None,
            ci_upper: None,
            pred_lower: None,
            pred_upper: None,
        });
    }
    out.tabs.push(build_tab(
        "roc-coordinates",
        "Sensitivity & specificity by cutoff",
        ResultTabKind::CurveCoordinates,
        coord_headers,
        coord_labels,
        coord_rows,
    ));
    out.fitted_curves.push(FittedCurveOverlay {
        data_set_index: cases.index,
        equation_id: String::from("ROC"),
        converged: true,
        ambiguous: false,
        points: curve_pts,
    });

    out.checklist.push(checklist_item(
        "ROC discrimination direction",
        if auc >= 0.5 { ChecklistStatus::Info } else { ChecklistStatus::Warn },
        Some(format!("AUC = {:.4} ({n_controls} controls, {n_cases} cases)", auc)),
        if auc >= 0.5 {
            format!("Prespecified direction: {dir_note}. Direction was not flipped automatically.")
        } else {
            format!(
                "Observed AUC < 0.5 under prespecified direction ({dir_note}); lower discrimination than chance was reported faithfully without auto-flipping. Verify whether higher or lower values indicate the positive group in analysis settings."
            )
        },
    ));
    if let Some(inf) = &infer {
        let p_clause = curvebook_stats_core::common::format_p_clause_from_str("P", &p_fmt.format_p(inf.p_val));
        out.checklist.push(checklist_item(
            "ROC significance test",
            ChecklistStatus::Info,
            Some(format!("{} ({p_clause})", inf.p_method.label())),
            match inf.p_method {
                RocPValueMethod::DeLongZTest => "Significance test against H0: AUC = 0.5 used the two-sided DeLong (1988) z-test.",
                RocPValueMethod::HanleyMcNeilZTest => "Significance test against H0: AUC = 0.5 used the two-sided Hanley-McNeil (1982) z-test.",
                RocPValueMethod::NewcombeScoreTest => {
                    "Significance test against H0: AUC = 0.5 inverted the Newcombe (2006) score variance evaluated at the null AUC = 0.5 so the P value agrees with the score CI."
                }
                RocPValueMethod::ExactMannWhitneyRankTest => "Significance test against H0: AUC = 0.5 used the exact two-sided Mann-Whitney rank test.",
                RocPValueMethod::AsymptoticMannWhitneyRankTest => "Significance test against H0: AUC = 0.5 used the tie-corrected asymptotic Mann-Whitney rank test.",
            },
        ));
    } else if let Some(reason) = omit_reason {
        out.checklist.push(checklist_item("ROC inference omitted", ChecklistStatus::Info, Some(String::from("AUC only")), reason));
    }
    if min_group_n <= ROC_YOUDEN_OPTIMISM_MIN_N {
        out.checklist.push(checklist_item(
            "Youden J cutpoint (exploratory)",
            ChecklistStatus::Info,
            Some(format!("min(n_cases, n_controls) = {min_group_n} <= {ROC_YOUDEN_OPTIMISM_MIN_N}")),
            "The maximum Youden J cutpoint is data-driven (exploratory / post-selection). With 50 or fewer observations in the smaller group, in-sample sensitivity and specificity at a data-chosen cutpoint carry optimism bias (Ewald 2006).",
        ));
    } else {
        out.checklist.push(checklist_item(
            "Youden J cutpoint (exploratory)",
            ChecklistStatus::Info,
            Some(format!("cutoff = {}", format_adaptive_scalar(optimal_cutoff.cutoff, 4))),
            "The maximum Youden J cutpoint is data-driven (exploratory / post-selection) rather than externally pre-specified.",
        ));
    }
    if infer.is_some() && (n_controls < 2 || n_cases < 2) {
        let note = match roc_spec.ci_method {
            RocCiMethod::Newcombe => {
                "Single-subject group prevents DeLong variance estimation and normal Wald inference; Newcombe (2006) score CI and exact Mann-Whitney rank test P value are reported."
            }
            RocCiMethod::HanleyMcNeil | RocCiMethod::DeLong => {
                "Single-subject group prevents DeLong variance estimation and normal Wald inference; Hanley-McNeil SE, Wilson score CI, and exact Mann-Whitney rank test P value are reported."
            }
        };
        out.checklist.push(checklist_item(
            "ROC small-sample inference",
            ChecklistStatus::Warn,
            Some(format!("{n_controls} controls, {n_cases} cases")),
            note,
        ));
    }

    let analyzed_total = n_controls.saturating_add(n_cases);
    let ignored_total = controls.non_numeric_count.saturating_add(cases.non_numeric_count);
    let excluded_total = controls.excluded_count.saturating_add(cases.excluded_count);
    if excluded_total > 0 {
        out.checklist.push(checklist_item(
            "Excluded cells",
            ChecklistStatus::Info,
            Some(format!("{excluded_total} excluded")),
            "Excluded cells were omitted from ROC curve calculations.",
        ));
    }
    out.observation_accounting = Some(unpaired_observation_accounting(analyzed_total, ignored_total, excluded_total));

    let ignored: Vec<(String, usize)> =
        [controls, cases].into_iter().filter(|c| c.non_numeric_count > 0).map(|c| (c.label.clone(), c.non_numeric_count)).collect();
    append_ignored_text_checklist_and_footnote(&mut out, "ROC curve", &ignored);
    sanitize_result_sheet_floats(&mut out)?;
    Ok(out)
}
