//! Flat-subcolumn coordinate mapping, populated-row scanning, and exclusion/linked-region helpers.

use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{Cell, CellCoord, DataSheet, LinkedDataRegion, SheetCellRange, TableArchetype, XColumnMode};
use curvebook_format::{CsvOptions, format_cell_token, write_delimited_records};
use curvebook_tools::GridCellCoord;

use super::MAX_MATERIALIZED_SELECTION_COORDS;

// ============================================================================
// Virtualized Flat-Subcolumn Mapping Helpers (O(1) for uniform subcolumns)
// ============================================================================

#[must_use]
pub fn total_flat_data_subcolumns(arch: &TableArchetype) -> usize {
    match arch {
        TableArchetype::Xy(t) => t.data_sets.len().saturating_mul(t.y_subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::Column(t) => t.data_sets.len().saturating_mul(t.subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::Grouped(t) => t.data_sets.len().saturating_mul(t.subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::Contingency(t) => t.data_sets.len(),
        TableArchetype::Survival(t) => t.cohorts.len(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.len(),
        TableArchetype::MultipleVariables(t) => t.variables.len(),
        TableArchetype::Nested(t) => t.groups.iter().map(|g| g.biological_unit_count().max(1)).sum(),
    }
}

#[must_use]
pub(crate) fn data_set_subcolumn_count(arch: &TableArchetype, col: usize) -> usize {
    if let Some(subs) = uniform_subcolumn_count(arch) {
        return subs;
    }
    if let TableArchetype::Nested(t) = arch {
        return t.groups.get(col).map_or(1, |g| g.biological_unit_count().max(1));
    }
    1
}

#[must_use]
fn uniform_subcolumn_count(arch: &TableArchetype) -> Option<usize> {
    match arch {
        TableArchetype::Xy(t) => Some(t.y_subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::Column(t) => Some(t.subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::Grouped(t) => Some(t.subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::Contingency(_) | TableArchetype::Survival(_) | TableArchetype::PartsOfWhole(_) | TableArchetype::MultipleVariables(_) => {
            Some(1)
        }
        TableArchetype::Nested(_) => None,
    }
}

#[must_use]
pub(crate) fn flat_index_for_coord(arch: &TableArchetype, col: usize, subcol: usize) -> usize {
    if let Some(subs) = uniform_subcolumn_count(arch) {
        return col.saturating_mul(subs).saturating_add(subcol.min(subs - 1));
    }
    if let TableArchetype::Nested(t) = arch {
        let mut offset = 0usize;
        for (idx, grp) in t.groups.iter().enumerate() {
            let units = grp.biological_unit_count().max(1);
            if idx == col {
                return offset.saturating_add(subcol.min(units - 1));
            }
            offset = offset.saturating_add(units);
        }
        return offset;
    }
    col
}

#[must_use]
pub(crate) fn resolve_flat_coord(arch: &TableArchetype, flat_col: usize) -> Option<(usize, usize)> {
    if let Some(subs) = uniform_subcolumn_count(arch) {
        let col = flat_col / subs;
        if col >= arch.column_count() {
            return None;
        }
        return Some((col, flat_col % subs));
    }
    if let TableArchetype::Nested(t) = arch {
        let mut offset = 0usize;
        for (col_idx, grp) in t.groups.iter().enumerate() {
            let units = grp.biological_unit_count().max(1);
            if flat_col < offset + units {
                return Some((col_idx, flat_col - offset));
            }
            offset += units;
        }
    }
    None
}

#[must_use]
pub(crate) fn selection_cell_count(sheet: &DataSheet, a: GridCellCoord, b: GridCellCoord) -> usize {
    let row_count = sheet.archetype.row_count();
    let total_flat = total_flat_data_subcolumns(&sheet.archetype);
    if row_count == 0 || total_flat == 0 {
        return 0;
    }
    let r0 = a.row.min(b.row);
    if r0 >= row_count {
        return 0;
    }
    let r1 = a.row.max(b.row).min(row_count - 1);

    let f0 = flat_index_for_coord(&sheet.archetype, a.col, a.subcol);
    let f1 = flat_index_for_coord(&sheet.archetype, b.col, b.subcol);
    let start_flat = f0.min(f1);
    if start_flat >= total_flat {
        return 0;
    }
    let end_flat = f0.max(f1).min(total_flat - 1);

    r1.saturating_sub(r0).saturating_add(1).saturating_mul(end_flat.saturating_sub(start_flat).saturating_add(1))
}

pub(super) fn graph_target_for_coord(
    arch: &TableArchetype,
    col: usize,
    row: usize,
    subcol: usize,
    max_series: usize,
) -> (usize, usize, Option<usize>) {
    let series = if max_series == 0 { col } else { col.min(max_series - 1) };
    let sub_opt = (data_set_subcolumn_count(arch, col) > 1).then_some(subcol);
    (series, row, sub_opt)
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn append_row_coords_bounded(arch: &TableArchetype, row: usize, col_count: usize, coord_set: &mut BTreeSet<GridCellCoord>) {
    for col in 0..col_count {
        let subs = data_set_subcolumn_count(arch, col);
        for subcol in 0..subs {
            if coord_set.len() >= MAX_MATERIALIZED_SELECTION_COORDS {
                return;
            }
            coord_set.insert(GridCellCoord::new(row, col, subcol));
        }
    }
}

pub(super) fn bounded_row_range_vec(sheet: &DataSheet, r0: usize, r1: usize) -> Vec<usize> {
    let total_rows = sheet.archetype.row_count();
    if total_rows == 0 || r0 > r1 || r0 >= total_rows {
        return Vec::new();
    }
    let clamped_r1 = r1.min(total_rows - 1);
    if clamped_r1 - r0 < MAX_MATERIALIZED_SELECTION_COORDS {
        return (r0..=clamped_r1).collect();
    }
    // Large contiguous selections stay in O(1) tool bounds (`selected_coords` / `selected_rows`
    // unmaterialized until `all_selected_coords` or `inspect` intersects populated rows).
    Vec::new()
}

pub(super) fn populated_row_bound_for_sheet(sheet: &DataSheet) -> usize {
    let total_rows = sheet.archetype.row_count();
    if total_rows == 0 {
        return 0;
    }
    last_populated_row_in_range(sheet, 0, total_rows - 1).map_or(0, |last_pop| last_pop + 1)
}

#[inline(always)]
pub(super) fn is_cell_populated(cell: &Cell) -> bool {
    match &cell.value {
        curvebook_doc::CellValue::Empty => cell.excluded,
        curvebook_doc::CellValue::Number(_) => true,
        curvebook_doc::CellValue::Text(s) => cell.excluded || !s.trim().is_empty(),
    }
}

#[inline(always)]
fn is_subrow_populated(subs: &[Cell]) -> bool {
    match subs {
        [c] => is_cell_populated(c),
        _ => subs.iter().any(is_cell_populated),
    }
}

#[inline(always)]
fn scan_window<T, F>(slice: &[T], r0: usize, r1: usize, best: Option<usize>, from_end: bool, is_pop: F) -> Option<usize>
where
    F: Fn(&T) -> bool,
{
    if r0 > r1 || r0 >= slice.len() {
        return best;
    }
    let max_hi = r1.min(slice.len() - 1);
    let (lo, hi) = if from_end {
        let Some(lo) = best.map_or(Some(r0), |b| b.checked_add(1).map(|n| n.max(r0))) else {
            return best;
        };
        (lo, max_hi)
    } else {
        let Some(hi) = best.map_or(Some(max_hi), |b| b.checked_sub(1).map(|p| p.min(max_hi))) else {
            return best;
        };
        (r0, hi)
    };
    let Some(window) = slice.get(lo..=hi) else {
        return best;
    };
    if from_end {
        window.iter().rposition(is_pop).map_or(best, |rel| Some(lo + rel))
    } else {
        window.iter().position(is_pop).map_or(best, |rel| Some(lo + rel))
    }
}

fn scan_cell_columns(columns: &[curvebook_doc::DataSetColumn], r0: usize, r1: usize, mut best: Option<usize>, from_end: bool) -> Option<usize> {
    let target = if from_end { r1 } else { r0 };
    for col in columns {
        if best == Some(target) {
            break;
        }
        best = scan_window(&col.cells, r0, r1, best, from_end, |subs| is_subrow_populated(subs));
    }
    best
}

fn populated_row_in_block(sheet: &DataSheet, r0: usize, r1: usize, from_end: bool) -> Option<usize> {
    let target = if from_end { r1 } else { r0 };
    let mut best = None;
    match &sheet.archetype {
        TableArchetype::Xy(t) => {
            best = scan_window(&t.x_cells, r0, r1, best, from_end, |subs| is_subrow_populated(subs));
            best = scan_cell_columns(&t.data_sets, r0, r1, best, from_end);
            best = scan_window(&t.row_titles, r0, r1, best, from_end, |s| !s.is_empty());
        }
        TableArchetype::Column(t) => {
            best = scan_cell_columns(&t.data_sets, r0, r1, best, from_end);
            best = scan_window(&t.row_titles, r0, r1, best, from_end, |s| !s.is_empty());
        }
        TableArchetype::Grouped(t) => {
            best = scan_cell_columns(&t.data_sets, r0, r1, best, from_end);
            best = scan_window(&t.row_titles, r0, r1, best, from_end, |s| !s.is_empty());
        }
        TableArchetype::Contingency(t) => {
            best = scan_cell_columns(&t.data_sets, r0, r1, best, from_end);
            best = scan_window(&t.row_titles, r0, r1, best, from_end, |s| !s.is_empty());
        }
        TableArchetype::Survival(t) => {
            best = scan_window(&t.times, r0, r1, best, from_end, is_cell_populated);
            best = scan_cell_columns(&t.cohorts, r0, r1, best, from_end);
            best = scan_window(&t.row_titles, r0, r1, best, from_end, |s| !s.is_empty());
        }
        TableArchetype::PartsOfWhole(t) => {
            best = scan_cell_columns(&t.data_sets, r0, r1, best, from_end);
            best = scan_window(&t.slice_labels, r0, r1, best, from_end, |s| !s.is_empty());
        }
        TableArchetype::MultipleVariables(t) => {
            for var in &t.variables {
                if best == Some(target) {
                    break;
                }
                best = scan_window(&var.cells, r0, r1, best, from_end, is_cell_populated);
            }
            best = scan_window(&t.row_titles, r0, r1, best, from_end, |s| !s.is_empty());
        }
        TableArchetype::Nested(t) => {
            for grp in &t.groups {
                if best == Some(target) {
                    break;
                }
                best = scan_window(&grp.cells, r0, r1, best, from_end, |subs| is_subrow_populated(subs));
            }
            best = scan_window(&t.row_titles, r0, r1, best, from_end, |s| !s.is_empty());
        }
    }
    best
}

pub(super) fn populated_row_in_range(sheet: &DataSheet, r0: usize, r1: usize, from_end: bool) -> Option<usize> {
    const INITIAL_SCAN_BLOCK: usize = 64;
    const SCAN_BLOCK: usize = 2_048;

    let total_rows = sheet.archetype.row_count();
    if total_rows == 0 || r0 > r1 || r0 >= total_rows {
        return None;
    }
    let r1 = r1.min(total_rows - 1);
    if matches!(&sheet.archetype, TableArchetype::Xy(t) if matches!(t.x_mode, XColumnMode::GeneratedSequence { .. })) {
        return Some(if from_end { r1 } else { r0 });
    }

    let mut block_len = INITIAL_SCAN_BLOCK;
    if from_end {
        let mut cur_end = r1;
        loop {
            let block_start = cur_end.saturating_sub(block_len - 1).max(r0);
            if let Some(found) = populated_row_in_block(sheet, block_start, cur_end, true) {
                return Some(found);
            }
            if block_start == r0 {
                return None;
            }
            cur_end = block_start - 1;
            block_len = SCAN_BLOCK;
        }
    } else {
        let mut cur_start = r0;
        while cur_start <= r1 {
            let block_end = cur_start.saturating_add(block_len - 1).min(r1);
            if let Some(found) = populated_row_in_block(sheet, cur_start, block_end, false) {
                return Some(found);
            }
            let Some(next_start) = block_end.checked_add(1) else {
                break;
            };
            cur_start = next_start;
            block_len = SCAN_BLOCK;
        }
        None
    }
}

pub(super) fn first_populated_row_in_range(sheet: &DataSheet, r0: usize, r1: usize) -> Option<usize> {
    populated_row_in_range(sheet, r0, r1, false)
}

pub(super) fn last_populated_row_in_range(sheet: &DataSheet, r0: usize, r1: usize) -> Option<usize> {
    populated_row_in_range(sheet, r0, r1, true)
}

pub(super) fn build_exclusion_ranges(arch: &TableArchetype, r0: usize, r1: usize, c0: usize, c1: usize) -> Vec<SheetCellRange> {
    if let Some(subs) = uniform_subcolumn_count(arch) {
        let col0 = c0 / subs;
        let sub0 = c0 % subs;
        let col1 = c1 / subs;
        let sub1 = c1 % subs;
        if col0 == col1 {
            return vec![SheetCellRange::new(CellCoord::new(r0, col0, sub0), CellCoord::new(r1, col0, sub1))];
        }
        let mut ranges = Vec::with_capacity(3);
        let mid_start = if sub0 > 0 {
            ranges.push(SheetCellRange::new(CellCoord::new(r0, col0, sub0), CellCoord::new(r1, col0, subs - 1)));
            col0 + 1
        } else {
            col0
        };
        let has_trailing = sub1 + 1 < subs;
        if let Some(mid_end) = if has_trailing { col1.checked_sub(1) } else { Some(col1) }
            && mid_start <= mid_end
        {
            ranges.push(SheetCellRange::new(CellCoord::new(r0, mid_start, 0), CellCoord::new(r1, mid_end, subs - 1)));
        }
        if has_trailing {
            ranges.push(SheetCellRange::new(CellCoord::new(r0, col1, 0), CellCoord::new(r1, col1, sub1)));
        }
        return ranges;
    }

    let mut ranges = Vec::new();
    if let TableArchetype::Nested(t) = arch {
        let mut offset = 0usize;
        for (col_idx, grp) in t.groups.iter().enumerate() {
            let units = grp.biological_unit_count().max(1);
            let lo = c0.max(offset);
            let hi = c1.min(offset + units - 1);
            if lo <= hi {
                ranges.push(SheetCellRange::new(CellCoord::new(r0, col_idx, lo - offset), CellCoord::new(r1, col_idx, hi - offset)));
            }
            offset += units;
        }
    }
    ranges
}

pub(in crate::grid_view) fn selection_flat_bounds(
    arch: &TableArchetype,
    anchor: Option<GridCellCoord>,
    active: Option<GridCellCoord>,
) -> Option<(usize, usize, usize, usize)> {
    let (a, b) = (anchor?, active?);
    let fa = flat_index_for_coord(arch, a.col, a.subcol);
    let fb = flat_index_for_coord(arch, b.col, b.subcol);
    Some((a.row.min(b.row), a.row.max(b.row), fa.min(fb), fa.max(fb)))
}

pub(in crate::grid_view) fn find_linked_region_at(sheet: &DataSheet, coord: GridCellCoord) -> Option<&LinkedDataRegion> {
    sheet.linked_regions.iter().rev().find(|region| region.owns_coord(CellCoord::from(coord)))
}

/// Blank cells tolerated when copying scattered blocks as one aligned table.
const MAX_BLANK_COPY_CELLS: usize = 16_000_000;

/// Format separate selection blocks as one table: one line per selected row, one field per selected
/// column, and an empty field where a cell is not selected.
pub(super) fn format_ranges_tsv(sheet: &DataSheet, ranges: &[SheetCellRange], decimal_separator: char) -> Result<String, String> {
    let mut rows: BTreeSet<usize> = BTreeSet::new();
    let mut row_spans_by_col: BTreeMap<(usize, usize), Vec<(usize, usize)>> = BTreeMap::new();
    let mut selected_cells = 0usize;
    for range in ranges {
        rows.extend(range.start.row..=range.end.row);
        for col in range.start.col..=range.end.col {
            let last_sub = range.end.subcol.min(data_set_subcolumn_count(&sheet.archetype, col).saturating_sub(1));
            for subcol in range.start.subcol..=last_sub {
                row_spans_by_col.entry((col, subcol)).or_default().push((range.start.row, range.end.row));
                selected_cells = selected_cells.saturating_add(range.end.row.saturating_sub(range.start.row).saturating_add(1));
            }
        }
    }
    if rows.len().saturating_mul(row_spans_by_col.len()).saturating_sub(selected_cells) > MAX_BLANK_COPY_CELLS {
        return Err(String::from("The selected blocks are too far apart to copy together. Copy them one at a time."));
    }
    let mut columns: Vec<_> = row_spans_by_col
        .into_iter()
        .map(|(col, mut spans)| {
            spans.sort_unstable();
            (col, spans.into_iter().peekable())
        })
        .collect();
    let opts = CsvOptions { decimal_separator, ..CsvOptions::tsv() };
    let records: Vec<Vec<String>> = rows
        .into_iter()
        .map(|row| {
            columns
                .iter_mut()
                .map(|((col, subcol), spans)| {
                    while spans.next_if(|&(_, end)| end < row).is_some() {}
                    let selected = spans.peek().is_some_and(|&(start, _)| start <= row);
                    let cell = selected.then(|| sheet.cell(CellCoord::new(row, *col, *subcol))).flatten();
                    cell.map_or_else(String::new, |cell| format_cell_token(cell, &opts))
                })
                .collect()
        })
        .collect();
    Ok(write_delimited_records(&records, &opts))
}
