//! Grid selection, clipboard copy/cut targets, virtualized flat-subcolumn mapping,
//! boundary-aware navigation, X-cell entry/paste, and keyboard/text dispatch.

mod coords;
mod input;
mod select;

pub use select::{SelectColumnOutcome, SelectExcludedOutcome};

use std::collections::{BTreeSet, HashSet};

use curvebook_doc::{CellCoord, DataSheet, SheetCellRange, SheetId};
use curvebook_format::{CsvOptions, format_cell_token, write_delimited_records};
use curvebook_tools::{GridCellCoord, ToolCommandIntent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::os_integration::ClipboardBundle;

#[cfg(any(test, feature = "test-support"))]
use super::FormatLinkInspectorState;
use super::GridViewState;

pub use coords::total_flat_data_subcolumns;
pub(crate) use coords::{data_set_subcolumn_count, flat_index_for_coord, resolve_flat_coord, selection_cell_count};
pub(super) use coords::{find_linked_region_at, selection_flat_bounds};

pub(super) use input::grid_disabled_err;
pub use input::{
    XPastePlan, handle_grid_key_down, handle_grid_text_input, linked_region_for_cell, linked_region_for_cell_subcol, plan_x_column_paste,
};
pub(crate) use input::{jump_boundary_step, paste_text_into_active_x_cell, range_overlaps_linked_region};

#[cfg(any(test, feature = "test-support"))]
use coords::append_row_coords_bounded;
use coords::{
    bounded_row_range_vec, build_exclusion_ranges, first_populated_row_in_range, graph_target_for_coord, last_populated_row_in_range,
    populated_row_bound_for_sheet,
};
use input::single_step;

const MAX_MATERIALIZED_SELECTION_COORDS: usize = 4_096;

/// Cardinal arrow navigation direction inside the spreadsheet grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MoveDirection {
    Up,
    Down,
    Left,
    Right,
}

/// Resolved selection target for grid clipboard copy/cut operations (`R15-GUI-19`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridClipboardTarget {
    /// Uncapped contiguous rectangular range clamped to valid sheet bounds.
    Range(SheetCellRange),
    /// Uncapped disjoint rectangular blocks (`CB-1829`).
    Ranges(Vec<SheetCellRange>),
    /// Exact deduplicated discontiguous cells sorted in reading order.
    Cells(Vec<CellCoord>),
    /// Active single X/Time column cell on an `Xy` or `Survival` table (`CB-827`).
    XCell { row: usize, subcol: usize },
    /// Active multi-cell X/Time column range on an `Xy` or `Survival` table (`F7`).
    XRange { row_start: usize, row_end: usize, subcol_start: usize, subcol_end: usize },
    /// No explicit cell selection: copy falls back to whole-sheet TSV, and cut is a no-op.
    WholeSheetFallback,
}

impl GridClipboardTarget {
    /// Build `table.clearCells` parameter payloads clearing only the exact target selection.
    ///
    /// - Contiguous ranges emit compact `range` payloads (uncapped in rows, never truncating at
    ///   `MAX_MATERIALIZED_SELECTION_COORDS`).
    /// - Discontiguous selections emit a single `cells` payload listing only selected coordinates
    ///   so unselected cells inside the enclosing bounding box remain untouched.
    /// - Single X/Time cells return empty here; callers use [`Self::clear_x_cell_request`] to emit
    ///   `table.setXCells`.
    #[must_use]
    pub fn clear_cells_requests(&self, sheet: &DataSheet) -> Vec<Value> {
        match self {
            Self::WholeSheetFallback | Self::XCell { .. } | Self::XRange { .. } => Vec::new(),
            Self::Cells(coords) => {
                if coords.is_empty() {
                    return Vec::new();
                }
                let cells_json: Vec<Value> = coords.iter().map(|c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol })).collect();
                vec![json!({ "sheet_id": sheet.id.as_str(), "cells": cells_json })]
            }
            Self::Range(range) => range_clear_cells_requests(sheet, *range),
            Self::Ranges(ranges) => ranges.iter().flat_map(|range| range_clear_cells_requests(sheet, *range)).collect(),
        }
    }

    /// Build a `table.setXCells` parameter payload clearing the targeted X/Time cell or range on Cut (`CB-827`, `F7`).
    #[must_use]
    pub fn clear_x_cell_request(&self, sheet: &DataSheet) -> Option<Value> {
        match self {
            Self::XCell { row, subcol } => Some(json!({
                "sheet_id": sheet.id.as_str(),
                "edits": [{ "row": row, "subcol": subcol, "value": Value::Null }],
            })),
            Self::XRange { row_start, row_end, subcol_start, subcol_end } => Some(json!({
                "sheet_id": sheet.id.as_str(),
                "clear_range": {
                    "row_start": row_start,
                    "row_end": row_end,
                    "subcol_start": subcol_start,
                    "subcol_end": subcol_end,
                },
            })),
            _ => None,
        }
    }
}

/// Prepared clipboard TSV text and exact target used by both `egui` shell and desktop host (`R15-GUI-19`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridClipboardSelectionPlan {
    pub tsv: String,
    pub target: GridClipboardTarget,
}

impl GridClipboardSelectionPlan {
    /// Build `table.clearCells` parameter payloads for cutting this selection.
    #[must_use]
    pub fn clear_cells_requests(&self, sheet: &DataSheet) -> Vec<Value> {
        self.target.clear_cells_requests(sheet)
    }

    /// Build a `table.setXCells` parameter payload when cutting a selected X/Time cell (`CB-827`).
    #[must_use]
    pub fn clear_x_cell_request(&self, sheet: &DataSheet) -> Option<Value> {
        self.target.clear_x_cell_request(sheet)
    }
}

fn range_clear_cells_requests(sheet: &DataSheet, range: SheetCellRange) -> Vec<Value> {
    let mut groups: Vec<(usize, usize, usize, usize)> = Vec::new();
    for col in range.start.col..=range.end.col {
        let max_sub = data_set_subcolumn_count(&sheet.archetype, col).saturating_sub(1);
        let s_min = if col == range.start.col { range.start.subcol.min(max_sub) } else { 0 };
        let s_max = if col == range.end.col { range.end.subcol.min(max_sub) } else { max_sub };
        if s_min > s_max {
            continue;
        }
        if let Some(last) = groups.last_mut()
            && last.1 + 1 == col
            && last.2 == s_min
            && last.3 == s_max
        {
            last.1 = col;
        } else {
            groups.push((col, col, s_min, s_max));
        }
    }
    groups
        .into_iter()
        .map(|(col_start, col_end, sub_start, sub_end)| {
            let sub_range =
                SheetCellRange::new(CellCoord::new(range.start.row, col_start, sub_start), CellCoord::new(range.end.row, col_end, sub_end));
            json!({ "sheet_id": sheet.id.as_str(), "range": sub_range })
        })
        .collect()
}

