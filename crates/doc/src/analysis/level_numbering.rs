//! Names behind the level numbers that an analysis of a Multiple Variables table stores.
//!
//! A control group, a selected pair or a preselected cell is stored as a number that counts the
//! levels found in a categorical column. Those numbers change meaning when rows are sorted, levels
//! are reordered or a value is excluded. [`LevelNumbering`] records which level each number stood
//! for, so the numbers can be moved to the same levels in the current data.

use super::{
    AnalysisKind, AnalysisSpec, CurveContrastFamily, MultiplicityMethod, MultiplicitySpec, NonlinearFitSpec, ParameterScope, SurvivalAnalysisSpec,
};
use crate::schema::{SchemaNode, array_schema, integer_schema, object_schema, string_schema};

/// The groups that stored level numbers count, in counting order.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelNumbering {
    /// Zero-based columns of the source table whose levels define the groups.
    pub columns: Vec<usize>,
    /// Groups in counting order; each entry names one level per column in `columns`.
    pub levels: Vec<Vec<String>>,
}

impl LevelNumbering {
    pub(crate) fn schema() -> SchemaNode {
        let columns = array_schema(integer_schema().with_minimum_i64(0));
        let levels = array_schema(array_schema(string_schema()));
        object_schema(vec![("columns", columns), ("levels", levels)], &["columns", "levels"], false)
    }

    /// Numbering of the levels of a single categorical column.
    #[must_use]
    pub fn single(column: usize, levels: Vec<String>) -> Self {
        Self { columns: vec![column], levels: levels.into_iter().map(|level| vec![level]).collect() }
    }

    /// Follow a rename of levels in table column `column` (`(old, new)` pairs).
    pub fn rename_levels(&mut self, column: usize, renames: &[(String, String)]) {
        let Some(position) = self.columns.iter().position(|&c| c == column) else {
            return;
        };
        for name in self.levels.iter_mut().filter_map(|names| names.get_mut(position)) {
            if let Some((_, new)) = renames.iter().find(|(old, _)| old.trim() == name.as_str()) {
                new.trim().clone_into(name);
            }
        }
    }

    /// Display name of the group with number `index`.
    #[must_use]
    pub fn label(&self, index: usize) -> Option<String> {
        self.levels.get(index).map(|names| {
            let display = if names.len() == self.columns.len().saturating_add(1) && names.last().is_some_and(|s| s.starts_with("__cb_y_")) {
                names.get(..self.columns.len()).unwrap_or(names.as_slice())
            } else {
                names.as_slice()
            };
            display.join(" / ")
        })
    }

    /// Display names of all groups in counting order.
    #[must_use]
    pub fn labels(&self) -> Vec<String> {
        (0..self.levels.len()).filter_map(|i| self.label(i)).collect()
    }
}

/// Group numbers of `cell` when the numberings are combined into one cell index (first most significant).
fn cell_coordinates(numbering: &[LevelNumbering], mut cell: usize) -> Option<Vec<usize>> {
    let total = numbering.iter().try_fold(1_usize, |acc, n| acc.checked_mul(n.levels.len()))?;
    if cell >= total {
        return None;
    }
    let mut coords = Vec::with_capacity(numbering.len());
    for n in numbering.iter().rev() {
        coords.push(cell.checked_rem(n.levels.len())?);
        cell = cell.checked_div(n.levels.len())?;
    }
    coords.reverse();
    Some(coords)
}

/// Which numbers a stored reference counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReferenceScope {
    /// The groups of one entry of the numbering.
    Entry(usize),
    /// The cells formed by all entries.
    Cell,
}

/// Move `index` from the numbering `from` to the numbering `to`.
///
/// `Ok(None)` means that `index` is outside `from`; `Err` names a group that `to` does not have.
fn move_reference(from: &[LevelNumbering], to: &[LevelNumbering], scope: ReferenceScope, index: usize) -> Result<Option<usize>, String> {
    let find = |entry: usize, position: usize| -> Result<Option<usize>, String> {
        let (Some(old), Some(new)) = (from.get(entry), to.get(entry)) else {
            return Ok(None);
        };
        let Some(names) = old.levels.get(position) else {
            return Ok(None);
        };
        new.levels.iter().position(|candidate| candidate == names).map(Some).ok_or_else(|| names.join(" / "))
    };
    match scope {
        ReferenceScope::Entry(entry) => find(entry, index),
        ReferenceScope::Cell => {
            let Some(coords) = cell_coordinates(from, index) else {
                return Ok(None);
            };
            let mut cell = 0_usize;
            for (entry, position) in coords.into_iter().enumerate() {
                let Some(mapped) = find(entry, position)? else {
                    return Ok(None);
                };
                let radix = to.get(entry).map_or(0, |n| n.levels.len());
                let Some(next) = cell.checked_mul(radix).and_then(|base| base.checked_add(mapped)) else {
                    return Ok(None);
                };
                cell = next;
            }
            Ok(Some(cell))
        }
    }
}

