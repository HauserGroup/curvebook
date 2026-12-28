//! Keeps stored group numbers (controls, selected pairs, preselected cells, graph brackets) on the
//! groups they were chosen for.
//!
//! - Factorial analyses: the factor is stored in `control_factor` the first time it can be resolved.
//! - Multiple Variables tables: `AnalysisSpec::level_numbering` names the levels behind the numbers,
//!   and the numbers move to the same names before every calculation.
//! - Texts and settings that quote a value of a group: the same names keep the quoted number on its group.
//! - Brackets on Grouped tables: `PairwiseBracketSpec::cells` names the table cells.
//!
//! Projects from older versions store bare numbers. They are given the meaning they had there when
//! the project is opened.

use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ComparedCell, CurveContrastFamily, DataSheet, ErrorCode, FactorialAnovaSpec, LevelNumbering, MultiplicitySpec,
    NonlinearFitSpec, ParameterScope, ProjectDocument, ResultSheet, ResultStatus, SheetId, SurvivalAnalysisSpec, TableArchetype, TableKind,
    has_spec_level_references, nl_selected_data_sets_are_curves, quoted_data_set_numbers, renumber_result_model_equations, renumber_result_quotes,
    settle_spec_level_references,
};

use crate::EngineError;
use crate::dag::resolve_source_table;

/// Groups that the numbers of `analysis` count in the current data of `source`; `None` when the
/// analysis has no groups named by levels or they cannot be read.
fn current_level_numbering(source: &DataSheet, analysis: &AnalysisSpec) -> Option<Vec<LevelNumbering>> {
    let TableArchetype::MultipleVariables(mv) = &source.archetype else {
        return None;
    };
    match &analysis.kind {
        AnalysisKind::FactorialAnova(spec) => Some(curvebook_stats::anova::factorial_level_numbering(mv, spec)),
        AnalysisKind::Ancova(spec) => curvebook_stats::anova::ancova_level_numbering(source, analysis, spec).map(|n| vec![n]),
        AnalysisKind::Survival(spec @ SurvivalAnalysisSpec::KaplanMeier { .. }) => {
            curvebook_stats::survival::kaplan_meier_level_numbering(source, analysis, spec).map(|n| vec![n])
        }
        AnalysisKind::NonlinearRegression(spec) => curve_level_numbering(source, spec).map(|n| vec![n]),
        AnalysisKind::CompetingRisks(spec) => {
            let levels = curvebook_stats::competing_risks::mv_group_labels(mv, &analysis.selected_data_sets, spec)?;
            Some(vec![LevelNumbering::single(spec.group_column?, levels)])
        }
        AnalysisKind::TwoGroupComparison(spec) => {
            let column = spec.mv_group_column?;
            let levels = mv.variables.get(column)?.ordered_levels().into_iter().filter(|l| l.included_count > 0).map(|l| l.level);
            Some(vec![LevelNumbering::single(column, levels.collect())])
        }
        _ => None,
    }
}

/// Groups behind the curves of a fit (one or more response columns); `None` when a curve is not
/// keyed by group levels.
fn curve_level_numbering(source: &DataSheet, spec: &NonlinearFitSpec) -> Option<LevelNumbering> {
    if spec.mv_group_columns.is_empty() {
        return None;
    }
    let responses: Vec<usize> = if spec.mv_y_columns.is_empty() { spec.mv_y_column.into_iter().collect() } else { spec.mv_y_columns.clone() };
    let keys = curvebook_fit::extract_mv_curve_keys(source, &spec.mv_group_columns, &spec.mv_x_columns, &responses).ok()?;
    let multi_y = responses.len() > 1;
    let levels = keys
        .into_iter()
        .map(|(y_slot, mut tokens)| {
            if multi_y {
                tokens.push(format!("__cb_y_{y_slot}"));
            }
            tokens
        })
        .collect();
    Some(LevelNumbering { columns: spec.mv_group_columns.clone(), levels })
}