fn format_discontiguous_cells_tsv(sheet: &DataSheet, coords: &[CellCoord], decimal_separator: char) -> String {
    if coords.is_empty() {
        return String::new();
    }
    let mut rows: BTreeSet<usize> = BTreeSet::new();
    let mut cols: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut selected: HashSet<(usize, usize, usize)> = HashSet::with_capacity(coords.len());
    for c in coords {
        rows.insert(c.row);
        cols.insert((c.col, c.subcol));
        selected.insert((c.row, c.col, c.subcol));
    }
    let opts = CsvOptions { decimal_separator, ..CsvOptions::tsv() };
    let records: Vec<Vec<String>> = rows
        .into_iter()
        .map(|row| {
            cols.iter()
                .map(|&(col, subcol)| {
                    if selected.contains(&(row, col, subcol)) {
                        sheet.cell(CellCoord::new(row, col, subcol)).map_or_else(String::new, |cell| format_cell_token(cell, &opts))
                    } else {
                        String::new()
                    }
                })
                .collect()
        })
        .collect();
    write_delimited_records(&records, &opts)
}

impl GridViewState {
    /// Return `true` only when the current grid selection is explicitly bound to `sheet_id` (`W3`).
    #[must_use]
    pub fn selection_belongs_to(&self, sheet_id: &SheetId) -> bool {
        self.selection_sheet_id.as_ref() == Some(sheet_id)
    }

    /// Sheet that currently owns the grid selection, if any.
    #[must_use]
    pub const fn selection_sheet_id(&self) -> Option<&SheetId> {
        self.selection_sheet_id.as_ref()
    }

    /// Return the active grid cell coordinate only when the current selection belongs to `sheet_id` (`GAP-07-02`).
    #[must_use]
    pub fn active_cell_for_sheet(&self, sheet_id: &SheetId) -> Option<GridCellCoord> {
        self.selection_belongs_to(sheet_id).then_some(self.tool.active).flatten()
    }

    /// Return the anchor grid cell coordinate only when the current selection belongs to `sheet_id`.
    #[must_use]
    pub fn anchor_cell_for_sheet(&self, sheet_id: &SheetId) -> Option<GridCellCoord> {
        self.selection_belongs_to(sheet_id).then_some(self.tool.anchor).flatten()
    }

    /// Return the active X-column cell coordinate only when the current selection belongs to `sheet_id` (`GAP-07-02`).
    #[must_use]
    pub fn active_x_cell_for_sheet(&self, sheet_id: &SheetId) -> Option<(usize, usize)> {
        self.selection_belongs_to(sheet_id).then_some(self.active_x_cell).flatten()
    }

    /// Return the active X-column `(anchor, active)` cell range only when the current selection belongs to `sheet_id`.
    #[must_use]
    pub fn active_x_range_for_sheet(&self, sheet_id: &SheetId) -> Option<((usize, usize), (usize, usize))> {
        let active = self.active_x_cell_for_sheet(sheet_id)?;
        let anchor = self.active_x_anchor.unwrap_or(active);
        Some((anchor, active))
    }

    /// Return rectangular `(start, end)` selection bounds only when the selection belongs to `sheet_id` (`W3`).
    #[must_use]
    pub fn selection_bounds_for_sheet(&self, sheet_id: &SheetId) -> Option<(GridCellCoord, GridCellCoord)> {
        self.selection_belongs_to(sheet_id).then(|| self.tool.selection_bounds()).flatten()
    }

    /// Return discontiguous selected cell coordinates only when the selection belongs to `sheet_id` (`W3`).
    #[must_use]
    pub fn selected_coords_for_sheet(&self, sheet_id: &SheetId) -> &[GridCellCoord] {
        if self.selection_belongs_to(sheet_id) { &self.selected_coords } else { &[] }
    }

    /// Return uncapped disjoint block ranges only when the selection belongs to `sheet_id` (`CB-1829`).
    #[must_use]
    pub fn selected_ranges_for_sheet(&self, sheet_id: &SheetId) -> &[SheetCellRange] {
        if self.selection_belongs_to(sheet_id) { &self.selected_ranges } else { &[] }
    }

    /// Return the top-left paste anchor cell for `sheet_id` (`CB-1819`):
    /// uses the first/minimum selected cell rather than the far active endpoint of an extended selection.
    #[must_use]
    pub fn paste_anchor_for_sheet(&self, sheet_id: &SheetId) -> Option<GridCellCoord> {
        if !self.selection_belongs_to(sheet_id) {
            return None;
        }
        if !self.selected_ranges.is_empty() {
            return self
                .selected_ranges
                .iter()
                .map(|r| GridCellCoord::new(r.start.row, r.start.col, r.start.subcol))
                .min_by_key(|c| (c.row, c.col, c.subcol));
        }
        if self.has_discontiguous_selection_for_sheet(sheet_id) {
            return self.selected_coords.iter().copied().min();
        }
        self.tool.selection_bounds().map(|(min_c, _)| min_c).or(self.tool.active)
    }

    /// Return selected row indices only when the selection belongs to `sheet_id` (`W3`).
    #[must_use]
    pub fn selected_rows_for_sheet(&self, sheet_id: &SheetId) -> &[usize] {
        if self.selection_belongs_to(sheet_id) { &self.selected_rows } else { &[] }
    }

    /// Return sorted, deduplicated `(col, subcol)` pairs present in `selected_coords` for `sheet_id` (`CB-1182`).
    #[must_use]
    pub fn selected_col_subcols_for_sheet(&self, sheet_id: &SheetId) -> &[(usize, usize)] {
        if self.selection_belongs_to(sheet_id) { &self.selected_col_subcols } else { &[] }
    }

    fn sync_selected_col_subcols(&mut self) {
        self.selected_col_subcols.clear();
        self.selected_col_subcols.extend(self.selected_coords.iter().map(|c| (c.col, c.subcol)));
        self.selected_col_subcols.sort_unstable();
        self.selected_col_subcols.dedup();
    }

    /// Clear active cell, anchor, discontiguous selection, and sheet binding.
    pub fn clear_selection(&mut self) {
        self.active_x_cell = None;
        self.active_x_anchor = None;
        self.tool.active = None;
        self.tool.anchor = None;
        self.selected_rows.clear();
        self.selected_coords.clear();
        self.selected_ranges.clear();
        self.selected_col_subcols.clear();
        self.selection_sheet_id = None;
    }

