//! Multiple comparisons (FWER) and False Discovery Rate (FDR) adjustment engines.
//!
//! Supports all 14+ procedures: Unadjusted, Tukey–Kramer, Šídák, Bonferroni, Holm–Šídák,
//! Holm–Bonferroni, Dunnett, Dunnett's T3, Games–Howell, Tamhane's T2, Dunn's rank-sum,
//! Fisher's LSD, Student–Newman–Keuls, Benjamini–Hochberg, Benjamini–Yekutieli, and
//! two-stage Benjamini–Krieger–Yekutieli, plus post-hoc linear trend testing.
//!
//! Each routine below cites its source in short `Author (Year)` form; full details are listed
//! here once. Hsu (1996) is the general reference for the familywise procedures.
//!
//! References:
//! - Benjamini, Y., & Hochberg, Y. (1995). Controlling the false discovery rate: a practical and
//!   powerful approach to multiple testing. *Journal of the Royal Statistical Society, Series B*,
//!   57(1), 289-300.
//! - Benjamini, Y., Krieger, A. M., & Yekutieli, D. (2006). Adaptive linear step-up procedures that
//!   control the false discovery rate. *Biometrika*, 93(3), 491-507.
//! - Benjamini, Y., & Yekutieli, D. (2001). The control of the false discovery rate in multiple
//!   testing under dependency. *Annals of Statistics*, 29(4), 1165-1188.
//! - Duncan, D. B. (1955). Multiple range and multiple F tests. *Biometrics*, 11(1), 1-42.
//!   doi:10.2307/3001478.
//! - Dunn, O. J. (1961). Multiple comparisons among means. *Journal of the American Statistical
//!   Association*, 56(293), 52-64.
//! - Dunn, O. J. (1964). Multiple comparisons using rank sums. *Technometrics*, 6(3), 241-252.
//! - Dunnett, C. W. (1955). A multiple comparison procedure for comparing several treatments with a
//!   control. *Journal of the American Statistical Association*, 50(272), 1096-1121.
//! - Dunnett, C. W. (1980). Pairwise multiple comparisons in the unequal variance case. *Journal of
//!   the American Statistical Association*, 75(372), 796-800. doi:10.1080/01621459.1980.10477552.
//! - Fisher, R. A. (1935). *The Design of Experiments*. Oliver & Boyd.
//! - Games, P. A., & Howell, J. F. (1976). Pairwise multiple comparison procedures with unequal n's
//!   and/or variances: a Monte Carlo study. *Journal of Educational Statistics*, 1(2), 113-125.
//! - Holland, B. S., & Copenhaver, M. D. (1987). An improved sequentially rejective Bonferroni test
//!   procedure. *Biometrics*, 43(2), 417-423. doi:10.2307/2531823.
//! - Hochberg, Y. (1988). A sharper Bonferroni procedure for multiple tests of significance.
//!   *Biometrika*, 75(4), 800-803. doi:10.2307/2336325.
//! - Holm, S. (1979). A simple sequentially rejective multiple test procedure. *Scandinavian Journal
//!   of Statistics*, 6(2), 65-70.
//! - Hommel, G. (1988). A stagewise rejective multiple test procedure based on a modified Bonferroni
//!   test. *Biometrika*, 75(2), 383-386. doi:10.2307/2336190.
//! - Hsu, J. C. (1996). *Multiple Comparisons: Theory and Methods*. Chapman & Hall.
//! - Keuls, M. (1952). The use of the "studentized range" in connection with an analysis of
//!   variance. *Euphytica*, 1(2), 112-122. doi:10.1007/BF01908269.
//! - Kramer, C. Y. (1956). Extension of multiple range tests to group means with unequal numbers of
//!   replications. *Biometrics*, 12(3), 307-310. doi:10.2307/3001469.
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum Associates.
//! - Meijer, R. J., Krebs, T. J. P., & Goeman, J. J. (2019). Hommel's procedure in linear time.
//!   *Biometrical Journal*, 61(3), 735-747. doi:10.1002/bimj.201700316.
//! - Newman, D. (1939). The distribution of range in samples from a normal population, expressed in
//!   terms of an independent estimate of standard deviation. *Biometrika*, 31(1-2), 20-30.
//!   doi:10.1093/biomet/31.1-2.20.
//! - Sarkar, S. K., & Chang, C. K. (1997). The Simes method for multiple hypothesis testing with
//!   positively dependent test statistics. *Journal of the American Statistical Association*,
//!   92(440), 1601-1608. doi:10.2307/2965431.
//! - Sarkar, S. K. (1998). Some probability inequalities for ordered MTP2 random variables: a proof
//!   of the Simes conjecture. *Annals of Statistics*, 26(2), 494-504. doi:10.1214/aos/1028144846.
//! - Scheffé, H. (1953). A method for judging all contrasts in the analysis of variance.
//!   *Biometrika*, 40(1/2), 87-104. `doi:10.1093/biomet/40.1-2.87`.
//! - Shaffer, J. P. (1995). Multiple hypothesis testing. *Annual Review of Psychology*, 46,
//!   561-584. doi:10.1146/annurev.ps.46.020195.003021.
//! - Šidák, Z. (1967). Rectangular confidence regions for the means of multivariate normal
//!   distributions. *Journal of the American Statistical Association*, 62(318), 626-633.
//! - Tamhane, A. C. (1979). A comparison of procedures for multiple comparisons of means with
//!   unequal variances. *Journal of the American Statistical Association*, 74(366), 471-480.
//!   doi:10.1080/01621459.1979.10482541.
//! - Tukey, J. W. (1953). *The Problem of Multiple Comparisons*. Unpublished manuscript, Princeton
//!   University (reprinted in *The Collected Works of John W. Tukey*, Vol. VIII, 1994).
//! - Wright, S. P. (1992). Adjusted P-values for simultaneous inference. *Biometrics*, 48(4),
//!   1005-1013. doi:10.2307/2532694.
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall.

