//! Analysis-scoped column selection and excluded-cell accounting helpers.

use crate::analysis::{AnalysisKind, AnalysisSpec, BaselineKind, GlmWeightSpec, SurvivalAnalysisSpec, TransformAnalysisSpec, TwoGroupMethod};
use crate::{DataSetColumn, DataSheet, TableArchetype};

use super::ResultSheet;

fn mv_analyzed_column_indices(kind: &AnalysisKind, total: usize) -> Option<Vec<usize>> {
    let explicit: Vec<usize> = match kind {
        AnalysisKind::TwoGroupComparison(s) if s.mv_group_column.is_some() || s.mv_response_column.is_some() => {
            [s.mv_group_column, s.mv_response_column].into_iter().flatten().filter(|&i| i < total).collect()
        }
        AnalysisKind::Ancova(s) => std::iter::once(s.response_column)
            .chain(std::iter::once(s.group_column))
            .chain(s.covariate_columns.iter().copied())
            .filter(|&i| i < total)
            .collect(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            mv_time_column,
            mv_status_column,
            mv_group_column,
            mv_status_columns,
            mv_group_columns,
            ..
        }) => [*mv_time_column, *mv_status_column, *mv_group_column]
            .into_iter()
            .flatten()
            .chain(mv_status_columns.iter().copied())
            .chain(mv_group_columns.iter().copied())
            .filter(|&i| i < total)
            .collect(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { time_column, status_column, predictor_columns, .. }) => {
            std::iter::once(*time_column)
                .chain(std::iter::once(*status_column))
                .chain(predictor_columns.iter().copied())
                .filter(|&i| i < total)
                .collect()
        }
        AnalysisKind::NonlinearRegression(nl) => nl
            .mv_group_columns
            .iter()
            .copied()
            .chain(nl.mv_x_columns.iter().copied())
            .chain(nl.mv_y_column)
            .chain(nl.mv_y_columns.iter().copied())
            .filter(|&i| i < total)
            .collect(),
        AnalysisKind::CompetingRisks(s) => [s.time_column, s.status_column, s.group_column].into_iter().flatten().filter(|&i| i < total).collect(),
        AnalysisKind::CochranMantelHaenszel(s) => {
            [s.exposure_column, s.outcome_column, s.stratum_column, s.count_column].into_iter().flatten().filter(|&i| i < total).collect()
        }
        AnalysisKind::Manova(s) if s.group_column.is_some() || !s.response_columns.is_empty() => {
            s.group_column.into_iter().chain(s.response_columns.iter().copied()).filter(|&i| i < total).collect()
        }
        AnalysisKind::FactorialAnova(s) if !s.multifactor_columns.is_empty() => {
            s.response_column.into_iter().chain(s.multifactor_columns.iter().copied()).filter(|&i| i < total).collect()
        }
        _ => return None,
    };
    if explicit.is_empty()
        && matches!(
            kind,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. })
                | AnalysisKind::NonlinearRegression(_)
                | AnalysisKind::CompetingRisks(_)
                | AnalysisKind::CochranMantelHaenszel(_)
        )
    {
        Some((0..total).collect())
    } else {
        Some(explicit)
    }
}