    /// Clear multi-selection, bind selection ownership to `sheet_id`, and select `coord` (`GAP-07-02`, `W3`).
    pub fn select_single_for_sheet(&mut self, sheet_id: &SheetId, coord: GridCellCoord) {
        self.selection_sheet_id = Some(sheet_id.clone());
        self.active_x_cell = None;
        self.active_x_anchor = None;
        self.tool.select_single(coord);
        self.selected_rows = vec![coord.row];
        self.selected_coords = vec![coord];
        self.selected_ranges.clear();
        self.selected_col_subcols = vec![(coord.col, coord.subcol)];
    }

    /// Focus/select a single X-column cell and bind selection ownership to `sheet_id` (`GAP-07-02`, `W3`).
    pub fn select_x_cell_for_sheet(&mut self, sheet_id: &SheetId, row: usize, subcol: usize) {
        self.select_x_range_for_sheet(sheet_id, (row, subcol), (row, subcol), vec![row]);
    }

    /// Select a rectangular X/Time column range `(anchor, active)` and bind selection ownership to `sheet_id`.
    pub fn select_x_range_for_sheet(&mut self, sheet_id: &SheetId, anchor: (usize, usize), active: (usize, usize), selected_rows: Vec<usize>) {
        self.selection_sheet_id = Some(sheet_id.clone());
        self.active_x_anchor = Some(anchor);
        self.active_x_cell = Some(active);
        self.tool.active = None;
        self.tool.anchor = None;
        self.selected_rows = selected_rows;
        self.selected_coords.clear();
        self.selected_ranges.clear();
        self.selected_col_subcols.clear();
    }

    /// Replace discontiguous selected coordinates and bind selection ownership to `sheet_id` (`W3`, `CB-397`).
    pub fn set_selected_coords_for_sheet(&mut self, sheet_id: &SheetId, mut coords: Vec<GridCellCoord>) {
        self.selection_sheet_id = Some(sheet_id.clone());
        self.active_x_cell = None;
        self.active_x_anchor = None;
        self.selected_ranges.clear();
        match coords.as_slice() {
            [] => {
                self.tool.anchor = None;
                self.tool.active = None;
            }
            [single] => {
                self.tool.select_single(*single);
            }
            [first, .., last] => {
                self.tool.anchor = Some(*first);
                self.tool.active = Some(*last);
            }
        }
        coords.sort_unstable();
        coords.dedup();
        let mut rows: Vec<usize> = coords.iter().map(|c| c.row).collect();
        rows.sort_unstable();
        rows.dedup();
        self.selected_rows = rows;
        self.selected_coords = coords;
        self.sync_selected_col_subcols();
    }

    /// Return `true` when `sheet_id` has an active discontiguous selection that takes precedence
    /// over `self.tool` rectangular bounds (`CB-397`).
    ///
    /// A single-cell `selected_coords` alongside a dragged `tool.anchor != tool.active` box is
    /// treated as the contiguous dragged rectangle, matching both `SelectionFastLookup` and
    /// `resolve_grid_selection`.
    #[must_use]
    pub fn has_discontiguous_selection_for_sheet(&self, sheet_id: &SheetId) -> bool {
        let coords = self.selected_coords_for_sheet(sheet_id);
        self.selected_ranges_for_sheet(sheet_id).len() > 1
            || coords.len() > 1
            || (coords.len() == 1 && self.tool.anchor.is_none() && self.tool.active.is_none())
    }

    /// Extend a contiguous rectangular / multi-row selection (`Shift+Click` or pointer drag) in `O(1)`
    /// range bounds without materializing every cell coordinate in multi-million-cell ranges (`RV-50`).
    pub fn extend_shift_range(&mut self, sheet: &DataSheet, coord: GridCellCoord) {
        if !self.selection_belongs_to(&sheet.id) {
            self.select_single_for_sheet(&sheet.id, coord);
            return;
        }
        self.selection_sheet_id = Some(sheet.id.clone());
        self.active_x_cell = None;
        self.active_x_anchor = None;
        self.tool.extend_selection(coord);
        self.selected_coords.clear();
        self.selected_ranges.clear();
        self.selected_col_subcols.clear();
        self.selected_rows = self.bounded_selected_rows(sheet);
    }

    fn toggle_cmd_in_block_ranges(&mut self, sheet: &DataSheet, coord: GridCellCoord) {
        let cell = CellCoord::from(coord);
        if let Some(hit_idx) = self.selected_ranges.iter().position(|r| range_contains_exact(r, cell)) {
            let total_cells: usize = self.selected_ranges.iter().map(range_cell_volume).fold(0usize, usize::saturating_add);
            if total_cells <= 1 {
                return;
            }
            let Some(hit) = self.selected_ranges.try_remove(hit_idx) else {
                return;
            };
            let split = subtract_cell_from_range(&sheet.archetype, hit, cell);
            self.selected_ranges.extend(split);
            self.selected_ranges.sort_by_key(|r| (r.start.row, r.start.col, r.start.subcol));
            if self.selected_ranges.len() == 1
                && let Some(only) = self.selected_ranges.first()
                && only.start == only.end
            {
                let c = GridCellCoord::from(only.start);
                self.select_single_for_sheet(&sheet.id, c);
                return;
            }
            if self.tool.anchor == Some(coord)
                || !self.tool.anchor.is_some_and(|a| self.selected_ranges.iter().any(|r| range_contains_exact(r, CellCoord::from(a))))
            {
                self.tool.anchor = self.selected_ranges.first().map(|r| GridCellCoord::from(r.start));
            }
            if self.tool.active == Some(coord)
                || !self.tool.active.is_some_and(|a| self.selected_ranges.iter().any(|r| range_contains_exact(r, CellCoord::from(a))))
            {
                self.tool.active = self.selected_ranges.last().map(|r| GridCellCoord::from(r.end));
            }
        } else if self.selected_ranges.len() < MAX_MATERIALIZED_SELECTION_COORDS {
            self.selected_ranges.push(SheetCellRange::new(cell, cell));
            self.selected_ranges.sort_by_key(|r| (r.start.row, r.start.col, r.start.subcol));
            self.tool.active = Some(coord);
            if self.tool.anchor.is_none() {
                self.tool.anchor = self.selected_ranges.first().map(|r| GridCellCoord::from(r.start));
            }
        }
        self.selected_coords.clear();
        self.selected_col_subcols.clear();
        self.selected_rows.clear();
    }

