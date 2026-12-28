//! The numbering of factorial design cells used by
//! [`FactorialAnovaSpec::preselected_pairs`](curvebook_doc::FactorialAnovaSpec::preselected_pairs).
//!
//! The analysis and the dialog that picks the pairs both number cells through this module, so a
//! chosen pair is always the pair that is compared. A cell index is the mixed-radix number of its
//! factor levels, first factor most significant, counting every level in the source table.
//!
//! Reference: Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data*
//! (2nd ed.). Lawrence Erlbaum (cell means of a factorial layout).

use std::collections::BTreeMap;

use curvebook_doc::{FactorialAnovaSpec, GroupedTable, LevelNumbering, MultipleVariablesTable, MultiplicityMethod, TableArchetype};

use super::grouped::{active_grouped_cols, active_grouped_rows, grouped_row_levels_for};

/// One selectable cell of a factorial design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactorialCell {
    /// Index as stored in `preselected_pairs`.
    pub index: usize,
    /// Name of the cell's level of each factor, in factor order.
    pub levels: Vec<String>,
}

/// Number of source levels of each factor of a Grouped design, in factor order.
pub(super) fn grouped_cell_radices(grouped: &GroupedTable, three_way: bool) -> Vec<usize> {
    if three_way { vec![2, 2, grouped.row_count()] } else { vec![grouped.row_count(), grouped.data_sets.len()] }
}

/// Mixed-radix cell index of `coords`, or `None` when a level is out of range or the design is too large.
fn flat_cell_index(radices: &[usize], coords: &[usize]) -> Option<usize> {
    if radices.len() != coords.len() {
        return None;
    }
    radices.iter().zip(coords).try_fold(0_usize, |acc, (&radix, &c)| if c < radix { acc.checked_mul(radix)?.checked_add(c) } else { None })
}

/// Factor levels of a Multiple Variables design as `control_column`, `selected_pairs` and
/// `preselected_pairs` count them, one entry per factor.
#[must_use]
pub fn factorial_level_numbering(mv: &MultipleVariablesTable, fac_spec: &FactorialAnovaSpec) -> Vec<LevelNumbering> {
    fac_spec
        .multifactor_columns
        .iter()
        .filter_map(|&c| mv.variables.get(c).map(|v| (c, v)))
        .map(|(c, v)| LevelNumbering::single(c, v.ordered_levels_with(&v.level_order).into_iter().map(|s| s.level).collect()))
        .collect()
}

/// List the cells of a factorial design that hold data, at most `limit`, in index order.
///
/// `numbering` is the numbering stored with the analysis ([`curvebook_doc::AnalysisSpec::level_numbering`]);
/// an empty one stands for the current levels of the table. Returns an empty list when the table and
/// `fac_spec` do not describe a factorial design.
#[must_use]
pub fn factorial_design_cells(
    archetype: &TableArchetype,
    selected: &[usize],
    fac_spec: &FactorialAnovaSpec,
    numbering: &[LevelNumbering],
    limit: usize,
) -> Vec<FactorialCell> {
    match archetype {
        TableArchetype::Grouped(grouped) => grouped_cells(grouped, selected, fac_spec.three_way, limit),
        TableArchetype::MultipleVariables(mv) => multiple_variables_cells(mv, fac_spec, numbering, limit),
        _ => Vec::new(),
    }
}

/// Factor that a control group or selected pairs without a stored
/// [`FactorialAnovaSpec::control_factor`] refer to: the first factor with at least two levels that
/// has data for every requested number.
///
/// Returns `None` when the design has no such factor or the comparisons name no group.
#[must_use]
pub fn resolve_reference_factor(archetype: &TableArchetype, selected: &[usize], fac_spec: &FactorialAnovaSpec) -> Option<usize> {
    reference_factors(archetype, selected, fac_spec).first().copied()
}

/// All factors with at least two levels that have data for every number requested by the control
/// group or selected pairs of `fac_spec`, in factor order.
#[must_use]
pub fn reference_factors(archetype: &TableArchetype, selected: &[usize], fac_spec: &FactorialAnovaSpec) -> Vec<usize> {
    let mult = &fac_spec.multiplicity;
    let requested: Vec<usize> = match (mult.method, mult.effective_control_column(), &mult.selected_pairs) {
        (MultiplicityMethod::Dunnett { control_column }, _, _) => vec![control_column],
        (_, Some(control), _) => vec![control],
        (_, None, Some(pairs)) if !pairs.is_empty() => pairs.iter().flat_map(|&(a, b)| [a, b]).collect(),
        _ => return Vec::new(),
    };
    let is_requested = |levels: &Vec<(usize, String)>| requested.iter().all(|index| levels.iter().any(|(i, _)| i == index));
    let factors = factorial_factor_levels(archetype, selected, fac_spec, &[]);
    factors.iter().enumerate().filter(|(_, levels)| levels.len() >= 2 && is_requested(levels)).map(|(factor, _)| factor).collect()
}

