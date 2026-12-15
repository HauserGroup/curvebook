#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../common/mod.rs"]
mod common;

mod anova;
mod anova_reml;
mod assumptions_and_small_n;
mod cld_published_oracles;
mod contingency_and_categorical;
mod contracts_and_guards;
mod d1_ancova_duncan_oracles;
mod d1_core_gap_oracles;
mod d1_edge_matrix;
mod d1_extended_stats_oracles;
mod d1_poisson_cox_result_sheets;
mod d1_r18_6_simple_logistic;
mod d1_reference_oracles;
mod descriptive_and_outliers;
mod effect_size_cis;
mod engine_smoke;
mod exact_min_p;
mod frequency_distribution;
mod fwer_defaults_and_labels;
mod glm_cox_r23_5_oracles;
mod lognormal_anova_kmeans_oracles;
mod manova_cif_cmh_scheffe_oracles;
mod multiplicity;
mod multivariate;
mod null_calibration_and_symmetry;
mod parity_g3_g7;
mod parity_g8_barnard_pb_mi;
mod power_and_roc;
mod power_oracle;
mod prop_stats;
mod regression;
mod relations;
mod robust_spread_and_shift;
mod run_blocked_and_singular_reml;
mod seeded_stats;
mod stated_nulls_and_defaults;
mod stats_v9_no_n_modes;
mod summary_mode_matrix_oracles;
mod survival;
mod trimmed_yuen;
mod two_group_and_nonparametric;
mod welch_first_defaults;