impl MultiplicitySpec {
    /// Visit every stored control and pair number.
    pub fn for_each_level_number(&mut self, mut visit: impl FnMut(&mut usize)) {
        visit_multiplicity(self, ReferenceScope::Cell, &mut |_, index| visit(index));
    }
}

fn visit_multiplicity(mult: &mut MultiplicitySpec, scope: ReferenceScope, visit: &mut dyn FnMut(ReferenceScope, &mut usize)) {
    if let MultiplicityMethod::Dunnett { control_column } = &mut mult.method {
        visit(scope, control_column);
    }
    if let Some(control) = &mut mult.control_column {
        visit(scope, control);
    }
    for (a, b) in mult.selected_pairs.iter_mut().flatten() {
        visit(scope, a);
        visit(scope, b);
    }
}

/// Visit the control curve and the curves with a fixed parameter value.
fn visit_curve_references(spec: &mut NonlinearFitSpec, visit: &mut dyn FnMut(&mut usize)) {
    if let Some(contrasts) = &mut spec.parameter_contrasts
        && let CurveContrastFamily::VsControl { control_dataset_index } = &mut contrasts.family
    {
        visit(control_dataset_index);
    }
    for rule in &mut spec.parameter_rules {
        if let ParameterScope::PerDatasetConstant(constants) = &mut rule.scope {
            constants.iter_mut().for_each(|(curve, _)| visit(curve));
        }
    }
}

/// Visit every stored number that counts levels of a Multiple Variables table.
fn visit_level_references(kind: &mut AnalysisKind, visit: &mut dyn FnMut(ReferenceScope, &mut usize)) {
    match kind {
        AnalysisKind::FactorialAnova(spec) => {
            if let Some(factor) = spec.control_factor {
                visit_multiplicity(&mut spec.multiplicity, ReferenceScope::Entry(factor), visit);
            }
            for (a, b) in &mut spec.preselected_pairs {
                visit(ReferenceScope::Cell, a);
                visit(ReferenceScope::Cell, b);
            }
        }
        AnalysisKind::Ancova(spec) => visit_multiplicity(&mut spec.multiplicity, ReferenceScope::Cell, visit),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            visit_multiplicity(multiplicity, ReferenceScope::Cell, visit);
        }
        AnalysisKind::NonlinearRegression(spec) if !spec.mv_group_columns.is_empty() => {
            visit_curve_references(spec, &mut |index| visit(ReferenceScope::Entry(0), index));
        }
        _ => {}
    }
}

/// Return `true` when `selected_data_sets` on a `MultipleVariables` nonlinear fit counts fitted
/// curves (group/response combinations) rather than source table columns.
#[must_use]
pub fn nl_selected_data_sets_are_curves(spec: &NonlinearFitSpec) -> bool {
    let has_y = !spec.mv_y_columns.is_empty() || spec.mv_y_column.is_some();
    let multi_y = spec.mv_y_columns.len() > 1;
    !spec.mv_x_columns.is_empty() && has_y && (!spec.mv_group_columns.is_empty() || multi_y)
}

/// Return `true` when `kind` stores a number that counts levels (a control, a pair or a cell).
#[must_use]
pub fn has_level_references(kind: &AnalysisKind) -> bool {
    let has_family = |mult: &MultiplicitySpec| mult.effective_control_column().is_some() || mult.selected_pairs.is_some();
    match kind {
        AnalysisKind::FactorialAnova(spec) => has_family(&spec.multiplicity) || !spec.preselected_pairs.is_empty(),
        AnalysisKind::Ancova(spec) => has_family(&spec.multiplicity),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => has_family(multiplicity),
        AnalysisKind::NonlinearRegression(spec) => {
            !spec.mv_group_columns.is_empty()
                && (spec.parameter_contrasts.as_ref().is_some_and(|c| matches!(c.family, CurveContrastFamily::VsControl { .. }))
                    || spec.parameter_rules.iter().any(|rule| matches!(rule.scope, ParameterScope::PerDatasetConstant(_))))
        }
        _ => false,
    }
}

