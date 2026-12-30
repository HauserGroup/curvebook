//! Lognormal distribution validation, transformation adapters, and back-transformed geometric-mean
//! ratio hypothesis tests across one-sample, two-group, one-way ANOVA (ordinary, Welch/Brown–Forsythe,
//! repeated-measures/REML), and multiple row-wise comparisons.
//!
//! # References
//!
//! - Bland, J. M., & Altman, D. G. (1996). Transformations, means, and confidence intervals.
//!   *BMJ*, 312(7038), 1079. `doi:10.1136/bmj.312.7038.1079`.
//! - Bland, J. M., & Altman, D. G. (1996). Statistics notes: The use of transformation when comparing
//!   two means. *BMJ*, 312(7039), 1153. `doi:10.1136/bmj.312.7039.1153`.
//! - Kirkwood, T. B. L. (1979). Geometric means and measures of dispersion. *Biometrics*, 35,
//!   908–909.
//! - Student (1908). The probable error of a mean. *Biometrika*, 6(1), 1–25.
//!   `doi:10.1093/biomet/6.1.1`.
//! - Welch, B. L. (1947). The generalization of 'Student's' problem when several different population
//!   variances are involved. *Biometrika*, 34(1–2), 28–35. `doi:10.1093/biomet/34.1-2.28`.
//! - Satterthwaite, F. E. (1946). An approximate distribution of estimates of variance components.
//!   *Biometrics Bulletin*, 2(6), 110–114. `doi:10.2307/3002019`.
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall. Ch. 7–11.
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - Benjamini, Y., Krieger, A. M., & Yekutieli, D. (2006). Adaptive linear step-up procedures that
//!   control the false discovery rate. *Biometrika*, 93(3), 491–507.
//!   `doi:10.1093/biomet/93.3.491`.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_math::ConfidenceLevel;
use curvebook_math::sum::SummaryMoments;
use serde::{Deserialize, Serialize};

use crate::column::{alternative_from_two_tailed, one_sample_t_test_with_alternative};
use crate::common::{exp_ratio_ci, t_ci_for_alternative};
use crate::error::StatsError;
use crate::two_group::{UnpairedTResult, welch_t_test_with_alternative};

pub use curvebook_stats_core::primitives::summary::validate_and_ln_transform;

/// Count finite values that are impossible under a strictly positive lognormal model (`x <= 0.0`).
#[must_use]
pub fn count_impossible_nonpositive(values: &[f64]) -> usize {
    values.iter().filter(|&&v| v.is_finite() && v <= 0.0).count()
}

/// Complete output of a one-sample lognormal / ratio *t*-test comparing a strictly positive sample's
/// geometric mean against a strictly positive hypothetical value `mu0` (Bland & Altman 1996;
/// Kirkwood 1979; Student 1908).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OneSampleRatioTResult {
    /// Sample size `n >= 2`.
    pub n: usize,
    /// Number of non-positive values encountered (zero when test succeeds).
    pub n_impossible_nonpositive: usize,
    /// Strictly positive hypothetical geometric mean `mu0`.
    pub hypothetical_geo_mean: f64,
    /// Sample geometric mean `exp(mean(ln x))`.
    pub geometric_mean: f64,
    /// Multiplicative geometric standard deviation factor `exp(sd(ln x)) >= 1`.
    pub geometric_sd_factor: f64,
    /// Asymmetric confidence interval `exp(mean(ln x) +/- t_crit * sem(ln x))` for the geometric mean.
    pub geometric_mean_ci: (f64, f64),
    /// Ratio of sample geometric mean to hypothetical value `geometric_mean / hypothetical_geo_mean`.
    pub ratio_gm_over_hypothetical: f64,
    /// Asymmetric confidence interval for `ratio_gm_over_hypothetical`.
    pub ratio_ci: (f64, f64),
    /// Arithmetic mean on natural-log scale `mean(ln x)`.
    pub mean_ln: f64,
    /// Sample SD on natural-log scale `sd(ln x)`.
    pub sd_ln: f64,
    /// Standard error of `mean_ln`.
    pub sem_ln: f64,
    /// Discrepancy on natural-log scale `mean(ln x) - ln(mu0)`.
    pub discrepancy_ln: f64,
    /// Symmetric confidence interval for `discrepancy_ln` on natural-log scale.
    pub ci_ln: (f64, f64),
    /// One-sample Student *t* statistic on natural-log scale.
    pub t_statistic: f64,
    /// Degrees of freedom `n - 1`.
    pub df: f64,
    /// Student *t*(df) *P* value (`two_tailed` or directional one-tailed).
    pub p_value: f64,
    /// Whether `p_value` is two-sided (`true`) or one-sided (`false`).
    pub two_tailed: bool,
    /// Bias-corrected Hedges' *g* on natural-log scale (`None` when `n = 2`).
    pub hedges_g: Option<f64>,
    /// Exact noncentral-*t* two-sided CI for `hedges_g` on natural-log scale scaled by $J(\mathrm{df})$ (Steiger & Fouladi 1997; `None` when `hedges_g` is `None` or inversion fails).
    #[serde(default)]
    pub hedges_g_ci: Option<(f64, f64)>,
}

/// One-sample lognormal / ratio *t*-test comparing `ln(x_i)` against `ln(hypothetical_geo_mean)`
/// (Bland & Altman 1996; Student 1908).
pub fn one_sample_ratio_t_test(
    values: &[f64],
    hypothetical_geo_mean: f64,
    two_tailed: bool,
    confidence: ConfidenceLevel,
) -> Result<OneSampleRatioTResult, StatsError> {
    one_sample_ratio_t_test_with_alternative(values, hypothetical_geo_mean, alternative_from_two_tailed(two_tailed), confidence)
}