    /// Toggle a cell coordinate in a discontiguous multi-selection (`Cmd/Ctrl+Click`).
    ///
    /// Large rectangular selections (`> MAX_MATERIALIZED_SELECTION_COORDS`) remain represented as
    /// compact disjoint blocks in `selected_ranges` so toggling a cell never silently truncates the
    /// selection (`CB-1829`).
    pub fn toggle_cmd_selection(&mut self, sheet: &DataSheet, coord: GridCellCoord) {
        if !self.selection_belongs_to(&sheet.id) {
            self.select_single_for_sheet(&sheet.id, coord);
            return;
        }
        self.selection_sheet_id = Some(sheet.id.clone());
        self.active_x_cell = None;
        self.active_x_anchor = None;
        if !self.selected_ranges.is_empty() {
            self.toggle_cmd_in_block_ranges(sheet, coord);
            return;
        }
        if self.selected_coords.is_empty()
            && let Some((a, b)) = self.tool.selection_bounds()
            && selection_cell_count(sheet, a, b) > MAX_MATERIALIZED_SELECTION_COORDS
        {
            let total_rows = sheet.archetype.row_count();
            let total_flat = total_flat_data_subcolumns(&sheet.archetype);
            if total_rows > 0 && total_flat > 0 && a.row.min(b.row) < total_rows {
                let r0 = a.row.min(b.row);
                let r1 = a.row.max(b.row).min(total_rows - 1);
                let fa = flat_index_for_coord(&sheet.archetype, a.col, a.subcol);
                let fb = flat_index_for_coord(&sheet.archetype, b.col, b.subcol);
                let c0 = fa.min(fb).min(total_flat - 1);
                let c1 = fa.max(fb).min(total_flat - 1);
                self.selected_ranges = build_exclusion_ranges(&sheet.archetype, r0, r1, c0, c1);
                if !self.selected_ranges.is_empty() {
                    self.toggle_cmd_in_block_ranges(sheet, coord);
                    return;
                }
            }
        }
        let mut set: BTreeSet<GridCellCoord> = if !self.selected_coords.is_empty() {
            self.selected_coords.iter().copied().collect()
        } else {
            self.selection_coords(sheet).into_iter().collect()
        };
        let mut removed = false;
        if set.contains(&coord) {
            if set.len() > 1 {
                set.remove(&coord);
                removed = true;
            }
        } else if set.len() < MAX_MATERIALIZED_SELECTION_COORDS {
            set.insert(coord);
        } else {
            // Convert materialized coordinates into compact vertical ranges so toggling never drops cells
            // or moves `tool.active` to an unselected cell (`CB-1829`).
            let compact = compact_coords_to_ranges(set);
            if compact.len() < MAX_MATERIALIZED_SELECTION_COORDS {
                self.selected_ranges = compact;
                self.toggle_cmd_in_block_ranges(sheet, coord);
            }
            return;
        }
        if set.len() == 1
            && let Some(&only) = set.iter().next()
        {
            self.tool.select_single(only);
            self.selected_coords.clear();
            self.selected_col_subcols.clear();
            self.selected_rows = vec![only.row];
            return;
        }
        if removed {
            if self.tool.anchor == Some(coord) || !self.tool.anchor.is_some_and(|a| set.contains(&a)) {
                self.tool.anchor = set.iter().next().copied();
            }
            if self.tool.active == Some(coord) || !self.tool.active.is_some_and(|a| set.contains(&a)) {
                self.tool.active = set.iter().next_back().copied();
            }
        } else {
            self.tool.active = Some(coord);
            if self.tool.anchor.is_none() || !self.tool.anchor.is_some_and(|a| set.contains(&a)) {
                self.tool.anchor = set.iter().next().copied();
            }
        }
        self.selected_rows = set.iter().map(|c| c.row).collect::<BTreeSet<_>>().into_iter().collect();
        self.selected_coords = set.into_iter().collect();
        self.sync_selected_col_subcols();
    }

    /// Select or toggle an entire row (across all data columns of `sheet`), supporting `Shift+Click`
    /// range and `Cmd/Ctrl+Click` discontiguous multi-row selection (`WF-22`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn select_row_click(&mut self, sheet: &DataSheet, row: usize, shift: bool, command: bool) {
        if !self.selection_belongs_to(&sheet.id) {
            self.clear_selection();
        }
        self.selection_sheet_id = Some(sheet.id.clone());
        self.active_x_cell = None;
        self.active_x_anchor = None;
        let total_rows = sheet.archetype.row_count();
        if total_rows == 0 {
            self.selected_rows.clear();
            self.selected_coords.clear();
            self.selected_col_subcols.clear();
            return;
        }
        let max_row = total_rows - 1;
        let clamped_row = row.min(max_row);
        let col_count = sheet.archetype.column_count().max(1);
        let last_col = col_count - 1;
        let last_subcol = data_set_subcolumn_count(&sheet.archetype, last_col).saturating_sub(1);
        let first_coord = GridCellCoord::new(clamped_row, 0, 0);
        let last_coord = GridCellCoord::new(clamped_row, last_col, last_subcol);