/// Return `true` when `spec` (including curve-indexed `selected_data_sets`) stores a number that
/// counts levels or grouped curves of a `MultipleVariables` table.
#[must_use]
pub fn has_spec_level_references(spec: &AnalysisSpec) -> bool {
    if has_level_references(&spec.kind) {
        return true;
    }
    matches!(&spec.kind, AnalysisKind::NonlinearRegression(nl) if nl_selected_data_sets_are_curves(nl) && !spec.selected_data_sets.is_empty())
}

fn visit_spec_level_references(spec: &mut AnalysisSpec, visit: &mut dyn FnMut(ReferenceScope, &mut usize)) {
    visit_level_references(&mut spec.kind, visit);
    if let AnalysisKind::NonlinearRegression(nl) = &spec.kind
        && nl_selected_data_sets_are_curves(nl)
    {
        for idx in &mut spec.selected_data_sets {
            visit(ReferenceScope::Entry(0), idx);
        }
    }
}

/// Like [`settle_level_references`], but also moves curve-indexed `selected_data_sets` on grouped
/// `MultipleVariables` nonlinear fits.
#[must_use]
pub fn settle_spec_level_references(spec: &mut AnalysisSpec, current: Vec<LevelNumbering>) -> Vec<LevelNumbering> {
    if !has_spec_level_references(spec) {
        return Vec::new();
    }
    let stored = spec.level_numbering.clone();
    if stored == current || !same_columns(&stored, &current) {
        return current;
    }
    let mut next = current;
    let mut probe = spec.clone();
    visit_spec_level_references(&mut probe, &mut |scope, index| {
        let referenced: Vec<(usize, usize)> = match scope {
            ReferenceScope::Entry(entry) => vec![(entry, *index)],
            ReferenceScope::Cell => cell_coordinates(&stored, *index).unwrap_or_default().into_iter().enumerate().collect(),
        };
        for (entry, position) in referenced {
            if let (Some(names), Some(target)) = (stored.get(entry).and_then(|n| n.levels.get(position)), next.get_mut(entry))
                && !target.levels.contains(names)
            {
                target.levels.push(names.clone());
            }
        }
    });
    visit_spec_level_references(spec, &mut |scope, index| {
        if let Ok(Some(moved)) = move_reference(&stored, &next, scope, *index) {
            *index = moved;
        }
    });
    next
}

fn same_columns(a: &[LevelNumbering], b: &[LevelNumbering]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.columns == y.columns)
}

/// Move the numbers in `kind` from the numbering `stored` to `current` and return the new numbering.
///
/// A group that is still referenced but no longer in the data keeps its name after the current
/// groups, so its number never becomes the number of another group. When `stored` is empty or
/// belongs to other columns, the numbers already count `current`.
#[must_use]
pub fn settle_level_references(kind: &mut AnalysisKind, stored: &[LevelNumbering], current: Vec<LevelNumbering>) -> Vec<LevelNumbering> {
    if !has_level_references(kind) {
        return Vec::new();
    }
    if stored == current.as_slice() || !same_columns(stored, &current) {
        return current;
    }
    let mut next = current;
    let mut probe = kind.clone();
    visit_level_references(&mut probe, &mut |scope, index| {
        let referenced: Vec<(usize, usize)> = match scope {
            ReferenceScope::Entry(entry) => vec![(entry, *index)],
            ReferenceScope::Cell => cell_coordinates(stored, *index).unwrap_or_default().into_iter().enumerate().collect(),
        };
        for (entry, position) in referenced {
            if let (Some(names), Some(target)) = (stored.get(entry).and_then(|n| n.levels.get(position)), next.get_mut(entry))
                && !target.levels.contains(names)
            {
                target.levels.push(names.clone());
            }
        }
    });
    visit_level_references(kind, &mut |scope, index| {
        if let Ok(Some(moved)) = move_reference(stored, &next, scope, *index) {
            *index = moved;
        }
    });
    next
}

/// Return `kind` with its numbers counting `current`, or the name of a referenced group that
/// `current` does not have.
///
/// An empty or unrelated `stored` numbering leaves the numbers unchanged.
pub fn resolve_level_references(kind: &AnalysisKind, stored: &[LevelNumbering], current: &[LevelNumbering]) -> Result<AnalysisKind, String> {
    let mut resolved = kind.clone();
    if stored.is_empty() || stored == current || !same_columns(stored, current) {
        return Ok(resolved);
    }
    let mut missing: Option<String> = None;
    visit_level_references(&mut resolved, &mut |scope, index| match move_reference(stored, current, scope, *index) {
        Ok(Some(moved)) => *index = moved,
        Ok(None) => {}
        Err(name) => missing = missing.take().or(Some(name)),
    });
    missing.map_or(Ok(resolved), Err)
}
