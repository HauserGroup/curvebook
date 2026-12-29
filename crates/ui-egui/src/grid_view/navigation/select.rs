//! Bulk grid selection actions (`Edit › Select ▸`: All, Row, Column, X Column, Excluded Cells).

use curvebook_doc::{DataSheet, TableArchetype};
use curvebook_tools::GridCellCoord;

use super::super::GridViewState;
use super::MAX_MATERIALIZED_SELECTION_COORDS;
use super::coords::{bounded_row_range_vec, data_set_subcolumn_count, total_flat_data_subcolumns};

/// Outcome returned by [`GridViewState::select_active_column`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectColumnOutcome {
    DataColumn { col: usize, subcol: usize, row_count: usize },
    XColumn { subcol_start: usize, subcol_end: usize, row_count: usize },
}

/// Outcome returned by [`GridViewState::select_excluded_cells`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectExcludedOutcome {
    None,
    DataCells { selected_count: usize, first: GridCellCoord },
    XCells { row_start: usize, row_end: usize, subcol: usize, selected_count: usize },
}

fn push_excluded_2d(rows: &[Vec<curvebook_doc::Cell>], col: usize, out: &mut Vec<GridCellCoord>, cap: usize) {
    for (row, subcols) in rows.iter().enumerate() {
        for (subcol, cell) in subcols.iter().enumerate() {
            if cell.excluded {
                if out.len() >= cap {
                    return;
                }
                out.push(GridCellCoord::new(row, col, subcol));
            }
        }
    }
}

/// Collect excluded data-cell coordinates on `sheet` in deterministic `(row, col, subcol)` order,
/// bounded by `max_coords`.
#[must_use]
pub fn collect_excluded_data_coords(sheet: &DataSheet, max_coords: usize) -> Vec<GridCellCoord> {
    let mut coords = Vec::new();
    match &sheet.archetype {
        TableArchetype::Xy(t) => {
            for (col, ds) in t.data_sets.iter().enumerate() {
                push_excluded_2d(&ds.cells, col, &mut coords, max_coords);
            }
        }
        TableArchetype::Column(t) => {
            for (col, ds) in t.data_sets.iter().enumerate() {
                push_excluded_2d(&ds.cells, col, &mut coords, max_coords);
            }
        }
        TableArchetype::Grouped(t) => {
            for (col, ds) in t.data_sets.iter().enumerate() {
                push_excluded_2d(&ds.cells, col, &mut coords, max_coords);
            }
        }
        TableArchetype::Contingency(t) => {
            for (col, ds) in t.data_sets.iter().enumerate() {
                push_excluded_2d(&ds.cells, col, &mut coords, max_coords);
            }
        }
        TableArchetype::PartsOfWhole(t) => {
            for (col, ds) in t.data_sets.iter().enumerate() {
                push_excluded_2d(&ds.cells, col, &mut coords, max_coords);
            }
        }
        TableArchetype::Survival(t) => {
            for (col, cohort) in t.cohorts.iter().enumerate() {
                push_excluded_2d(&cohort.cells, col, &mut coords, max_coords);
            }
        }
        TableArchetype::MultipleVariables(t) => {
            for (col, var) in t.variables.iter().enumerate() {
                for (row, cell) in var.cells.iter().enumerate() {
                    if cell.excluded {
                        if coords.len() >= max_coords {
                            break;
                        }
                        coords.push(GridCellCoord::new(row, col, 0));
                    }
                }
            }
        }
        TableArchetype::Nested(t) => {
            for (col, grp) in t.groups.iter().enumerate() {
                push_excluded_2d(&grp.cells, col, &mut coords, max_coords);
            }
        }
    }
    coords.sort_unstable();
    coords.dedup();
    coords
}

fn collect_excluded_x_cells(sheet: &DataSheet) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    match &sheet.archetype {
        TableArchetype::Xy(t) => {
            for (row, subs) in t.x_cells.iter().enumerate() {
                for (subcol, cell) in subs.iter().enumerate() {
                    if cell.excluded {
                        out.push((row, subcol));
                    }
                }
            }
        }
        TableArchetype::Survival(t) => {
            for (row, cell) in t.times.iter().enumerate() {
                if cell.excluded {
                    out.push((row, 0));
                }
            }
        }
        _ => {}
    }
    out
}

fn x_subcolumn_count(arch: &TableArchetype) -> Option<usize> {
    match arch {
        TableArchetype::Xy(xy) => Some(xy.x_cells.first().map_or(1, Vec::len).max(1)),
        TableArchetype::Survival(_) => Some(1),
        _ => None,
    }
}

impl GridViewState {
    /// Select all data cells in `sheet` using O(1) rectangular selection bounds (`ui.select.all`).
    pub fn select_all_data_cells(&mut self, sheet: &DataSheet) -> usize {
        let total_rows = sheet.archetype.row_count();
        let col_count = sheet.archetype.column_count();
        if total_rows == 0 || col_count == 0 {
            return 0;
        }
        let last_row = total_rows - 1;
        let last_col = col_count - 1;
        let last_subcol = data_set_subcolumn_count(&sheet.archetype, last_col).saturating_sub(1);
        self.selection_sheet_id = Some(sheet.id.clone());
        self.active_x_cell = None;
        self.active_x_anchor = None;
        self.selected_coords.clear();
        self.selected_ranges.clear();
        self.selected_col_subcols.clear();
        self.tool.select_single(GridCellCoord::new(0, 0, 0));
        self.tool.extend_selection(GridCellCoord::new(last_row, last_col, last_subcol));
        self.selected_rows = bounded_row_range_vec(sheet, 0, last_row);
        self.refresh_selection_stats_for_sheet(sheet);
        total_rows.saturating_mul(total_flat_data_subcolumns(&sheet.archetype))
    }

