//! Analysis-scoped column selection and excluded-cell accounting helpers.

use crate::analysis::{
    AnalysisKind, AnalysisSpec, BaselineKind, FormulaTerm, GlmWeightSpec, ModelFormulaSpec, SurvivalAnalysisSpec, TransformAnalysisSpec,
    TwoGroupMethod,
};
use crate::{DataSetColumn, DataSheet, TableArchetype, VariableRole};

use super::ResultSheet;

fn push_formula_columns(formula: &ModelFormulaSpec, cols: &mut Vec<usize>) {
    for term in &formula.terms {
        match *term {
            FormulaTerm::Main(c) | FormulaTerm::Power { column: c, .. } | FormulaTerm::Sqrt(c) | FormulaTerm::Ln(c) | FormulaTerm::Log10(c) => {
                cols.push(c)
            }
            FormulaTerm::Interaction2(a, b) => cols.extend([a, b]),
            FormulaTerm::Interaction3(a, b, c) => cols.extend([a, b, c]),
        }
    }
}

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
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { time_column, status_column, predictor_columns, formula, .. }) => {
            let mut cols: Vec<usize> =
                std::iter::once(*time_column).chain(std::iter::once(*status_column)).chain(predictor_columns.iter().copied()).collect();
            if let Some(f) = formula {
                push_formula_columns(f, &mut cols);
            }
            cols.into_iter().filter(|&i| i < total).collect()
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
                let y_col = s.effective_xy_y_column();
                if y_col < total {
                    cols.push(y_col);
                }
            } else {
                cols.extend([s.column_a, s.column_b].into_iter().filter(|&i| i < total));
            }
        }
        AnalysisKind::GeneralizedLinearModel(s) => {
            if matches!(ds.archetype, TableArchetype::Xy(_)) {
                if s.response_column < total {
                    cols.push(s.response_column);
                }
            } else {
                let mut glm_cols: Vec<usize> = std::iter::once(s.response_column)
                    .chain(s.predictor_columns.iter().copied())
                    .chain(match s.weights {
                        GlmWeightSpec::Column(c) => Some(c),
                        GlmWeightSpec::None | GlmWeightSpec::Scheme(_) => None,
                    })
                    .collect();
                if let Some(f) = &s.formula {
                    push_formula_columns(f, &mut glm_cols);
                }
                cols.extend(glm_cols.into_iter().filter(|&i| i < total));
            }
        }
        AnalysisKind::PassingBablok(s) => {
            if matches!(ds.archetype, TableArchetype::Xy(_)) {
                for c in [s.x_column, s.y_column] {
                    if let Some(ds_idx) = c.checked_sub(1)
                        && ds_idx < total
                    {
                        cols.push(ds_idx);
                    }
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
    let mut cols: Vec<usize> = if let (TableArchetype::Xy(_), AnalysisKind::GeneralizedLinearModel(s)) = (&ds.archetype, &spec.kind) {
        let y_idx = match spec.selected_data_sets.as_slice() {
            [sel] if s.response_column == 0 || s.response_column == *sel => *sel,
            _ => s.response_column,
        };
        (y_idx < total).then_some(y_idx).into_iter().collect()
    } else if !spec.selected_data_sets.is_empty() {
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
            AnalysisKind::MultipleRowTTests(_) if matches!(ds.archetype, TableArchetype::Grouped(_) | TableArchetype::Xy(_)) => {
                (0..total.min(2)).collect()
            }
            AnalysisKind::RocCurve(_) => match &ds.archetype {
                TableArchetype::Column(_) => (0..total.min(2)).collect(),
                TableArchetype::MultipleVariables(mv) => mv
                    .variables
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !matches!(v.role, VariableRole::Categorical | VariableRole::Label))
                    .map(|(i, _)| i)
                    .take(2)
                    .collect(),
                _ => (0..total).collect(),
            },
            AnalysisKind::PValueStack(s) if s.column.is_some() => explicit_spec_column_indices(ds, &spec.kind, total),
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
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::Multivariate(_)
        | AnalysisKind::RowStatistics(_) => true,
        AnalysisKind::PassingBablok(s) => s.x_column == 0 || s.y_column == 0,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{
        BlandAltmanSpec, CoxTieMethod, FormulaTerm, ModelFormulaSpec, MultipleRowTestsSpec, PValueStackSpec, PassingBablokSpec, RocSpec, TwoGroupSpec,
    };
    use crate::{ColumnDesignHint, ColumnTable, GroupedTable, MultipleVariablesTable, SubcolumnMode, XyTable};

    #[test]
    fn analyzed_column_indices_honors_passing_bablok_xy_subset_columns_and_cox_formula() {
        // F68d: PassingBablok on XyTable uses 0 = X, 1.. = data_sets[col - 1].
        let xy = DataSheet::new("xy", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 3, 4).unwrap())).unwrap();
        let pb_x_y3 = AnalysisSpec::new("r1", "xy", AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 3 })).unwrap();
        assert_eq!(analyzed_column_indices(&xy, &pb_x_y3), vec![2]);
        assert!(analysis_uses_xy_x(&pb_x_y3.kind));

        let pb_y1_y2 = AnalysisSpec::new("r2", "xy", AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 1, y_column: 2 })).unwrap();
        assert_eq!(analyzed_column_indices(&xy, &pb_y1_y2), vec![0, 1]);
        assert!(!analysis_uses_xy_x(&pb_y1_y2.kind));

        // F77a: Subset-column analyses with selected_data_sets: [] report only analyzed columns.
        let col =
            DataSheet::new("col", "Col", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 4).unwrap())).unwrap();
        let tg = AnalysisSpec::new("r3", "col", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
        assert_eq!(analyzed_column_indices(&col, &tg), vec![0, 1]);
        let roc = AnalysisSpec::new("r4", "col", AnalysisKind::RocCurve(RocSpec::default())).unwrap();
        assert_eq!(analyzed_column_indices(&col, &roc), vec![0, 1]);
        let ba =
            AnalysisSpec::new("r5", "col", AnalysisKind::BlandAltman(BlandAltmanSpec { column_a: 1, column_b: 3, ..BlandAltmanSpec::default() }))
                .unwrap();
        assert_eq!(analyzed_column_indices(&col, &ba), vec![1, 3]);
        let ps =
            AnalysisSpec::new("r6", "col", AnalysisKind::PValueStack(PValueStackSpec { column: Some(2), ..PValueStackSpec::default() })).unwrap();
        assert_eq!(analyzed_column_indices(&col, &ps), vec![2]);

        let grp = DataSheet::new("grp", "Grp", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 3).unwrap())).unwrap();
        let mr = AnalysisSpec::new("r7", "grp", AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())).unwrap();
        assert_eq!(analyzed_column_indices(&grp, &mr), vec![0, 1]);

        // F78b: Cox PH includes formula predictor columns when predictor_columns is empty.
        let mv = DataSheet::new("mv", "MV", TableArchetype::MultipleVariables(MultipleVariablesTable::new(5, 4).unwrap())).unwrap();
        let cox = AnalysisSpec::new(
            "r8",
            "mv",
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column: 0,
                status_column: 1,
                predictor_columns: Vec::new(),
                reference_levels: Vec::new(),
                tie_method: CoxTieMethod::Efron,
                formula: Some(ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(2), FormulaTerm::Interaction2(2, 4)] }),
                covariate_profiles: Vec::new(),
                nested_comparison: None,
                emit_cox_snell_residuals: false,
                ci_method: Default::default(),
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
            }),
        )
        .unwrap();
        assert_eq!(analyzed_column_indices(&mv, &cox), vec![0, 1, 2, 4]);
    }

    #[test]
    fn analyzed_column_indices_multiple_row_roc_mv_and_xy_glm() {
        use crate::Cell;
        use crate::analysis::GlmSpec;

        // F81: ColumnTable MultipleRowTTests splits ALL columns (0..N/2 vs N/2..N), so none are truncated.
        let mut col_tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 4).unwrap();
        col_tbl.data_sets[3].cells[0][0] = Cell::excluded_number(9.0);
        let col = DataSheet::new("col-mr", "ColMR", TableArchetype::Column(col_tbl)).unwrap();
        let mr_col = AnalysisSpec::new("r-mr-col", "col-mr", AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())).unwrap();
        let mr_col_idx = analyzed_column_indices(&col, &mr_col);
        assert_eq!(mr_col_idx, vec![0, 1, 2, 3]);
        assert_eq!(count_excluded_cells_scoped(&col, &mr_col, &mr_col_idx), 1);

        // F81: XyTable MultipleRowTTests analyzes only the first two Y data sets when selected_data_sets is empty.
        let xy3 = DataSheet::new("xy3", "XY3", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(2), 3, 4).unwrap())).unwrap();
        let mr_xy = AnalysisSpec::new("r-mr-xy", "xy3", AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())).unwrap();
        assert_eq!(analyzed_column_indices(&xy3, &mr_xy), vec![0, 1]);

        // F81: MultipleVariablesTable RocCurve picks the first two numeric (non-Label, non-Categorical) columns.
        let mut mv_tbl = MultipleVariablesTable::new(5, 4).unwrap();
        mv_tbl.variables[0].lock_role(VariableRole::Label);
        mv_tbl.variables[1].lock_role(VariableRole::Categorical);
        mv_tbl.variables[2].lock_role(VariableRole::Continuous);
        mv_tbl.variables[3].lock_role(VariableRole::Continuous);
        mv_tbl.variables[4].lock_role(VariableRole::Continuous);
        let mv = DataSheet::new("mv-roc", "MVROC", TableArchetype::MultipleVariables(mv_tbl)).unwrap();
        let roc_mv = AnalysisSpec::new("r-roc-mv", "mv-roc", AnalysisKind::RocCurve(RocSpec::default())).unwrap();
        assert_eq!(analyzed_column_indices(&mv, &roc_mv), vec![2, 3]);

        // P3 #1: XyTable GLM models only y_idx vs X; predictor_columns and formula must not pull in other Y columns.
        let mut xy2_tbl = XyTable::new(SubcolumnMode::Single, 2, 4).unwrap();
        xy2_tbl.data_sets[1].cells[0][0] = Cell::excluded_number(42.0);
        let xy2 = DataSheet::new("xy2", "XY2", TableArchetype::Xy(xy2_tbl)).unwrap();
        let glm_xy = AnalysisSpec::new(
            "r-glm-xy",
            "xy2",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                response_column: 0,
                predictor_columns: vec![1],
                formula: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(1)] }),
                ..GlmSpec::default()
            }),
        )
        .unwrap();
        let glm_xy_idx = analyzed_column_indices(&xy2, &glm_xy);
        assert_eq!(glm_xy_idx, vec![0]);
        assert_eq!(count_excluded_cells_scoped(&xy2, &glm_xy, &glm_xy_idx), 0);

        let mut glm_xy_sel1 = glm_xy.clone();
        glm_xy_sel1.selected_data_sets = vec![1];
        assert_eq!(analyzed_column_indices(&xy2, &glm_xy_sel1), vec![1]);

        // Non-XY (MultipleVariables) GLM retains response, predictors, explicit weight column, and formula columns.
        let glm_mv = AnalysisSpec::new(
            "r-glm-mv",
            "mv-roc",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                response_column: 0,
                predictor_columns: vec![1],
                weights: GlmWeightSpec::Column(2),
                formula: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Interaction2(1, 3)] }),
                ..GlmSpec::default()
            }),
        )
        .unwrap();
        assert_eq!(analyzed_column_indices(&mv, &glm_mv), vec![0, 1, 2, 3]);
    }
}
