//! Parametric two-group and one-sample *t*-tests (unpaired Student, Welch, lognormal, paired,
//! ratio-paired, and pre-summarized) together with standardized effect sizes and exact
//! noncentral-*t* confidence intervals.
//!
//! # References
//!
//! - Student (1908). The probable error of a mean. *Biometrika* 6(1):1–25. doi:10.1093/biomet/6.1.1
//! - Welch, B. L. (1947). The generalization of 'Student's' problem when several different population
//!   variances are involved. *Biometrika* 34(1–2):28–35. doi:10.1093/biomet/34.1-2.28
//! - Satterthwaite, F. E. (1946). An approximate distribution of estimates of variance components.
//!   *Biometrics Bulletin* 2(6):110–114. doi:10.2307/3002019
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall. Ch. 7 (one-sample),
//!   ch. 8 (two-sample), ch. 9 (paired-sample hypotheses).
//! - Brown, M. B., & Forsythe, A. B. (1974). Robust tests for the equality of variances.
//!   *Journal of the American Statistical Association* 69(346):364–367. doi:10.1080/01621459.1974.10482955
//! - Cohen, J. (1988). *Statistical Power Analysis for the Behavioral Sciences* (2nd ed.). Lawrence Erlbaum.
//! - Hedges, L. V. (1981). Distribution theory for Glass's estimator of effect size and related
//!   estimators. *Journal of Educational Statistics* 6(2):107–128. doi:10.3102/10769986006002107
//! - Glass, G. V. (1976). Primary, secondary, and meta-analysis of research. *Educational Researcher*
//!   5(10):3–8. doi:10.3102/0013189X005010003
//! - Steiger, J. H., & Fouladi, R. T. (1997). Noncentrality interval estimation and the evaluation of
//!   statistical models. In L. L. Harlow, S. A. Mulaik, & J. H. Steiger (Eds.), *What If There Were No
//!   Significance Tests?*, pp. 221–257. Lawrence Erlbaum.
//! - Steiger, J. H. (2004). Beyond the F test: Effect size confidence intervals and tests of close
//!   fit in the analysis of variance and contrast analysis. *Psychological Methods* 9(2):164–182.
//!   doi:10.1037/1082-989X.9.2.164
//! - Cumming, G., & Finch, S. (2001). A primer on the understanding, use, and calculation of confidence
//!   intervals that are based on central and noncentral distributions. *Educational and Psychological
//!   Measurement* 61(4):532–574.
//! - Rosenthal, R. (1991). *Meta-Analytic Procedures for Social Research* (rev. ed.). Sage.
//! - Bland, J. M., & Altman, D. G. (1996). Statistics notes: The use of transformation when comparing
//!   two means. *BMJ* 312(7039):1153. doi:10.1136/bmj.312.7039.1153
//! - Schuirmann, D. J. (1987). A comparison of the Two One-Sided Tests Procedure and the Power
//!   Approach for assessing the equivalence of average bioavailability. *Journal of Pharmacokinetics
//!   and Biopharmaceutics* 15(6):657–680. doi:10.1007/BF01068419
//! - Lakens, D. (2017). Equivalence tests: A practical primer for t tests, correlations, and
//!   meta-analyses. *Social Psychological and Personality Science* 8(4):355–362.
//!   doi:10.1177/1948550617697177
//! - Goulet-Pelletier, J.-C., & Cousineau, D. (2018). A review of effect sizes and their
//!   confidence intervals, Part I: The Cohen's *d* family. *The Quantitative Methods for Psychology*
//!   14(4):242–265. doi:10.20982/tqmp.14.4.p242
//! - Caldwell, A. R. (2022). Exploring equivalence testing with the updated TOSTER R package.
//!   *PsyArXiv*. doi:10.31234/osf.io/ty8de

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{EquivalenceBoundsUnit, EquivalenceSpec};
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{nct_cdf, nct_sf, student_t_cdf, student_t_sf, student_t_two_sided_isf, student_t_two_sided_p};
use curvebook_math::noncentral_t_ci;
use curvebook_math::sum::{SummaryMoments, pearson_r};
use serde::{Deserialize, Serialize};

use super::variance::{LeveneTestResult, VarianceFTestResult, f_test_from_summary, f_test_variances, levene_variance_test};
use crate::column::{OneSampleTResult, alternative_from_two_tailed, hedges_g_with_ci, hedges_j_factor, student_t_p_for_alternative};
use crate::common::{exp_ratio_ci, t_ci_for_alternative, validate_finite_slice, welch_se_and_df_from_sds};
use crate::error::StatsError;

/// Standardized effect sizes and exact noncentral-*t* confidence intervals for two-group tests.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TwoGroupEffectSizes {
    /// Standardized mean difference `(mean_a - mean_b) / s_pooled` (standardized by pooled SD for both Student *t* and Welch *t*; Cohen 1988).
    pub cohens_d: f64,
    /// Exact noncentral-*t* confidence interval `(lower, upper)` for `cohens_d` using pooled `df = n_a + n_b - 2` at configured `ConfidenceLevel` (Steiger & Fouladi 1997; `None` if inversion fails).
    pub cohens_d_ci: Option<(f64, f64)>,
    /// Small-sample bias-corrected standardized difference `J(df) * cohens_d` (Hedges 1981).
    pub hedges_g: f64,
    /// Exact noncentral-*t* CI for `hedges_g` scaled by `J(df)` at configured `ConfidenceLevel` (`None` when `cohens_d_ci` is `None`).
    pub hedges_g_ci: Option<(f64, f64)>,
    /// Glass's $\Delta = (\bar{x}_a - \bar{x}_b) / s_a$ (`None` when group A SD `s_a` is zero or unavailable; never substitutes `s_b`).
    pub glass_delta: Option<f64>,
    /// Approximate/noncentral CI for Glass's $\Delta$ (`None` when unavailable).
    pub glass_delta_ci: Option<(f64, f64)>,
    /// Variance explained `eta^2 = t^2 / (t^2 + df)` in `[0, 1]`.
    pub r_squared: f64,
}

/// Complete output of an unpaired Student *t*, Welch *t*, or lognormal unpaired *t*-test.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnpairedTResult {
    /// Descriptive test method label (`"Unpaired Student t test"`, `"Welch's t test"`, or `"Lognormal unpaired t test"`).
    pub method_label: &'static str,
    /// Sample size in group A (raw count or rounded `n_a` from summary inputs).
    pub n_a: usize,
    /// Sample size in group B.
    pub n_b: usize,
    /// Sample arithmetic mean of group A (`mean(ln A)` when lognormal).
    pub mean_a: f64,
    /// Sample arithmetic mean of group B (`mean(ln B)` when lognormal).
    pub mean_b: f64,
    /// Sample standard deviation (`n - 1` denominator) of group A.
    pub sd_a: f64,
    /// Sample standard deviation (`n - 1` denominator) of group B.
    pub sd_b: f64,
    /// Signed difference `mean_a - mean_b` (on raw scale, or log scale for lognormal *t*).
    pub difference: f64,
    /// Standard error of `difference` (`s_p sqrt(1/n_a + 1/n_b)` for Student; `sqrt(s_a^2/n_a + s_b^2/n_b)` for Welch).
    pub se_difference: f64,
    /// Two-sided or matching one-sided `t(df)` confidence interval `(lower, upper)` for `difference` at configured `ConfidenceLevel` (`f64::INFINITY` / `f64::NEG_INFINITY` on open directional side).
    pub ci: (f64, f64),
    /// Two-sample *t* statistic `difference / se_difference`.
    pub t_statistic: f64,
    /// Residual degrees of freedom (`n_a + n_b - 2` for Student; Welch–Satterthwaite effective *df* for Welch).
    pub df: f64,
    /// Student *t*(df) *P* value under the pre-specified [`Self::alternative`].
    pub p_value: f64,
    /// True when `alternative` is [`AlternativeHypothesis::TwoSided`]; false when directional one-tailed.
    pub two_tailed: bool,
    /// Pre-specified hypothesis alternative (`TwoSided`, `Greater: mean_a - mean_b > 0`, or `Less: mean_a - mean_b < 0`).
    pub alternative: AlternativeHypothesis,
    /// Variance-ratio *F*-test comparing `sd_a^2` and `sd_b^2` (Zar 2010).
    pub f_test: VarianceFTestResult,
    /// Brown–Forsythe (median-based Levene) test when raw replicates are available; `None` for summary inputs.
    pub levene_median: Option<LeveneTestResult>,
    /// Standardized effect sizes (`cohens_d`, `hedges_g`, `glass_delta`, `r_squared`) and exact noncentral-*t* CIs.
    pub effect_sizes: TwoGroupEffectSizes,
    /// Present for `LognormalUnpairedT`: geometric mean ratio `exp(mean_ln_a - mean_ln_b)` and CI.
    pub geometric_mean_ratio: Option<f64>,
    /// Present for `LognormalUnpairedT`: exponentiated *t*(df) CI `exp(ci)` for `geometric_mean_ratio` (`(0.0, exp(hi))` or `(exp(lo), +inf)` when one-sided).
    pub geometric_mean_ratio_ci: Option<(f64, f64)>,
}