/// Levels with data of each factor, as `(number, name)` in the numbering of `control_column` and
/// `selected_pairs`. `numbering` is as in [`factorial_design_cells`].
#[must_use]
pub fn factorial_factor_levels(
    archetype: &TableArchetype,
    selected: &[usize],
    fac_spec: &FactorialAnovaSpec,
    numbering: &[LevelNumbering],
) -> Vec<Vec<(usize, String)>> {
    let radices = match archetype {
        TableArchetype::Grouped(grouped) => grouped_cell_radices(grouped, fac_spec.three_way),
        TableArchetype::MultipleVariables(mv) => mv_level_names(mv, fac_spec, numbering).iter().map(Vec::len).collect(),
        _ => return Vec::new(),
    };
    let mut observed: Vec<BTreeMap<usize, String>> = vec![BTreeMap::new(); radices.len()];
    for cell in factorial_design_cells(archetype, selected, fac_spec, numbering, usize::MAX) {
        let mut rest = cell.index;
        for ((levels, &radix), name) in observed.iter_mut().zip(&radices).zip(cell.levels).rev() {
            if let (Some(level), Some(outer)) = (rest.checked_rem(radix), rest.checked_div(radix)) {
                levels.entry(level).or_insert(name);
                rest = outer;
            }
        }
    }
    observed.into_iter().map(|levels| levels.into_iter().collect()).collect()
}

/// Resolve the human-readable label (e.g. `"Topaz / Carla"`) for a factorial cell index `flat_idx`,
/// even when the cell's group currently holds no active data.
#[must_use]
pub fn factorial_cell_label(
    archetype: &TableArchetype,
    selected: &[usize],
    fac_spec: &FactorialAnovaSpec,
    numbering: &[LevelNumbering],
    flat_idx: usize,
) -> Option<String> {
    let radices = match archetype {
        TableArchetype::Grouped(grouped) => grouped_cell_radices(grouped, fac_spec.three_way),
        TableArchetype::MultipleVariables(mv) => mv_level_names(mv, fac_spec, numbering).iter().map(Vec::len).collect(),
        _ => return None,
    };
    if radices.is_empty() || radices.contains(&0) {
        return None;
    }
    let mv_names = match archetype {
        TableArchetype::MultipleVariables(mv) => Some(mv_level_names(mv, fac_spec, numbering)),
        _ => None,
    };
    let mut rest = flat_idx;
    let mut parts = vec![String::new(); radices.len()];
    for (factor, &radix) in radices.iter().enumerate().rev() {
        let level = rest % radix;
        rest /= radix;
        let name = if let Some(ref names) = mv_names {
            names.get(factor).and_then(|v| v.get(level)).cloned()?
        } else {
            source_level_name(archetype, selected, fac_spec, factor, level)?
        };
        if let Some(slot) = parts.get_mut(factor) {
            *slot = name;
        }
    }
    if rest != 0 {
        return None;
    }
    Some(parts.join(" / "))
}

/// Name of level `index` of factor `factor` in the source table, whether or not it holds data.
pub(super) fn source_level_name(
    archetype: &TableArchetype,
    selected: &[usize],
    fac_spec: &FactorialAnovaSpec,
    factor: usize,
    index: usize,
) -> Option<String> {
    match archetype {
        TableArchetype::Grouped(grouped) => {
            let row_name = || (index < grouped.row_count()).then(|| grouped_row_levels_for(grouped, &[index]).pop()).flatten();
            match (fac_spec.three_way, factor) {
                (false, 0) | (true, 2) => row_name(),
                (false, 1) => grouped.data_sets.get(index).filter(|_| selected.is_empty() || selected.contains(&index)).map(|d| {
                    let title = d.title.trim();
                    if title.is_empty() { format!("Column {}", index + 1) } else { title.to_owned() }
                }),
                (true, 0 | 1) => {
                    let (levels, prefix) = grouped.three_way_grouping.as_ref().map_or((None, if factor == 0 { "A" } else { "B" }), |g| {
                        (Some(if factor == 0 { &g.factor_1_levels } else { &g.factor_2_levels }), "")
                    });
                    (index < 2).then(|| levels.and_then(|l| l.get(index).cloned()).unwrap_or_else(|| format!("{prefix}{}", index + 1)))
                }
                _ => None,
            }
        }
        TableArchetype::MultipleVariables(mv) => factorial_level_numbering(mv, fac_spec).get(factor).and_then(|n| n.label(index)),
        _ => None,
    }
}