/// Store the factor and the level names behind the group numbers of `analysis`, and move the numbers
/// to the same levels in the current data of `source`.
pub(crate) fn settle_analysis(source: &DataSheet, analysis: &mut AnalysisSpec) {
    if !has_spec_level_references(analysis) {
        // A quoted value may still need the names; `settle_with_quotes` decides.
        return;
    }
    if let AnalysisKind::FactorialAnova(spec) = &mut analysis.kind
        && spec.control_factor.is_none()
    {
        spec.control_factor = curvebook_stats::anova::resolve_reference_factor(&source.archetype, &analysis.selected_data_sets, spec);
    }
    if matches!(source.archetype, TableArchetype::MultipleVariables(_)) {
        if let Some(current) = current_level_numbering(source, analysis) {
            analysis.level_numbering = settle_spec_level_references(analysis, current);
        }
    } else {
        analysis.level_numbering.clear();
    }
}

/// The values of this analysis are numbered by group, so a quoted number counts levels.
fn numbers_values_by_group(kind: &AnalysisKind) -> bool {
    match kind {
        AnalysisKind::NonlinearRegression(spec) => !spec.mv_group_columns.is_empty(),
        AnalysisKind::TwoGroupComparison(spec) => spec.mv_group_column.is_some(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }) | AnalysisKind::CompetingRisks(_) => true,
        _ => false,
    }
}

/// Numbers that texts and settings use to quote values of `rs`, when these count levels in `source`.
fn quoted_levels(doc: &ProjectDocument, source: &DataSheet, rs: &ResultSheet) -> BTreeSet<usize> {
    if source.kind() == TableKind::MultipleVariables && numbers_values_by_group(&rs.analysis.kind) {
        quoted_data_set_numbers(doc, &rs.id)
    } else {
        BTreeSet::new()
    }
}

/// A recalculation can move numbers in texts, because they quote a value of a group.
pub(crate) fn has_quoted_levels(doc: &ProjectDocument) -> bool {
    doc.result_sheets.iter().any(|rs| {
        !rs.analysis.level_numbering.is_empty() && numbers_values_by_group(&rs.analysis.kind) && !quoted_data_set_numbers(doc, &rs.id).is_empty()
    })
}

/// Settle `analysis`, and return the new number of every value in `quoted` whose group has moved.
///
/// A quoted group without data keeps its name after the current groups, so the quote never shows the
/// value of another group.
fn settle_with_quotes(source: &DataSheet, analysis: &mut AnalysisSpec, quoted: &BTreeSet<usize>) -> BTreeMap<usize, usize> {
    let stored = analysis.level_numbering.first().cloned();
    settle_analysis(source, analysis);
    if !has_spec_level_references(analysis) {
        if quoted.is_empty() {
            analysis.level_numbering.clear();
        } else if let Some(current) = current_level_numbering(source, analysis) {
            analysis.level_numbering = current;
        }
    }
    let (Some(stored), Some(next)) = (stored, analysis.level_numbering.first_mut()) else {
        return BTreeMap::new();
    };
    if stored.columns != next.columns {
        return BTreeMap::new();
    }
    let mut moved = BTreeMap::new();
    for &number in quoted {
        let Some(names) = stored.levels.get(number) else {
            continue;
        };
        let position = next.levels.iter().position(|candidate| candidate == names).unwrap_or_else(|| {
            next.levels.push(names.clone());
            next.levels.len().saturating_sub(1)
        });
        if position != number {
            moved.insert(number, position);
        }
    }
    moved
}