/// Standardized two-group effect sizes.
///
/// - Cohen's `d = diff / s_pooled` (Cohen 1988).
/// - Hedges' `g = J(df) * d` with `df = n_a + n_b - 2` and the exact gamma-function bias correction
///   `J` of Hedges (1981) (large-`df` approximation `1 - 3 / (4 df - 1)`, also Hedges 1981).
/// - Confidence interval for `d` by inverting the noncentral *t* distribution of
///   `d * sqrt(n_a n_b / (n_a + n_b))` on pooled `df = n_a + n_b - 2` (Steiger & Fouladi 1997;
///   Cumming & Finch 2001; Steiger 2004). Because `d` standardizes by `s_pooled`, the pivot
///   follows noncentral `t(df = n_a + n_b - 2)` even when paired with Welch's `t` test. The `g`
///   interval scales the `d` limits by `J(n_a + n_b - 2)`.
/// - Glass's `Delta = diff / s_a` (Glass 1976), with a noncentral-*t* interval on `n_a - 1` df
///   of the standardizing group A (Hedges 1981); returns `None` when `s_a == 0` without substituting `s_b`.
/// - `r^2 = t^2 / (t^2 + df)` using the test's own `t` statistic and `df` (Rosenthal 1991).
fn compute_unpaired_effect_sizes_f(
    diff: f64,
    sds: (f64, f64, f64),
    n_pair: (f64, f64),
    t_df_conf: (f64, f64, ConfidenceLevel),
) -> Result<TwoGroupEffectSizes, StatsError> {
    let (sd_a, _sd_b, sd_pooled) = sds;
    let (na, nb) = n_pair;
    let (t_stat, df_test, confidence) = t_df_conf;
    let n_eff = ((na * nb) / (na + nb)).sqrt();
    let d = if sd_pooled > 0.0 { diff / sd_pooled } else { 0.0 };
    let df_pool = (na + nb - 2.0).max(1.0);
    let j = if df_pool > 1.0 { hedges_j_factor(df_pool)? } else { 1.0 };
    let g = j * d;

    let (d_ci, g_ci) = if sd_pooled > 0.0 && n_eff > 0.0 {
        let t_for_d = d * n_eff;
        if let Ok((lo, hi)) = noncentral_t_ci(t_for_d, df_pool, confidence.percent()) {
            let dl = lo / n_eff;
            let dh = hi / n_eff;
            (Some((dl, dh)), Some((j * dl, j * dh)))
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let (glass_delta, glass_delta_ci) = if sd_a > 0.0 {
        let gd = diff / sd_a;
        let t_glass = gd * n_eff;
        let g_ci = noncentral_t_ci(t_glass, (na - 1.0).max(1.0), confidence.percent()).ok().map(|(lo, hi)| (lo / n_eff, hi / n_eff));
        (Some(gd), g_ci)
    } else {
        (None, None)
    };

    let r_sq = if df_test > 0.0 { (t_stat * t_stat) / (t_stat * t_stat + df_test) } else { 0.0 };
    Ok(TwoGroupEffectSizes { cohens_d: d, cohens_d_ci: d_ci, hedges_g: g, hedges_g_ci: g_ci, glass_delta, glass_delta_ci, r_squared: r_sq })
}

fn compute_unpaired_effect_sizes(
    diff: f64,
    sds: (f64, f64, f64),
    n_pair: (usize, usize),
    t_df_conf: (f64, f64, ConfidenceLevel),
) -> Result<TwoGroupEffectSizes, StatsError> {
    compute_unpaired_effect_sizes_f(diff, sds, (n_pair.0 as f64, n_pair.1 as f64), t_df_conf)
}

/// Student pooled-variance *t* (Student 1908; Zar 2010, ch. 8) or Welch *t* with Welch–Satterthwaite
/// `df` (Welch 1947; Satterthwaite 1946) from `(mean, sd, n)` summaries.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn build_unpaired_t_from_moments(
    welch: bool,
    a: (f64, f64, f64),
    b: (f64, f64, f64),
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
    levene_median: Option<LeveneTestResult>,
) -> Result<UnpairedTResult, StatsError> {
    let (mean_a, sd_a, na) = a;
    let (mean_b, sd_b, nb) = b;
    if na < 2.0 {
        return Err(StatsError::InsufficientSampleSize {
            context: if welch { "Welch t-test group A" } else { "unpaired t-test group A" },
            required: 2,
            actual: na.max(0.0) as usize,
        });
    }
    if nb < 2.0 {
        return Err(StatsError::InsufficientSampleSize {
            context: if welch { "Welch t-test group B" } else { "unpaired t-test group B" },
            required: 2,
            actual: nb.max(0.0) as usize,
        });
    }
    const MAX_EXACT_INT_F64: f64 = 9_007_199_254_740_992.0; // 2^53
    let max_n_f64 = MAX_EXACT_INT_F64.min(usize::MAX as f64);
    if !mean_a.is_finite() || !sd_a.is_finite() || sd_a < 0.0 || !na.is_finite() || na > max_n_f64 {
        return Err(StatsError::InvalidParameter { name: "group_a_summary", value: if !na.is_finite() || na > max_n_f64 { na } else { sd_a } });
    }
    if !mean_b.is_finite() || !sd_b.is_finite() || sd_b < 0.0 || !nb.is_finite() || nb > max_n_f64 {
        return Err(StatsError::InvalidParameter { name: "group_b_summary", value: if !nb.is_finite() || nb > max_n_f64 { nb } else { sd_b } });
    }

    let df_pool = na + nb - 2.0;
    let s_max = sd_a.max(sd_b);
    let sp = if s_max > 0.0 {
        let sa = sd_a / s_max;
        let sb = sd_b / s_max;
        s_max * (((na - 1.0) * sa * sa + (nb - 1.0) * sb * sb) / df_pool).sqrt()
    } else {
        0.0
    };

    let (se, df) = if welch {
        welch_se_and_df_from_sds(sd_a, na, sd_b, nb).ok_or(StatsError::ZeroVariance { context: "Welch t-test" })?
    } else {
        if sp <= 0.0 {
            return Err(StatsError::ZeroVariance { context: "unpaired t-test" });
        }
        (sp * (1.0 / na + 1.0 / nb).sqrt(), df_pool)
    };

    let diff = mean_a - mean_b;
    let t_stat = diff / se;
    let p_value = student_t_p_for_alternative(t_stat, df, alternative)?;
    let two_tailed = matches!(alternative, AlternativeHypothesis::TwoSided);
    let ci = t_ci_for_alternative(diff, se, df, alternative, confidence)?;
    let f_test = f_test_from_summary(sd_a, na, sd_b, nb)?;
    let effect_sizes = compute_unpaired_effect_sizes_f(diff, (sd_a, sd_b, sp), (na, nb), (t_stat, df, confidence))?;

    Ok(UnpairedTResult {
        method_label: if welch { "Welch's t test" } else { "Unpaired Student t test" },
        n_a: na.round() as usize,
        n_b: nb.round() as usize,
        mean_a,
        mean_b,
        sd_a,
        sd_b,
        difference: diff,
        se_difference: se,
        ci,
        t_statistic: t_stat,
        df,
        p_value,
        two_tailed,
        alternative,
        f_test,
        levene_median,
        effect_sizes,
        geometric_mean_ratio: None,
        geometric_mean_ratio_ci: None,
    })
}

/// Unpaired Student *t*-test reconstructed directly from pre-summarized `(mean, sd, n)` moments.
///
/// Pooled-variance *t* (Student 1908; Zar 2010, ch. 8) with the exact two-sample variance-ratio
/// *F* test from summary SDs and sample sizes. Levene/Brown–Forsythe requires raw replicates, so
/// `levene_median` is `None`. Legacy `two_tailed: false` maps to invariant
/// [`AlternativeHypothesis::Greater`].
pub fn unpaired_t_test_from_summary(
    group_a: (f64, f64, f64),
    group_b: (f64, f64, f64),
    two_tailed: bool,
    confidence: ConfidenceLevel,
) -> Result<UnpairedTResult, StatsError> {
    unpaired_t_test_from_summary_with_alternative(group_a, group_b, alternative_from_two_tailed(two_tailed), confidence)
}

/// Unpaired Student *t*-test from pre-summarized `(mean, sd, n)` moments under a pre-specified
/// [`AlternativeHypothesis`] (`TwoSided`, `Greater: mean_a > mean_b`, or `Less: mean_a < mean_b`;
/// Student 1908; Zar 2010, ch. 8).
pub fn unpaired_t_test_from_summary_with_alternative(
    group_a: (f64, f64, f64),
    group_b: (f64, f64, f64),
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<UnpairedTResult, StatsError> {
    build_unpaired_t_from_moments(false, group_a, group_b, alternative, confidence, None)
}

/// Unpaired Welch *t*-test reconstructed directly from pre-summarized `(mean, sd, n)` moments.
///
/// Welch (1947) statistic with Welch–Satterthwaite `df` (Satterthwaite 1946) and the exact
/// two-sample variance-ratio *F* test from summary SDs and sample sizes. Levene/Brown–Forsythe
/// requires raw replicates, so `levene_median` is `None`. Legacy `two_tailed: false` maps to
/// invariant [`AlternativeHypothesis::Greater`].
pub fn welch_t_test_from_summary(
    group_a: (f64, f64, f64),
    group_b: (f64, f64, f64),
    two_tailed: bool,
    confidence: ConfidenceLevel,
) -> Result<UnpairedTResult, StatsError> {
    welch_t_test_from_summary_with_alternative(group_a, group_b, alternative_from_two_tailed(two_tailed), confidence)
}

/// Unpaired Welch *t*-test from pre-summarized `(mean, sd, n)` moments under a pre-specified
/// [`AlternativeHypothesis`] (`TwoSided`, `Greater: mean_a > mean_b`, or `Less: mean_a < mean_b`;
/// Welch 1947; Satterthwaite 1946).
pub fn welch_t_test_from_summary_with_alternative(
    group_a: (f64, f64, f64),
    group_b: (f64, f64, f64),
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<UnpairedTResult, StatsError> {
    build_unpaired_t_from_moments(true, group_a, group_b, alternative, confidence, None)
}

/// One-sample Student *t*-test reconstructed directly from pre-summarized `(mean, sd, n)` moments.
///
/// Legacy `two_tailed: false` maps to invariant [`AlternativeHypothesis::Greater`] (`mean > mu0`).
pub fn one_sample_t_test_from_summary(
    mean: f64,
    sd: f64,
    n: f64,
    hypothetical_mean: f64,
    two_tailed: bool,
    confidence: ConfidenceLevel,
) -> Result<OneSampleTResult, StatsError> {
    one_sample_t_test_from_summary_with_alternative(mean, sd, n, hypothetical_mean, alternative_from_two_tailed(two_tailed), confidence)
}

/// One-sample Student *t*-test reconstructed directly from pre-summarized `(mean, sd, n)` moments
/// under a pre-specified [`AlternativeHypothesis`] (`TwoSided`, `Greater: mean > mu0`, or `Less: mean < mu0`).
///
/// One-sample *t* on `n - 1` df (Student 1908; Zar 2010, ch. 7). Cohen's `d = (mean - mu0) / sd`
/// (Cohen 1988), Hedges' `g = J(n - 1) * d` (Hedges 1981), and a noncentral-*t* interval for the
/// standardized effect (Steiger & Fouladi 1997; Cumming & Finch 2001) whose limits are scaled by `J`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn one_sample_t_test_from_summary_with_alternative(
    mean: f64,
    sd: f64,
    n: f64,
    hypothetical_mean: f64,
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<OneSampleTResult, StatsError> {
    if !hypothetical_mean.is_finite() {
        return Err(StatsError::InvalidParameter { name: "hypothetical_mean", value: hypothetical_mean });
    }
    const MAX_EXACT_INT_F64: f64 = 9_007_199_254_740_992.0; // 2^53
    let max_n_f64 = MAX_EXACT_INT_F64.min(usize::MAX as f64);
    if !mean.is_finite() || !sd.is_finite() || sd < 0.0 || !n.is_finite() || n > max_n_f64 {
        return Err(StatsError::InvalidParameter { name: "one_sample_summary", value: if !n.is_finite() || n > max_n_f64 { n } else { sd } });
    }
    if n < 2.0 {
        return Err(StatsError::InsufficientSampleSize { context: "one-sample t test", required: 2, actual: n.max(0.0) as usize });
    }
    if sd == 0.0 {
        return Err(StatsError::ZeroVariance { context: "one-sample t test" });
    }
    let sem = sd / n.sqrt();
    let discrepancy = mean - hypothetical_mean;
    let t_stat = discrepancy / sem;
    let df = n - 1.0;
    let p_value = student_t_p_for_alternative(t_stat, df, alternative)?;
    let two_tailed = matches!(alternative, AlternativeHypothesis::TwoSided);
    let ci = t_ci_for_alternative(discrepancy, sem, df, alternative, confidence)?;
    let d = discrepancy / sd;
    let inv_sqrt_n = 1.0 / n.sqrt();
    let (g, g_ci) = hedges_g_with_ci(d, t_stat, df, inv_sqrt_n, confidence.percent())?;

    Ok(OneSampleTResult {
        n: n.round() as usize,
        hypothetical_mean,
        sample_mean: mean,
        discrepancy,
        sd,
        sem,
        t_statistic: t_stat,
        df,
        p_value,
        two_tailed,
        alternative,
        ci,
        cohens_d: d,
        hedges_g: g,
        hedges_g_ci: g_ci,
    })
}

/// Unpaired two-sample Student *t*-test (`a - b` or `b - a`; here `mean_a - mean_b`).
///
/// Pooled-variance *t* on `n_a + n_b - 2` df (Student 1908; Zar 2010, ch. 8), reported together with
/// the variance-ratio *F* test, the Brown & Forsythe (1974) test, Cohen's `d` (Cohen 1988), Hedges'
/// `g` (Hedges 1981), Glass's `Delta` (Glass 1976), noncentral-*t* intervals for them (Steiger &
/// Fouladi 1997; Cumming & Finch 2001), and `r^2 = t^2 / (t^2 + df)` (Rosenthal 1991). Legacy
/// `two_tailed: false` maps to invariant [`AlternativeHypothesis::Greater`].
pub fn unpaired_t_test(a: &[f64], b: &[f64], two_tailed: bool, confidence: ConfidenceLevel) -> Result<UnpairedTResult, StatsError> {
    unpaired_t_test_with_alternative(a, b, alternative_from_two_tailed(two_tailed), confidence)
}

/// Minimal two-sample *t*-test core output shared by the full test functions and the
/// multiple-row *t*-test hot loops (avoids computing unused NCT CIs, *F*, and Levene tests).
#[derive(Debug, Clone, Copy)]
pub(crate) struct TwoGroupTCore {
    pub(crate) mean_a: f64,
    pub(crate) mean_b: f64,
    pub(crate) sd_a: f64,
    pub(crate) sd_b: f64,
    pub(crate) sd_pooled: f64,
    pub(crate) difference: f64,
    pub(crate) se: f64,
    pub(crate) t_statistic: f64,
    pub(crate) df: f64,
    pub(crate) p_value: f64,
}

pub(crate) fn unpaired_t_test_core(a: &[f64], b: &[f64], alternative: AlternativeHypothesis) -> Result<TwoGroupTCore, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "unpaired t-test group A", required: 2, actual: a.len() });
    }
    if b.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "unpaired t-test group B", required: 2, actual: b.len() });
    }
    let ma = SummaryMoments::from_slice(a)?;
    let mb = SummaryMoments::from_slice(b)?;
    let sd_a = ma.sample_sd()?;
    let sd_b = mb.sample_sd()?;
    let df = (a.len() + b.len() - 2) as f64;
    let sp2 = (ma.css + mb.css) / df;
    if sp2 == 0.0 {
        return Err(StatsError::ZeroVariance { context: "unpaired t-test" });
    }
    let sp = sp2.sqrt();
    let se = sp * (1.0 / (a.len() as f64) + 1.0 / (b.len() as f64)).sqrt();
    let diff = ma.mean - mb.mean;
    let t_stat = diff / se;
    let p_value = student_t_p_for_alternative(t_stat, df, alternative)?;
    Ok(TwoGroupTCore { mean_a: ma.mean, mean_b: mb.mean, sd_a, sd_b, sd_pooled: sp, difference: diff, se, t_statistic: t_stat, df, p_value })
}

