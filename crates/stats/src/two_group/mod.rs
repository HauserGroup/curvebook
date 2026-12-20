//! Two-group parametric and nonparametric hypothesis tests, standardized effect sizes with
//! exact noncentral-*t* confidence intervals, variance homogeneity tests, and Bland–Altman agreement.
//!
//! # References
//!
//! Full bibliographic details for the methods implemented in this module; individual items cite
//! them in short `Author (Year)` form.
//!
//! - Student (1908). The probable error of a mean. *Biometrika* 6(1):1–25. doi:10.1093/biomet/6.1.1
//! - Welch, B. L. (1947). The generalization of 'Student's' problem when several different population
//!   variances are involved. *Biometrika* 34(1–2):28–35. doi:10.1093/biomet/34.1-2.28
//! - Satterthwaite, F. E. (1946). An approximate distribution of estimates of variance components.
//!   *Biometrics Bulletin* 2(6):110–114. doi:10.2307/3002019
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall. Ch. 7 (one-sample),
//!   ch. 8 (two-sample, including the variance-ratio *F* test), ch. 9 (paired-sample hypotheses).
//! - Levene, H. (1960). Robust tests for equality of variances. In I. Olkin et al. (Eds.),
//!   *Contributions to Probability and Statistics: Essays in Honor of Harold Hotelling*, pp. 278–292.
//!   Stanford University Press.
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
//! - Wilcoxon, F. (1945). Individual comparisons by ranking methods. *Biometrics Bulletin* 1(6):80–83.
//!   doi:10.2307/3001968
//! - Mann, H. B., & Whitney, D. R. (1947). On a test of whether one of two random variables is
//!   stochastically larger than the other. *Annals of Mathematical Statistics* 18(1):50–60.
//!   doi:10.1214/aoms/1177730491
//! - Brunner, E., & Munzel, U. (2000). The nonparametric Behrens-Fisher problem: Asymptotic theory
//!   and a small-sample approximation. *Biometrical Journal* 42(1):17–25.
//!   doi:10.1002/(SICI)1521-4036(200001)42:1<17::AID-BIMJ17>3.0.CO;2-U
//! - Neubert, K., & Brunner, E. (2007). A studentized permutation test for the non-parametric
//!   Behrens-Fisher problem. *Computational Statistics & Data Analysis* 51(10):5192–5204.
//!   doi:10.1016/j.csda.2006.08.024
//! - Streitberg, B., & Röhmel, J. (1986). Exact distributions for permutation and rank tests:
//!   An introduction to some recently published algorithms. *Statistical Software Newsletter*
//!   12(1):10–17.
//! - Pratt, J. W. (1959). Remarks on zeros and ties in the Wilcoxon signed rank procedures.
//!   *Journal of the American Statistical Association* 54(287):655–667. doi:10.1080/01621459.1959.10501526
//! - Hodges, J. L., & Lehmann, E. L. (1963). Estimates of location based on rank tests.
//!   *Annals of Mathematical Statistics* 34(2):598–611. doi:10.1214/aoms/1177704172
//! - Monahan, J. F. (1984). Algorithm 616: Fast computation of the Hodges–Lehmann location estimator.
//!   *ACM Transactions on Mathematical Software* 10(3):265–270. doi:10.1145/1271.319414
//! - Hollander, M., Wolfe, D. A., & Chicken, E. (2014). *Nonparametric Statistical Methods* (3rd ed.).
//!   Wiley. Ch. 3 (paired/one-sample location: signed-rank test, Walsh-average estimator), ch. 4
//!   (two-sample location: rank-sum test, Hodges–Lehmann shift estimator, Moses interval).
//! - Conover, W. J. (1999). *Practical Nonparametric Statistics* (3rd ed.). Wiley.
//! - Dixon, W. J., & Mood, A. M. (1946). The statistical sign test. *Journal of the American
//!   Statistical Association* 41:557–566.
//! - Cliff, N. (1993). Dominance statistics: Ordinal analyses to answer ordinal questions.
//!   *Psychological Bulletin* 114(3):494–509. doi:10.1037/0033-2909.114.3.494
//! - Wendt, H. W. (1972). Dealing with a common problem in social science: A simplified rank-biserial
//!   coefficient of correlation based on the U statistic. *European Journal of Social Psychology* 2.
//!   doi:10.1002/ejsp.2420020412
//! - Kerby, D. S. (2014). The simple difference formula: An approach to teaching nonparametric
//!   correlation. *Comprehensive Psychology* 3. doi:10.2466/11.IT.3.1
//! - Smirnov, N. (1948). Table for estimating the goodness of fit of empirical distributions.
//!   *Annals of Mathematical Statistics* 19(2):279–281. doi:10.1214/aoms/1177730256
//! - Hodges, J. L. (1958). The significance probability of the Smirnov two-sample test.
//!   *Arkiv för Matematik* 3(5):469–486. doi:10.1007/BF02589501
//! - Bland, J. M., & Altman, D. G. (1986). Statistical methods for assessing agreement between two
//!   methods of clinical measurement. *Lancet* 327(8476):307–310. doi:10.1016/S0140-6736(86)90837-8
//! - Bland, J. M., & Altman, D. G. (1999). Measuring agreement in method comparison studies.
//!   *Statistical Methods in Medical Research* 8(2):135–160. doi:10.1177/096228029900800204
//! - Schuirmann, D. J. (1987). A comparison of the Two One-Sided Tests Procedure and the Power
//!   Approach for assessing the equivalence of average bioavailability. *Journal of Pharmacokinetics
//!   and Biopharmaceutics* 15(6):657–680. doi:10.1007/BF01068419
//! - Lakens, D. (2017). Equivalence tests: A practical primer for t tests, correlations, and
//!   meta-analyses. *Social Psychological and Personality Science* 8(4):355–362.
//!   doi:10.1177/1948550617697177
//! - Rouder, J. N., Speckman, P. L., Sun, D., Morey, R. D., & Iverson, G. (2009). Bayesian *t*
//!   tests for accepting and rejecting the null hypothesis. *Psychonomic Bulletin & Review*
//!   16(2):225–237. doi:10.3758/PBR.16.2.225
//! - Jeffreys, H. (1961). *Theory of Probability* (3rd ed.). Oxford University Press.
//! - Ly, A., Verhagen, J., & Wagenmakers, E.-J. (2016). Harold Jeffreys's default Bayes factor
//!   hypothesis tests: Explanation, extension, and application in psychology. *Journal of
//!   Mathematical Psychology* 72:19–32.
//!
//! Module layout: default JZS Bayes factors (`bayes`), variance-homogeneity tests (`variance`),
//! parametric *t*-tests and standardized effect sizes (`parametric`), nonparametric rank/sign/KS
//! tests (`nonparametric`), Bland–Altman method comparison (`bland_altman`), row-wise multiple
//! testing (`multiple_row`), and the `ResultSheet` builders (`sheet`). Every public item is
//! re-exported here.

