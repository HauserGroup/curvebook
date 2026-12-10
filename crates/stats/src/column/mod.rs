//! Column descriptive statistics, exact binomial median CIs, normality & lognormality tests,
//! outlier identification (Grubbs & ROUT), and one-sample hypothesis tests.
//!
//! References (D1 citation pass 2026-11-18; other routines cite their sources inline):
//! - Chan, T. F., Golub, G. H., & LeVeque, R. J. (1983). Algorithms for computing the sample
//!   variance: Analysis and recommendations. *The American Statistician*, 37(3), 242-247.
//!   `doi:10.1080/00031305.1983.10483115`.
//! - Student (1908). The probable error of a mean. *Biometrika*, 6(1), 1-25.
//!   `doi:10.1093/biomet/6.1.1`.
//! - Grubbs, F. E. (1969). Procedures for detecting outlying observations in samples.
//!   *Technometrics*, 11(1), 1-21. `doi:10.1080/00401706.1969.10490657`.
//! - Motulsky, H. J., & Brown, R. E. (2006). Detecting outliers when fitting data with nonlinear
//!   regression – a new method based on robust nonlinear regression and the false discovery rate.
//!   *BMC Bioinformatics*, 7, 123. `doi:10.1186/1471-2105-7-123`.
//! - Hollander, M., Wolfe, D. A., & Chicken, E. (2014). *Nonparametric Statistical Methods* (3rd ed.).
//!   Wiley. Ch. 3 (signed-rank Hodges–Lehmann pseudomedian & Walsh-average confidence intervals).

mod moments;
mod outliers;
mod sheet;
mod wilcoxon;

pub use moments::{
    DescriptiveSummary, MedianCi, NormalityBatteryResult, NormalityTestOutcome, PooledSummaryResult, PreferredDistribution, anderson_darling,
    dagostino_pearson_k2, exact_binomial_median_ci, lilliefors_ks, normality_battery, qq_expected_quantiles, shapiro_wilk, summarize_column,
    summarize_pre_summarized_points,
};
pub use outliers::{GrubbsResult, OutlierFlag, RoutResult, grubbs_outliers, rout_outliers};
#[allow(unused_imports)]
pub(crate) use sheet::{
    DescriptiveSeriesExtraction, IndexedIntervalSummarySeries, IndexedPooledSeries, IndexedRawSeries, IndexedSpreadOnlySeries,
    extract_indexed_series_for_descriptive,
};
pub use sheet::{extract_series_for_descriptive, run_descriptive_analysis, run_outlier_analysis};
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use wilcoxon::hodges_lehmann_one_sample;
#[allow(unused_imports)]
pub(crate) use wilcoxon::{
    HedgesEstimate, HodgesLehmannWithCoverage, alternative_from_two_tailed, hedges_g_with_ci, hedges_j_factor,
    hodges_lehmann_one_sample_with_coverage, ks_asymptotic_p, student_t_p_for_alternative, wilcoxon_asymptotic_p, wilcoxon_exact_hl_ci_rank,
    wilcoxon_exact_p, wilcoxon_max_achievable_coverage_percent,
};
pub use wilcoxon::{
    OneSampleTResult, OneSampleWilcoxonResult, one_sample_ks_normal, one_sample_ks_normal_at_alpha, one_sample_t_test,
    one_sample_t_test_with_alternative, one_sample_wilcoxon, one_sample_wilcoxon_with_alternative,
};