/// Unpaired two-sample Student *t*-test under a pre-specified [`AlternativeHypothesis`]
/// (`TwoSided`, `Greater: mean_a > mean_b`, or `Less: mean_a < mean_b`; Student 1908; Zar 2010, ch. 8).
pub fn unpaired_t_test_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<UnpairedTResult, StatsError> {
    let core = unpaired_t_test_core(a, b, alternative)?;
    let two_tailed = matches!(alternative, AlternativeHypothesis::TwoSided);
    let ci = t_ci_for_alternative(core.difference, core.se, core.df, alternative, confidence)?;
    let f_test = f_test_variances(a, b)?;
    let levene_median = Some(levene_variance_test(&[a, b], true)?);
    let effect_sizes = compute_unpaired_effect_sizes(
        core.difference,
        (core.sd_a, core.sd_b, core.sd_pooled),
        (a.len(), b.len()),
        (core.t_statistic, core.df, confidence),
    )?;

    Ok(UnpairedTResult {
        method_label: "Unpaired Student t test",
        n_a: a.len(),
        n_b: b.len(),
        mean_a: core.mean_a,
        mean_b: core.mean_b,
        sd_a: core.sd_a,
        sd_b: core.sd_b,
        difference: core.difference,
        se_difference: core.se,
        ci,
        t_statistic: core.t_statistic,
        df: core.df,
        p_value: core.p_value,
        two_tailed,
        alternative,
        f_test,
        levene_median,
        effect_sizes,
        geometric_mean_ratio: None,
        geometric_mean_ratio_ci: None,
    })
}