/// Settle the analysis of result `index` before it is calculated.
pub(crate) fn settle_result(doc: &mut ProjectDocument, index: usize) {
    let Some(existing) = doc.result_sheets.get(index) else {
        return;
    };
    let Some(Ok(source)) = existing.analysis.source_sheet_id.as_ref().map(|id| resolve_source_table(doc, id)) else {
        return;
    };
    let quoted = quoted_levels(doc, source, existing);
    if !has_spec_level_references(&existing.analysis) && existing.analysis.level_numbering.is_empty() && quoted.is_empty() {
        return;
    }
    let mut analysis = existing.analysis.clone();
    let id = existing.id.clone();
    let moved = settle_with_quotes(source, &mut analysis, &quoted);
    if let Some(target) = doc.result_sheets.get_mut(index) {
        target.analysis = analysis;
    }
    if !moved.is_empty() {
        renumber_result_quotes(doc, &id, |number| moved.get(&number).copied().unwrap_or(number));
        renumber_result_model_equations(doc, &id, |number| moved.get(&number).copied().unwrap_or(number));
    }
}

/// Group numbers that a parameter change states itself. The others are inherited, and must keep
/// their groups.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GivenReferences {
    /// A control group or selected pairs.
    levels: bool,
    /// The factor of the control group or pairs.
    factor: bool,
    /// Preselected cells.
    cells: bool,
    /// Curve contrasts, per-curve fixed parameters, or curve-indexed `selected_data_sets`.
    curves: bool,
}

impl GivenReferences {
    /// Read which numbers are present in the parameter objects of a change.
    pub(crate) fn from_params(params: &[&serde_json::Value]) -> Self {
        let has = |key: &str| params.iter().any(|p| p.get(key).is_some_and(|v| !v.is_null()));
        let has_spec = params.iter().any(|p| p.get("multiplicity").is_some_and(serde_json::Value::is_object));
        Self {
            levels: has("control_column") || has("selected_pairs") || has_spec,
            factor: has("control_factor"),
            cells: has("preselected_pairs"),
            curves: has("parameter_contrasts") || has("parameter_rules") || has("selected_data_sets"),
        }
    }
}