        if shift {
            let anchor_row = self.tool.anchor.map_or(clamped_row, |a| a.row.min(max_row));
            self.tool.select_single(GridCellCoord::new(anchor_row, 0, 0));
            self.tool.extend_selection(last_coord);
            self.selected_coords.clear();
            self.selected_col_subcols.clear();
            self.selected_rows = bounded_row_range_vec(sheet, anchor_row.min(clamped_row), anchor_row.max(clamped_row));
        } else if command {
            self.toggle_command_row_selection(sheet, clamped_row, col_count, first_coord);
        } else {
            self.tool.select_single(first_coord);
            self.tool.extend_selection(last_coord);
            self.selected_rows = vec![clamped_row];
            self.selected_coords.clear();
            self.selected_col_subcols.clear();
        }
        self.refresh_selection_stats_for_sheet(sheet);
    }

    #[cfg(any(test, feature = "test-support"))]
    fn toggle_command_row_selection(&mut self, sheet: &DataSheet, clamped_row: usize, col_count: usize, first_coord: GridCellCoord) {
        let mut row_set: BTreeSet<usize> = self.selected_rows.iter().copied().collect();
        let mut coord_set: BTreeSet<GridCellCoord> = if !self.selected_coords.is_empty() {
            self.selected_coords.iter().copied().collect()
        } else {
            self.selection_coords(sheet).into_iter().collect()
        };
        let mut removed = false;
        if row_set.contains(&clamped_row) {
            if row_set.len() > 1 {
                row_set.remove(&clamped_row);
                coord_set.retain(|c| c.row != clamped_row);
                removed = true;
            }
        } else {
            if row_set.len() < MAX_MATERIALIZED_SELECTION_COORDS {
                row_set.insert(clamped_row);
            }
            append_row_coords_bounded(&sheet.archetype, clamped_row, col_count, &mut coord_set);
        }
        if row_set.len() == 1
            && let Some(&only_row) = row_set.iter().next()
        {
            let last_col = col_count.saturating_sub(1);
            let last_sub = data_set_subcolumn_count(&sheet.archetype, last_col).saturating_sub(1);
            self.tool.select_single(GridCellCoord::new(only_row, 0, 0));
            self.tool.extend_selection(GridCellCoord::new(only_row, last_col, last_sub));
            self.selected_rows = vec![only_row];
            self.selected_coords.clear();
            self.selected_col_subcols.clear();
            return;
        }
        self.selected_rows = row_set.into_iter().collect();
        self.selected_coords = coord_set.into_iter().collect();
        self.sync_selected_col_subcols();
        if removed {
            if self.tool.anchor.is_some_and(|a| a.row == clamped_row) || !self.tool.anchor.is_some_and(|a| self.selected_rows.contains(&a.row)) {
                self.tool.anchor = self.selected_coords.first().copied();
            }
            if self.tool.active.is_some_and(|a| a.row == clamped_row) || !self.tool.active.is_some_and(|a| self.selected_rows.contains(&a.row)) {
                self.tool.active = self.selected_coords.last().copied();
            }
        } else {
            self.tool.active = Some(first_coord);
            if self.tool.anchor.is_none() || !self.tool.anchor.is_some_and(|a| self.selected_rows.contains(&a.row)) {
                self.tool.anchor = self.selected_coords.first().copied().or(Some(first_coord));
            }
        }
    }

    fn bounded_selected_rows(&self, sheet: &DataSheet) -> Vec<usize> {
        let total_rows = sheet.archetype.row_count();
        let Some((min_c, max_c)) = self.tool.selection_bounds() else {
            return Vec::new();
        };
        if total_rows == 0 || min_c.row >= total_rows {
            return Vec::new();
        }
        bounded_row_range_vec(sheet, min_c.row, max_c.row.min(total_rows - 1))
    }

    /// Check in `O(1)` time for rectangular ranges (or `O(log k)` for discontiguous selections)
    /// whether `coord` is currently selected on `sheet`.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn is_cell_selected(&self, sheet: &DataSheet, coord: GridCellCoord) -> bool {
        if !self.selection_belongs_to(&sheet.id) {
            return false;
        }
        let total_rows = sheet.archetype.row_count();
        let total_flat = total_flat_data_subcolumns(&sheet.archetype);
        if coord.row >= total_rows || total_flat == 0 {
            return false;
        }
        if !self.selected_ranges.is_empty() {
            let cell = CellCoord::from(coord);
            return self.selected_ranges.iter().any(|r| range_contains_exact(r, cell));
        }
        if self.has_discontiguous_selection() {
            return self.selected_coords.binary_search(&coord).is_ok() || self.selected_coords.contains(&coord);
        }
        let Some((r0, r1, f0, f1)) = selection_flat_bounds(&sheet.archetype, self.tool.anchor, self.tool.active) else {
            return false;
        };
        let flat = flat_index_for_coord(&sheet.archetype, coord.col, coord.subcol);
        (r0..=r1).contains(&coord.row) && (f0..=f1).contains(&flat)
    }

    fn has_discontiguous_selection(&self) -> bool {
        !self.selected_coords.is_empty()
    }

    /// Resolve the uncapped clipboard copy/cut target for `sheet` (`R15-GUI-19`):
    /// - discontiguous selections resolve to their exact deduplicated cell coordinates;
    /// - contiguous rectangular selections resolve to uncapped `selection_bounds` clamped to `sheet`;
    /// - empty selections fall back to whole-sheet copy (and cut is a no-op).
    #[must_use]
    pub fn clipboard_target(&self, sheet: &DataSheet) -> GridClipboardTarget {
        if !self.selection_belongs_to(&sheet.id) {
            return GridClipboardTarget::WholeSheetFallback;
        }
        let total_rows = sheet.archetype.row_count();
        let total_cols = sheet.archetype.column_count();
        if total_rows == 0 || total_cols == 0 {
            return GridClipboardTarget::WholeSheetFallback;
        }
        if !self.selected_ranges.is_empty() {
            let clamped = clamp_ranges_to_sheet(sheet, &self.selected_ranges);
            return match clamped.as_slice() {
                [] => GridClipboardTarget::WholeSheetFallback,
                [single] => GridClipboardTarget::Range(*single),
                _ => GridClipboardTarget::Ranges(clamped),
            };
        }
        if self.has_discontiguous_selection() {
            let mut unique: BTreeSet<(usize, usize, usize)> = BTreeSet::new();
            for &c in &self.selected_coords {
                if c.row < total_rows && c.col < total_cols && c.subcol < data_set_subcolumn_count(&sheet.archetype, c.col) {
                    unique.insert((c.row, c.col, c.subcol));
                }
            }
            if !unique.is_empty() {
                let coords = unique.into_iter().map(|(row, col, subcol)| CellCoord::new(row, col, subcol)).collect();
                return GridClipboardTarget::Cells(coords);
            }
        }
        if let Some((min_c, max_c)) = self.tool.selection_bounds()
            && min_c.row < total_rows
            && min_c.col < total_cols
        {
            let start_row = min_c.row;
            let end_row = max_c.row.min(total_rows - 1);
            let start_col = min_c.col;
            let end_col = max_c.col.min(total_cols - 1);
            let start_sub = min_c.subcol.min(data_set_subcolumn_count(&sheet.archetype, start_col).saturating_sub(1));
            let end_sub = max_c.subcol.min(data_set_subcolumn_count(&sheet.archetype, end_col).saturating_sub(1));
            return GridClipboardTarget::Range(SheetCellRange::new(
                CellCoord::new(start_row, start_col, start_sub),
                CellCoord::new(end_row, end_col, end_sub),
            ));
        }
        if let Some(((ar, asub), (xr, xs))) = self.active_x_range_for_sheet(&sheet.id)
            && matches!(sheet.archetype, curvebook_doc::TableArchetype::Xy(_) | curvebook_doc::TableArchetype::Survival(_))
        {
            let r0 = ar.min(xr);
            let r1 = ar.max(xr).min(total_rows - 1);
            if r0 < total_rows {
                let s0 = asub.min(xs);
                let s1 = asub.max(xs);
                if r0 == r1 && s0 == s1 {
                    return GridClipboardTarget::XCell { row: r0, subcol: s0 };
                }
                return GridClipboardTarget::XRange { row_start: r0, row_end: r1, subcol_start: s0, subcol_end: s1 };
            }
        }
        GridClipboardTarget::WholeSheetFallback
    }

    /// Format the current grid selection on `sheet` as TSV and capture the exact target used by
    /// both copy and cut across the `egui` shell and the desktop host (`R15-GUI-19`).
    ///
    /// # Errors
    /// Returns an error if whole-sheet fallback CSV/TSV export fails.
    pub fn prepare_clipboard_selection(&self, sheet: &DataSheet, decimal_separator: char) -> Result<GridClipboardSelectionPlan, String> {
        let target = self.clipboard_target(sheet);
        let tsv = match &target {
            GridClipboardTarget::Range(range) => ClipboardBundle::tsv_from_datasheet_range(sheet, *range, decimal_separator),
            GridClipboardTarget::Ranges(ranges) => coords::format_ranges_tsv(sheet, ranges, decimal_separator)?,
            GridClipboardTarget::Cells(coords) => format_discontiguous_cells_tsv(sheet, coords, decimal_separator),
            GridClipboardTarget::XCell { row, subcol } => {
                let opts = CsvOptions { decimal_separator, ..CsvOptions::tsv() };
                crate::grid_view::effective_x_or_time_cell(&sheet.archetype, *row, *subcol)
                    .map_or_else(String::new, |cell| format_cell_token(&cell, &opts))
            }
            GridClipboardTarget::XRange { row_start, row_end, subcol_start, subcol_end } => {
                let opts = CsvOptions { decimal_separator, ..CsvOptions::tsv() };
                let records: Vec<Vec<String>> = (*row_start..=*row_end)
                    .map(|r| {
                        (*subcol_start..=*subcol_end)
                            .map(|sc| {
                                crate::grid_view::effective_x_or_time_cell(&sheet.archetype, r, sc)
                                    .map_or_else(String::new, |cell| format_cell_token(&cell, &opts))
                            })
                            .collect()
                    })
                    .collect();
                write_delimited_records(&records, &opts)
            }
            GridClipboardTarget::WholeSheetFallback => ClipboardBundle::tsv_from_datasheet(sheet, decimal_separator)?,
        };
        Ok(GridClipboardSelectionPlan { tsv, target })
    }

    /// Return all currently selected [`GridCellCoord`] entries (combining rectangular range and
    /// discontiguous `Cmd/Ctrl+Click` selections), bounded to populated sheet dimensions.
    #[must_use]
    pub fn all_selected_coords(&self, sheet: &DataSheet) -> Vec<GridCellCoord> {
        if !self.selection_belongs_to(&sheet.id) {
            return Vec::new();
        }
        if !self.selected_ranges.is_empty() {
            let clamped = clamp_ranges_to_sheet(sheet, &self.selected_ranges);
            let mut out = Vec::new();
            for r in clamped {
                for row in r.start.row..=r.end.row {
                    for col in r.start.col..=r.end.col {
                        for subcol in r.start.subcol..=r.end.subcol {
                            if out.len() >= MAX_MATERIALIZED_SELECTION_COORDS {
                                return out;
                            }
                            out.push(GridCellCoord::new(row, col, subcol));
                        }
                    }
                }
            }
            return out;
        }
        if !self.selected_coords.is_empty() {
            let total_rows = sheet.archetype.row_count();
            let total_cols = sheet.archetype.column_count();
            let cap = self.selected_coords.len().min(MAX_MATERIALIZED_SELECTION_COORDS);
            let mut seen = HashSet::with_capacity(cap);
            let mut out = Vec::with_capacity(cap);
            for &c in &self.selected_coords {
                if c.row < total_rows
                    && c.col < total_cols
                    && c.subcol < data_set_subcolumn_count(&sheet.archetype, c.col)
                    && seen.insert((c.row, c.col, c.subcol))
                {
                    out.push(c);
                    if out.len() >= MAX_MATERIALIZED_SELECTION_COORDS {
                        break;
                    }
                }
            }
            return out;
        }
        self.selection_coords(sheet)
    }

    /// Map currently selected grid rows/cells into `(series_index, point_index, subcol)` targets,
    /// intersecting with populated sheet rows and deduplicating in `O(n)` via `HashSet` (`RV-50`).
    #[must_use]
    pub fn selected_graph_point_targets(&self, sheet: &DataSheet, max_series: usize) -> Vec<(usize, usize, Option<usize>)> {
        if !self.selection_belongs_to(&sheet.id) {
            return Vec::new();
        }
        if !self.selected_coords.is_empty() {
            return self.discontiguous_graph_point_targets(sheet, max_series);
        }
        let mut out = self.rectangular_graph_point_targets(sheet, max_series);
        if out.is_empty() && !self.selected_rows.is_empty() {
            let row_cap = populated_row_bound_for_sheet(sheet);
            let mut seen = HashSet::with_capacity(self.selected_rows.len().min(MAX_MATERIALIZED_SELECTION_COORDS));
            for &row in &self.selected_rows {
                if row < row_cap && seen.insert(row) {
                    out.push((0, row, None));
                    if out.len() >= MAX_MATERIALIZED_SELECTION_COORDS {
                        break;
                    }
                }
            }
        }
        out
    }

    fn discontiguous_graph_point_targets(&self, sheet: &DataSheet, max_series: usize) -> Vec<(usize, usize, Option<usize>)> {
        let total_rows = sheet.archetype.row_count();
        let total_cols = sheet.archetype.column_count();
        let cap = self.selected_coords.len().min(MAX_MATERIALIZED_SELECTION_COORDS);
        let mut seen = HashSet::with_capacity(cap);
        let mut out = Vec::with_capacity(cap);
        for &c in &self.selected_coords {
            if c.row >= total_rows || c.col >= total_cols || c.subcol >= data_set_subcolumn_count(&sheet.archetype, c.col) {
                continue;
            }
            let target = graph_target_for_coord(&sheet.archetype, c.col, c.row, c.subcol, max_series);
            if seen.insert(target) {
                out.push(target);
                if out.len() >= MAX_MATERIALIZED_SELECTION_COORDS {
                    break;
                }
            }
        }
        out
    }

    fn rectangular_graph_point_targets(&self, sheet: &DataSheet, max_series: usize) -> Vec<(usize, usize, Option<usize>)> {
        let Some((r0, r1, lo, hi)) = self.materialized_selection_flat_rect(sheet, true) else {
            return Vec::new();
        };
        let mut col_targets = Vec::with_capacity(hi - lo + 1);
        let mut seen_cols = HashSet::with_capacity(hi - lo + 1);
        for flat in lo..=hi {
            if let Some((col, subcol)) = resolve_flat_coord(&sheet.archetype, flat) {
                let series = if max_series == 0 { col } else { col.min(max_series - 1) };
                let sub_opt = (data_set_subcolumn_count(&sheet.archetype, col) > 1).then_some(subcol);
                if seen_cols.insert((series, sub_opt)) {
                    col_targets.push((series, sub_opt));
                }
            }
        }
        if col_targets.is_empty() {
            return Vec::new();
        }
        let max_rows = (MAX_MATERIALIZED_SELECTION_COORDS / col_targets.len()).max(1);
        let eff_r1 = r1.min(r0.saturating_add(max_rows - 1));
        let mut out = Vec::with_capacity((eff_r1 - r0 + 1).saturating_mul(col_targets.len()).min(MAX_MATERIALIZED_SELECTION_COORDS));
        for row in r0..=eff_r1 {
            for &(series, sub_opt) in &col_targets {
                if out.len() >= MAX_MATERIALIZED_SELECTION_COORDS {
                    return out;
                }
                out.push((series, row, sub_opt));
            }
        }
        out
    }

    /// Expand the current rectangular selection into concrete [`GridCellCoord`] coordinates
    /// intersected with populated sheet dimensions and capped safely (`RV-50`).
    #[must_use]
    pub fn selection_coords(&self, sheet: &DataSheet) -> Vec<GridCellCoord> {
        if !self.selection_belongs_to(&sheet.id) {
            return Vec::new();
        }
        let Some((r0, r1, lo, hi)) = self.materialized_selection_flat_rect(sheet, false) else {
            return Vec::new();
        };
        let flat_coords: Vec<(usize, usize)> = (lo..=hi).filter_map(|flat| resolve_flat_coord(&sheet.archetype, flat)).collect();
        if flat_coords.is_empty() {
            return Vec::new();
        }
        let max_rows = (MAX_MATERIALIZED_SELECTION_COORDS / flat_coords.len()).max(1);
        let eff_r1 = r1.min(r0.saturating_add(max_rows - 1));
        let mut coords = Vec::with_capacity((eff_r1 - r0 + 1).saturating_mul(flat_coords.len()).min(MAX_MATERIALIZED_SELECTION_COORDS));
        for row in r0..=eff_r1 {
            for &(col, subcol) in &flat_coords {
                if coords.len() >= MAX_MATERIALIZED_SELECTION_COORDS {
                    return coords;
                }
                coords.push(GridCellCoord::new(row, col, subcol));
            }
        }
        coords
    }

    fn materialized_selection_flat_rect(&self, sheet: &DataSheet, require_populated_on_small: bool) -> Option<(usize, usize, usize, usize)> {
        let total_rows = sheet.archetype.row_count();
        let total_flat = total_flat_data_subcolumns(&sheet.archetype);
        if total_rows == 0 || total_flat == 0 {
            return None;
        }
        let (min_c, max_c) = self.tool.selection_bounds()?;
        if min_c.row >= total_rows {
            return None;
        }
        let r0 = min_c.row;
        let raw_r1 = max_c.row.min(total_rows - 1);
        let f0 = flat_index_for_coord(&sheet.archetype, min_c.col, min_c.subcol);
        let f1 = flat_index_for_coord(&sheet.archetype, max_c.col, max_c.subcol);
        let lo = f0.min(f1);
        if lo >= total_flat {
            return None;
        }
        let hi = f0.max(f1).min(total_flat - 1);

        if min_c == max_c && !require_populated_on_small {
            return Some((r0, r0, lo, hi));
        }

        let span_cells = (raw_r1 - r0 + 1).saturating_mul(hi - lo + 1);
        if !require_populated_on_small && span_cells <= MAX_MATERIALIZED_SELECTION_COORDS {
            return Some((r0, raw_r1, lo, hi));
        }

        let max_rows_for_cols = (MAX_MATERIALIZED_SELECTION_COORDS / (hi - lo + 1).max(1)).max(1);
        let first_pop = first_populated_row_in_range(sheet, r0, raw_r1)?;
        let window_r1 = raw_r1.min(first_pop.saturating_add(max_rows_for_cols - 1));
        let last_pop = last_populated_row_in_range(sheet, first_pop, window_r1).unwrap_or(first_pop);
        let out_r0 = if last_pop.saturating_sub(r0) < max_rows_for_cols { r0 } else { first_pop };
        Some((out_r0, last_pop, lo, hi))
    }

    /// Inspect any [`LinkedDataRegion`] containing `coord` (for double-click `Format Link`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn inspect_link_at(&mut self, sheet: &DataSheet, coord: GridCellCoord) -> bool {
        if let Some(region) = find_linked_region_at(sheet, coord) {
            self.format_link_inspector = FormatLinkInspectorState {
                open: true,
                region_id: region.id.clone(),
                border_color: region.border_color(),
                provenance_summary: region.provenance_summary.clone(),
                spec: Some(region.spec.clone()),
            };
            true
        } else {
            self.format_link_inspector.open = false;
            false
        }
    }

    /// Boundary-aware arrow navigation (`Shift+Cmd/Ctrl+Arrow` stops cleanly at the first empty
    /// cell boundary). Updates `tool.anchor` and `tool.active`.
    pub fn navigate(&mut self, sheet: &DataSheet, dir: MoveDirection, extend_selection: bool, jump_to_boundary: bool) {
        let total_rows = sheet.archetype.row_count();
        let total_flat = total_flat_data_subcolumns(&sheet.archetype);
        if total_rows == 0 || total_flat == 0 {
            return;
        }
        let same_sheet = self.selection_belongs_to(&sheet.id);
        let current = if same_sheet { self.tool.active.unwrap_or_default() } else { GridCellCoord::default() };
        let curr_flat = flat_index_for_coord(&sheet.archetype, current.col, current.subcol).min(total_flat - 1);
        let curr_row = current.row.min(total_rows - 1);

        let (next_row, next_flat) = if jump_to_boundary {
            jump_boundary_step(sheet, curr_row, curr_flat, total_rows, total_flat, dir)
        } else {
            single_step(curr_row, curr_flat, total_rows, total_flat, dir)
        };

        let Some((col, subcol)) = resolve_flat_coord(&sheet.archetype, next_flat) else {
            return;
        };
        let next = GridCellCoord::new(next_row, col, subcol);
        self.selection_sheet_id = Some(sheet.id.clone());
        self.active_x_cell = None;
        self.active_x_anchor = None;
        self.selected_coords.clear();
        self.selected_ranges.clear();
        self.selected_col_subcols.clear();
        if extend_selection && same_sheet {
            if self.tool.anchor.is_none() {
                self.tool.anchor = Some(GridCellCoord::new(curr_row, current.col, current.subcol));
            }
            self.tool.active = Some(next);
            self.selected_rows = self.bounded_selected_rows(sheet);
        } else {
            self.tool.select_single(next);
            self.selected_rows = vec![next_row];
        }
        self.refresh_selection_stats_for_sheet(sheet);
    }

    /// Emit batched rectangular `"table.excludeCells"` range intents (`Cmd+E` / `Ctrl+E`) toggling
    /// exclusion across the current selection (`docs/implementation/data-tables-and-transforms.md` §1.2).
    /// Returns the number of `"range"` command intents queued into `tool.pending_intents`.
    pub fn emit_toggle_exclude_intents(&mut self, sheet: &DataSheet, excluded: bool) -> usize {
        if !self.selection_belongs_to(&sheet.id) {
            return 0;
        }
        let total_rows = sheet.archetype.row_count();
        let total_flat = total_flat_data_subcolumns(&sheet.archetype);
        if total_rows == 0 || total_flat == 0 {
            return 0;
        }
        let ranges = if !self.selected_ranges.is_empty() {
            clamp_ranges_to_sheet(sheet, &self.selected_ranges)
        } else if !self.selected_coords.is_empty() {
            let mut coords: Vec<(usize, usize, usize)> =
                self.all_selected_coords(sheet).into_iter().filter(|c| c.row < total_rows).map(|c| (c.col, c.subcol, c.row)).collect();
            coords.sort_unstable();
            coords.dedup();
            let mut out = Vec::new();
            let mut i = 0;
            while i < coords.len() {
                let (col, subcol, start_row) = coords[i];
                let mut end_row = start_row;
                while i + 1 < coords.len() && coords[i + 1].0 == col && coords[i + 1].1 == subcol && coords[i + 1].2 == end_row + 1 {
                    i += 1;
                    end_row = coords[i].2;
                }
                out.push(SheetCellRange::new(CellCoord::new(start_row, col, subcol), CellCoord::new(end_row, col, subcol)));
                i += 1;
            }
            out
        } else {
            let (Some(a), Some(b)) = (self.tool.anchor, self.tool.active) else {
                return 0;
            };
            let raw_r0 = a.row.min(b.row);
            if raw_r0 >= total_rows {
                return 0;
            }
            let r0 = raw_r0;
            let r1 = a.row.max(b.row).min(total_rows - 1);
            let f0 = flat_index_for_coord(&sheet.archetype, a.col, a.subcol);
            let f1 = flat_index_for_coord(&sheet.archetype, b.col, b.subcol);
            let raw_c0 = f0.min(f1);
            if raw_c0 >= total_flat {
                return 0;
            }
            let c0 = raw_c0;
            let c1 = f0.max(f1).min(total_flat - 1);
            build_exclusion_ranges(&sheet.archetype, r0, r1, c0, c1)
        };
        let emitted = ranges.len();
        for range in ranges {
            self.tool.pending_intents.push(ToolCommandIntent {
                command_id: String::from("table.excludeCells"),
                params: json!({
                    "sheet_id": sheet.id.as_str(),
                    "range": range,
                    "excluded": excluded,
                }),
            });
        }
        emitted
    }
}