pub(crate) fn welch_t_test_core(a: &[f64], b: &[f64], alternative: AlternativeHypothesis) -> Result<TwoGroupTCore, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Welch t-test group A", required: 2, actual: a.len() });
    }
    if b.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "Welch t-test group B", required: 2, actual: b.len() });
    }
    let ma = SummaryMoments::from_slice(a)?;
    let mb = SummaryMoments::from_slice(b)?;
    let sd_a = ma.sample_sd()?;
    let sd_b = mb.sample_sd()?;
    let na = a.len() as f64;
    let nb = b.len() as f64;
    let (se, df) = welch_se_and_df_from_sds(sd_a, na, sd_b, nb).ok_or(StatsError::ZeroVariance { context: "Welch t-test" })?;
    let diff = ma.mean - mb.mean;
    let t_stat = diff / se;
    let p_value = student_t_p_for_alternative(t_stat, df, alternative)?;
    let sd_pooled = ((ma.css + mb.css) / (na + nb - 2.0)).sqrt();
    Ok(TwoGroupTCore { mean_a: ma.mean, mean_b: mb.mean, sd_a, sd_b, sd_pooled, difference: diff, se, t_statistic: t_stat, df, p_value })
}

/// Unpaired Welch *t*-test (unequal variances, Welch–Satterthwaite fractional df).
///
/// `t = diff / sqrt(s_a^2/n_a + s_b^2/n_b)` (Welch 1947) with
/// `df = (s_a^2/n_a + s_b^2/n_b)^2 / [(s_a^2/n_a)^2/(n_a-1) + (s_b^2/n_b)^2/(n_b-1)]` (Satterthwaite 1946).
/// Standardized effect sizes `d` and `g` (Cohen 1988; Hedges 1981) standardize by the pooled SD, so
/// their noncentral-*t* confidence intervals use pooled `df = n_a + n_b - 2` (Steiger 2004), while
/// `r^2 = t^2 / (t^2 + df)` uses the Welch `t` and Welch–Satterthwaite `df`. Legacy
/// `two_tailed: false` maps to invariant [`AlternativeHypothesis::Greater`].
pub fn welch_t_test(a: &[f64], b: &[f64], two_tailed: bool, confidence: ConfidenceLevel) -> Result<UnpairedTResult, StatsError> {
    welch_t_test_with_alternative(a, b, alternative_from_two_tailed(two_tailed), confidence)
}

/// Unpaired Welch *t*-test under a pre-specified [`AlternativeHypothesis`]
/// (`TwoSided`, `Greater: mean_a > mean_b`, or `Less: mean_a < mean_b`; Welch 1947; Satterthwaite 1946).
pub fn welch_t_test_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<UnpairedTResult, StatsError> {
    let core = welch_t_test_core(a, b, alternative)?;
    let two_tailed = matches!(alternative, AlternativeHypothesis::TwoSided);
    let ci = t_ci_for_alternative(core.difference, core.se, core.df, alternative, confidence)?;
    let f_test = f_test_variances(a, b)?;
    let levene_median = Some(levene_variance_test(&[a, b], true)?);
    let effect_sizes = compute_unpaired_effect_sizes(
        core.difference,
        (core.sd_a, core.sd_b, core.sd_pooled),
        (a.len(), b.len()),
        (core.t_statistic, core.df, confidence),
    )?;

    Ok(UnpairedTResult {
        method_label: "Welch's t test",
        n_a: a.len(),
        n_b: b.len(),
        mean_a: core.mean_a,
        mean_b: core.mean_b,
        sd_a: core.sd_a,
        sd_b: core.sd_b,
        difference: core.difference,
        se_difference: core.se,
        ci,
        t_statistic: core.t_statistic,
        df: core.df,
        p_value: core.p_value,
        two_tailed,
        alternative,
        f_test,
        levene_median,
        effect_sizes,
        geometric_mean_ratio: None,
        geometric_mean_ratio_ci: None,
    })
}

pub(crate) fn lognormal_unpaired_t_test_core(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
    assume_equal_sd: bool,
) -> Result<(TwoGroupTCore, (f64, f64)), StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.iter().any(|&v| v <= 0.0) || b.iter().any(|&v| v <= 0.0) {
        return Err(StatsError::InvalidParameter { name: "lognormal_x", value: 0.0 });
    }
    let la: Vec<f64> = a.iter().map(|v| v.ln()).collect();
    let lb: Vec<f64> = b.iter().map(|v| v.ln()).collect();
    let core = if assume_equal_sd { unpaired_t_test_core(&la, &lb, alternative)? } else { welch_t_test_core(&la, &lb, alternative)? };
    let ci = t_ci_for_alternative(core.difference, core.se, core.df, alternative, confidence)?;
    Ok((core, exp_ratio_ci(ci)))
}

/// Unpaired lognormal *t*-test (Student *t*-test performed on `ln(x)` for strictly positive observations).
///
/// The back-transformed difference and CI are the ratio of geometric means and its interval
/// (Bland & Altman 1996). Legacy `two_tailed: false` maps to invariant
/// [`AlternativeHypothesis::Greater`].
pub fn lognormal_unpaired_t_test(a: &[f64], b: &[f64], two_tailed: bool, confidence: ConfidenceLevel) -> Result<UnpairedTResult, StatsError> {
    lognormal_unpaired_t_test_with_alternative(a, b, alternative_from_two_tailed(two_tailed), confidence)
}

