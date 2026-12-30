//! Moves the column numbers inside result sheets when the columns of their source table move.
//!
//! A recalculated result gets new numbers by itself. A frozen one keeps its values, so its numbers
//! must move here, or graphs would read the values of another column from it.

use curvebook_doc::{AnalysisKind, AnalysisSpec, ResultSheet, SurvivalAnalysisSpec, TableKind, renumber_scalar_reference};

use super::col_plan::ConversionColPlan;
use super::remap_analysis::{POISON_COL_SENTINEL, SourceRemapMeta, two_group_method_is_one_sample};
use super::remap_graph::map_comparison_groups;

/// Whether the values and curves of this analysis are numbered by column of its source table, and not
/// by group or in an order of their own.
pub(super) fn numbers_values_by_column(spec: &AnalysisSpec, plan: &ConversionColPlan, meta: &SourceRemapMeta) -> bool {
    let is_variables_table = plan.target_table_kind == TableKind::MultipleVariables;
    match &spec.kind {
        AnalysisKind::NonlinearRegression(fit) => fit.plot_distribution.is_none() && !is_variables_table,
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. }) => false,
        AnalysisKind::Survival(_) | AnalysisKind::CompetingRisks(_) => !is_variables_table,
        AnalysisKind::TwoGroupComparison(two) if is_variables_table && !two_group_method_is_one_sample(two.method) => {
            // Without named columns, a categorical column among the analysed ones holds the groups.
            let is_numeric = |column: &usize| meta.mv_numeric_cols.contains(column);
            let all: Vec<usize> = (0..plan.cols.len()).collect();
            let analysed = if spec.selected_data_sets.is_empty() { &all } else { &spec.selected_data_sets };
            two.mv_group_column.is_none() && two.mv_response_column.is_none() && analysed.iter().all(is_numeric)
        }
        _ => true,
    }
}

/// New number of a value or curve that belonged to `column`; non-revivable sentinel when gone (`F49`).
pub(super) fn moved_number(plan: &ConversionColPlan, column: usize) -> usize {
    if column < plan.cols.len() { plan.map_one(column, "quoted value").unwrap_or(POISON_COL_SENTINEL) } else { column }
}

/// Move the numbers of a frozen result; `plan` must keep comparison brackets. `by_column` is the answer of [`numbers_values_by_column`].
pub(super) fn renumber_frozen_result(rs: &mut ResultSheet, plan: &ConversionColPlan, by_column: bool, source_row_count: Option<usize>) {
    if by_column {
        for entry in &mut rs.scalars {
            renumber_scalar_reference(&mut entry.key, &mut entry.data_set_index, |column| moved_number(plan, column));
        }
        for curve in &mut rs.fitted_curves {
            curve.data_set_index = moved_number(plan, curve.data_set_index);
        }
    }
    // Pairs move exactly as the brackets that point at them. Pairs of table cells are found by cell.
    if rs.comparison_cells.is_empty() {
        let mut pairs = std::mem::take(&mut rs.pairwise_comparisons);
        for pair in &mut pairs {
            let groups = map_comparison_groups((pair.group_a, pair.group_b), plan, Some(rs), source_row_count);
            (pair.group_a, pair.group_b) = groups.unwrap_or((POISON_COL_SENTINEL, POISON_COL_SENTINEL));
        }
        rs.pairwise_comparisons = pairs;
    }
}
