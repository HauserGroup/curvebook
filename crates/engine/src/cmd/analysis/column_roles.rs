//! Which table column plays which part in an analysis, and how `selected_data_sets` decides it.
//!
//! Some analyses store the columns they read (`column_a`, `response_column`, `time_column`, ...) beside the
//! general `selected_data_sets` list. A selection that names no such field fills them in the order the fields are
//! listed here, so the saved selection and the analysed columns always agree. Every match is exhaustive:
//! a new analysis kind must state how it uses the selection (pitfall #18).

use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, MultivariateSpec, SurvivalAnalysisSpec, TableArchetype, VariableRole};
use serde_json::Value;

use crate::EngineError;
use crate::cmd::helpers::bad_input;

/// Parameters given in one command, used to tell a column the caller named from a stored or default one.
#[derive(Clone, Copy)]
pub(super) struct NamedColumns<'a> {
    top: &'a Value,
    patch: Option<&'a Value>,
}

impl<'a> NamedColumns<'a> {
    pub(super) const fn new(top: &'a Value, patch: Option<&'a Value>) -> Self {
        Self { top, patch }
    }

    fn has(self, keys: &[&str]) -> bool {
        keys.iter().any(|k| self.top.get(*k).is_some() || self.patch.is_some_and(|p| p.get(*k).is_some()))
    }

    /// The full kind given as an object, either as `kind` or inside `spec`.
    fn kind_object(self) -> Option<&'a serde_json::Map<String, Value>> {
        self.top.get("kind").or_else(|| self.top.get("spec").and_then(|s| s.get("kind"))).and_then(Value::as_object)
    }

    /// As [`Self::has`], also counting a field written inside a full kind object.
    pub(super) fn has_in_kind(self, key: &str) -> bool {
        self.has(&[key]) || self.kind_object().is_some_and(|o| o.values().any(|inner| inner.get(key).is_some()))
    }
}

/// Fill the columns that were not named from the rest of the selection: first the single columns in order,
/// then the list, which takes everything left over.
fn fill_from_selection(
    selected: &[usize],
    reserved: &[usize],
    singles: &mut [(&mut usize, bool)],
    list: Option<(&mut Vec<usize>, bool)>,
    needs: &str,
) -> Result<(), EngineError> {
    if singles.iter().all(|(_, named)| *named) && list.as_ref().is_none_or(|(_, named)| *named) {
        let mut used: Vec<usize> = reserved.to_vec();
        used.extend(singles.iter().map(|(c, _)| **c));
        if let Some((cols, _)) = &list {
            used.extend(cols.iter().copied());
        }
        let has_unused = selected.iter().any(|c| !used.contains(c));
        let missing_named =
            singles.iter().any(|(c, _)| !selected.contains(*c)) || list.as_ref().is_some_and(|(cols, _)| cols.iter().any(|c| !selected.contains(c)));
        if has_unused || missing_named {
            return Err(bad_input(format!("`selected_data_sets` {selected:?} conflicts with explicit role columns (expected {used:?})"))
                .with_remediation(
                    "Omit `selected_data_sets` when naming role columns explicitly, or keep `selected_data_sets` consistent with them.",
                ));
        }
        return Ok(());
    }
    let mut taken = reserved.to_vec();
    taken.extend(singles.iter().filter(|(_, named)| *named).map(|(c, _)| **c));
    if let Some((cols, true)) = &list {
        taken.extend(cols.iter().copied());
    }
    if singles.iter().any(|(c, named)| *named && !selected.contains(*c))
        || list.as_ref().is_some_and(|(cols, named)| *named && cols.iter().any(|c| !selected.contains(c)))
    {
        return Err(bad_input(format!("`selected_data_sets` {selected:?} conflicts with explicit role columns"))
            .with_remediation("Include every explicitly named role column in `selected_data_sets`, or omit `selected_data_sets`."));
    }
    let mut rest = selected.iter().copied().filter(|c| !taken.contains(c));
    let mismatch = || {
        bad_input(format!("`selected_data_sets` {selected:?} does not fit this analysis, which needs {needs}"))
            .with_remediation("Select the columns in that order, or name each column with its own parameter.")
    };
    for (slot, named) in singles.iter_mut() {
        if !*named {
            **slot = rest.next().ok_or_else(mismatch)?;
        }
    }
    let rest: Vec<usize> = rest.collect();
    match list {
        Some((cols, false)) if !rest.is_empty() => *cols = rest,
        Some((_, false)) => return Err(mismatch()),
        _ if !rest.is_empty() => return Err(mismatch()),
        _ => {}
    }
    Ok(())
}