/// Unpaired lognormal *t*-test under a pre-specified [`AlternativeHypothesis`]
/// (`TwoSided`, `Greater: GM(A) > GM(B)`, or `Less: GM(A) < GM(B)`; Bland & Altman 1996).
pub fn lognormal_unpaired_t_test_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<UnpairedTResult, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.iter().any(|&v| v <= 0.0) || b.iter().any(|&v| v <= 0.0) {
        return Err(StatsError::InvalidParameter { name: "lognormal_x", value: 0.0 });
    }
    let la: Vec<f64> = a.iter().map(|v| v.ln()).collect();
    let lb: Vec<f64> = b.iter().map(|v| v.ln()).collect();
    let mut out = unpaired_t_test_with_alternative(&la, &lb, alternative, confidence)?;
    out.method_label = "Lognormal unpaired t test";
    out.geometric_mean_ratio = Some(out.difference.exp());
    out.geometric_mean_ratio_ci = Some(exp_ratio_ci(out.ci));
    Ok(out)
}

/// Complete output of a paired or ratio-paired Student *t*-test.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedTResult {
    /// Descriptive method label (`"Paired t test"` or `"Ratio paired t test"`).
    pub method_label: &'static str,
    /// Number of complete paired observations `(a_i, b_i)` (`n_pairs >= 2`).
    pub n_pairs: usize,
    /// Arithmetic mean of paired differences `mean(a - b)` (or `mean(ln(a / b))` for ratio paired *t*).
    pub mean_of_differences: f64,
    /// Sample standard deviation of paired differences (`n_pairs - 1` denominator).
    pub sd_of_differences: f64,
    /// Standard error of the mean difference `sd_of_differences / sqrt(n_pairs)`.
    pub sem_of_differences: f64,
    /// Two-sided or matching one-sided `t(df)` confidence interval `(lower, upper)` for `mean_of_differences` at configured `ConfidenceLevel` (`f64::INFINITY` / `f64::NEG_INFINITY` on open directional side).
    pub ci: (f64, f64),
    /// Paired Student *t* statistic `mean_of_differences / sem_of_differences`.
    pub t_statistic: f64,
    /// Degrees of freedom `n_pairs - 1` (`>= 1.0`).
    pub df: f64,
    /// Student *t*(df) *P* value under the pre-specified [`Self::alternative`].
    pub p_value: f64,
    /// True when `alternative` is [`AlternativeHypothesis::TwoSided`]; false when directional one-tailed.
    pub two_tailed: bool,
    /// Pre-specified hypothesis alternative (`TwoSided`, `Greater: mean(a - b) > 0`, or `Less: mean(a - b) < 0`).
    pub alternative: AlternativeHypothesis,
    /// Pearson correlation `r` assessing pairing effectiveness (`None` when `n_pairs < 3` or zero variance in either column).
    pub pairing_r: Option<f64>,
    /// Two-sided *P* value testing $H_0: \rho_{\text{pairing}} = 0$ on `n_pairs - 2` df (`None` when `n_pairs < 3` or `pairing_r` unavailable).
    pub pairing_p: Option<f64>,
    /// Standardized paired effect size `d_z = mean_of_differences / sd_of_differences` (Cohen 1988).
    pub cohens_dz: f64,
    /// Bias-corrected Hedges' `g_z = J(df) * d_z` (Hedges 1981); `None` when `df <= 1.0` (`n_pairs = 2`, gamma pole).
    pub hedges_gz: Option<f64>,
    /// Exact noncentral-*t* two-sided CI for `hedges_gz` (Steiger & Fouladi 1997); `None` when `hedges_gz` is `None` or inversion fails.
    pub hedges_gz_ci: Option<(f64, f64)>,
    /// Present for `ratio_paired_t_test`: geometric mean of ratios `exp(mean(ln(a / b)))`; `None` for additive `paired_t_test`.
    pub geometric_mean_ratio: Option<f64>,
    /// Present for `ratio_paired_t_test`: exponentiated `t(df)` CI `exp(ci)` for `geometric_mean_ratio`; `None` otherwise.
    pub geometric_mean_ratio_ci: Option<(f64, f64)>,
}

/// Paired *t*-test on matched pairs `(a_i, b_i)` analyzing `a_i - b_i`.
///
/// One-sample *t* on the differences with `n - 1` df (Student 1908; Zar 2010, ch. 9). Effect size
/// `d_z = mean(d) / sd(d)` (Cohen 1988), `g_z = J(n - 1) * d_z` (Hedges 1981), with a noncentral-*t*
/// interval (Steiger & Fouladi 1997) whose limits are scaled by `J`. The pairing check reports
/// Pearson `r` with a **two-sided** *p*-value for `H0: rho = 0` from `t = r sqrt((n-2)/(1-r^2))` on
/// `n - 2` df (returning `0` continuously at both `r = -1` and `r = +1` when `n >= 3`). Legacy
/// `two_tailed: false` maps to invariant [`AlternativeHypothesis::Greater`].
pub fn paired_t_test(a: &[f64], b: &[f64], two_tailed: bool, confidence: ConfidenceLevel) -> Result<PairedTResult, StatsError> {
    paired_t_test_with_alternative(a, b, alternative_from_two_tailed(two_tailed), confidence)
}

/// Paired *t*-test on matched pairs `(a_i, b_i)` under a pre-specified [`AlternativeHypothesis`]
/// (`TwoSided`, `Greater: mean(a - b) > 0`, or `Less: mean(a - b) < 0`; Student 1908; Zar 2010, ch. 9).
pub fn paired_t_test_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<PairedTResult, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.len() != b.len() {
        return Err(StatsError::DimensionMismatch { expected: a.len(), actual: b.len() });
    }
    let diffs: Vec<f64> = a.iter().zip(b.iter()).map(|(&x, &y)| x - y).collect();
    paired_t_test_from_diffs("Paired t test", &diffs, (a, b), "paired t-test differences", alternative, confidence)
}

/// Numerically stable within-pair log ratio `ln(a / b)` without catastrophic subtraction when `a ≈ b`.
fn log_ratio_stable(a: f64, b: f64) -> f64 {
    let ratio = a / b;
    if ratio.is_finite() && ratio > 0.0 { if (0.5..=2.0).contains(&ratio) { ((a - b) / b).ln_1p() } else { ratio.ln() } } else { a.ln() - b.ln() }
}

/// Minimal paired *t*-test core output shared by the full paired test and multiple-row hot loops.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PairedTCore {
    pub(crate) n_pairs: usize,
    pub(crate) mean_of_differences: f64,
    pub(crate) sd_of_differences: f64,
    pub(crate) sem_of_differences: f64,
    pub(crate) t_statistic: f64,
    pub(crate) df: f64,
    pub(crate) p_value: f64,
}

fn paired_t_test_core_from_diffs(diffs: &[f64], zero_var_ctx: &'static str, alternative: AlternativeHypothesis) -> Result<PairedTCore, StatsError> {
    let n = diffs.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "paired t-test", required: 2, actual: n });
    }
    let md = SummaryMoments::from_slice(diffs)?;
    let sd = md.sample_sd()?;
    if sd == 0.0 {
        return Err(StatsError::ZeroVariance { context: zero_var_ctx });
    }
    let sem = md.sem()?;
    let df = (n - 1) as f64;
    let t_stat = md.mean / sem;
    let p_value = student_t_p_for_alternative(t_stat, df, alternative)?;
    Ok(PairedTCore { n_pairs: n, mean_of_differences: md.mean, sd_of_differences: sd, sem_of_differences: sem, t_statistic: t_stat, df, p_value })
}

pub(crate) fn paired_t_test_core(a: &[f64], b: &[f64], alternative: AlternativeHypothesis) -> Result<PairedTCore, StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.len() != b.len() {
        return Err(StatsError::DimensionMismatch { expected: a.len(), actual: b.len() });
    }
    let diffs: Vec<f64> = a.iter().zip(b.iter()).map(|(&x, &y)| x - y).collect();
    paired_t_test_core_from_diffs(&diffs, "paired t-test differences", alternative)
}