/// One-sample lognormal / ratio *t*-test under a pre-specified [`AlternativeHypothesis`]
/// (`TwoSided`, `Greater: GM > hypothetical`, or `Less: GM < hypothetical`; Bland & Altman 1996; Student 1908).
pub fn one_sample_ratio_t_test_with_alternative(
    values: &[f64],
    hypothetical_geo_mean: f64,
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<OneSampleRatioTResult, StatsError> {
    if !hypothetical_geo_mean.is_finite() || hypothetical_geo_mean <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "hypothetical_geo_mean", value: hypothetical_geo_mean });
    }
    let logs = validate_and_ln_transform(values, "lognormal_x")?;
    if values.len() >= 2 && curvebook_math::varies_only_by_rounding(values) {
        return Err(StatsError::ZeroVariance { context: "one-sample ratio t test" });
    }
    let ln_mu0 = hypothetical_geo_mean.ln();
    let res = one_sample_t_test_with_alternative(&logs, ln_mu0, alternative, confidence)?;
    let moments = SummaryMoments::from_slice(&logs)?;
    let sd_ln = moments.sample_sd()?;
    let sem_ln = moments.sem()?;
    let gm_ci_ln = t_ci_for_alternative(res.sample_mean, sem_ln, res.df, alternative, confidence)?;
    let gm_ci = exp_ratio_ci(gm_ci_ln);
    let ratio_ci = exp_ratio_ci(res.ci);

    Ok(OneSampleRatioTResult {
        n: res.n,
        n_impossible_nonpositive: 0,
        hypothetical_geo_mean,
        geometric_mean: res.sample_mean.exp(),
        geometric_sd_factor: sd_ln.exp(),
        geometric_mean_ci: gm_ci,
        ratio_gm_over_hypothetical: res.discrepancy.exp(),
        ratio_ci,
        mean_ln: res.sample_mean,
        sd_ln,
        sem_ln,
        discrepancy_ln: res.discrepancy,
        ci_ln: res.ci,
        t_statistic: res.t_statistic,
        df: res.df,
        p_value: res.p_value,
        two_tailed: res.two_tailed,
        hedges_g: res.hedges_g,
        hedges_g_ci: res.hedges_g_ci,
    })
}

/// Unpaired lognormal Welch *t*-test (Welch–Satterthwaite *t*-test performed on `ln(x)` for
/// strictly positive observations; Welch 1947; Satterthwaite 1946; Bland & Altman 1996).
///
/// Back-transforms `mean(ln A) - mean(ln B)` and its confidence interval into the geometric mean
/// ratio `GM(A) / GM(B)` and its asymmetric confidence interval.
pub fn lognormal_welch_t_test(a: &[f64], b: &[f64], two_tailed: bool, confidence: ConfidenceLevel) -> Result<UnpairedTResult, StatsError> {
    lognormal_welch_t_test_with_alternative(a, b, alternative_from_two_tailed(two_tailed), confidence)
}

/// Unpaired lognormal Welch *t*-test under a pre-specified [`AlternativeHypothesis`]
/// (`TwoSided`, `Greater: GM(A) > GM(B)`, or `Less: GM(A) < GM(B)`; Welch 1947; Satterthwaite 1946; Bland & Altman 1996).
pub fn lognormal_welch_t_test_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<UnpairedTResult, StatsError> {
    let mut la = validate_and_ln_transform(a, "lognormal_x")?;
    let mut lb = validate_and_ln_transform(b, "lognormal_x")?;
    if a.len() >= 2 && b.len() >= 2 {
        let const_a = curvebook_math::varies_only_by_rounding(a);
        let const_b = curvebook_math::varies_only_by_rounding(b);
        if const_a && const_b {
            return Err(StatsError::ZeroVariance { context: "Lognormal Welch t-test" });
        }
        if const_a {
            let m = SummaryMoments::from_slice(&la)?.mean;
            la.fill(m);
        }
        if const_b {
            let m = SummaryMoments::from_slice(&lb)?.mean;
            lb.fill(m);
        }
    }
    let mut out = welch_t_test_with_alternative(&la, &lb, alternative, confidence)?;
    out.method_label = "Lognormal Welch's t test";
    out.geometric_mean_ratio = Some(out.difference.exp());
    out.geometric_mean_ratio_ci = Some(exp_ratio_ci(out.ci));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use curvebook_math::ConfidenceLevel;

    use super::{lognormal_welch_t_test, one_sample_ratio_t_test};
    use crate::error::StatsError;

    #[test]
    fn lognormal_tests_reject_one_ulp_constant_inputs() {
        let ulp_col = [0.3, 0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64];
        assert!(matches!(one_sample_ratio_t_test(&ulp_col, 0.3, true, ConfidenceLevel::DEFAULT_95), Err(StatsError::ZeroVariance { .. })));
        let a = [0.3, 0.3, 0.1_f64 + 0.2_f64, 0.3, 0.1_f64 + 0.2_f64, 0.3];
        let b = [0.1_f64 + 0.2_f64, 0.3, 0.3, 0.1_f64 + 0.2_f64, 0.3, 0.1_f64 + 0.2_f64];
        assert!(matches!(lognormal_welch_t_test(&a, &b, true, ConfidenceLevel::DEFAULT_95), Err(StatsError::ZeroVariance { .. })));
    }
}
