//! Group comparison, ANOVA, ANCOVA, nested, agreement, variance, and multiplicity narratives.

mod anova;
mod correlation;
mod two_group;

#[allow(unused_imports)]
pub(super) use anova::{append_welch_posthoc_runs, describe_ancova, describe_factorial_anova, describe_nested, describe_one_way_anova};
#[allow(unused_imports)]
pub(super) use correlation::{
    describe_bland_altman, describe_dunn_multiplicity_runs, describe_levene_test, describe_manova, describe_multiplicity_runs, describe_pvalue_stack,
};
#[allow(unused_imports)]
pub(super) use two_group::{describe_multiple_row_tests, describe_non_anova_multiplicity_runs, describe_two_group};