/// Follow a parameter change that leaves stored group numbers as they were in `previous`.
///
/// `previous` must be settled. Numbers given in the change count the current groups. A control or
/// pairs given without `control_factor` stay on the stored factor when it has those levels, and are
/// resolved again otherwise. `given` is `None` when the change replaced the whole analysis kind,
/// which then states every number itself.
pub(crate) fn follow_parameter_change(
    source: &DataSheet,
    previous: &AnalysisSpec,
    updated: &mut AnalysisSpec,
    given: Option<GivenReferences>,
) -> Result<(), EngineError> {
    updated.level_numbering.clone_from(&previous.level_numbering);
    let Some(given) = given else {
        return Ok(());
    };
    let selected = updated.selected_data_sets.clone();
    let cohort_columns = |numbering: Option<&LevelNumbering>| numbering.map(|n| n.columns.clone());
    let new_cohorts = if matches!(updated.kind, AnalysisKind::Survival(_)) { current_level_numbering(source, updated) } else { None };
    match (&previous.kind, &mut updated.kind) {
        (AnalysisKind::FactorialAnova(old), AnalysisKind::FactorialAnova(new)) => follow_factorial_change(source, &selected, old, new, given),
        (AnalysisKind::Ancova(old), AnalysisKind::Ancova(new))
            if source.kind() == TableKind::Xy && !given.levels && old.multiplicity == new.multiplicity =>
        {
            let columns = source.archetype.column_count();
            let analysed = |selection: &[usize]| -> Vec<usize> { if selection.is_empty() { (0..columns).collect() } else { selection.to_vec() } };
            let (before, after) = (analysed(&previous.selected_data_sets), analysed(&selected));
            let mut dropped = false;
            new.multiplicity.for_each_level_number(|index| match before.get(*index).map(|c| after.iter().position(|a| a == c)) {
                Some(Some(position)) => *index = position,
                Some(None) => dropped = true,
                None => {}
            });
            if dropped {
                Err(needs_new_reference("/selected_data_sets", "the comparisons refer to a data set that is no longer analysed"))
            } else {
                Ok(())
            }
        }
        (AnalysisKind::Ancova(old), AnalysisKind::Ancova(new))
            if !given.levels && old.group_column != new.group_column && names_same_numbers(&old.multiplicity, &new.multiplicity) =>
        {
            Err(needs_new_reference("/group_column", "the chosen control group or compared pairs are groups of another column"))
        }
        (AnalysisKind::Survival(old), AnalysisKind::Survival(new)) if !given.levels => {
            let (
                SurvivalAnalysisSpec::KaplanMeier { multiplicity: before, mv_status_columns: old_status, .. },
                SurvivalAnalysisSpec::KaplanMeier { multiplicity: after, mv_status_columns: new_status, .. },
            ) = (old, new)
            else {
                return Ok(());
            };
            let regrouped = !previous.level_numbering.is_empty()
                && (old_status != new_status
                    || new_cohorts.is_some_and(|n| cohort_columns(n.first()) != cohort_columns(previous.level_numbering.first())));
            if regrouped && names_same_numbers(before, after) {
                Err(needs_new_reference("/mv_group_column", "the chosen control group or compared pairs are groups of other columns"))
            } else {
                Ok(())
            }
        }
        (AnalysisKind::NonlinearRegression(old), AnalysisKind::NonlinearRegression(new))
            if source.kind() == TableKind::MultipleVariables && !given.curves =>
        {
            let old_y: Vec<usize> = if old.mv_y_columns.is_empty() { old.mv_y_column.into_iter().collect() } else { old.mv_y_columns.clone() };
            let new_y: Vec<usize> = if new.mv_y_columns.is_empty() { new.mv_y_column.into_iter().collect() } else { new.mv_y_columns.clone() };
            let regrouped = old.mv_group_columns != new.mv_group_columns || (old_y != new_y && (old_y.len() > 1 || new_y.len() > 1));
            let has_ctrl = old.parameter_contrasts.as_ref().is_some_and(|c| matches!(c.family, CurveContrastFamily::VsControl { .. }))
                && old.parameter_contrasts == new.parameter_contrasts;
            let has_per_ds = old.parameter_rules.iter().any(|r| matches!(r.scope, ParameterScope::PerDatasetConstant(_)))
                && old.parameter_rules == new.parameter_rules;
            let has_curve_sel =
                nl_selected_data_sets_are_curves(old) && !previous.selected_data_sets.is_empty() && previous.selected_data_sets == selected;
            if regrouped && (has_ctrl || has_per_ds || has_curve_sel) {
                let ptr = if old.mv_group_columns != new.mv_group_columns { "/mv_group_columns" } else { "/mv_y_columns" };
                Err(needs_new_reference(ptr, "the chosen control curve or per-curve settings belong to other grouping columns"))
            } else {
                Ok(())
            }
        }
        _ => Ok(()),
    }
}

/// Both settings name groups, and by the same numbers.
fn names_same_numbers(a: &MultiplicitySpec, b: &MultiplicitySpec) -> bool {
    let numbers = |m: &MultiplicitySpec| (m.effective_control_column(), m.selected_pairs.clone());
    numbers(a) == numbers(b) && numbers(a) != (None, None)
}

fn needs_new_reference(pointer: &str, message: &str) -> EngineError {
    EngineError::with_code(ErrorCode::BadInput, message)
        .with_details(serde_json::json!({ "pointer": pointer }))
        .with_remediation("Give the control group or compared pairs again in the same command, or remove them first.")
}