fn paired_t_test_from_diffs(
    method_label: &'static str,
    diffs: &[f64],
    pair_for_r: (&[f64], &[f64]),
    zero_var_ctx: &'static str,
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<PairedTResult, StatsError> {
    let core = paired_t_test_core_from_diffs(diffs, zero_var_ctx, alternative)?;
    let n = core.n_pairs;
    let two_tailed = matches!(alternative, AlternativeHypothesis::TwoSided);
    let ci = t_ci_for_alternative(core.mean_of_differences, core.sem_of_differences, core.df, alternative, confidence)?;

    let (pa, pb) = pair_for_r;
    let (pairing_r, pairing_p) = if n >= 3 {
        if let Ok(r) = pearson_r(pa, pb) {
            let r_clamped = r.clamp_or_lo(-1.0, 1.0);
            let one_minus_r2 = 1.0 - r_clamped * r_clamped;
            let p_r = if one_minus_r2 > 0.0 {
                let tr = r_clamped * (((n - 2) as f64) / one_minus_r2).sqrt();
                student_t_two_sided_p(tr, (n - 2) as f64).ok()
            } else {
                Some(0.0)
            };
            (Some(r_clamped), p_r)
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let dz = core.mean_of_differences / core.sd_of_differences;
    let inv_sqrt_n = 1.0 / (n as f64).sqrt();
    let (gz, gz_ci) = hedges_g_with_ci(dz, core.t_statistic, core.df, inv_sqrt_n, confidence.percent())?;

    Ok(PairedTResult {
        method_label,
        n_pairs: n,
        mean_of_differences: core.mean_of_differences,
        sd_of_differences: core.sd_of_differences,
        sem_of_differences: core.sem_of_differences,
        ci,
        t_statistic: core.t_statistic,
        df: core.df,
        p_value: core.p_value,
        two_tailed,
        alternative,
        pairing_r,
        pairing_p,
        cohens_dz: dz,
        hedges_gz: gz,
        hedges_gz_ci: gz_ci,
        geometric_mean_ratio: None,
        geometric_mean_ratio_ci: None,
    })
}

/// Lean ratio paired *t*-test core returning `(core, ratio_ci, gm_a, gm_b)` without pairing
/// correlation or Hedges' `g_z` noncentral-*t* CI.
pub(crate) fn ratio_paired_t_test_core_with_arm_means(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<(PairedTCore, (f64, f64), f64, f64), StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.len() != b.len() {
        return Err(StatsError::DimensionMismatch { expected: a.len(), actual: b.len() });
    }
    if a.iter().any(|&v| v <= 0.0) || b.iter().any(|&v| v <= 0.0) {
        return Err(StatsError::InvalidParameter { name: "ratio_paired_x", value: 0.0 });
    }
    let log_ratios: Vec<f64> = a.iter().zip(b.iter()).map(|(&x, &y)| log_ratio_stable(x, y)).collect();
    let la: Vec<f64> = a.iter().map(|v| v.ln()).collect();
    let lb: Vec<f64> = b.iter().map(|v| v.ln()).collect();
    let core = paired_t_test_core_from_diffs(&log_ratios, "ratio paired t-test log ratios", alternative)?;
    let ci = t_ci_for_alternative(core.mean_of_differences, core.sem_of_differences, core.df, alternative, confidence)?;
    let ratio_ci = exp_ratio_ci(ci);
    let gm_a = SummaryMoments::from_slice(&la)?.mean.exp();
    let gm_b = SummaryMoments::from_slice(&lb)?.mean.exp();
    Ok((core, ratio_ci, gm_a, gm_b))
}

/// Ratio paired *t*-test on strictly positive pairs `(a_i, b_i)` analyzing `ln(a_i / b_i)`.
///
/// Paired *t* on log-transformed values; the back-transformed mean difference and CI are the
/// geometric mean ratio and its interval (Bland & Altman 1996). Legacy `two_tailed: false` maps to
/// invariant [`AlternativeHypothesis::Greater`].
pub fn ratio_paired_t_test(a: &[f64], b: &[f64], two_tailed: bool, confidence: ConfidenceLevel) -> Result<PairedTResult, StatsError> {
    ratio_paired_t_test_with_alternative(a, b, alternative_from_two_tailed(two_tailed), confidence)
}

/// Ratio paired *t*-test on strictly positive pairs `(a_i, b_i)` returning the test result
/// alongside per-arm geometric means `(gm_a, gm_b)` computed in a single `ln()` pass.
pub(crate) fn ratio_paired_t_test_with_arm_means(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<(PairedTResult, f64, f64), StatsError> {
    validate_finite_slice(a)?;
    validate_finite_slice(b)?;
    if a.len() != b.len() {
        return Err(StatsError::DimensionMismatch { expected: a.len(), actual: b.len() });
    }
    if a.iter().any(|&v| v <= 0.0) || b.iter().any(|&v| v <= 0.0) {
        return Err(StatsError::InvalidParameter { name: "ratio_paired_x", value: 0.0 });
    }
    let log_ratios: Vec<f64> = a.iter().zip(b.iter()).map(|(&x, &y)| log_ratio_stable(x, y)).collect();
    let la: Vec<f64> = a.iter().map(|v| v.ln()).collect();
    let lb: Vec<f64> = b.iter().map(|v| v.ln()).collect();
    let mut out =
        paired_t_test_from_diffs("Ratio paired t test", &log_ratios, (&la, &lb), "ratio paired t-test log ratios", alternative, confidence)?;
    out.geometric_mean_ratio = Some(out.mean_of_differences.exp());
    out.geometric_mean_ratio_ci = Some(exp_ratio_ci(out.ci));
    let gm_a = SummaryMoments::from_slice(&la)?.mean.exp();
    let gm_b = SummaryMoments::from_slice(&lb)?.mean.exp();
    Ok((out, gm_a, gm_b))
}

/// Ratio paired *t*-test on strictly positive pairs `(a_i, b_i)` under a pre-specified
/// [`AlternativeHypothesis`] (`TwoSided`, `Greater: GMR(A/B) > 1`, or `Less: GMR(A/B) < 1`;
/// Bland & Altman 1996).
pub fn ratio_paired_t_test_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    confidence: ConfidenceLevel,
) -> Result<PairedTResult, StatsError> {
    ratio_paired_t_test_with_arm_means(a, b, alternative, confidence).map(|(out, _, _)| out)
}

// ============================================================================
// TOST Equivalence Testing (Schuirmann 1987; Lakens 2017)
// ============================================================================

/// Plain-language conclusion of a Two One-Sided Tests (TOST) equivalence test at level `alpha`
/// (Schuirmann 1987; Lakens 2017).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TostDecision {
    /// Both one-sided tests reject non-equivalence (`p_tost < alpha`; the `(1 - 2 * alpha)` CI lies strictly inside `(raw_lower, raw_upper)`).
    Equivalent,
    /// Equivalence is ruled out: the `(1 - 2 * alpha)` TOST confidence interval lies completely outside `(raw_lower, raw_upper)` (`ci_upper <= raw_lower || ci_lower >= raw_upper`).
    NotEquivalent,
    /// Equivalence is neither established (`p_tost >= alpha`) nor ruled out: the `(1 - 2 * alpha)` TOST confidence interval overlaps `(raw_lower, raw_upper)`.
    Inconclusive,
}

impl TostDecision {
    /// Plain-language label for result sheets and reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Equivalent => "Equivalent",
            Self::NotEquivalent => "Not equivalent",
            Self::Inconclusive => "Inconclusive",
        }
    }
}