/// Derive the stored columns from a selection that was chosen in this command.
pub(super) fn assign_columns_from_selection(source: &DataSheet, spec: &mut AnalysisSpec, named: NamedColumns<'_>) -> Result<(), EngineError> {
    if spec.selected_data_sets.is_empty() {
        return Ok(());
    }
    let selected = spec.selected_data_sets.as_slice();
    // A full kind object states its own columns; only fields it may leave out are filled.
    let full_object = named.kind_object().is_some();
    let mv = match &source.archetype {
        TableArchetype::MultipleVariables(mv) => Some(mv),
        _ => None,
    };
    match &mut spec.kind {
        AnalysisKind::BlandAltman(ba) => {
            let named_pair = [named.has_in_kind("column_a"), named.has_in_kind("column_b")];
            if named_pair == [true, true] {
                return Ok(());
            }
            if let TableArchetype::Xy(xy) = &source.archetype {
                let mode_named = named.has_in_kind("xy_compare_x_vs_y");
                let y_named = named.has_in_kind("xy_y_column");
                let x_vs_y = if mode_named { ba.xy_compare_x_vs_y } else { None }.unwrap_or(xy.data_sets.len() == 1);
                if x_vs_y {
                    let &[only_y] = selected else {
                        return Err(bad_input("Bland-Altman of X against Y compares X with one Y data set; select a single Y data set"));
                    };
                    (ba.column_a, ba.column_b, ba.xy_compare_x_vs_y) = (0, 1, Some(true));
                    if !y_named {
                        ba.xy_y_column = (only_y != 0).then_some(only_y);
                    } else if ba.effective_xy_y_column() != only_y {
                        return Err(bad_input(format!(
                            "Bland-Altman `xy_y_column` ({}) conflicts with `selected_data_sets` ([{only_y}])",
                            ba.effective_xy_y_column()
                        )));
                    }
                    return Ok(());
                }
                ba.xy_compare_x_vs_y = Some(false);
                if !y_named {
                    ba.xy_y_column = None;
                }
            }
            fill_from_selection(
                selected,
                &[],
                &mut [(&mut ba.column_a, named_pair[0]), (&mut ba.column_b, named_pair[1])],
                None,
                "two columns: method A, then method B",
            )
        }
        AnalysisKind::PassingBablok(pb) => {
            let named_pair = [named.has_in_kind("x_column"), named.has_in_kind("y_column")];
            // On an XY table column 0 is X and Y data set `i` is column `i + 1`; one selected data set is compared with X.
            let columns = match &source.archetype {
                TableArchetype::Xy(_) => match selected {
                    [y] if named_pair == [false, false] || (named_pair[0] && pb.x_column == 0) => vec![0, y + 1],
                    several => several.iter().map(|y| y + 1).collect(),
                },
                _ => selected.to_vec(),
            };
            fill_from_selection(
                &columns,
                &[],
                &mut [(&mut pb.x_column, named_pair[0]), (&mut pb.y_column, named_pair[1])],
                None,
                "two columns: method X, then method Y",
            )
        }
        AnalysisKind::GeneralizedLinearModel(glm) if !full_object => {
            let response_named = named.has(&["response_column"]);
            if matches!(source.archetype, TableArchetype::Xy(_)) {
                if selected.len() > 1 {
                    return Err(bad_input(format!(
                        "`selected_data_sets` {selected:?} selects {} Y data sets, but XY GLM fits a single Y response column",
                        selected.len()
                    ))
                    .with_remediation("Select a single Y data set index in `selected_data_sets`, or omit `selected_data_sets`."));
                }
                if let ([only], false) = (selected, response_named) {
                    glm.response_column = *only;
                }
                return Ok(());
            }
            let weight = match glm.weights {
                curvebook_doc::GlmWeightSpec::Column(c) => vec![c],
                _ => Vec::new(),
            };
            fill_from_selection(
                selected,
                &weight,
                &mut [(&mut glm.response_column, response_named)],
                Some((&mut glm.predictor_columns, named.has(&["predictor_columns"]))),
                "the response column, then one or more predictor columns",
            )
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { time_column, status_column, predictor_columns, .. })
            if !full_object =>
        {
            fill_from_selection(
                selected,
                &[],
                &mut [(time_column, named.has(&["time_column"])), (status_column, named.has(&["status_column"]))],
                Some((predictor_columns, named.has(&["predictor_columns"]))),
                "the time column, the status column, then one or more predictor columns",
            )
        }
        // On an XY table the selected Y data sets are the groups, so no column is stored.
        AnalysisKind::Ancova(anc) if !full_object && mv.is_some() => fill_from_selection(
            selected,
            &[],
            &mut [(&mut anc.response_column, named.has(&["response_column"])), (&mut anc.group_column, named.has(&["group_column"]))],
            Some((&mut anc.covariate_columns, named.has(&["covariate_columns"]))),
            "the response column, the group column, then one or more covariate columns",
        ),
        AnalysisKind::FactorialAnova(fac) if !full_object => {
            let Some(mv) = mv else { return Ok(()) };
            let response_named = named.has(&["response_column"]);
            let factors_named = named.has(&["multifactor_columns"]);
            let needs = "the factor columns and one response column";
            let mut response = match fac.response_column.filter(|_| response_named) {
                Some(c) => c,
                None if factors_named => selected.first().copied().unwrap_or_default(),
                None => {
                    // Factors may be coded as numbers, so the column type settles the response only when it is unique.
                    let is_measured = |c: &&usize| mv.variables.get(**c).is_some_and(|v| v.role != VariableRole::Categorical);
                    let mut measured = selected.iter().filter(is_measured);
                    match (measured.next(), measured.next()) {
                        (Some(only), None) => *only,
                        _ => {
                            return Err(bad_input(format!(
                                "`selected_data_sets` {selected:?} does not show which column is the response of this ANOVA"
                            ))
                            .with_remediation("Name the columns with `multifactor_columns` and `response_column`."));
                        }
                    }
                }
            };
            let response_known = response_named || !factors_named;
            fill_from_selection(selected, &[], &mut [(&mut response, response_known)], Some((&mut fac.multifactor_columns, factors_named)), needs)?;
            fac.response_column = Some(response);
            Ok(())
        }
        AnalysisKind::CochranMantelHaenszel(cmh) => {
            let Some(mv) = mv else { return Ok(()) };
            let columns = [&mut cmh.exposure_column, &mut cmh.outcome_column, &mut cmh.stratum_column];
            let open = columns.iter().filter(|c| c.is_none()).count();
            let mut used: Vec<usize> = columns.iter().filter_map(|c| **c).chain(cmh.count_column).collect();
            if used.iter().any(|c| !selected.contains(c)) {
                return Err(bad_input(format!("`selected_data_sets` {selected:?} conflicts with explicit CMH role columns {used:?}"))
                    .with_remediation("Omit `selected_data_sets` when naming CMH columns explicitly, or keep them consistent."));
            }
            let free: Vec<usize> = selected.iter().copied().filter(|c| !used.contains(c)).collect();
            let categorical: Vec<usize> =
                free.iter().copied().filter(|&c| mv.variables.get(c).is_some_and(|v| v.role == VariableRole::Categorical)).collect();
            // Columns coded as numbers are taken only when the selection leaves no doubt about which ones are meant.
            let mut pool = if categorical.len() < open && !full_object && free.len() == open { free.iter() } else { categorical.iter() };
            for column in columns.into_iter().filter(|c| c.is_none()) {
                let &next = pool.next().ok_or_else(|| {
                    bad_input(format!(
                        "`selected_data_sets` {selected:?} does not fit this analysis, which needs the exposure, outcome and stratum columns"
                    ))
                })?;
                *column = Some(next);
                used.push(next);
            }
            if open > 0
                && cmh.count_column.is_none()
                && let [only] = free.iter().copied().filter(|c| !used.contains(c) && !categorical.contains(c)).collect::<Vec<_>>()[..]
            {
                cmh.count_column = Some(only);
                used.push(only);
            }
            let leftover: Vec<usize> = selected.iter().copied().filter(|c| !used.contains(c)).collect();
            if !leftover.is_empty() {
                return Err(bad_input(format!(
                    "`selected_data_sets` {selected:?} has extra unused column(s) {leftover:?} for CMH (needs 3 categorical columns plus optional count column)"
                )));
            }
            Ok(())
        }
        AnalysisKind::CompetingRisks(cr) => {
            let Some(mv) = mv else { return Ok(()) };
            let mut used: Vec<usize> = [cr.time_column, cr.status_column, cr.group_column].into_iter().flatten().collect();
            if used.iter().any(|c| !selected.contains(c)) {
                return Err(bad_input(format!("`selected_data_sets` {selected:?} conflicts with explicit competing-risks columns {used:?}"))
                    .with_remediation("Omit `selected_data_sets` when naming columns explicitly, or keep them consistent."));
            }
            if selected.len() > 3 {
                return Err(bad_input(format!(
                    "`selected_data_sets` {selected:?} selects {} columns, but competing risks uses at most 3 (time, status, optional group)",
                    selected.len()
                )));
            }
            let is_num = |c: usize| mv.variables.get(c).is_some_and(|v| !matches!(v.role, VariableRole::Categorical | VariableRole::Label));
            if cr.time_column.is_none()
                && let Some(t) = selected.iter().copied().find(|&c| !used.contains(&c) && is_num(c))
            {
                used.push(t);
            }
            if cr.status_column.is_none()
                && let Some(st) = selected.iter().copied().find(|&c| !used.contains(&c) && is_num(c))
            {
                used.push(st);
            }
            if cr.group_column.is_none()
                && let Some(g) =
                    selected.iter().copied().find(|&c| !used.contains(&c) && mv.variables.get(c).is_some_and(|v| v.role == VariableRole::Categorical))
            {
                used.push(g);
            }
            let leftover: Vec<usize> = selected.iter().copied().filter(|c| !used.contains(c)).collect();
            if !leftover.is_empty() {
                return Err(bad_input(format!(
                    "`selected_data_sets` {selected:?} has extra unused column(s) {leftover:?} for competing risks (needs time, status, and optional categorical group)"
                )));
            }
            Ok(())
        }
        // The responses come from the selection when the analysis runs; the group column must come from it too.
        AnalysisKind::Manova(manova) => {
            let Some(mv) = mv else { return Ok(()) };
            if manova.group_column.is_none() {
                manova.group_column = selected.iter().copied().find(|&c| mv.variables.get(c).is_some_and(|v| v.role == VariableRole::Categorical));
            }
            if !manova.response_columns.is_empty() {
                let mut used: Vec<usize> = manova.response_columns.clone();
                if let Some(g) = manova.group_column {
                    used.push(g);
                }
                let has_unused = selected.iter().any(|c| !used.contains(c));
                let missing_named = used.iter().any(|c| !selected.contains(c));
                if has_unused || missing_named {
                    return Err(bad_input(format!("`selected_data_sets` {selected:?} conflicts with explicit MANOVA columns {used:?}"))
                        .with_remediation("Omit `selected_data_sets` when naming `response_columns` explicitly, or keep them consistent."));
                }
            } else {
                let extra_cats: Vec<usize> = selected
                    .iter()
                    .copied()
                    .filter(|&c| Some(c) != manova.group_column && mv.variables.get(c).is_some_and(|v| v.role == VariableRole::Categorical))
                    .collect();
                if !extra_cats.is_empty() {
                    return Err(bad_input(format!(
                        "`selected_data_sets` {selected:?} contains extra categorical column(s) {extra_cats:?}; MANOVA accepts one categorical grouping column and numeric response columns"
                    )));
                }
            }
            Ok(())
        }
        AnalysisKind::GeneralizedLinearModel(_) | AnalysisKind::Ancova(_) | AnalysisKind::FactorialAnova(_) => Ok(()),
        // Columns left open by these kinds are resolved within the selection, here or when the analysis runs.
        AnalysisKind::TwoGroupComparison(_)
        | AnalysisKind::NonlinearRegression(_)
        | AnalysisKind::Survival(_)
        | AnalysisKind::Multivariate(_)
        | AnalysisKind::PValueStack(_) => Ok(()),
        // These read `selected_data_sets` directly, or have no source columns to choose.
        AnalysisKind::Transform(_)
        | AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::Contingency(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::LinearRegression(_)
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
        | AnalysisKind::FrequencyDistribution(_) => Ok(()),
    }
}

/// Fit the stored columns to a selection made while changing the source table.
///
/// The dialog behind that command lists the ticked columns in table order, so the order says nothing about
/// which column is the response. Columns that are still selected therefore keep their part, predictors that
/// are no longer selected are dropped, and losing any other column is an error rather than a guess.
pub(super) fn keep_columns_within_selection(source: &DataSheet, spec: &mut AnalysisSpec) -> Result<(), EngineError> {
    if spec.selected_data_sets.is_empty() {
        return Ok(());
    }
    let is_mv = matches!(source.archetype, TableArchetype::MultipleVariables(_));
    let selected = spec.selected_data_sets.as_slice();
    let keep = |singles: &[usize], list: &mut Vec<usize>| -> Result<(), EngineError> {
        let kept: Vec<usize> = list.iter().copied().filter(|c| selected.contains(c)).collect();
        if (kept.is_empty() && !list.is_empty()) || !singles.iter().all(|c| selected.contains(c)) {
            return Err(bad_input(format!("`selected_data_sets` {selected:?} leaves out a column that this analysis needs"))
                .with_remediation("Keep the analysed columns selected, or choose others with `analysis.updateParams`."));
        }
        *list = kept;
        Ok(())
    };
    match &mut spec.kind {
        AnalysisKind::BlandAltman(ba) if ba.xy_compare_x_vs_y == Some(true) && selected.contains(&ba.effective_xy_y_column()) => Ok(()),
        AnalysisKind::BlandAltman(ba) if ba.xy_compare_x_vs_y != Some(true) && [ba.column_a, ba.column_b].iter().all(|c| selected.contains(c)) => {
            Ok(())
        }
        AnalysisKind::PassingBablok(pb) => {
            let offset = usize::from(matches!(source.archetype, TableArchetype::Xy(_)));
            // Column 0 of an XY table is X, which is not a data set and so never appears in the selection.
            let still_selected = |c: usize| c.checked_sub(offset).is_none_or(|y| selected.contains(&y));
            if still_selected(pb.x_column) && still_selected(pb.y_column) {
                return Ok(());
            }
            assign_columns_from_selection(source, spec, NamedColumns::new(&Value::Null, None))
        }
        AnalysisKind::GeneralizedLinearModel(glm) if is_mv => keep(&[glm.response_column], &mut glm.predictor_columns),
        AnalysisKind::Ancova(anc) if is_mv => keep(&[anc.response_column, anc.group_column], &mut anc.covariate_columns),
        AnalysisKind::FactorialAnova(fac) if is_mv => {
            let response: Vec<usize> = fac.response_column.into_iter().collect();
            keep(&response, &mut fac.multifactor_columns)
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { time_column, status_column, predictor_columns, .. }) => {
            keep(&[*time_column, *status_column], predictor_columns)
        }
        _ => assign_columns_from_selection(source, spec, NamedColumns::new(&Value::Null, None)),
    }
}

/// Reset the optional columns stored by an earlier command when a new selection is made, so that they are
/// chosen again from that selection. Columns named in the same command are kept (`CB-1685`).
pub(super) fn clear_unexplicit_mv_columns_on_selection_change(kind: &mut AnalysisKind, named: NamedColumns<'_>) {
    match kind {
        AnalysisKind::TwoGroupComparison(tg) => {
            if !named.has(&["mv_group_column", "group_column"]) {
                tg.mv_group_column = None;
            }
            if !named.has(&["mv_response_column", "response_column"]) {
                tg.mv_response_column = None;
            }
            if !named.has(&["subject_variable"]) {
                tg.subject_variable = None;
            }
        }
        AnalysisKind::NonlinearRegression(nl) => {
            if !named.has(&["mv_x_columns", "x_columns", "x_column"]) {
                nl.mv_x_columns.clear();
            }
            if !named.has(&["mv_y_column", "y_column"]) {
                nl.mv_y_column = None;
            }
            if !named.has(&["mv_y_columns", "y_columns"]) {
                nl.mv_y_columns.clear();
            }
            if !named.has(&["mv_group_columns", "group_columns", "group_column"]) {
                nl.mv_group_columns.clear();
            }
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            mv_time_column,
            mv_status_column,
            mv_status_columns,
            mv_group_column,
            mv_group_columns,
            ..
        }) => {
            if !named.has(&["mv_time_column", "time_column"]) {
                *mv_time_column = None;
            }
            if !named.has(&["mv_status_column", "status_column"]) {
                *mv_status_column = None;
            }
            if !named.has(&["mv_status_columns", "status_columns"]) {
                mv_status_columns.clear();
            }
            if !named.has(&["mv_group_column", "group_column"]) {
                *mv_group_column = None;
            }
            if !named.has(&["mv_group_columns", "group_columns"]) {
                mv_group_columns.clear();
            }
        }
        AnalysisKind::CompetingRisks(cr) => {
            if !named.has(&["time_column"]) {
                cr.time_column = None;
            }
            if !named.has(&["status_column"]) {
                cr.status_column = None;
            }
            if !named.has(&["group_column"]) {
                cr.group_column = None;
            }
        }
        AnalysisKind::Manova(manova) => {
            if !named.has(&["group_column"]) {
                manova.group_column = None;
            }
            if !named.has(&["response_columns"]) {
                manova.response_columns.clear();
            }
        }
        AnalysisKind::CochranMantelHaenszel(cmh) => {
            for (key, column) in [
                ("exposure_column", &mut cmh.exposure_column),
                ("outcome_column", &mut cmh.outcome_column),
                ("stratum_column", &mut cmh.stratum_column),
                ("count_column", &mut cmh.count_column),
            ] {
                if !named.has(&[key]) {
                    *column = None;
                }
            }
        }
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. }) => {
            if !named.has(&["response_column"]) {
                *response_column = None;
            }
            if !named.has(&["predictor_columns"]) {
                predictor_columns.clear();
            }
        }
        // Always-present columns: `assign_columns_from_selection` replaces them.
        AnalysisKind::BlandAltman(_)
        | AnalysisKind::PassingBablok(_)
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. })
        // The outcome of principal component regression is separate from the selected predictors.
        | AnalysisKind::Multivariate(_)
        // `analysis.updateParams` settles the stacked column itself.
        | AnalysisKind::PValueStack(_) => {}
        // No source column is stored outside the selection.
        AnalysisKind::Transform(_)
        | AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::Contingency(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::LinearRegression(_)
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
        | AnalysisKind::FrequencyDistribution(_) => {}
    }
}

