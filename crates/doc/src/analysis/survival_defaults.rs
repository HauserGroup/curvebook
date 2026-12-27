//! Default cohort-counting and multiplicity helpers for [`SurvivalAnalysisSpec`] (`SP8.4`).

use super::{MultiplicityMethod, SurvivalAnalysisSpec};

impl SurvivalAnalysisSpec {
    /// Estimate the number of Kaplan–Meier cohorts analyzed on `sheet` for the given column
    /// selection and multivariable grouping settings (`SP8.4`).
    ///
    /// - For [`crate::TableArchetype::Survival`], counts selected cohorts containing at least one
    ///   active (non-excluded, non-empty) status+time row when any selected cohort has data,
    ///   falling back to the selected cohort count for empty template tables.
    /// - For [`crate::TableArchetype::MultipleVariables`], counts distinct active levels across
    ///   the specified grouping column(s) (or, when `infer_mv_group` is `true` and no grouping
    ///   column is specified yet, the first selected categorical column), returning `1` when no
    ///   grouping column applies.
    #[must_use]
    pub fn km_effective_cohort_count(
        sheet: &crate::DataSheet,
        selected_data_sets: &[usize],
        mv_group_column: Option<usize>,
        mv_group_columns: &[usize],
        infer_mv_group: bool,
    ) -> usize {
        match &sheet.archetype {
            crate::TableArchetype::Survival(table) => {
                let selected_cols: Vec<usize> = if selected_data_sets.is_empty() {
                    (0..table.cohorts.len()).collect()
                } else {
                    selected_data_sets.iter().copied().filter(|&i| i < table.cohorts.len()).collect()
                };
                let populated = selected_cols
                    .iter()
                    .filter(|&&c| {
                        let Some(cohort) = table.cohorts.get(c) else {
                            return false;
                        };
                        (0..table.row_count()).any(|r| {
                            table.times.get(r).is_some_and(|t| !t.excluded && !t.is_empty())
                                && cohort.cells.get(r).and_then(|s| s.first()).is_some_and(|cell| !cell.excluded && !cell.is_empty())
                        })
                    })
                    .count();
                if populated > 0 { populated } else { selected_cols.len() }
            }
            crate::TableArchetype::MultipleVariables(mv) => {
                let n_vars = mv.variables.len();
                let mut group_cols: Vec<usize> = if !mv_group_columns.is_empty() {
                    mv_group_columns.iter().copied().filter(|&g| g < n_vars).collect()
                } else if let Some(g) = mv_group_column.filter(|&g| g < n_vars) {
                    vec![g]
                } else if infer_mv_group {
                    let pool: Vec<usize> = if selected_data_sets.is_empty() {
                        (0..n_vars).collect()
                    } else {
                        selected_data_sets.iter().copied().filter(|&i| i < n_vars).collect()
                    };
                    pool.into_iter().find(|&i| mv.variables.get(i).is_some_and(|v| v.role == crate::VariableRole::Categorical)).into_iter().collect()
                } else {
                    Vec::new()
                };
                group_cols.dedup();
                match group_cols.as_slice() {
                    [] => 1,
                    [gc] => mv.variables.get(*gc).map_or(1, |v| v.ordered_levels().into_iter().filter(|l| l.included_count > 0).count().max(1)),
                    cols => {
                        let mut seen = std::collections::HashSet::new();
                        for r in 0..mv.row_count() {
                            let mut key = Vec::with_capacity(cols.len());
                            let mut complete = true;
                            for &gc in cols {
                                let Some(cell) = mv.variables.get(gc).and_then(|v| v.cells.get(r)) else {
                                    complete = false;
                                    break;
                                };
                                if cell.excluded || cell.is_empty() {
                                    complete = false;
                                    break;
                                }
                                let tok = match &cell.value {
                                    crate::CellValue::Text(s) if !s.trim().is_empty() => s.trim().to_owned(),
                                    crate::CellValue::Number(v) if v.is_finite() => v.to_string(),
                                    _ => {
                                        complete = false;
                                        break;
                                    }
                                };
                                key.push(tok);
                            }
                            if complete {
                                seen.insert(key);
                            }
                        }
                        seen.len().max(1)
                    }
                }
            }
            _ => 0,
        }
    }

    /// Default pairwise multiplicity method for a new Kaplan–Meier analysis on `sheet`:
    /// [`MultiplicityMethod::HolmBonferroni`] for `>= 3` cohorts (`SP8.4`), and
    /// [`MultiplicityMethod::None`] for 1 or 2 cohorts.
    #[must_use]
    pub fn default_km_multiplicity_method(
        sheet: &crate::DataSheet,
        selected_data_sets: &[usize],
        mv_group_column: Option<usize>,
        mv_group_columns: &[usize],
        infer_mv_group: bool,
    ) -> MultiplicityMethod {
        if Self::km_effective_cohort_count(sheet, selected_data_sets, mv_group_column, mv_group_columns, infer_mv_group) >= 3 {
            MultiplicityMethod::HolmBonferroni
        } else {
            MultiplicityMethod::None
        }
    }
}