fn range_contains_exact(r: &SheetCellRange, c: CellCoord) -> bool {
    c.row >= r.start.row && c.row <= r.end.row && c.col >= r.start.col && c.col <= r.end.col && c.subcol >= r.start.subcol && c.subcol <= r.end.subcol
}

fn range_cell_volume(r: &SheetCellRange) -> usize {
    r.end
        .row
        .saturating_sub(r.start.row)
        .saturating_add(1)
        .saturating_mul(r.end.col.saturating_sub(r.start.col).saturating_add(1))
        .saturating_mul(r.end.subcol.saturating_sub(r.start.subcol).saturating_add(1))
}

fn subtract_cell_from_range(arch: &curvebook_doc::TableArchetype, r: SheetCellRange, cell: CellCoord) -> Vec<SheetCellRange> {
    let mut out = Vec::new();
    if cell.row > r.start.row {
        out.push(SheetCellRange::new(r.start, CellCoord::new(cell.row - 1, r.end.col, r.end.subcol)));
    }
    if cell.row < r.end.row {
        out.push(SheetCellRange::new(CellCoord::new(cell.row + 1, r.start.col, r.start.subcol), r.end));
    }
    let f0 = flat_index_for_coord(arch, r.start.col, r.start.subcol);
    let f1 = flat_index_for_coord(arch, r.end.col, r.end.subcol);
    let fc = flat_index_for_coord(arch, cell.col, cell.subcol);
    if fc > f0 {
        out.extend(build_exclusion_ranges(arch, cell.row, cell.row, f0, fc - 1));
    }
    if fc < f1 {
        out.extend(build_exclusion_ranges(arch, cell.row, cell.row, fc + 1, f1));
    }
    out
}

