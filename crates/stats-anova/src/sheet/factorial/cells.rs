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

use curvebook_doc::{FactorialAnovaSpec, GroupedTable, MultipleVariablesTable, TableArchetype};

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

/// List the cells of a factorial design that hold data, at most `limit`, in index order.
///
/// Returns an empty list when the table and `fac_spec` do not describe a factorial design.
#[must_use]
pub fn factorial_design_cells(archetype: &TableArchetype, selected: &[usize], fac_spec: &FactorialAnovaSpec, limit: usize) -> Vec<FactorialCell> {
    match archetype {
        TableArchetype::Grouped(grouped) => grouped_cells(grouped, selected, fac_spec.three_way, limit),
        TableArchetype::MultipleVariables(mv) => multiple_variables_cells(mv, fac_spec, limit),
        _ => Vec::new(),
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

fn multiple_variables_cells(mv: &MultipleVariablesTable, fac_spec: &FactorialAnovaSpec, limit: usize) -> Vec<FactorialCell> {
    let Some(response) = fac_spec.response_column.and_then(|c| mv.variables.get(c)) else {
        return Vec::new();
    };
    let Some(factors) = fac_spec.multifactor_columns.iter().map(|&c| mv.variables.get(c)).collect::<Option<Vec<_>>>() else {
        return Vec::new();
    };
    if factors.is_empty() {
        return Vec::new();
    }
    let levels: Vec<Vec<String>> = factors.iter().map(|v| v.ordered_levels_with(&v.level_order).into_iter().map(|s| s.level).collect()).collect();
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
