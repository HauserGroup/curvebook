//! Grid selection, clipboard copy/cut targets, virtualized flat-subcolumn mapping,
//! boundary-aware navigation, X-cell entry/paste, and keyboard/text dispatch.

use std::collections::{BTreeSet, HashSet};

use curvebook_doc::{Cell, CellCoord, DataSheet, LinkedDataRegion, SheetCellRange, SheetId, TableArchetype, XColumnMode};
use curvebook_format::{CsvOptions, format_cell_token, write_delimited_records};
use curvebook_tools::{GridCellCoord, ToolCommandIntent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::os_integration::ClipboardBundle;

#[cfg(any(test, feature = "test-support"))]
use super::FormatLinkInspectorState;
use super::GridViewState;
use super::formatting::{cell_existing_text, parse_grid_scalar_value, parse_x_cell_widget_id};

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
    /// Exact deduplicated discontiguous cells sorted in reading order.
    Cells(Vec<CellCoord>),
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
    #[must_use]
    pub fn clear_cells_requests(&self, sheet: &DataSheet) -> Vec<Value> {
        match self {
            Self::WholeSheetFallback => Vec::new(),
            Self::Cells(coords) => {
                if coords.is_empty() {
                    return Vec::new();
                }
                let cells_json: Vec<Value> = coords.iter().map(|c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol })).collect();
                vec![json!({ "sheet_id": sheet.id.as_str(), "cells": cells_json })]
            }
            Self::Range(range) => range_clear_cells_requests(sheet, *range),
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

    /// Return the active X-column cell coordinate only when the current selection belongs to `sheet_id` (`GAP-07-02`).
    #[must_use]
    pub fn active_x_cell_for_sheet(&self, sheet_id: &SheetId) -> Option<(usize, usize)> {
        self.selection_belongs_to(sheet_id).then_some(self.active_x_cell).flatten()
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

    /// Return selected row indices only when the selection belongs to `sheet_id` (`W3`).
    #[must_use]
    pub fn selected_rows_for_sheet(&self, sheet_id: &SheetId) -> &[usize] {
        if self.selection_belongs_to(sheet_id) { &self.selected_rows } else { &[] }
    }

    /// Clear active cell, anchor, discontiguous selection, and sheet binding.
    pub fn clear_selection(&mut self) {
        self.active_x_cell = None;
        self.tool.active = None;
        self.tool.anchor = None;
        self.selected_rows.clear();
        self.selected_coords.clear();
        self.selection_sheet_id = None;
    }

    /// Clear multi-selection, bind selection ownership to `sheet_id`, and select `coord` (`GAP-07-02`, `W3`).
    pub fn select_single_for_sheet(&mut self, sheet_id: &SheetId, coord: GridCellCoord) {
        self.selection_sheet_id = Some(sheet_id.clone());
        self.active_x_cell = None;
        self.tool.select_single(coord);
        self.selected_rows = vec![coord.row];
        self.selected_coords = vec![coord];
    }

    /// Focus/select a single X-column cell and bind selection ownership to `sheet_id` (`GAP-07-02`, `W3`).
    pub fn select_x_cell_for_sheet(&mut self, sheet_id: &SheetId, row: usize, subcol: usize) {
        self.selection_sheet_id = Some(sheet_id.clone());
        self.active_x_cell = Some((row, subcol));
        self.tool.active = None;
        self.tool.anchor = None;
        self.selected_rows = vec![row];
        self.selected_coords.clear();
    }

    /// Replace discontiguous selected coordinates and bind selection ownership to `sheet_id` (`W3`, `CB-397`).
    pub fn set_selected_coords_for_sheet(&mut self, sheet_id: &SheetId, coords: Vec<GridCellCoord>) {
        self.selection_sheet_id = Some(sheet_id.clone());
        self.active_x_cell = None;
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
        let mut rows: Vec<usize> = coords.iter().map(|c| c.row).collect();
        rows.sort_unstable();
        rows.dedup();
        self.selected_rows = rows;
        self.selected_coords = coords;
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
        coords.len() > 1 || (coords.len() == 1 && self.tool.anchor.is_none() && self.tool.active.is_none())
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
        self.tool.extend_selection(coord);
        self.selected_coords.clear();
        self.selected_rows = self.bounded_selected_rows(sheet);
    }

    /// Toggle a cell coordinate in a discontiguous multi-selection (`Cmd/Ctrl+Click`).
    pub fn toggle_cmd_selection(&mut self, sheet: &DataSheet, coord: GridCellCoord) {
        if !self.selection_belongs_to(&sheet.id) {
            self.select_single_for_sheet(&sheet.id, coord);
            return;
        }
        self.selection_sheet_id = Some(sheet.id.clone());
        self.active_x_cell = None;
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
        }
        if set.len() == 1
            && let Some(&only) = set.iter().next()
        {
            self.tool.select_single(only);
            self.selected_coords.clear();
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
        let total_rows = sheet.archetype.row_count();
        if total_rows == 0 {
            self.selected_rows.clear();
            self.selected_coords.clear();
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
            self.selected_rows = bounded_row_range_vec(sheet, anchor_row.min(clamped_row), anchor_row.max(clamped_row));
        } else if command {
            self.toggle_command_row_selection(sheet, clamped_row, col_count, first_coord);
        } else {
            self.tool.select_single(first_coord);
            self.tool.extend_selection(last_coord);
            self.selected_rows = vec![clamped_row];
            self.selected_coords.clear();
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
            return;
        }
        self.selected_rows = row_set.into_iter().collect();
        self.selected_coords = coord_set.into_iter().collect();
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
            GridClipboardTarget::Cells(coords) => format_discontiguous_cells_tsv(sheet, coords, decimal_separator),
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
        self.selected_coords.clear();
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
        let ranges = if !self.selected_coords.is_empty() {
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
            let r0 = a.row.min(b.row).min(total_rows - 1);
            let r1 = a.row.max(b.row).min(total_rows - 1);
            let f0 = flat_index_for_coord(&sheet.archetype, a.col, a.subcol);
            let f1 = flat_index_for_coord(&sheet.archetype, b.col, b.subcol);
            let c0 = f0.min(f1).min(total_flat - 1);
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

fn graph_target_for_coord(arch: &TableArchetype, col: usize, row: usize, subcol: usize, max_series: usize) -> (usize, usize, Option<usize>) {
    let series = if max_series == 0 { col } else { col.min(max_series - 1) };
    let sub_opt = (data_set_subcolumn_count(arch, col) > 1).then_some(subcol);
    (series, row, sub_opt)
}

#[cfg(any(test, feature = "test-support"))]
fn append_row_coords_bounded(arch: &TableArchetype, row: usize, col_count: usize, coord_set: &mut BTreeSet<GridCellCoord>) {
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

fn bounded_row_range_vec(sheet: &DataSheet, r0: usize, r1: usize) -> Vec<usize> {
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

fn populated_row_bound_for_sheet(sheet: &DataSheet) -> usize {
    let total_rows = sheet.archetype.row_count();
    if total_rows == 0 {
        return 0;
    }
    last_populated_row_in_range(sheet, 0, total_rows - 1).map_or(0, |last_pop| last_pop + 1)
}

#[inline(always)]
fn is_cell_populated(cell: &Cell) -> bool {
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

fn populated_row_in_range(sheet: &DataSheet, r0: usize, r1: usize, from_end: bool) -> Option<usize> {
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

fn first_populated_row_in_range(sheet: &DataSheet, r0: usize, r1: usize) -> Option<usize> {
    populated_row_in_range(sheet, r0, r1, false)
}

fn last_populated_row_in_range(sheet: &DataSheet, r0: usize, r1: usize) -> Option<usize> {
    populated_row_in_range(sheet, r0, r1, true)
}

fn build_exclusion_ranges(arch: &TableArchetype, r0: usize, r1: usize, c0: usize, c1: usize) -> Vec<SheetCellRange> {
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

pub(super) fn selection_flat_bounds(
    arch: &TableArchetype,
    anchor: Option<GridCellCoord>,
    active: Option<GridCellCoord>,
) -> Option<(usize, usize, usize, usize)> {
    let (a, b) = (anchor?, active?);
    let fa = flat_index_for_coord(arch, a.col, a.subcol);
    let fb = flat_index_for_coord(arch, b.col, b.subcol);
    Some((a.row.min(b.row), a.row.max(b.row), fa.min(fb), fa.max(fb)))
}

pub(super) fn find_linked_region_at(sheet: &DataSheet, coord: GridCellCoord) -> Option<&LinkedDataRegion> {
    sheet.linked_regions.iter().rev().find(|region| region.owns_coord(CellCoord::from(coord)))
}

// ============================================================================
// Boundary-Aware Range Navigation Helpers
// ============================================================================

fn single_step(row: usize, flat_col: usize, total_rows: usize, total_flat: usize, dir: MoveDirection) -> (usize, usize) {
    match dir {
        MoveDirection::Up => (row.saturating_sub(1), flat_col),
        MoveDirection::Down => ((row + 1).min(total_rows - 1), flat_col),
        MoveDirection::Left => (row, flat_col.saturating_sub(1)),
        MoveDirection::Right => (row, (flat_col + 1).min(total_flat - 1)),
    }
}

fn jump_boundary_step(sheet: &DataSheet, row: usize, flat_col: usize, total_rows: usize, total_flat: usize, dir: MoveDirection) -> (usize, usize) {
    let step = |r: usize, f: usize| -> Option<(usize, usize)> {
        match dir {
            MoveDirection::Up => (r > 0).then(|| (r - 1, f)),
            MoveDirection::Down => (r + 1 < total_rows).then(|| (r + 1, f)),
            MoveDirection::Left => (f > 0).then(|| (r, f - 1)),
            MoveDirection::Right => (f + 1 < total_flat).then(|| (r, f + 1)),
        }
    };

    let is_filled = |r: usize, f: usize| -> bool {
        resolve_flat_coord(&sheet.archetype, f).and_then(|(c, s)| sheet.cell(CellCoord::new(r, c, s))).is_some_and(|cell| !cell.is_empty())
    };

    let Some((mut cur_r, mut cur_f)) = step(row, flat_col) else {
        return (row, flat_col);
    };

    if is_filled(row, flat_col) && is_filled(cur_r, cur_f) {
        while let Some((nr, nf)) = step(cur_r, cur_f) {
            if !is_filled(nr, nf) {
                break;
            }
            cur_r = nr;
            cur_f = nf;
        }
        return (cur_r, cur_f);
    }

    while !is_filled(cur_r, cur_f) {
        let Some((nr, nf)) = step(cur_r, cur_f) else {
            return (cur_r, cur_f);
        };
        cur_r = nr;
        cur_f = nf;
    }
    (cur_r, cur_f)
}

pub(super) fn grid_disabled_err(reason: impl Into<String>) -> curvebook_engine::EngineError {
    let msg = reason.into();
    curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::Conflict, msg.clone())
        .with_remediation("Satisfy the control precondition or select a compatible mode/sheet first.")
        .with_details(json!({ "disabled": true, "disabled_reason": msg }))
}

/// Paste delimited/scalar text starting at `(x_row, x_subcol)` in the active X/Time column,
/// spilling multi-column TSV into Y columns atomically on failure.
pub(crate) fn paste_text_into_active_x_cell(
    app: &mut crate::UiApp,
    sheet_id: &SheetId,
    x_row: usize,
    x_subcol: usize,
    text: &str,
) -> Result<Value, curvebook_engine::EngineError> {
    apply_type_text_to_x_cell(app, sheet_id, None, x_row, x_subcol, text, true, false)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_type_text_to_x_cell(
    app: &mut crate::UiApp,
    sheet_id: &SheetId,
    wid: Option<&str>,
    x_row: usize,
    x_subcol: usize,
    text: &str,
    clear_existing: bool,
    commit_enter: bool,
) -> Result<Value, curvebook_engine::EngineError> {
    if app.inline_editor.active {
        crate::interaction::commit_inline_edit_if_active(app)
            .map_err(|msg| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::BadInput, msg))?;
    }
    {
        let Some(ds) = app.document().data_sheet(sheet_id) else {
            return Err(curvebook_engine::EngineError::with_code(
                curvebook_doc::ErrorCode::NotFound,
                format!("data sheet `{}` not found", sheet_id.as_str()),
            ));
        };
        if ds.frozen {
            return Err(grid_disabled_err("Data sheet is frozen (read-only)."));
        }
        match &ds.archetype {
            TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) => {
                return Err(grid_disabled_err("X column is a generated sequence (read-only)."));
            }
            TableArchetype::Xy(_) | TableArchetype::Survival(_) => {}
            _ => {
                return Err(curvebook_engine::EngineError::with_code(
                    curvebook_doc::ErrorCode::BadInput,
                    "active sheet does not have an X/Time column",
                ));
            }
        }
    }

    if text.contains('\n') || text.contains('\t') {
        let preset = app.locale_preset.clone();
        let x_subcol_count = app.document().data_sheet(sheet_id).map_or(1, |ds| match &ds.archetype {
            TableArchetype::Xy(xy) => xy.x_cells.first().map_or(1, Vec::len).max(1),
            _ => 1,
        });
        let avail_x_cols = x_subcol_count.saturating_sub(x_subcol);
        let mut x_edits = Vec::new();
        let mut y_lines = Vec::new();
        let mut has_y_cols = false;

        for (dr, line) in text.lines().enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let cols: Vec<&str> = line.split('\t').collect();
            for (dc, token) in cols.iter().take(avail_x_cols).enumerate() {
                x_edits.push(json!({
                    "row": x_row + dr,
                    "subcol": x_subcol + dc,
                    "value": parse_grid_scalar_value(token, &preset),
                    "decimal_separator": preset.decimal_separator.to_string(),
                }));
            }
            if cols.len() > avail_x_cols {
                has_y_cols = true;
                y_lines.push(cols[avail_x_cols..].join("\t"));
            } else {
                y_lines.push(String::new());
            }
        }

        let dec = if preset.decimal_separator == ',' { "," } else { "." };
        let out = app.execute_atomic_group(|app| {
            if has_y_cols {
                let _ = app.execute_command(
                    "table.paste",
                    json!({
                        "sheet_id": sheet_id.as_str(),
                        "text": y_lines.join("\n"),
                        "start_row": x_row,
                        "start_col": 0,
                        "start_subcol": 0,
                        "delimiter": "\t",
                        "decimal_separator": dec,
                    }),
                )?;
            }

            if x_edits.is_empty() {
                app.execute_command(
                    "table.setXCells",
                    json!({
                        "sheet_id": sheet_id.as_str(),
                        "start_row": x_row,
                        "subcol": x_subcol,
                        "values": [],
                    }),
                )
            } else {
                app.execute_command(
                    "table.setXCells",
                    json!({
                        "sheet_id": sheet_id.as_str(),
                        "edits": x_edits,
                    }),
                )
            }
        })?;
        app.grid.select_x_cell_for_sheet(sheet_id, x_row, x_subcol);
        app.grid.refresh_selection_stats(app.session.document());
        return Ok(json!({
            "pasted": true,
            "x_col": true,
            "multi_col_spill": has_y_cols,
            "sheet_id": sheet_id.as_str(),
            "row": x_row,
            "subcol": x_subcol,
            "payload": out.payload,
        }));
    }

    let final_text = if clear_existing {
        text.to_owned()
    } else {
        let existing = cell_existing_text(app.document().data_sheet(sheet_id).and_then(|ds| ds.x_or_time_cell(x_row, x_subcol)), &app.locale_preset);
        format!("{existing}{text}")
    };
    let scalar = parse_grid_scalar_value(&final_text, &app.locale_preset);
    let out = app.execute_command(
        "table.setXCells",
        json!({
            "sheet_id": sheet_id.as_str(),
            "row": x_row,
            "subcol": x_subcol,
            "value": scalar,
            "decimal_separator": app.locale_preset.decimal_separator.to_string(),
        }),
    )?;
    let next_row = if commit_enter { x_row + 1 } else { x_row };
    app.grid.select_x_cell_for_sheet(sheet_id, next_row, x_subcol);
    if wid.is_some() || app.focus_widget_id.as_deref().and_then(parse_x_cell_widget_id).is_some() {
        app.focus_widget_id = Some(format!("grid.xcell.{next_row}.{x_subcol}"));
    }
    app.grid.refresh_selection_stats(app.session.document());
    Ok(json!({
        "sheet_id": sheet_id.as_str(),
        "x_col": true,
        "row": x_row,
        "subcol": x_subcol,
        "value": scalar,
        "mutated": out.mutated,
    }))
}

/// Return the [`LinkedDataRegion`] containing any owned subcolumn of domain cell `(row, col)`.
#[must_use]
pub fn linked_region_for_cell(ds: &DataSheet, row: usize, col: usize) -> Option<&curvebook_doc::LinkedDataRegion> {
    let subs = data_set_subcolumn_count(&ds.archetype, col).max(1);
    ds.linked_regions.iter().rev().find(|region| (0..subs).any(|sub| region.owns_coord(CellCoord::new(row, col, sub))))
}

/// Return the [`LinkedDataRegion`] containing domain cell `(row, col, subcol)`, if owned (`CB-164`).
#[must_use]
pub fn linked_region_for_cell_subcol(ds: &DataSheet, row: usize, col: usize, subcol: usize) -> Option<&curvebook_doc::LinkedDataRegion> {
    ds.linked_regions.iter().rev().find(|region| region.owns_coord(CellCoord::new(row, col, subcol)))
}

/// Block direct typing when the active grid cell sits inside a frozen sheet or [`LinkedDataRegion`].
#[must_use]
pub fn handle_grid_text_input(app: &crate::UiApp, text: &str) -> crate::interaction::UiEventOutcome {
    if text.is_empty() {
        return crate::interaction::UiEventOutcome::default();
    }
    let doc = app.document();
    let Some(ds) = doc.active_sheet_id.as_ref().and_then(|sid| doc.data_sheet(sid)) else {
        return crate::interaction::UiEventOutcome::default();
    };
    if ds.frozen {
        return crate::interaction::UiEventOutcome { handled: true, action: String::from("grid_core.frozen_read_only"), ..Default::default() };
    }
    let Some(active) = app.grid.active_cell_for_sheet(&ds.id) else {
        return crate::interaction::UiEventOutcome::default();
    };
    if linked_region_for_cell_subcol(ds, active.row, active.col, active.subcol).is_some() {
        return crate::interaction::UiEventOutcome { handled: true, action: String::from("grid_core.link_read_only_prompt"), ..Default::default() };
    }
    crate::interaction::UiEventOutcome::default()
}

/// Handle grid keyboard navigation, range extension, boundary jumping, and Delete/Backspace clear.
///
/// # Errors
/// Returns an error string when an underlying engine command fails.
pub fn handle_grid_key_down(
    app: &mut crate::UiApp,
    key: &str,
    mods: crate::interaction::KeyModifiers,
) -> Result<crate::interaction::UiEventOutcome, String> {
    let jump = mods.meta || mods.ctrl;
    let action = match key {
        "ArrowUp" | "Up" => Some(GridNavEvent::Arrow { dir: MoveDirection::Up, extend: mods.shift, jump }),
        "ArrowDown" | "Down" => Some(GridNavEvent::Arrow { dir: MoveDirection::Down, extend: mods.shift, jump }),
        "ArrowLeft" | "Left" => Some(GridNavEvent::Arrow { dir: MoveDirection::Left, extend: mods.shift, jump }),
        "ArrowRight" | "Right" => Some(GridNavEvent::Arrow { dir: MoveDirection::Right, extend: mods.shift, jump }),
        "Tab" => Some(GridNavEvent::Tab { backward: mods.shift }),
        "Enter" | "Return" => Some(GridNavEvent::Enter { backward: mods.shift }),
        "Delete" | "Backspace" => Some(GridNavEvent::ClearSelection),
        _ => None,
    };
    let Some(nav) = action else {
        return Ok(crate::interaction::UiEventOutcome::default());
    };
    apply_grid_nav_event(app, nav)
}

#[derive(Debug, Clone, Copy)]
enum GridNavEvent {
    Arrow { dir: MoveDirection, extend: bool, jump: bool },
    Tab { backward: bool },
    Enter { backward: bool },
    ClearSelection,
}

enum ClearSelectionPlan {
    Frozen,
    LinkBlocked,
    NothingToClear,
    Execute { requests: Vec<Value> },
}

fn range_contains_coord(range: SheetCellRange, coord: CellCoord) -> bool {
    let min_r = range.start.row.min(range.end.row);
    let max_r = range.start.row.max(range.end.row);
    let a_cs = (range.start.col, range.start.subcol);
    let b_cs = (range.end.col, range.end.subcol);
    let (min_cs, max_cs) = if a_cs <= b_cs { (a_cs, b_cs) } else { (b_cs, a_cs) };
    let cs = (coord.col, coord.subcol);
    coord.row >= min_r && coord.row <= max_r && cs >= min_cs && cs <= max_cs
}

/// Canonical linked-region overlap predicate honoring `is_empty_footprint()` and sparse
/// `owned_cells` (`CB-396`).
#[must_use]
pub(crate) fn range_overlaps_linked_region(range: SheetCellRange, reg: &curvebook_doc::LinkedDataRegion) -> bool {
    if reg.is_empty_footprint() {
        return false;
    }
    if let Some(coords) = &reg.owned_cells {
        return coords.iter().any(|&c| range_contains_coord(range, c));
    }
    let rr = reg.target_range;
    let r_start = range.start.row.min(range.end.row).max(rr.start.row.min(rr.end.row));
    let r_end = range.start.row.max(range.end.row).min(rr.start.row.max(rr.end.row));
    if r_start > r_end {
        return false;
    }
    let r_a = (range.start.col, range.start.subcol);
    let r_b = (range.end.col, range.end.subcol);
    let (r_cs_min, r_cs_max) = if r_a <= r_b { (r_a, r_b) } else { (r_b, r_a) };
    let rr_a = (rr.start.col, rr.start.subcol);
    let rr_b = (rr.end.col, rr.end.subcol);
    let (rr_cs_min, rr_cs_max) = if rr_a <= rr_b { (rr_a, rr_b) } else { (rr_b, rr_a) };
    r_cs_min.max(rr_cs_min) <= r_cs_max.min(rr_cs_max)
}

fn first_overlapping_linked_cell(ds: &DataSheet, range: SheetCellRange) -> bool {
    ds.linked_regions.iter().any(|region| range_overlaps_linked_region(range, region))
}

fn prepare_clear_selected_cells(ds: &DataSheet, grid: &GridViewState) -> ClearSelectionPlan {
    if ds.frozen {
        return ClearSelectionPlan::Frozen;
    }
    let target = match grid.clipboard_target(ds) {
        GridClipboardTarget::WholeSheetFallback => match grid.active_cell_for_sheet(&ds.id) {
            Some(c) if c.row < ds.archetype.row_count() && c.col < ds.archetype.column_count() => {
                GridClipboardTarget::Cells(vec![CellCoord::new(c.row, c.col, c.subcol)])
            }
            _ => return ClearSelectionPlan::NothingToClear,
        },
        other => other,
    };
    match &target {
        GridClipboardTarget::Range(range) => {
            if first_overlapping_linked_cell(ds, *range) {
                return ClearSelectionPlan::LinkBlocked;
            }
        }
        GridClipboardTarget::Cells(coords) => {
            if coords.iter().any(|coord| linked_region_for_cell_subcol(ds, coord.row, coord.col, coord.subcol).is_some()) {
                return ClearSelectionPlan::LinkBlocked;
            }
        }
        GridClipboardTarget::WholeSheetFallback => return ClearSelectionPlan::NothingToClear,
    }
    let requests = target.clear_cells_requests(ds);
    if requests.is_empty() {
        return ClearSelectionPlan::NothingToClear;
    }
    ClearSelectionPlan::Execute { requests }
}

fn step_tab_cell(grid: &mut GridViewState, ds: &DataSheet, backward: bool) {
    let before = grid.active_cell_for_sheet(&ds.id).unwrap_or_default();
    let dir = if backward { MoveDirection::Left } else { MoveDirection::Right };
    grid.navigate(ds, dir, false, false);
    if grid.active_cell_for_sheet(&ds.id).unwrap_or_default() == before {
        let total_rows = ds.archetype.row_count();
        let total_cols = ds.archetype.column_count();
        if total_rows == 0 || total_cols == 0 {
            return;
        }
        if !backward && before.row + 1 < total_rows {
            grid.select_single_for_sheet(&ds.id, GridCellCoord::new(before.row + 1, 0, 0));
        } else if backward && before.row > 0 {
            let last_col = total_cols.saturating_sub(1);
            let last_sub = data_set_subcolumn_count(&ds.archetype, last_col).saturating_sub(1);
            grid.select_single_for_sheet(&ds.id, GridCellCoord::new(before.row - 1, last_col, last_sub));
        }
    }
}

fn apply_grid_nav_event(app: &mut crate::UiApp, event: GridNavEvent) -> Result<crate::interaction::UiEventOutcome, String> {
    let mut outcome = crate::interaction::UiEventOutcome { handled: true, action: String::from("grid_core.nav"), ..Default::default() };

    if matches!(event, GridNavEvent::ClearSelection) {
        let prepared = {
            let doc = app.session.document();
            let Some(ds) = doc.active_sheet_id.as_ref().and_then(|sid| doc.data_sheet(sid)) else {
                return Ok(crate::interaction::UiEventOutcome::default());
            };
            prepare_clear_selected_cells(ds, &app.grid)
        };
        match prepared {
            ClearSelectionPlan::Frozen => outcome.action = String::from("grid_core.frozen_read_only"),
            ClearSelectionPlan::LinkBlocked => outcome.action = String::from("grid_core.link_read_only_prompt"),
            ClearSelectionPlan::NothingToClear => outcome.action = String::from("grid_core.clear_selection_empty"),
            ClearSelectionPlan::Execute { requests } => {
                let last_out = app.execute_atomic_group(|a| {
                    let mut out = None;
                    for req in requests {
                        out = Some(a.execute_command("table.clearCells", req).map_err(|e| e.to_string())?);
                    }
                    Ok::<_, String>(out)
                })?;
                outcome.action = String::from("grid_core.clear_selection");
                if let Some(out) = last_out {
                    outcome.command_id = Some(out.command_id);
                    outcome.command_result = Some(out.payload);
                }
            }
        }
        app.grid.refresh_selection_stats(app.session.document());
        return Ok(outcome);
    }

    // Borrow `app.session` and `&mut app.grid` as disjoint fields so 1M-cell navigation never clones `DataSheet` or `ProjectDocument`.
    {
        let doc = app.session.document();
        let Some(ds) = doc.active_sheet_id.as_ref().and_then(|sid| doc.data_sheet(sid)) else {
            return Ok(crate::interaction::UiEventOutcome::default());
        };
        match event {
            GridNavEvent::Arrow { dir, extend, jump } => {
                app.grid.navigate(ds, dir, extend, jump);
                let cur = app.grid.active_cell_for_sheet(&ds.id).unwrap_or_default();
                if extend {
                    app.grid.extend_shift_range(ds, cur);
                } else {
                    app.grid.select_single_for_sheet(&ds.id, cur);
                }
                outcome.action = format!("grid_core.arrow:{dir:?}:extend={extend}:jump={jump}->({},{},{})", cur.row, cur.col, cur.subcol);
            }
            GridNavEvent::Tab { backward } => {
                step_tab_cell(&mut app.grid, ds, backward);
                let cur = app.grid.active_cell_for_sheet(&ds.id).unwrap_or_default();
                app.grid.select_single_for_sheet(&ds.id, cur);
                outcome.action = format!("grid_core.tab:backward={backward}->({},{},{})", cur.row, cur.col, cur.subcol);
            }
            GridNavEvent::Enter { backward } => {
                let dir = if backward { MoveDirection::Up } else { MoveDirection::Down };
                app.grid.navigate(ds, dir, false, false);
                let cur = app.grid.active_cell_for_sheet(&ds.id).unwrap_or_default();
                app.grid.select_single_for_sheet(&ds.id, cur);
                outcome.action = format!("grid_core.enter:backward={backward}->({},{},{})", cur.row, cur.col, cur.subcol);
            }
            GridNavEvent::ClearSelection => {}
        }
        app.grid.refresh_selection_stats(doc);
    }

    Ok(outcome)
}