/// Complete output of a parametric Two One-Sided Tests (TOST) equivalence procedure
/// (Schuirmann 1987, doi:10.1007/BF01068419; Lakens 2017, doi:10.1177/1948550617697177).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TostResult {
    /// Descriptive test method label (`"Unpaired Student TOST"`, `"Welch's TOST"`, `"Paired TOST"`, or `"One-sample TOST"`).
    pub method_label: &'static str,
    /// Point estimate of the contrast (`mean_a - mean_b`, `mean(a - b)`, or `mean - hypothetical`).
    pub estimate: f64,
    /// Standard error of `estimate`.
    pub se: f64,
    /// Degrees of freedom (`n_a + n_b - 2`, Welch–Satterthwaite `df`, `n_pairs - 1`, or `n - 1`).
    pub df: f64,
    /// User-specified equivalence bounds `(lower, upper)` in `bounds_unit`.
    pub specified_bounds: (f64, f64),
    /// Scale unit of `specified_bounds` (`Raw` vs `Standardized`).
    pub bounds_unit: EquivalenceBoundsUnit,
    /// Standardizing SD used to convert standardized bounds to raw units (pooled SD for two-sample, SD of paired differences for paired, sample SD for one-sample), or `None` when `bounds_unit == EquivalenceBoundsUnit::Raw`.
    pub standardizing_sd: Option<f64>,
    /// Explicit description of the standardizing SD used when `bounds_unit == EquivalenceBoundsUnit::Standardized`.
    pub standardizing_sd_label: Option<&'static str>,
    /// Effective equivalence bounds `(raw_lower, raw_upper)` in raw data units.
    pub raw_bounds: (f64, f64),
    /// Lower-bound one-sided *t* statistic `(estimate - raw_lower) / se` testing $H_{01}: \Delta \le \Delta_L$.
    pub t_lower: f64,
    /// Lower-bound one-sided *p*-value $P(T_{\text{df}} \ge t_{\text{lower}})$.
    pub p_lower: f64,
    /// Upper-bound one-sided *t* statistic `(estimate - raw_upper) / se` testing $H_{02}: \Delta \ge \Delta_U$.
    pub t_upper: f64,
    /// Upper-bound one-sided *p*-value $P(T_{\text{df}} \le t_{\text{upper}})$.
    pub p_upper: f64,
    /// Overall TOST equivalence *p*-value $\max(p_{\text{lower}}, p_{\text{upper}})$.
    pub p_tost: f64,
    /// One-sided significance level $\alpha = 1 - \text{confidence\_level}$.
    pub alpha: f64,
    /// Two-sided TOST confidence interval percentage $(1 - 2\alpha) \times 100$ (e.g. `90.0` at $\alpha = 0.05$).
    pub ci_percent: f64,
    /// Two-sided $(1 - 2\alpha)$ confidence interval `(ci_lo, ci_hi)` for `estimate` (directly comparable to `raw_bounds`).
    pub ci_tost: (f64, f64),
    /// Two-sided NHST *p*-value for $H_0: \Delta = 0$, paired with `p_tost` to distinguish `"Not equivalent"` from `"Inconclusive"` (Lakens 2017).
    pub nhst_p_two_sided: f64,
    /// Plain-language equivalence decision (`"Equivalent"`, `"Not equivalent"`, or `"Inconclusive"`).
    pub decision: TostDecision,
}

/// Returns `true` when `method` supports Two One-Sided Tests (TOST) equivalence testing
/// (`UnpairedT`, `WelchT`, `PairedT`, or `OneSampleT`).
#[must_use]
pub const fn two_group_method_supports_tost(method: curvebook_doc::TwoGroupMethod) -> bool {
    matches!(
        method,
        curvebook_doc::TwoGroupMethod::UnpairedT
            | curvebook_doc::TwoGroupMethod::WelchT
            | curvebook_doc::TwoGroupMethod::PairedT
            | curvebook_doc::TwoGroupMethod::OneSampleT { .. }
    )
}

/// Returns `true` when `method` supports two-group nonparametric bootstrap confidence intervals
/// (all two-group comparisons; one-sample tests are excluded).
#[must_use]
pub const fn two_group_method_supports_bootstrap_ci(method: curvebook_doc::TwoGroupMethod) -> bool {
    !matches!(
        method,
        curvebook_doc::TwoGroupMethod::OneSampleT { .. }
            | curvebook_doc::TwoGroupMethod::OneSampleWilcoxon { .. }
            | curvebook_doc::TwoGroupMethod::OneSampleRatioT { .. }
    )
}

fn validate_equivalence_spec(eq: EquivalenceSpec, confidence: ConfidenceLevel) -> Result<f64, StatsError> {
    if !eq.lower.is_finite() {
        return Err(StatsError::InvalidParameter { name: "equivalence.lower", value: eq.lower });
    }
    if !eq.upper.is_finite() {
        return Err(StatsError::InvalidParameter { name: "equivalence.upper", value: eq.upper });
    }
    if eq.lower >= eq.upper {
        return Err(StatsError::InvalidParameter { name: "equivalence_bounds_order", value: eq.lower });
    }
    let alpha = confidence.alpha();
    if !alpha.is_finite() || alpha <= 0.0 || alpha >= 0.5 {
        return Err(StatsError::InvalidParameter { name: "equivalence_alpha", value: alpha });
    }
    Ok(alpha)
}

struct TostContrastInput {
    method_label: &'static str,
    estimate: f64,
    se: f64,
    df: f64,
    std_sd: f64,
    std_sd_label: &'static str,
    ncp_scale: f64,
}

fn tost_from_contrast(input: TostContrastInput, eq: EquivalenceSpec, confidence: ConfidenceLevel) -> Result<TostResult, StatsError> {
    let TostContrastInput { method_label, estimate, se, df, std_sd, std_sd_label, ncp_scale } = input;
    let alpha = validate_equivalence_spec(eq, confidence)?;
    if !estimate.is_finite() || !se.is_finite() || se <= 0.0 {
        return Err(StatsError::ZeroVariance { context: method_label });
    }
    if !df.is_finite() || df <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "tost_df", value: df });
    }

    let (raw_lower, raw_upper, standardizing_sd, standardizing_sd_label) = match eq.unit {
        EquivalenceBoundsUnit::Raw => (eq.lower, eq.upper, None, None),
        EquivalenceBoundsUnit::Standardized => {
            if !std_sd.is_finite() || std_sd <= 0.0 {
                return Err(StatsError::ZeroVariance { context: "TOST standardized bounds" });
            }
            if !ncp_scale.is_finite() || ncp_scale <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "tost_ncp_scale", value: ncp_scale });
            }
            (eq.lower * std_sd, eq.upper * std_sd, Some(std_sd), Some(std_sd_label))
        }
    };

    let t_lower = (estimate - raw_lower) / se;
    let t_upper = (estimate - raw_upper) / se;
    let nhst_t = estimate / se;
    let (p_lower, p_upper) = match eq.unit {
        EquivalenceBoundsUnit::Raw => (student_t_sf(t_lower, df)?.clamp_or_lo(0.0, 1.0), student_t_cdf(t_upper, df)?.clamp_or_lo(0.0, 1.0)),
        EquivalenceBoundsUnit::Standardized => {
            // Exact noncentral-t TOST for standardized Cohen's d margins (Steiger & Fouladi 1997;
            // Goulet-Pelletier & Cousineau 2018; Caldwell 2022): under H_0k: delta = d_k,
            // T = estimate / se ~ t(df, ncp = d_k * ncp_scale), accounting for sampling error in SD.
            let ncp_lower = eq.lower * ncp_scale;
            let ncp_upper = eq.upper * ncp_scale;
            (nct_sf(nhst_t, df, ncp_lower)?.clamp_or_lo(0.0, 1.0), nct_cdf(nhst_t, df, ncp_upper)?.clamp_or_lo(0.0, 1.0))
        }
    };
    let p_tost = p_lower.max(p_upper);

    let ci_percent = (1.0 - 2.0 * alpha) * 100.0;
    let ci_tost = match eq.unit {
        EquivalenceBoundsUnit::Raw => {
            let t_crit_tost = student_t_two_sided_isf(2.0 * alpha, df)?;
            (estimate - t_crit_tost * se, estimate + t_crit_tost * se)
        }
        EquivalenceBoundsUnit::Standardized => {
            if let Ok((ncp_lo, ncp_hi)) = noncentral_t_ci(nhst_t, df, ci_percent) {
                ((ncp_lo / ncp_scale) * std_sd, (ncp_hi / ncp_scale) * std_sd)
            } else {
                let t_crit_tost = student_t_two_sided_isf(2.0 * alpha, df)?;
                (estimate - t_crit_tost * se, estimate + t_crit_tost * se)
            }
        }
    };

    let nhst_p_two_sided = student_t_two_sided_p(nhst_t, df)?.clamp_or_lo(0.0, 1.0);

    let decision = if p_tost < alpha {
        TostDecision::Equivalent
    } else if ci_tost.1 <= raw_lower || ci_tost.0 >= raw_upper {
        TostDecision::NotEquivalent
    } else {
        TostDecision::Inconclusive
    };

    Ok(TostResult {
        method_label,
        estimate,
        se,
        df,
        specified_bounds: (eq.lower, eq.upper),
        bounds_unit: eq.unit,
        standardizing_sd,
        standardizing_sd_label,
        raw_bounds: (raw_lower, raw_upper),
        t_lower,
        p_lower,
        t_upper,
        p_upper,
        p_tost,
        alpha,
        ci_percent,
        ci_tost,
        nhst_p_two_sided,
        decision,
    })
}