fn follow_factorial_change(
    source: &DataSheet,
    selected: &[usize],
    old: &FactorialAnovaSpec,
    new: &mut FactorialAnovaSpec,
    given: GivenReferences,
) -> Result<(), EngineError> {
    let same_levels = old.multiplicity.effective_control_column() == new.multiplicity.effective_control_column()
        && old.multiplicity.selected_pairs == new.multiplicity.selected_pairs
        && old.control_factor == new.control_factor;
    let same_cells = old.preselected_pairs == new.preselected_pairs;
    let grouped = matches!(source.archetype, TableArchetype::Grouped(_));
    let design_changed = if grouped { old.three_way != new.three_way } else { old.multifactor_columns != new.multifactor_columns };
    if !design_changed {
        if !same_levels && old.control_factor == new.control_factor && new.control_factor.is_some() {
            let mut unpinned = new.clone();
            unpinned.control_factor = None;
            let stays = new
                .control_factor
                .is_some_and(|factor| curvebook_stats::anova::reference_factors(&source.archetype, selected, &unpinned).contains(&factor));
            if !stays {
                new.control_factor = None;
            }
        }
        return Ok(());
    }
    // Only numbers that the change did not give are carried over to the other design.
    let (same_levels, same_cells) = (same_levels && !given.levels && !given.factor, same_cells && !given.cells);
    let mut carried = old.clone();
    if !same_levels {
        carried.multiplicity = MultiplicitySpec::default();
    }
    if !same_cells {
        carried.preselected_pairs.clear();
    }
    let (converted, pointer) = if grouped {
        let (rows, columns) = (source.archetype.row_count(), source.archetype.column_count());
        (carried.with_three_way(new.three_way, rows, columns, selected), "/three_way")
    } else {
        (carried.with_factor_columns(new.multifactor_columns.clone()), "/multifactor_columns")
    };
    let Some(converted) = converted else {
        return Err(needs_new_reference(pointer, "the chosen control group or compared pairs have no equivalent after this change"));
    };
    if same_levels {
        new.control_factor = converted.control_factor;
    } else if !given.factor && old.control_factor == new.control_factor {
        new.control_factor = None;
    }
    if same_cells {
        new.preselected_pairs = converted.preselected_pairs;
    }
    Ok(())
}

/// Return `true` when a stored number of `analysis` still lacks its factor or level names.
fn is_unsettled(source: &DataSheet, analysis: &AnalysisSpec) -> bool {
    if !has_spec_level_references(analysis) {
        return false;
    }
    let lacks_names = matches!(source.archetype, TableArchetype::MultipleVariables(_)) && analysis.level_numbering.is_empty();
    let lacks_factor = matches!(&analysis.kind, AnalysisKind::FactorialAnova(spec)
        if spec.control_factor.is_none() && (spec.multiplicity.effective_control_column().is_some() || spec.multiplicity.selected_pairs.is_some()));
    lacks_names || lacks_factor
}

/// Settle a document that was just loaded. A result from an older version has no cell list, so a
/// bracket on it may need its analysis to run once.
pub(crate) fn settle_loaded_document(doc: &mut ProjectDocument) {
    settle(doc, true);
}

/// Settle what a command added, and refresh the group numbers of brackets that name their cells.
pub(crate) fn settle_after_command(doc: &mut ProjectDocument) {
    settle(doc, false);
}

fn settle(doc: &mut ProjectDocument, from_older_version: bool) {
    for index in 0..doc.result_sheets.len() {
        let settled = doc.result_sheets.get(index).filter(|rs| !rs.is_imported()).and_then(|rs| {
            let source = resolve_source_table(doc, rs.analysis.source_sheet_id.as_ref()?).ok()?;
            // The levels in the table are not those of an outdated frozen result.
            let nameless = rs.analysis.level_numbering.is_empty() && !matches!(rs.status, ResultStatus::FrozenStale);
            let quoted = if nameless { quoted_levels(doc, source, rs) } else { BTreeSet::new() };
            (is_unsettled(source, &rs.analysis) || !quoted.is_empty()).then(|| {
                let mut analysis = rs.analysis.clone();
                settle_with_quotes(source, &mut analysis, &quoted);
                analysis
            })
        });
        if let (Some(analysis), Some(rs)) = (settled, doc.result_sheets.get_mut(index)) {
            rs.analysis = analysis;
        }
    }
    settle_brackets(doc, from_older_version);
}

