//! Deterministic seeded nonparametric bootstrap confidence intervals (Percentile and BCa).
//!
//! Provides a shared, bounded, platform-deterministic resampling engine built on
//! [`curvebook_math::rng::DeterministicRng`] for one-sample, unpaired two-sample, and paired
//! statistics, together with convenience kernels for the sample mean, sample median, two-group
//! mean difference, two-group median difference, Hedges' *g*, and Cliff's *delta*.
//!
//! # References
//!
//! - Efron, B. (1987). Better bootstrap confidence intervals. *Journal of the American
//!   Statistical Association*, 82(397), 171-185. `doi:10.1080/01621459.1987.10478410`.
//! - Efron, B., & Tibshirani, R. J. (1993). *An Introduction to the Bootstrap*. Chapman & Hall/CRC.
//!   Ch. 13-14. `doi:10.1201/9780429246593`.
//! - DiCiccio, T. J., & Efron, B. (1996). Bootstrap confidence intervals. *Statistical Science*,
//!   11(3), 189-228. `doi:10.1214/ss/1032280214`.
//! - Hedges, L. V. (1981). Distribution theory for Glass's estimator of effect size and related
//!   estimators. *Journal of Educational Statistics*, 6(2), 107-128.
//!   `doi:10.3102/10769986006002107`.
//! - Cliff, N. (1993). Dominance statistics: Ordinal analyses to answer ordinal questions.
//!   *Psychological Bulletin*, 114(3), 494-509. `doi:10.1037/0033-2909.114.3.494`.
//! - Silverman, B. W. (1986). *Density Estimation for Statistics and Data Analysis*. Chapman & Hall,
//!   eq. 3.31 (Gaussian kernel density rule-of-thumb bandwidth `0.9 * min(s, IQR / 1.34) * n^(-1/5)`).
//! - Cumming, G. (2012). *Understanding the New Statistics: Effect Sizes, Confidence Intervals, and
//!   Meta-Analysis*. Routledge. `doi:10.4324/9780203807002`.
//! - Ho, J., Tumkaya, T., Aryal, S., Choi, H., & Claridge-Chang, A. (2019). Moving beyond
//!   *P* values: data analysis with estimation graphics. *Nature Methods*, 16(7), 565-566.
//!   `doi:10.1038/s41592-019-0470-3`.
//! - Hesterberg, T. C. (2015). What teachers should know about the bootstrap: Resampling in the
//!   undergraduate statistics curriculum. *The American Statistician*, 69(4), 371-386.
//!   `doi:10.1080/00031305.2015.1089789`.
//! - Wilcox, R. R. (2017). *Introduction to Robust Estimation and Hypothesis Testing* (4th ed.).
//!   Academic Press. §5.3.2 (`yuenbt` studentized bootstrap-*t*) and §5.9.2 (paired bootstrap-*t*).

mod bca;
mod estimators;
mod kde;
mod resampling;
mod types;

pub use bca::{bca_adjusted_quantiles, bca_jackknife_acceleration, bca_two_sample_jackknife_acceleration};
pub(crate) use estimators::bootstrap_one_sample_harrell_davis_quantiles_sorted;
pub use estimators::{
    bootstrap_one_sample_harrell_davis_quantile, bootstrap_one_sample_median, bootstrap_two_group_effect_distribution, bootstrap_two_group_paired,
    bootstrap_two_group_paired_with_distributions, bootstrap_two_group_paired_with_distributions_cancellable, bootstrap_two_group_unpaired,
    bootstrap_two_group_unpaired_with_distributions, bootstrap_two_group_unpaired_with_distributions_cancellable,
    bootstrap_yuen_paired_studentized_t, bootstrap_yuen_paired_studentized_t_cancellable, bootstrap_yuen_unpaired_studentized_t,
    bootstrap_yuen_unpaired_studentized_t_cancellable, paired_hedges_gz_stat, sample_mean_stat, sample_median_stat, two_group_cliffs_delta_stat,
    two_group_hedges_g_stat, two_group_mean_diff_stat, two_group_median_diff_stat,
};
pub use kde::{DEFAULT_BOOTSTRAP_KDE_SAMPLES, gaussian_kde_profile_sorted};
pub use resampling::{bootstrap_ci_one_sample, bootstrap_ci_paired, bootstrap_ci_two_sample, validate_bootstrap_spec};
pub use types::{
    BcaParameters, BootstrapCiResult, BootstrapDensityCurve, BootstrapDistributionResult, MAX_BCA_GENERIC_JACKKNIFE_SIZE,
    MAX_BOOTSTRAP_RESAMPLE_WORK, MAX_BOOTSTRAP_SAMPLE_SIZE, StudentizedBootstrapCiResult, TwoGroupBootstrapDistributions, TwoGroupBootstrapSummary,
};

#[cfg(test)]
use crate::common::sorted_finite;
#[cfg(test)]
use crate::error::StatsError;
#[cfg(test)]
use bca::{bca_one_sample_acceleration_partial, bca_two_sample_acceleration_partial};
#[cfg(test)]
use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec};
#[cfg(test)]
use curvebook_math::ConfidenceLevel;
#[cfg(test)]
use curvebook_math::quantile::harrell_davis_weights;
#[cfg(test)]
use estimators::{
    jackknife_one_sample_harrell_davis_sorted, jackknife_one_sample_medians, jackknife_paired_hedges_gz_accel, jackknife_two_group_hedges_g_accel,
    median_in_place, paired_hedges_gz_from_diffs,
};
#[cfg(test)]
use resampling::min_valid_bootstrap_replicates;

#[cfg(test)]
#[path = "../bootstrap_tests.rs"]
mod tests;