    /// Select an entire row (defaulting to the active row, or row 0) across all data columns (`ui.select.row`).
    pub fn select_active_row(&mut self, sheet: &DataSheet, row_override: Option<usize>) -> Option<usize> {
        let total_rows = sheet.archetype.row_count();
        let col_count = sheet.archetype.column_count();
        if total_rows == 0 || col_count == 0 {
            return None;
        }
        let last_row = total_rows - 1;
        let target_row = row_override
            .or_else(|| self.active_x_cell_for_sheet(&sheet.id).map(|(r, _)| r))
            .or_else(|| self.active_cell_for_sheet(&sheet.id).map(|c| c.row))
            .unwrap_or(0)
            .min(last_row);
        let last_col = col_count - 1;
        let last_subcol = data_set_subcolumn_count(&sheet.archetype, last_col).saturating_sub(1);
        self.selection_sheet_id = Some(sheet.id.clone());
        self.active_x_cell = None;
        self.active_x_anchor = None;
        self.selected_coords.clear();
        self.selected_ranges.clear();
        self.selected_col_subcols.clear();
        self.tool.select_single(GridCellCoord::new(target_row, 0, 0));
        self.tool.extend_selection(GridCellCoord::new(target_row, last_col, last_subcol));
        self.selected_rows = vec![target_row];
        self.refresh_selection_stats_for_sheet(sheet);
        Some(target_row)
    }

    /// Select an entire column (or active X/Time column when focus is in X) across all rows (`ui.select.column`).
    pub fn select_active_column(
        &mut self,
        sheet: &DataSheet,
        col_override: Option<usize>,
        subcol_override: Option<usize>,
    ) -> Option<SelectColumnOutcome> {
        let total_rows = sheet.archetype.row_count();
        if total_rows == 0 {
            return None;
        }
        let last_row = total_rows - 1;
        if col_override.is_none()
            && let Some((_, xs)) = self.active_x_cell_for_sheet(&sheet.id)
            && let Some(x_subs) = x_subcolumn_count(&sheet.archetype)
        {
            let sx = xs.min(x_subs.saturating_sub(1));
            self.select_x_range_for_sheet(&sheet.id, (0, sx), (last_row, sx), bounded_row_range_vec(sheet, 0, last_row));
            self.refresh_selection_stats_for_sheet(sheet);
            return Some(SelectColumnOutcome::XColumn { subcol_start: sx, subcol_end: sx, row_count: total_rows });
        }
        let col_count = sheet.archetype.column_count();
        if col_count == 0 {
            return None;
        }
        let active = self.active_cell_for_sheet(&sheet.id);
        let col = col_override.or_else(|| active.map(|c| c.col)).unwrap_or(0).min(col_count - 1);
        let max_sub = data_set_subcolumn_count(&sheet.archetype, col).saturating_sub(1);
        let subcol = subcol_override.or_else(|| active.map(|c| c.subcol)).unwrap_or(0).min(max_sub);
        self.selection_sheet_id = Some(sheet.id.clone());
        self.active_x_cell = None;
        self.active_x_anchor = None;
        self.selected_coords.clear();
        self.selected_ranges.clear();
        self.selected_col_subcols.clear();
        self.tool.select_single(GridCellCoord::new(0, col, subcol));
        self.tool.extend_selection(GridCellCoord::new(last_row, col, subcol));
        self.selected_rows = bounded_row_range_vec(sheet, 0, last_row);
        self.refresh_selection_stats_for_sheet(sheet);
        Some(SelectColumnOutcome::DataColumn { col, subcol, row_count: total_rows })
    }

    /// Select the entire X/Time column on an `Xy` or `Survival` table (`ui.select.xColumn`).
    pub fn select_x_column(&mut self, sheet: &DataSheet) -> Option<(usize, usize, usize)> {
        let x_subs = x_subcolumn_count(&sheet.archetype)?;
        let total_rows = sheet.archetype.row_count();
        if total_rows == 0 {
            return None;
        }
        let last_row = total_rows - 1;
        let last_sub = x_subs.saturating_sub(1);
        self.select_x_range_for_sheet(&sheet.id, (0, 0), (last_row, last_sub), bounded_row_range_vec(sheet, 0, last_row));
        self.refresh_selection_stats_for_sheet(sheet);
        Some((0, last_sub, total_rows))
    }

    /// Select all currently excluded cells on `sheet` as a discontiguous selection (`ui.select.excludedCells`).
    pub fn select_excluded_cells(&mut self, sheet: &DataSheet) -> SelectExcludedOutcome {
        let coords = collect_excluded_data_coords(sheet, MAX_MATERIALIZED_SELECTION_COORDS);
        if let Some(&first) = coords.first() {
            let count = coords.len();
            self.set_selected_coords_for_sheet(&sheet.id, coords);
            self.refresh_selection_stats_for_sheet(sheet);
            return SelectExcludedOutcome::DataCells { selected_count: count, first };
        }
        let x_excluded = collect_excluded_x_cells(sheet);
        if let Some(&(r0, s0)) = x_excluded.first() {
            let r1 = x_excluded.iter().map(|&(r, _)| r).max().unwrap_or(r0);
            let rows: Vec<usize> = x_excluded.iter().map(|&(r, _)| r).collect();
            self.select_x_range_for_sheet(&sheet.id, (r0, s0), (r1, s0), rows);
            self.refresh_selection_stats_for_sheet(sheet);
            return SelectExcludedOutcome::XCells { row_start: r0, row_end: r1, subcol: s0, selected_count: x_excluded.len() };
        }
        SelectExcludedOutcome::None
    }
}