mod bayes;
mod bland_altman;
mod cliff;
mod multiple_row;
mod nonparametric;
mod parametric;
mod sheet;
mod shift_function;
mod variance;
mod yuen;

#[cfg(test)]
mod tests;

pub use crate::lognormal::{
    OneSampleRatioTResult, lognormal_welch_t_test, lognormal_welch_t_test_with_alternative, one_sample_ratio_t_test,
    one_sample_ratio_t_test_with_alternative,
};
pub use bayes::{
    JZS_DEFAULT_PRIOR_SCALE_R, JZS_ROBUSTNESS_GRID_R, JZS_ULTRAWIDE_PRIOR_SCALE_R, JZS_WIDE_PRIOR_SCALE_R, JzsBayesFactorResult, JzsRobustnessPoint,
    JzsRobustnessPointOutcome, jzs_robustness_curve, jzs_robustness_curve_partial, jzs_t_bayes_factor, two_group_method_supports_jzs_bayes_factor,
};
pub use bland_altman::{BlandAltmanResult, bland_altman};
pub use multiple_row::{MultipleRowTestEntry, multiple_row_t_tests};
pub use nonparametric::{
    BRUNNER_MUNZEL_DEFAULT_PERMUTATIONS, BRUNNER_MUNZEL_DEFAULT_SEED, BRUNNER_MUNZEL_MAX_PERMUTATION_WORK, BRUNNER_MUNZEL_MAX_PERMUTATIONS,
    BRUNNER_MUNZEL_MIN_PERMUTATIONS, BrunnerMunzelPMethod, BrunnerMunzelResult, MannWhitneyPMethod, MannWhitneyResult, PairedSignTestResult,
    TwoSampleKsResult, WilcoxonMatchedResult, brunner_munzel, brunner_munzel_with_alternative, brunner_munzel_with_method,
    brunner_munzel_with_options, ks_two_sample, mann_whitney_u, mann_whitney_u_with_alternative, mann_whitney_u_with_method, paired_sign_test,
    paired_sign_test_with_alternative, wilcoxon_matched_pairs, wilcoxon_matched_pairs_with_alternative,
};
pub(crate) use parametric::ratio_paired_t_test_with_arm_means;
pub use parametric::{
    PairedTResult, TostDecision, TostResult, TwoGroupEffectSizes, UnpairedTResult, lognormal_unpaired_t_test,
    lognormal_unpaired_t_test_with_alternative, one_sample_t_test_from_summary, one_sample_t_test_from_summary_with_alternative, paired_t_test,
    paired_t_test_with_alternative, ratio_paired_t_test, ratio_paired_t_test_with_alternative, tost_from_one_sample_result, tost_from_paired_result,
    tost_from_unpaired_result, tost_one_sample, tost_paired, tost_unpaired_student, tost_welch, two_group_method_supports_bootstrap_ci,
    two_group_method_supports_tost, unpaired_t_test, unpaired_t_test_from_summary, unpaired_t_test_from_summary_with_alternative,
    unpaired_t_test_with_alternative, welch_t_test, welch_t_test_from_summary, welch_t_test_from_summary_with_alternative,
    welch_t_test_with_alternative,
};
pub use sheet::{run_bland_altman_analysis, run_multiple_row_t_tests_analysis, run_two_group_analysis, run_two_group_analysis_cancellable};
pub use shift_function::{SHIFT_FUNCTION_DECILES, ShiftFunctionDecile, ShiftFunctionResult, doksum_shift_function};
pub(crate) use variance::levene_variance_core;
pub use variance::{LeveneTestResult, VarianceFTestResult, f_test_variances, levene_variance_test};
pub use yuen::{PairedYuenResult, UnpairedYuenResult, yuen_paired_test, yuen_unpaired_test};
pub(crate) use yuen::{yuen_paired_estimate_and_se, yuen_unpaired_diff_and_se};

pub(super) fn sample_median_unsorted(values: &[f64]) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let m = sorted.len();
    if m % 2 == 1 {
        sorted[m / 2]
    } else {
        let lo = sorted[m / 2 - 1];
        let hi = sorted[m / 2];
        let diff = hi - lo;
        if diff.is_finite() { lo + 0.5 * diff } else { 0.5 * lo + 0.5 * hi }
    }
}

pub(super) use curvebook_stats_core::is_cancelled;

pub(super) const fn legacy_two_tailed_to_alternative(two_tailed: bool) -> curvebook_doc::analysis::AlternativeHypothesis {
    if two_tailed { curvebook_doc::analysis::AlternativeHypothesis::TwoSided } else { curvebook_doc::analysis::AlternativeHypothesis::Greater }
}