/// Highest column index among the settings [`clear_unexplicit_mv_columns_on_selection_change`] resets.
/// Kinds whose columns cannot be reset give `None`: a missing column is then an error when the analysis runs.
pub(super) fn highest_stored_mv_column(kind: &AnalysisKind) -> Option<usize> {
    match kind {
        AnalysisKind::TwoGroupComparison(tg) => tg.mv_group_column.max(tg.mv_response_column).max(tg.subject_variable),
        AnalysisKind::NonlinearRegression(nl) => {
            nl.mv_x_columns.iter().chain(&nl.mv_y_column).chain(&nl.mv_y_columns).chain(&nl.mv_group_columns).copied().max()
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            mv_time_column,
            mv_status_column,
            mv_status_columns,
            mv_group_column,
            mv_group_columns,
            ..
        }) => mv_time_column.iter().chain(mv_status_column).chain(mv_status_columns).chain(mv_group_column).chain(mv_group_columns).copied().max(),
        AnalysisKind::CompetingRisks(cr) => cr.time_column.max(cr.status_column).max(cr.group_column),
        AnalysisKind::Manova(manova) => manova.response_columns.iter().chain(&manova.group_column).copied().max(),
        AnalysisKind::CochranMantelHaenszel(cmh) => cmh.exposure_column.max(cmh.outcome_column).max(cmh.stratum_column).max(cmh.count_column),
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. }) => {
            predictor_columns.iter().chain(response_column).copied().max()
        }
        AnalysisKind::BlandAltman(_)
        | AnalysisKind::PassingBablok(_)
        | AnalysisKind::GeneralizedLinearModel(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. })
        | AnalysisKind::Multivariate(_)
        | AnalysisKind::PValueStack(_)
        | AnalysisKind::Transform(_)
        | AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::Contingency(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::LinearRegression(_)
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
        | AnalysisKind::FrequencyDistribution(_) => None,
    }
}