struct BracketUpdate {
    graph_index: usize,
    bracket_index: usize,
    cells: Option<[ComparedCell; 2]>,
    groups: (usize, usize),
}

fn settle_brackets(doc: &mut ProjectDocument, from_older_version: bool) {
    let mut recomputed: Vec<(SheetId, Option<ResultSheet>)> = Vec::new();
    let mut updates: Vec<BracketUpdate> = Vec::new();
    for (graph_index, graph) in doc.graph_sheets.iter().enumerate() {
        for (bracket_index, bracket) in graph.spec.comparisons.iter().enumerate() {
            let Some(result) = doc.result_sheet(&bracket.result_sheet_id) else {
                continue;
            };
            let is_grouped_two_way =
                matches!(&result.analysis.kind, AnalysisKind::FactorialAnova(f) if !f.three_way && f.multifactor_columns.is_empty());
            if !is_grouped_two_way || result.is_imported() || result.analysis.source_sheet_id.as_ref() != Some(&graph.spec.primary_source_sheet_id) {
                continue;
            }
            let stored_groups = (bracket.group_a, bracket.group_b);
            if bracket.cells.is_some() {
                if let Some(groups) = result.bracket_groups(bracket).filter(|groups| *groups != stored_groups) {
                    updates.push(BracketUpdate { graph_index, bracket_index, cells: bracket.cells, groups });
                }
                continue;
            }
            let cells = if result.comparison_cells.is_empty() {
                if !from_older_version {
                    continue;
                }
                if !recomputed.iter().any(|(id, _)| *id == result.id) {
                    recomputed.push((result.id.clone(), recompute_for_cells(doc, result)));
                }
                recomputed
                    .iter()
                    .find(|(id, _)| *id == result.id)
                    .and_then(|(_, fresh)| fresh.as_ref())
                    .filter(|fresh| names_same_groups(result, fresh, stored_groups))
                    .and_then(|fresh| fresh.bracket_cells(stored_groups.0, stored_groups.1))
            } else {
                result.bracket_cells(stored_groups.0, stored_groups.1)
            };
            if cells.is_some() {
                updates.push(BracketUpdate { graph_index, bracket_index, cells, groups: stored_groups });
            }
        }
    }
    for BracketUpdate { graph_index, bracket_index, cells, groups } in updates {
        if let Some(bracket) = doc.graph_sheets.get_mut(graph_index).and_then(|g| g.spec.comparisons.get_mut(bracket_index)) {
            bracket.cells = cells;
            (bracket.group_a, bracket.group_b) = groups;
        }
    }
}

fn recompute_for_cells(doc: &ProjectDocument, result: &ResultSheet) -> Option<ResultSheet> {
    if result.pairwise_comparisons.is_empty() {
        return None;
    }
    let source = resolve_source_table(doc, result.analysis.source_sheet_id.as_ref()?).ok()?;
    let AnalysisKind::FactorialAnova(spec) = &result.analysis.kind else {
        return None;
    };
    curvebook_stats::anova::run_factorial_anova(source, &result.analysis, spec).ok()
}

/// Both results give the pair `groups` the same two names, so the numbers mean the same cells.
fn names_same_groups(stored: &ResultSheet, fresh: &ResultSheet, groups: (usize, usize)) -> bool {
    let names = |rs: &ResultSheet| {
        rs.pairwise_comparisons.iter().find_map(|r| match (r.group_a, r.group_b) {
            pair if pair == groups => Some((r.label_a.clone(), r.label_b.clone())),
            (b, a) if (a, b) == groups => Some((r.label_b.clone(), r.label_a.clone())),
            _ => None,
        })
    };
    names(stored).is_some_and(|pair| names(fresh) == Some(pair))
}