fn clamp_ranges_to_sheet(sheet: &DataSheet, ranges: &[SheetCellRange]) -> Vec<SheetCellRange> {
    let row_count = sheet.archetype.row_count();
    let col_count = sheet.archetype.column_count();
    if row_count == 0 || col_count == 0 {
        return Vec::new();
    }
    let max_row = row_count - 1;
    let max_col = col_count - 1;
    let mut out = Vec::with_capacity(ranges.len());
    for &r in ranges {
        if r.start.row > max_row || r.start.col > max_col {
            continue;
        }
        let r0 = r.start.row;
        let r1 = r.end.row.min(max_row);
        let c0 = r.start.col;
        let c1 = r.end.col.min(max_col);
        let max_sub0 = data_set_subcolumn_count(&sheet.archetype, c0).saturating_sub(1);
        let max_sub1 = data_set_subcolumn_count(&sheet.archetype, c1).saturating_sub(1);
        if r.start.subcol > max_sub0 {
            continue;
        }
        let s0 = r.start.subcol;
        let s1 = r.end.subcol.min(max_sub1);
        if c0 == c1 && s0 > s1 {
            continue;
        }
        out.push(SheetCellRange::new(CellCoord::new(r0, c0, s0), CellCoord::new(r1, c1, s1)));
    }
    out
}

fn compact_coords_to_ranges(coords: impl IntoIterator<Item = GridCellCoord>) -> Vec<SheetCellRange> {
    let mut sorted: Vec<(usize, usize, usize)> = coords.into_iter().map(|c| (c.col, c.subcol, c.row)).collect();
    sorted.sort_unstable();
    sorted.dedup();
    let mut out = Vec::new();
    let mut i = 0;
    while i < sorted.len() {
        let (col, subcol, start_row) = sorted[i];
        let mut end_row = start_row;
        while i + 1 < sorted.len() && sorted[i + 1].0 == col && sorted[i + 1].1 == subcol && sorted[i + 1].2 == end_row + 1 {
            i += 1;
            end_row = sorted[i].2;
        }
        out.push(SheetCellRange::new(CellCoord::new(start_row, col, subcol), CellCoord::new(end_row, col, subcol)));
        i += 1;
    }
    out.sort_by_key(|r| (r.start.row, r.start.col, r.start.subcol));
    out
}