fn explicit_spec_column_indices(ds: &DataSheet, kind: &AnalysisKind, total: usize) -> Vec<usize> {
    let mut cols = Vec::new();
    if matches!(ds.archetype, TableArchetype::MultipleVariables(_))
        && let Some(mv_cols) = mv_analyzed_column_indices(kind, total)
    {
        cols.extend(mv_cols);
    }
    match kind {
        AnalysisKind::BlandAltman(s) => {
            if let TableArchetype::Xy(xy) = &ds.archetype
                && s.xy_compare_x_vs_y.unwrap_or(xy.data_sets.len() == 1)
            {
                if 0 < total {
                    cols.push(0);
                }
            } else {
                cols.extend([s.column_a, s.column_b].into_iter().filter(|&i| i < total));
            }
        }
        AnalysisKind::GeneralizedLinearModel(s) => {
            cols.extend(
                std::iter::once(s.response_column)
                    .chain(s.predictor_columns.iter().copied())
                    .chain(match s.weights {
                        GlmWeightSpec::Column(c) => Some(c),
                        GlmWeightSpec::None | GlmWeightSpec::Scheme(_) => None,
                    })
                    .filter(|&i| i < total),
            );
        }
        AnalysisKind::PassingBablok(s) => {
            if matches!(ds.archetype, TableArchetype::Xy(_)) {
                if s.y_column < total {
                    cols.push(s.y_column);
                }
            } else {
                cols.extend([s.x_column, s.y_column].into_iter().filter(|&i| i < total));
            }
        }
        AnalysisKind::PValueStack(s) => {
            if let Some(c) = s.column.filter(|&i| i < total) {
                cols.push(c);
            }
        }
        AnalysisKind::Contingency(s) => {
            if let Some(c) = s.nnt_outcome_column.filter(|&i| i < total) {
                cols.push(c);
            }
        }
        AnalysisKind::OneWayAnova(s) => {
            if let Some(c) = s.multiplicity.effective_control_column().filter(|&i| i < total) {
                cols.push(c);
            }
        }
        AnalysisKind::NestedComparison(s) => {
            if let Some(c) = s.multiplicity.effective_control_column().filter(|&i| i < total) {
                cols.push(c);
            }
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            if let Some(c) = multiplicity.effective_control_column().filter(|&i| i < total) {
                cols.push(c);
            }
        }
        // On FactorialAnova and Ancova, `multiplicity.effective_control_column()` indexes a factor/group
        // level rather than a table column; their MV table columns are already collected above.
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. })
        | AnalysisKind::Transform(_)
        | AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::TwoGroupComparison(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::Multivariate(_)
        | AnalysisKind::LinearRegression(_)
        | AnalysisKind::NonlinearRegression(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::PowerAnalysis(_)
        | AnalysisKind::SimpleLogisticRegression(_)
        | AnalysisKind::LeveneTest(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::ImportedSnapshot(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::CurveCalculus(_)
        | AnalysisKind::MonteCarloSimulation(_)
        | AnalysisKind::FrequencyDistribution(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::Manova(_)
        | AnalysisKind::CompetingRisks(_)
        | AnalysisKind::CochranMantelHaenszel(_) => {}
    }
    cols
}

/// Return sorted, deduplicated zero-based column indices analyzed by `spec` on `ds`.
#[must_use]
pub fn analyzed_column_indices(ds: &DataSheet, spec: &AnalysisSpec) -> Vec<usize> {
    let total = ds.archetype.column_count();
    let mut cols: Vec<usize> = if !spec.selected_data_sets.is_empty() {
        let mut selected: Vec<usize> = spec.selected_data_sets.iter().copied().filter(|&i| i < total).collect();
        selected.extend(explicit_spec_column_indices(ds, &spec.kind, total));
        selected
    } else if matches!(ds.archetype, TableArchetype::MultipleVariables(_))
        && let Some(mv_cols) = mv_analyzed_column_indices(&spec.kind, total)
    {
        mv_cols
    } else {
        match &spec.kind {
            AnalysisKind::TwoGroupComparison(s) if matches!(ds.archetype, TableArchetype::Column(_) | TableArchetype::Grouped(_)) => {
                if matches!(
                    s.method,
                    TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::OneSampleRatioT { .. }
                ) {
                    (0 < total).then_some(0).into_iter().collect()
                } else {
                    (0..total.min(2)).collect()
                }
            }
            AnalysisKind::BlandAltman(_) | AnalysisKind::GeneralizedLinearModel(_) | AnalysisKind::PassingBablok(_) => {
                explicit_spec_column_indices(ds, &spec.kind, total)
            }
            _ => (0..total).collect(),
        }
    };
    cols.sort_unstable();
    cols.dedup();
    cols
}

/// Return `true` when `kind` consumes the independent *X* column on an [`crate::XyTable`].
#[must_use]
pub const fn analysis_uses_xy_x(kind: &AnalysisKind) -> bool {
    match kind {
        AnalysisKind::LinearRegression(_)
        | AnalysisKind::NonlinearRegression(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::CurveCalculus(_)
        | AnalysisKind::SimpleLogisticRegression(_)
        | AnalysisKind::PassingBablok(_)
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::Multivariate(_)
        | AnalysisKind::RowStatistics(_) => true,
        AnalysisKind::BlandAltman(ba) => matches!(ba.xy_compare_x_vs_y, Some(true)),
        AnalysisKind::DescriptiveStats(desc) => desc.include_x_column,
        AnalysisKind::Transform(tx) => matches!(
            tx,
            TransformAnalysisSpec::Math { x_transform: Some(_), .. }
                | TransformAnalysisSpec::Math { pharmacology_preset: Some(_), .. }
                | TransformAnalysisSpec::Math { interchange_xy: true, .. }
                | TransformAnalysisSpec::Math { zero_x_substitute: Some(_), .. }
                | TransformAnalysisSpec::SelectAndTransform { .. }
                | TransformAnalysisSpec::RemoveBaseline { baseline_kind: Some(BaselineKind::OlsLinearWithX { .. }), .. }
                | TransformAnalysisSpec::Transpose { .. }
                | TransformAnalysisSpec::PruneRows { .. }
        ),
        _ => false,
    }
}

/// Count cells marked `excluded == true` in `ds` that fall within the columns analyzed by `spec`
/// (including `XyTable::x_cells` when [`analysis_uses_xy_x`] is true and `SurvivalTable::times`).
#[must_use]
pub fn count_excluded_cells_scoped(ds: &DataSheet, spec: &AnalysisSpec, analyzed_cols: &[usize]) -> usize {
    let cols_excluded = |cols: &[DataSetColumn]| -> usize {
        analyzed_cols
            .iter()
            .filter_map(|&idx| cols.get(idx))
            .flat_map(|c| c.cells.iter())
            .flat_map(|row| row.iter())
            .filter(|cell| cell.excluded)
            .count()
    };
    match &ds.archetype {
        TableArchetype::Xy(t) => {
            let uses_x = analysis_uses_xy_x(&spec.kind)
                || matches!(&spec.kind, AnalysisKind::BlandAltman(ba) if ba.xy_compare_x_vs_y.unwrap_or(t.data_sets.len() == 1));
            let x_ex = if uses_x { t.x_cells.iter().flat_map(|r| r.iter()).filter(|c| c.excluded).count() } else { 0 };
            x_ex + cols_excluded(&t.data_sets)
        }
        TableArchetype::Column(t) => cols_excluded(&t.data_sets),
        TableArchetype::Grouped(t) => cols_excluded(&t.data_sets),
        TableArchetype::Contingency(t) => cols_excluded(&t.data_sets),
        TableArchetype::Survival(t) => {
            let t_ex = t.times.iter().filter(|c| c.excluded).count();
            t_ex + cols_excluded(&t.cohorts)
        }
        TableArchetype::PartsOfWhole(t) => cols_excluded(&t.data_sets),
        TableArchetype::MultipleVariables(t) => {
            analyzed_cols.iter().filter_map(|&idx| t.variables.get(idx)).flat_map(|v| v.cells.iter()).filter(|c| c.excluded).count()
        }
        TableArchetype::Nested(t) => analyzed_cols
            .iter()
            .filter_map(|&idx| t.groups.get(idx))
            .flat_map(|g| g.cells.iter())
            .flat_map(|r| r.iter())
            .filter(|c| c.excluded)
            .count(),
    }
}

/// Resolve the analysis-scoped excluded cell count for `res` against its primary `DataSheet` `ds`.
///
/// Uses `res.observation_accounting().excluded_cells` when `res.is_computed_up_to_date()`,
/// otherwise falls back to [`count_excluded_cells_scoped`].
#[must_use]
pub fn resolve_result_excluded_cell_count(ds: &DataSheet, res: &ResultSheet) -> usize {
    if res.is_computed_up_to_date()
        && let Some(acc) = res.observation_accounting()
    {
        return acc.excluded_cells;
    }
    let analyzed_cols = analyzed_column_indices(ds, &res.analysis);
    count_excluded_cells_scoped(ds, &res.analysis, &analyzed_cols)
}