fn grouped_cells(grouped: &GroupedTable, selected: &[usize], three_way: bool, limit: usize) -> Vec<FactorialCell> {
    let columns: Vec<usize> = if selected.is_empty() {
        (0..grouped.data_sets.len()).collect()
    } else {
        selected.iter().copied().filter(|&c| c < grouped.data_sets.len()).collect()
    };
    let radices = grouped_cell_radices(grouped, three_way);
    let rows = active_grouped_rows(grouped, &columns);
    let row_levels = grouped_row_levels_for(grouped, &rows);
    let mut out = Vec::new();
    if three_way {
        if columns.len() != 4 {
            return out;
        }
        let grouping = grouped.three_way_grouping.as_ref();
        let first = grouping.map_or_else(|| [String::from("A1"), String::from("A2")], |g| g.factor_1_levels.clone());
        let second = grouping.map_or_else(|| [String::from("B1"), String::from("B2")], |g| g.factor_2_levels.clone());
        for (a, a_level) in first.iter().enumerate() {
            for (b, b_level) in second.iter().enumerate() {
                for (&r, row_level) in rows.iter().zip(&row_levels) {
                    let has_data = columns.get(a * 2 + b).is_some_and(|&c| !grouped.active_replicates(r, c).is_empty());
                    if has_data
                        && out.len() < limit
                        && let Some(index) = flat_cell_index(&radices, &[a, b, r])
                    {
                        out.push(FactorialCell { index, levels: vec![a_level.clone(), b_level.clone(), row_level.clone()] });
                    }
                }
            }
        }
        return out;
    }
    let cols = active_grouped_cols(grouped, &columns, &rows);
    for (&r, row_level) in rows.iter().zip(&row_levels) {
        for &c in &cols {
            if out.len() >= limit {
                return out;
            }
            if let Some(index) = flat_cell_index(&radices, &[r, c]) {
                let title = grouped.data_sets.get(c).map(|d| d.title.trim()).filter(|t| !t.is_empty());
                let col_level = title.map_or_else(|| format!("Column {}", c + 1), str::to_owned);
                out.push(FactorialCell { index, levels: vec![row_level.clone(), col_level] });
            }
        }
    }
    out
}

/// Level names per factor in the stored numbering, or in the current one when none applies.
fn mv_level_names(mv: &MultipleVariablesTable, fac_spec: &FactorialAnovaSpec, numbering: &[LevelNumbering]) -> Vec<Vec<String>> {
    let current = factorial_level_numbering(mv, fac_spec);
    let stored_applies = numbering.len() == current.len() && numbering.iter().zip(&current).all(|(a, b)| a.columns == b.columns);
    if stored_applies { numbering } else { &current }.iter().map(LevelNumbering::labels).collect()
}

fn multiple_variables_cells(
    mv: &MultipleVariablesTable,
    fac_spec: &FactorialAnovaSpec,
    numbering: &[LevelNumbering],
    limit: usize,
) -> Vec<FactorialCell> {
    let Some(response) = fac_spec.response_column.and_then(|c| mv.variables.get(c)) else {
        return Vec::new();
    };
    let Some(factors) = fac_spec.multifactor_columns.iter().map(|&c| mv.variables.get(c)).collect::<Option<Vec<_>>>() else {
        return Vec::new();
    };
    if factors.is_empty() {
        return Vec::new();
    }
    let levels = mv_level_names(mv, fac_spec, numbering);
    let radices: Vec<usize> = levels.iter().map(Vec::len).collect();
    let mut seen: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for r in 0..mv.row_count() {
        if response.cells.get(r).and_then(curvebook_doc::Cell::active_number).is_none() {
            continue;
        }
        let coords: Option<Vec<usize>> = factors
            .iter()
            .zip(&levels)
            .map(|(factor, names)| {
                let cell = factor.cells.get(r).filter(|c| !c.excluded)?;
                let token = cell.value.categorical_token()?;
                names.iter().position(|n| n == token.as_ref())
            })
            .collect();
        if let Some(coords) = coords
            && let Some(index) = flat_cell_index(&radices, &coords)
        {
            seen.entry(index).or_insert_with(|| coords.iter().zip(&levels).filter_map(|(&c, names)| names.get(c).cloned()).collect());
        }
    }
    seen.into_iter().take(limit).map(|(index, levels)| FactorialCell { index, levels }).collect()
}
