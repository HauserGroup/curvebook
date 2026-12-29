//! Group comparison, ANOVA, ANCOVA, nested, agreement, variance, and multiplicity narratives.

mod anova;
mod correlation;
mod factorial;
mod two_group;

#[cfg(test)]
pub(super) use anova::append_welch_posthoc_runs;
pub(super) use anova::{describe_ancova, describe_one_way_anova};
#[cfg(test)]
pub(super) use correlation::describe_dunn_multiplicity_runs;
pub(super) use correlation::{describe_bland_altman, describe_levene_test, describe_manova, describe_multiplicity_runs, describe_pvalue_stack};
pub(super) use factorial::{describe_factorial_anova, describe_nested};
pub(super) use two_group::{describe_multiple_row_tests, describe_non_anova_multiplicity_runs, describe_two_group};
