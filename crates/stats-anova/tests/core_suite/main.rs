#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;
mod constant_response;

mod anova_core;
mod anova_reml_df_ar1;
mod anova_reml_mixed;
mod anova_reml_unstructured;
mod anova_rm_and_ar1;
mod anova_strata_and_lsmeans;
mod d1_ancova_duncan_oracles;
mod fwer_defaults_and_labels;
mod run_blocked_and_singular_reml;
mod selective_formula;
mod trimmed_yuen_posthoc;
mod welch_first_defaults;