/// Evaluate TOST equivalence from an already-computed [`UnpairedTResult`] (raw or pre-summarized;
/// Schuirmann 1987; Lakens 2017; Goulet-Pelletier & Cousineau 2018; Caldwell 2022).
///
/// Standardized bounds (`EquivalenceBoundsUnit::Standardized`) convert via the pooled standard
/// deviation $s_p = \sqrt{((n_a - 1) s_a^2 + (n_b - 1) s_b^2) / (n_a + n_b - 2)}$ and evaluate
/// exact noncentral-*t* tails with `ncp = d_bound * sqrt(n_a * n_b / (n_a + n_b))` for pooled
/// Student TOST, or Welch–Satterthwaite `df` with `ncp = d_bound * (s_p / SE_Welch)` for Welch
/// TOST (Goulet-Pelletier & Cousineau 2018; Caldwell 2022).
pub fn tost_from_unpaired_result(
    out: &UnpairedTResult,
    welch: bool,
    eq: EquivalenceSpec,
    confidence: ConfidenceLevel,
) -> Result<TostResult, StatsError> {
    let df_pool = (out.n_a + out.n_b).saturating_sub(2) as f64;
    let s_max = out.sd_a.max(out.sd_b);
    let sp = if s_max > 0.0 && df_pool > 0.0 {
        let sa = out.sd_a / s_max;
        let sb = out.sd_b / s_max;
        let na_m1 = out.n_a.saturating_sub(1) as f64;
        let nb_m1 = out.n_b.saturating_sub(1) as f64;
        s_max * ((na_m1 * sa * sa + nb_m1 * sb * sb) / df_pool).sqrt()
    } else {
        0.0
    };
    let ncp_scale = if welch {
        if out.se_difference > 0.0 { sp / out.se_difference } else { 0.0 }
    } else {
        let na = out.n_a as f64;
        let nb = out.n_b as f64;
        ((na * nb) / (na + nb)).sqrt()
    };
    let label = if welch { "Welch's TOST" } else { "Unpaired Student TOST" };
    tost_from_contrast(
        TostContrastInput {
            method_label: label,
            estimate: out.difference,
            se: out.se_difference,
            df: out.df,
            std_sd: sp,
            std_sd_label: "Pooled SD",
            ncp_scale,
        },
        eq,
        confidence,
    )
}

/// Evaluate TOST equivalence from an already-computed [`PairedTResult`] (Schuirmann 1987; Lakens 2017).
///
/// Standardized bounds (`EquivalenceBoundsUnit::Standardized`) use the SD of paired differences
/// (`out.sd_of_differences`) and exact noncentral-*t* tails with `ncp = d_bound * sqrt(n_pairs)`.
pub fn tost_from_paired_result(out: &PairedTResult, eq: EquivalenceSpec, confidence: ConfidenceLevel) -> Result<TostResult, StatsError> {
    tost_from_contrast(
        TostContrastInput {
            method_label: "Paired TOST",
            estimate: out.mean_of_differences,
            se: out.sem_of_differences,
            df: out.df,
            std_sd: out.sd_of_differences,
            std_sd_label: "SD of paired differences",
            ncp_scale: (out.n_pairs as f64).sqrt(),
        },
        eq,
        confidence,
    )
}

/// Evaluate TOST equivalence from an already-computed [`OneSampleTResult`] (raw or pre-summarized;
/// Schuirmann 1987; Lakens 2017).
///
/// Standardized bounds (`EquivalenceBoundsUnit::Standardized`) use the sample standard deviation
/// (`out.sd`) and exact noncentral-*t* tails with `ncp = d_bound * sqrt(n)`.
pub fn tost_from_one_sample_result(out: &OneSampleTResult, eq: EquivalenceSpec, confidence: ConfidenceLevel) -> Result<TostResult, StatsError> {
    tost_from_contrast(
        TostContrastInput {
            method_label: "One-sample TOST",
            estimate: out.discrepancy,
            se: out.sem,
            df: out.df,
            std_sd: out.sd,
            std_sd_label: "Sample SD",
            ncp_scale: (out.n as f64).sqrt(),
        },
        eq,
        confidence,
    )
}

/// Unpaired Student *t* Two One-Sided Tests (TOST) equivalence procedure (Schuirmann 1987; Lakens 2017).
///
/// Evaluates $H_{01}: (\mu_a - \mu_b) \le \Delta_L$ and $H_{02}: (\mu_a - \mu_b) \ge \Delta_U$
/// using pooled variance on $n_a + n_b - 2$ degrees of freedom at one-sided level $\alpha = 1 - \text{confidence}$.
/// Standardized bounds are converted via pooled SD.
pub fn tost_unpaired_student(a: &[f64], b: &[f64], eq: EquivalenceSpec, confidence: ConfidenceLevel) -> Result<TostResult, StatsError> {
    validate_equivalence_spec(eq, confidence)?;
    let out = unpaired_t_test(a, b, true, confidence)?;
    tost_from_unpaired_result(&out, false, eq, confidence)
}

/// Unpaired Welch *t* Two One-Sided Tests (TOST) equivalence procedure (Schuirmann 1987; Lakens 2017).
///
/// Evaluates $H_{01}: (\mu_a - \mu_b) \le \Delta_L$ and $H_{02}: (\mu_a - \mu_b) \ge \Delta_U$
/// using unpooled standard error and Welch–Satterthwaite fractional degrees of freedom at one-sided
/// level $\alpha = 1 - \text{confidence}$. Standardized bounds are converted via pooled SD.
pub fn tost_welch(a: &[f64], b: &[f64], eq: EquivalenceSpec, confidence: ConfidenceLevel) -> Result<TostResult, StatsError> {
    validate_equivalence_spec(eq, confidence)?;
    let out = welch_t_test(a, b, true, confidence)?;
    tost_from_unpaired_result(&out, true, eq, confidence)
}

/// Paired *t* Two One-Sided Tests (TOST) equivalence procedure on within-subject differences `a_i - b_i`
/// (Schuirmann 1987; Lakens 2017).
///
/// Standardized bounds are converted via the sample SD of paired differences.
pub fn tost_paired(a: &[f64], b: &[f64], eq: EquivalenceSpec, confidence: ConfidenceLevel) -> Result<TostResult, StatsError> {
    validate_equivalence_spec(eq, confidence)?;
    let out = paired_t_test(a, b, true, confidence)?;
    tost_from_paired_result(&out, eq, confidence)
}

/// One-sample *t* Two One-Sided Tests (TOST) equivalence procedure comparing `mean(values) - hypothetical`
/// against equivalence bounds `[lower, upper]` (Schuirmann 1987; Lakens 2017).
///
/// Standardized bounds are converted via the sample SD.
pub fn tost_one_sample(values: &[f64], hypothetical: f64, eq: EquivalenceSpec, confidence: ConfidenceLevel) -> Result<TostResult, StatsError> {
    validate_equivalence_spec(eq, confidence)?;
    let out = crate::column::one_sample_t_test(values, hypothetical, true, confidence)?;
    tost_from_one_sample_result(&out, eq, confidence)
}