mod linear_trend;
mod p_adjust;
mod posthoc;
mod types;

#[path = "../multiplicity_tab.rs"]
mod multiplicity_tab;

pub use linear_trend::{LinearTrendResult, linear_trend_test};
pub use multiplicity_tab::{
    MultiplicityTabOverrides, PerSliceFamilyMeta, adjusted_p_column_header, build_multiplicity_tab, build_multiplicity_tab_with_options,
    build_multiplicity_tab_with_overrides, build_multiplicity_tab_with_slice_families, build_multiplicity_tab_with_spec,
    format_sp8_6_family_footnote, format_sp8_6_family_footnote_with_overrides,
};
pub use p_adjust::{
    adjust_benjamini_hochberg, adjust_benjamini_yekutieli, adjust_bonferroni, adjust_hochberg, adjust_holm_bonferroni, adjust_holm_sidak,
    adjust_hommel, adjust_p_values, adjust_sidak, adjust_two_stage_bky, positive_dependence_note, try_adjust_p_values, validate_raw_p_procedure,
};
pub use posthoc::{
    MultiplicityFamilySelection, compare_dunn_ranks, compare_dunn_ranks_with_confidence, compare_groups_pairwise,
    compare_groups_pairwise_with_confidence, compare_groups_with_confidence, compare_groups_with_procedure, duncan_range_adjusted_p,
    resolve_selected_pair_positions, validate_multiplicity_control_spec, validate_multiplicity_family_spec, welch_pair_se_df, zero_se_stat_p,
};
pub use types::{ContrastDetailFields, GroupComparisonInput, MultiplicityProcedure, PairwiseComparisonDetail};

#[cfg(test)]
use p_adjust::hommel_adjust_finite;

#[cfg(test)]
#[path = "../multiplicity_tests.rs"]
mod holm_duncan_tests;
