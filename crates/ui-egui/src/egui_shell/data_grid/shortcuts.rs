//! Unified keyboard navigation, exclusion, typing-to-edit, and clipboard shortcuts for all 8 data
//! grid archetypes.

use curvebook_doc::{CellCoord, DataSheet, SheetCellRange, TableArchetype, VariableSource, XColumnMode};
use curvebook_tools::GridCellCoord;
use egui::{Id, Key, Ui};
use serde_json::json;

use crate::UiApp;
use crate::grid_view::{MoveDirection, data_set_subcolumn_count, jump_boundary_step, linked_region_for_cell_subcol};

use super::super::{PendingUiIntents, UiIntent};
use super::GridInlineEditTarget;
use super::inline_edit::begin_inline_edit;
use super::linked_regions::open_link_popover;
use super::shared::{
    MultiGridCtx, MultiGridFrameState, MultiGridGeom, format_cell_into, initial_edit_text_for_cell, is_grid_focus_active,
    pressed_key_event_modifiers, push_select_x_if_needed, push_select_x_range_if_needed,
};

pub fn is_x_column_readonly(ds: &DataSheet) -> bool {
    ds.frozen || matches!(&ds.archetype, TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }))
}

fn x_clipboard_cache_id() -> Id {
    Id::unique("r15_6_grid_x_clipboard")
}

pub(super) fn copy_x_range_to_clipboard(ui: &Ui, app: &UiApp, ds: &DataSheet, r0: usize, r1: usize, s0: usize, s1: usize) -> Result<(), String> {
    let mut text = String::new();
    let mut cell_buf = String::new();
    for row in r0..=r1 {
        if row > r0 {
            text.push('\n');
        }
        for subcol in s0..=s1 {
            if subcol > s0 {
                text.push('\t');
            }
            cell_buf.clear();
            if let Some(cell) = crate::grid_view::effective_x_or_time_cell(&ds.archetype, row, subcol) {
                format_cell_into(&cell, &app.locale_preset, &mut cell_buf);
                if cell.excluded && !cell_buf.is_empty() {
                    cell_buf.push('*');
                }
            }
            text.push_str(&cell_buf);
        }
    }
    app.write_clipboard_text(&text)?;
    if !app.is_human_path_only() {
        ui.ctx().copy_text(text.clone());
    }
    let snapshot = app.interaction.last_clipboard_text.clone();
    ui.ctx().data_mut(|d| d.insert_temp(x_clipboard_cache_id(), Some((text, snapshot))));
    Ok(())
}

pub(super) fn push_x_range_clear_intents(ds: &DataSheet, r0: usize, r1: usize, s0: usize, s1: usize, intents: &mut PendingUiIntents) {
    let Some(max_row) = ds.archetype.row_count().checked_sub(1) else {
        return;
    };
    if is_x_column_readonly(ds) || r0 > r1 || r0 > max_row || s0 > s1 {
        return;
    }
    let r1 = r1.min(max_row);
    if r0 == r1 && s0 == s1 {
        intents.push_engine("table.setXCells", json!({ "sheet_id": ds.id.as_str(), "row": r0, "subcol": s0, "value": serde_json::Value::Null }));
        return;
    }
    intents.push_engine(
        "table.setXCells",
        json!({
            "sheet_id": ds.id.as_str(),
            "clear_range": {
                "row_start": r0,
                "row_end": r1,
                "subcol_start": s0,
                "subcol_end": s1,
            },
        }),
    );
}

pub(super) fn push_x_range_exclude_intent(ds: &DataSheet, r0: usize, r1: usize, s0: usize, s1: usize, intents: &mut PendingUiIntents) {
    let Some(max_row) = ds.archetype.row_count().checked_sub(1) else {
        return;
    };
    if r0 > r1 || r0 > max_row || s0 > s1 {
        return;
    }
    let r1 = r1.min(max_row);
    let was_ex = ds.archetype.x_or_time_cell(r0, s0).is_some_and(|c| c.excluded);
    if r0 == r1 && s0 == s1 {
        intents.push_engine("table.excludeCells", json!({ "sheet_id": ds.id.as_str(), "target": "x", "row": r0, "subcol": s0, "excluded": !was_ex }));
    } else {
        intents.push_engine(
            "table.excludeCells",
            json!({
                "sheet_id": ds.id.as_str(),
                "target": "x",
                "row_start": r0,
                "row_end": r1,
                "subcol_start": s0,
                "subcol_end": s1,
                "excluded": !was_ex
            }),
        );
    }
}

pub(super) fn clear_x_clipboard_cache(ui: &Ui) {
    ui.ctx().data_mut(|d| d.insert_temp::<Option<(String, Option<String>)>>(x_clipboard_cache_id(), None));
}

fn read_x_cached_clipboard_if_fresher(ui: &Ui, app: &UiApp) -> Option<String> {
    let cached = ui.ctx().data(|d| d.get_temp::<Option<(String, Option<String>)>>(x_clipboard_cache_id())).flatten()?;
    let (x_text, app_snapshot) = cached;
    if app.interaction.last_clipboard_text != app_snapshot {
        return None;
    }
    (!x_text.is_empty()).then_some(x_text)
}

/// Clipboard text for an X/Time paste. `None` when there is nothing to paste or the clipboard could
/// not be read; callers then hand the paste to the clipboard executor, which reports the failure.
pub(super) fn read_clipboard_text_for_x_paste(ui: &Ui, app: &UiApp) -> Option<String> {
    let status = app.read_clipboard_text().ok()?;
    if let Some(text) = status.text
        && status.available
        && !text.is_empty()
    {
        return Some(text);
    }
    if let Some(x_text) = read_x_cached_clipboard_if_fresher(ui, app) {
        return Some(x_text);
    }
    app.interaction.last_clipboard_text.clone().filter(|t| !t.is_empty())
}

pub(super) fn extract_multiline_or_tab_x_input(ui: &Ui, app: &UiApp) -> Option<String> {
    let direct = ui.input(|i| {
        i.events.iter().find_map(|ev| match ev {
            egui::Event::Paste(t) | egui::Event::Text(t) if t.contains('\n') || t.contains('\r') || t.contains('\t') => Some(t.clone()),
            _ => None,
        })
    });
    if direct.is_some() {
        return direct;
    }
    if pressed_key_event_modifiers(ui, Key::V).is_some_and(|m| !m.shift && !m.alt && (m.command || m.mac_cmd || m.ctrl))
        && let Some(clip) = read_clipboard_text_for_x_paste(ui, app)
        && (clip.contains('\n') || clip.contains('\r') || clip.contains('\t'))
    {
        return Some(clip);
    }
    None
}

pub(super) fn push_x_cell_text_paste_intents(
    _app: &UiApp,
    ds: &DataSheet,
    start_row: usize,
    start_subcol: usize,
    text: &str,
    intents: &mut PendingUiIntents,
) {
    if is_x_column_readonly(ds) || text.is_empty() {
        return;
    }
    intents.push(UiIntent::PasteXCellText { sheet_id: ds.id.clone(), x_row: start_row, x_subcol: start_subcol, text: text.to_owned() });
}

fn take_matching_intent(intents: &mut PendingUiIntents, pred: impl Fn(&UiIntent) -> bool) -> bool {
    if !intents.intents().iter().any(&pred) {
        return false;
    }
    let kept: Vec<UiIntent> = intents.intents().iter().filter(|it| !pred(it)).cloned().collect();
    intents.clear();
    for it in kept {
        intents.push(it);
    }
    true
}

fn handle_multi_clipboard_shortcuts(ui: &Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>) -> bool {
    let app = mctx.app;
    let ds = mctx.ds;
    let label_has_selection = crate::egui_shell::has_label_text_selection(ui.ctx());
    let has_workspace_copy = fstate.intents.intents().iter().any(|it| matches!(it, UiIntent::WorkspaceCopy { .. }));
    let edit_copy_combo = app.shortcuts.active_combo("edit.copy").unwrap_or("Cmd+C");
    let copy_key = !label_has_selection
        && ((ui.input(|i| i.events.iter().any(|ev| matches!(ev, egui::Event::Copy))) && edit_copy_combo == "Cmd+C")
            || pressed_shortcut_matches_combo(ui, edit_copy_combo));
    if !label_has_selection && (has_workspace_copy || copy_key) {
        if let Some((xr0, xr1, xs0, xs1)) = fstate.aux.selected_x_bounds() {
            let _ = take_matching_intent(fstate.intents, |it| matches!(it, UiIntent::WorkspaceCopy { .. }));
            let _ = copy_x_range_to_clipboard(ui, app, ds, xr0, xr1, xs0, xs1);
            return true;
        }
        clear_x_clipboard_cache(ui);
        if !has_workspace_copy {
            fstate.intents.push(UiIntent::GridCopySelection);
        }
        return true;
    }

    let has_grid_cut = fstate.intents.intents().iter().any(|it| matches!(it, UiIntent::GridCutSelection));
    let edit_cut_combo = app.shortcuts.active_combo("edit.cut").unwrap_or("Cmd+X");
    let cut_key = (ui.input(|i| i.events.iter().any(|ev| matches!(ev, egui::Event::Cut))) && edit_cut_combo == "Cmd+X")
        || pressed_shortcut_matches_combo(ui, edit_cut_combo);
    if has_grid_cut || cut_key {
        if let Some((xr0, xr1, xs0, xs1)) = fstate.aux.selected_x_bounds() {
            let _ = take_matching_intent(fstate.intents, |it| matches!(it, UiIntent::GridCutSelection));
            if copy_x_range_to_clipboard(ui, app, ds, xr0, xr1, xs0, xs1).is_ok() {
                push_x_range_clear_intents(ds, xr0, xr1, xs0, xs1, fstate.intents);
            }
            return true;
        }
        if ds.frozen {
            let _ = take_matching_intent(fstate.intents, |it| matches!(it, UiIntent::GridCutSelection));
            return true;
        }
        if let Some(active) = app.grid.active_cell_for_sheet(&ds.id)
            && let Some(reg) = linked_region_for_cell_subcol(ds, active.row, active.col, active.subcol)
        {
            let _ = take_matching_intent(fstate.intents, |it| matches!(it, UiIntent::GridCutSelection));
            open_link_popover(fstate.state, reg, mctx.locale);
            ui.ctx().request_repaint();
            return true;
        }
        clear_x_clipboard_cache(ui);
        if !has_grid_cut {
            fstate.intents.push(UiIntent::GridCutSelection);
        }
        return true;
    }

    let paste_event_text = ui.input(|i| {
        i.events.iter().find_map(|ev| match ev {
            egui::Event::Paste(t) if !t.is_empty() => Some(t.clone()),
            _ => None,
        })
    });
    let edit_paste_combo = app.shortcuts.active_combo("edit.paste").unwrap_or("Cmd+V");
    let paste_key = pressed_shortcut_matches_combo(ui, edit_paste_combo) || (paste_event_text.is_some() && edit_paste_combo == "Cmd+V");
    if paste_key {
        if let Some((xr0, _, xs0, _)) = fstate.aux.selected_x_bounds() {
            if let Some(clip) = paste_event_text.or_else(|| read_clipboard_text_for_x_paste(ui, app)) {
                push_x_cell_text_paste_intents(app, ds, xr0, xs0, &clip, fstate.intents);
            } else {
                fstate.intents.push(UiIntent::GridPasteFromClipboard { start_coord: None });
            }
            return true;
        }
        if ds.frozen {
            return true;
        }
        if app.grid.has_discontiguous_selection_for_sheet(&ds.id) {
            fstate.intents.push(UiIntent::GridPasteFromClipboard { start_coord: None });
            return true;
        }
        let Some(anchor) = app.grid.paste_anchor_for_sheet(&ds.id) else {
            fstate.intents.push(UiIntent::GridPasteFromClipboard { start_coord: None });
            return true;
        };
        if let Some(reg) = linked_region_for_cell_subcol(ds, anchor.row, anchor.col, anchor.subcol) {
            open_link_popover(fstate.state, reg, mctx.locale);
            ui.ctx().request_repaint();
            return true;
        }
        let x_fallback = paste_event_text.or_else(|| {
            // An unreadable clipboard counts as live too: the executor reads it again and reports the failure.
            let use_live = app.read_clipboard_text().map_or(true, |s| s.available && s.text.as_deref().is_some_and(|t| !t.is_empty()));
            if use_live { None } else { read_x_cached_clipboard_if_fresher(ui, app) }
        });
        if let Some(clip) = x_fallback {
            let paste_params = crate::grid_view::build_grid_paste_params(&ds.id, &clip, anchor, &app.locale_preset);
            fstate.intents.push_engine("table.paste", paste_params);
            return true;
        }
        fstate.intents.push(UiIntent::GridPasteFromClipboard { start_coord: Some(anchor) });
        return true;
    }
    false
}

/// Exact resolved data-grid selection distinguishing discontiguous `Cmd/Ctrl+Click` cells
/// from contiguous visual `(row, col, subcol)` spans decomposed into column-aligned sub-ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedGridSelection {
    Discontiguous(Vec<GridCellCoord>),
    Ranges(Vec<SheetCellRange>),
}

impl ResolvedGridSelection {
    /// Parameter naming exactly these cells in one `table.clearCells` / `table.excludeCells` call:
    /// `range` for a single block, otherwise `cells`.
    pub(crate) fn command_target(&self) -> (&'static str, serde_json::Value) {
        let cell_json = |row: usize, col: usize, subcol: usize| json!({ "row": row, "col": col, "subcol": subcol });
        let cells = match self {
            Self::Discontiguous(coords) => coords.iter().map(|c| cell_json(c.row, c.col, c.subcol)).collect(),
            Self::Ranges(ranges) => {
                if let [single] = ranges.as_slice() {
                    return ("range", json!(single));
                }
                let mut cells = Vec::new();
                for range in ranges {
                    for row in range.start.row..=range.end.row {
                        for col in range.start.col..=range.end.col {
                            cells.extend((range.start.subcol..=range.end.subcol).map(|subcol| cell_json(row, col, subcol)));
                        }
                    }
                }
                cells
            }
        };
        ("cells", serde_json::Value::Array(cells))
    }

    /// Returns `true` when `target` lies inside this resolved selection.
    #[must_use]
    pub fn contains_coord(&self, target: GridCellCoord) -> bool {
        match self {
            Self::Discontiguous(coords) => coords.contains(&target),
            Self::Ranges(ranges) => ranges.iter().any(|r| {
                target.row >= r.start.row
                    && target.row <= r.end.row
                    && target.col >= r.start.col
                    && target.col <= r.end.col
                    && target.subcol >= r.start.subcol
                    && target.subcol <= r.end.subcol
            }),
        }
    }

    /// Whether this selection is exactly one cell.
    pub(crate) fn is_single_cell(&self) -> bool {
        match self {
            Self::Discontiguous(coords) => coords.len() == 1,
            Self::Ranges(ranges) => matches!(ranges.as_slice(), [only] if only.start == only.end),
        }
    }

    /// Return the first representative cell coordinate in this selection.
    #[must_use]
    pub fn first_coord(&self) -> Option<CellCoord> {
        match self {
            Self::Discontiguous(coords) => coords.first().copied().map(CellCoord::from),
            Self::Ranges(ranges) => ranges.first().map(|r| r.start),
        }
    }

    /// Concise human-readable summary for the Trailing Studio Table Selection panel.
    #[must_use]
    pub fn summary_label(&self) -> String {
        match self {
            Self::Discontiguous(coords) => match coords.as_slice() {
                [] => String::from("No cells selected"),
                [only] => format!("Row {}  •  Col {}", only.row + 1, only.col + 1),
                many => format!("{} selected cells (discontiguous)", many.len()),
            },
            Self::Ranges(ranges) => {
                let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
                    return String::from("No cells selected");
                };
                format!("Rows {}..{}  •  Cols {}..{}", first.start.row + 1, last.end.row + 1, first.start.col + 1, last.end.col + 1)
            }
        }
    }
}

/// Decompose a visual contiguous selection `(a, b)` in flat `(col, subcol)` order into exact
/// column-aligned [`SheetCellRange`] blocks so engine `CellRangeInput::resolve()` never expands
/// or skips replicate subcolumns across column boundaries (`AUD-09-04`).
#[must_use]
pub fn selected_visual_subranges(ds: &DataSheet, a: GridCellCoord, b: GridCellCoord) -> Vec<SheetCellRange> {
    let row_count = ds.archetype.row_count();
    let col_count = ds.archetype.column_count();
    if row_count == 0 || col_count == 0 {
        return Vec::new();
    }
    let max_row = row_count - 1;
    let max_col = col_count - 1;
    let raw_r0 = a.row.min(b.row);
    if raw_r0 > max_row {
        return Vec::new();
    }
    let r0 = raw_r0;
    let r1 = a.row.max(b.row).min(max_row);
    let ((raw_c0, raw_s0), (raw_c1, raw_s1)) =
        if (a.col, a.subcol) <= (b.col, b.subcol) { ((a.col, a.subcol), (b.col, b.subcol)) } else { ((b.col, b.subcol), (a.col, a.subcol)) };
    if raw_c0 > max_col {
        return Vec::new();
    }
    let c0 = raw_c0;
    let c1 = raw_c1.min(max_col);
    let sub_count = |col: usize| data_set_subcolumn_count(&ds.archetype, col).max(1);
    if raw_c0 == raw_c1 && raw_s0 >= sub_count(c0) {
        return Vec::new();
    }
    let s0 = raw_s0.min(sub_count(c0) - 1);
    let s1 = if raw_c1 > max_col { sub_count(c1) - 1 } else { raw_s1.min(sub_count(c1) - 1) };

    if c0 == c1 {
        return vec![SheetCellRange::new(CellCoord::new(r0, c0, s0.min(s1)), CellCoord::new(r1, c0, s0.max(s1)))];
    }

    let c1_subs = sub_count(c1);
    if s0 == 0 && s1 + 1 == c1_subs && (c0..=c1).all(|col| sub_count(col) == c1_subs) {
        return vec![SheetCellRange::new(CellCoord::new(r0, c0, 0), CellCoord::new(r1, c1, s1))];
    }

    let mut out = Vec::new();
    let c0_last_sub = sub_count(c0) - 1;
    out.push(SheetCellRange::new(CellCoord::new(r0, c0, s0), CellCoord::new(r1, c0, c0_last_sub)));

    let mut run_col = c0 + 1;
    while run_col < c1 {
        let subs = sub_count(run_col);
        let mut run_end = run_col;
        while run_end + 1 < c1 && sub_count(run_end + 1) == subs {
            run_end += 1;
        }
        out.push(SheetCellRange::new(CellCoord::new(r0, run_col, 0), CellCoord::new(r1, run_end, subs - 1)));
        run_col = run_end + 1;
    }

    out.push(SheetCellRange::new(CellCoord::new(r0, c1, 0), CellCoord::new(r1, c1, s1)));
    out
}

/// Resolve the active grid selection on `ds` honoring discontiguous `app.grid.selected_coords`
/// and flat visual multi-subcolumn spans (`AUD-09-04`).
#[must_use]
pub fn resolve_grid_selection(app: &UiApp, ds: &DataSheet) -> Option<ResolvedGridSelection> {
    if !app.grid.selection_belongs_to(&ds.id) {
        return None;
    }
    let row_count = ds.archetype.row_count();
    let col_count = ds.archetype.column_count();
    if row_count == 0 || col_count == 0 {
        return None;
    }
    let block_ranges = app.grid.selected_ranges_for_sheet(&ds.id);
    if !block_ranges.is_empty() {
        let mut ranges = Vec::with_capacity(block_ranges.len());
        for &r in block_ranges {
            ranges.extend(selected_visual_subranges(ds, GridCellCoord::from(r.start), GridCellCoord::from(r.end)));
        }
        return (!ranges.is_empty()).then_some(ResolvedGridSelection::Ranges(ranges));
    }
    let sheet_coords = app.grid.selected_coords_for_sheet(&ds.id);
    if app.grid.has_discontiguous_selection_for_sheet(&ds.id) {
        let coords: Vec<GridCellCoord> = sheet_coords
            .iter()
            .copied()
            .filter(|c| c.row < row_count && c.col < col_count && c.subcol < data_set_subcolumn_count(&ds.archetype, c.col).max(1))
            .collect();
        return (!coords.is_empty()).then_some(ResolvedGridSelection::Discontiguous(coords));
    }
    let (a, b) = app.grid.selection_bounds_for_sheet(&ds.id)?;
    let ranges = selected_visual_subranges(ds, a, b);
    (!ranges.is_empty()).then_some(ResolvedGridSelection::Ranges(ranges))
}

fn range_overlaps_linked_region(range: SheetCellRange, reg: &curvebook_doc::LinkedDataRegion) -> bool {
    crate::grid_view::range_overlaps_linked_region(range, reg)
}

fn coord_in_linked_region(coord: GridCellCoord, reg: &curvebook_doc::LinkedDataRegion) -> bool {
    reg.owns_coord(CellCoord::from(coord))
}

/// O(regions) check for any linked region intersecting `selection` (`AUD-09-04`).
pub fn first_linked_region_in_selection<'a>(ds: &'a DataSheet, selection: &ResolvedGridSelection) -> Option<&'a curvebook_doc::LinkedDataRegion> {
    if ds.linked_regions.is_empty() {
        return None;
    }
    match selection {
        ResolvedGridSelection::Discontiguous(coords) => ds.linked_regions.iter().find(|reg| coords.iter().any(|&c| coord_in_linked_region(c, reg))),
        ResolvedGridSelection::Ranges(ranges) => {
            ds.linked_regions.iter().find(|reg| ranges.iter().any(|range| range_overlaps_linked_region(*range, reg)))
        }
    }
}

/// Emit an atomic `table.clearCells` intent (or `EngineCommandGroup`) for `selection` (`AUD-09-04`).
pub fn push_clear_selection_intent(ds: &DataSheet, selection: &ResolvedGridSelection, intents: &mut PendingUiIntents) {
    match selection {
        ResolvedGridSelection::Discontiguous(coords) => {
            let cells: Vec<serde_json::Value> = coords.iter().map(|c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol })).collect();
            intents.push_engine("table.clearCells", json!({ "sheet_id": ds.id.as_str(), "cells": cells }));
        }
        ResolvedGridSelection::Ranges(ranges) => match ranges.as_slice() {
            [] => {}
            [single] => intents.push_engine("table.clearCells", json!({ "sheet_id": ds.id.as_str(), "range": single })),
            many => {
                let commands =
                    many.iter().map(|range| (String::from("table.clearCells"), json!({ "sheet_id": ds.id.as_str(), "range": range }))).collect();
                intents.push(UiIntent::EngineCommandGroup { commands });
            }
        },
    }
}

/// Emit an atomic `table.excludeCells` intent (or `EngineCommandGroup`) for `selection` (`AUD-09-04`).
pub fn push_exclude_selection_intent(ds: &DataSheet, selection: &ResolvedGridSelection, excluded: bool, intents: &mut PendingUiIntents) {
    match selection {
        ResolvedGridSelection::Discontiguous(coords) => {
            let cells: Vec<serde_json::Value> = coords.iter().map(|c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol })).collect();
            intents.push_engine("table.excludeCells", json!({ "sheet_id": ds.id.as_str(), "cells": cells, "excluded": excluded }));
        }
        ResolvedGridSelection::Ranges(ranges) => match ranges.as_slice() {
            [] => {}
            [single] => intents.push_engine("table.excludeCells", json!({ "sheet_id": ds.id.as_str(), "range": single, "excluded": excluded })),
            many => {
                let commands = many
                    .iter()
                    .map(|range| (String::from("table.excludeCells"), json!({ "sheet_id": ds.id.as_str(), "range": range, "excluded": excluded })))
                    .collect();
                intents.push(UiIntent::EngineCommandGroup { commands });
            }
        },
    }
}

fn handle_multi_exclude_shortcut(ui: &Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>) -> bool {
    let Some(e_mods) = pressed_key_event_modifiers(ui, Key::E) else {
        return false;
    };
    if !(e_mods.command || e_mods.mac_cmd || e_mods.ctrl) {
        return false;
    }
    let app = mctx.app;
    let ds = mctx.ds;
    if ds.frozen {
        return true;
    }
    if let Some((xr0, xr1, xs0, xs1)) = fstate.aux.selected_x_bounds() {
        if e_mods.shift {
            fstate.intents.push_ui("ui.grid.excludeWithReason", json!({ "sheet_id": ds.id.as_str() }));
        } else {
            push_x_range_exclude_intent(ds, xr0, xr1, xs0, xs1, fstate.intents);
        }
        return true;
    }
    if let Some(sel) = resolve_grid_selection(app, ds) {
        if let Some(reg) = first_linked_region_in_selection(ds, &sel) {
            super::linked_regions::open_link_popover(fstate.state, reg, &app.locale);
            ui.ctx().request_repaint();
            return true;
        }
        if e_mods.shift {
            fstate.intents.push_ui("ui.grid.excludeWithReason", json!({ "sheet_id": ds.id.as_str() }));
        } else {
            let target_excluded = !sel.first_coord().and_then(|c| ds.archetype.data_cell(c)).is_some_and(|c| c.excluded);
            push_exclude_selection_intent(ds, &sel, target_excluded, fstate.intents);
        }
        return true;
    }
    false
}

fn handle_multi_clear_and_edit_shortcuts(ui: &Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>) -> bool {
    let app = mctx.app;
    let ds = mctx.ds;
    if ds.frozen {
        return false;
    }
    if pressed_key_event_modifiers(ui, Key::Delete).is_some() || pressed_key_event_modifiers(ui, Key::Backspace).is_some() {
        if let Some((xr0, xr1, xs0, xs1)) = fstate.aux.selected_x_bounds() {
            push_x_range_clear_intents(ds, xr0, xr1, xs0, xs1, fstate.intents);
            return true;
        }
        if let Some(sel) = resolve_grid_selection(app, ds) {
            if let Some(reg) = first_linked_region_in_selection(ds, &sel) {
                super::linked_regions::open_link_popover(fstate.state, reg, &app.locale);
                ui.ctx().request_repaint();
                return true;
            }
            push_clear_selection_intent(ds, &sel, fstate.intents);
            return true;
        }
    }
    if pressed_key_event_modifiers(ui, Key::F2).is_some() {
        if let Some((xr, xs)) = fstate.aux.selected_x_cell {
            if !is_x_column_readonly(ds) {
                let init = initial_edit_text_for_cell(ds.archetype.x_or_time_cell(xr, xs), &app.locale_preset);
                begin_inline_edit(ui, mctx, fstate, GridInlineEditTarget::XCell { row: xr, subcol: xs }, init);
            }
            return true;
        }
        if let Some(c) = app.grid.active_cell_for_sheet(&ds.id) {
            if matches!(&ds.archetype, TableArchetype::MultipleVariables(mv) if mv.variables.get(c.col).is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. })))
            {
                fstate.intents.push_ui("ui.table.openFormulaBar", json!({ "sheet_id": ds.id.as_str(), "col": c.col }));
                return true;
            }
            if let Some(reg) = linked_region_for_cell_subcol(ds, c.row, c.col, c.subcol) {
                super::linked_regions::open_link_popover(fstate.state, reg, &app.locale);
                ui.ctx().request_repaint();
                return true;
            }
            let init = initial_edit_text_for_cell(ds.archetype.data_cell(c.into()), &app.locale_preset);
            begin_inline_edit(ui, mctx, fstate, GridInlineEditTarget::Cell(c), init);
            return true;
        }
    }
    let mods = ui.input(|i| i.modifiers);
    if !(mods.command || mods.mac_cmd || mods.ctrl || mods.alt) {
        let typed: String = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|ev| match ev {
                    egui::Event::Text(t) if !t.is_empty() && !t.chars().all(char::is_control) => Some(t.as_str()),
                    egui::Event::Ime(egui::ImeEvent::Commit(t)) if !t.is_empty() => Some(t.as_str()),
                    _ => None,
                })
                .collect()
        });
        if !typed.is_empty() {
            ui.input_mut(|i| {
                i.events.retain(|ev| !matches!(ev, egui::Event::Text(_) | egui::Event::Ime(egui::ImeEvent::Commit(_))));
            });
            if let Some((xr, xs)) = fstate.aux.selected_x_cell {
                if !is_x_column_readonly(ds) {
                    begin_inline_edit(ui, mctx, fstate, GridInlineEditTarget::XCell { row: xr, subcol: xs }, typed);
                }
                return true;
            }
            if let Some(c) = app.grid.active_cell_for_sheet(&ds.id) {
                if let Some(reg) = linked_region_for_cell_subcol(ds, c.row, c.col, c.subcol) {
                    open_link_popover(fstate.state, reg, mctx.locale);
                    ui.ctx().request_repaint();
                    return true;
                }
                let is_calc = matches!(&ds.archetype, TableArchetype::MultipleVariables(mv) if mv.variables.get(c.col).is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. })));
                if !is_calc {
                    begin_inline_edit(ui, mctx, fstate, GridInlineEditTarget::Cell(c), typed);
                }
                return true;
            }
        }
    }
    false
}

/// Platform-appropriate column selection shortcut (`I2.5`, `I2.2`, `CB-162`):
/// `Ctrl+Space` on Windows/Linux, and `Ctrl+Alt+Space` on macOS (avoiding macOS-reserved
/// `Ctrl+Space` input switching, `Opt+Cmd+Space` Finder search, and `Cmd+Space` Spotlight).
#[must_use]
pub(crate) const fn is_column_select_space_for_os(is_macos: bool, ctrl: bool, command: bool, alt: bool, shift: bool) -> bool {
    if shift {
        return false;
    }
    if is_macos { ctrl && alt && !command } else { ctrl && !alt }
}

fn pressed_shortcut_matches_combo(ui: &Ui, combo: &str) -> bool {
    let trimmed = combo.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut want_cmd = false;
    let mut want_ctrl = false;
    let mut want_alt = false;
    let mut want_shift = false;
    let mut key_tok: Option<&str> = None;
    for tok in trimmed.split('+') {
        match tok {
            "Cmd" => want_cmd = true,
            "Ctrl" => want_ctrl = true,
            "Alt" => want_alt = true,
            "Shift" => want_shift = true,
            other => key_tok = Some(other),
        }
    }
    let Some(target) = key_tok.and_then(|tok| crate::egui_shell::inspect_bridge::parse_egui_key(tok).or_else(|| Key::from_name(tok))) else {
        return false;
    };
    let Some(m) = pressed_key_event_modifiers(ui, target) else {
        return false;
    };
    let is_macos = cfg!(target_os = "macos");
    let cmd_ok = if want_cmd {
        (m.command || m.mac_cmd) && (!is_macos || want_ctrl || !m.ctrl)
    } else if want_ctrl {
        true
    } else {
        !m.command && !m.mac_cmd
    };
    let ctrl_ok = if want_ctrl {
        m.ctrl && (!is_macos || !m.mac_cmd || want_cmd)
    } else if want_cmd {
        true
    } else {
        !m.ctrl
    };
    cmd_ok && ctrl_ok && m.alt == want_alt && m.shift == want_shift
}

pub(super) fn handle_multi_keyboard_shortcuts(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>) {
    if !mctx.pane_focused {
        return;
    }
    let app = mctx.app;
    let ds = mctx.ds;
    let geom = mctx.geom;
    if fstate.state.inline_edit.is_some() || ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    if app.grid.selection_sheet_id().is_some_and(|sid| sid != &ds.id) && fstate.aux.selected_x_cell.is_none() {
        return;
    }
    let active_for_sheet = app.grid.active_cell_for_sheet(&ds.id);
    if !is_grid_focus_active(ui, app, &ds.id) && fstate.aux.selected_x_cell.is_none() && active_for_sheet.is_none() {
        return;
    }
    if handle_multi_exclude_shortcut(ui, mctx, fstate) || handle_multi_clipboard_shortcuts(ui, mctx, fstate) {
        return;
    }
    if handle_multi_clear_and_edit_shortcuts(ui, mctx, fstate) {
        return;
    }

    // I2.5 / CB-162: Select All (`Cmd+A`), row selection (`table.selectRow` / `ui.select.row`, default `Shift+Space`),
    // and column selection (`table.selectCol` / `ui.select.column`).
    if geom.row_count > 0 && geom.total_flat_cols > 0 {
        let select_all_combo = app.shortcuts.active_combo("ui.select.all").filter(|s| !s.is_empty()).unwrap_or("Cmd+A");
        if pressed_shortcut_matches_combo(ui, select_all_combo) {
            fstate.aux.clear_x_selection();
            fstate.intents.push_ui("ui.select.all", json!({ "sheet_id": ds.id.as_str() }));
            ui.ctx().request_repaint();
            return;
        }
        let row_combo = app
            .shortcuts
            .active_combo("ui.select.row")
            .filter(|s| !s.is_empty())
            .or_else(|| app.shortcuts.active_combo("table.selectRow"))
            .unwrap_or("Shift+Space");
        let col_default = if cfg!(target_os = "macos") { "Ctrl+Alt+Space" } else { "Ctrl+Space" };
        let col_combo = app
            .shortcuts
            .active_combo("ui.select.column")
            .filter(|s| !s.is_empty())
            .or_else(|| app.shortcuts.active_combo("table.selectCol"))
            .unwrap_or(col_default);
        let row_triggered = pressed_shortcut_matches_combo(ui, row_combo);
        let col_triggered = !row_triggered
            && (pressed_shortcut_matches_combo(ui, col_combo)
                || (col_combo == col_default
                    && pressed_key_event_modifiers(ui, Key::Space)
                        .is_some_and(|km| is_column_select_space_for_os(cfg!(target_os = "macos"), km.ctrl, km.command, km.alt, km.shift))));
        if row_triggered {
            let cur_row = fstate.aux.selected_x_cell.map(|(r, _)| r).or_else(|| active_for_sheet.map(|c| c.row)).unwrap_or(0);
            let data_cols = geom.total_flat_cols.saturating_sub(geom.x_subcols);
            if data_cols > 0
                && let Some((c0, s0)) = geom.flat_data_to_coord(0)
                && let Some((c1, s1)) = geom.flat_data_to_coord(data_cols - 1)
            {
                fstate.aux.clear_x_selection();
                fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord: GridCellCoord::new(cur_row, c0, s0) });
                fstate.intents.push(UiIntent::ExtendGridSelection { sheet_id: Some(ds.id.clone()), coord: GridCellCoord::new(cur_row, c1, s1) });
                ui.ctx().request_repaint();
                return;
            }
        } else if col_triggered {
            let last_row = geom.row_count - 1;
            if let Some((_, xs)) = fstate.aux.selected_x_cell {
                fstate.aux.set_single_x((0, xs));
                fstate.aux.extend_x_selection((last_row, xs));
                push_select_x_range_if_needed(app, &ds.id, (0, xs), (last_row, xs), fstate.intents);
                ui.ctx().request_repaint();
                return;
            } else if let Some(c) = active_for_sheet {
                fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord: GridCellCoord::new(0, c.col, c.subcol) });
                fstate
                    .intents
                    .push(UiIntent::ExtendGridSelection { sheet_id: Some(ds.id.clone()), coord: GridCellCoord::new(last_row, c.col, c.subcol) });
                ui.ctx().request_repaint();
                return;
            }
        }
    }

    for (key, dx, dy, dir) in [
        (Key::ArrowLeft, -1_isize, 0_isize, MoveDirection::Left),
        (Key::ArrowRight, 1, 0, MoveDirection::Right),
        (Key::ArrowUp, 0, -1, MoveDirection::Up),
        (Key::ArrowDown, 0, 1, MoveDirection::Down),
    ] {
        if let Some(km) = pressed_key_event_modifiers(ui, key) {
            if geom.row_count == 0 || geom.total_flat_cols == 0 {
                return;
            }
            let cur_row = fstate.aux.selected_x_cell.map(|(r, _)| r).or_else(|| active_for_sheet.map(|c| c.row)).unwrap_or(0);
            let cur_flat = match (fstate.aux.selected_x_cell, active_for_sheet) {
                (Some((_, xs)), _) => xs,
                (None, Some(c)) => geom.coord_to_flat_all(false, c.col, c.subcol),
                (None, None) => 0,
            };
            let jump = km.command || km.mac_cmd || km.ctrl;
            let (next_row, next_flat) = if jump {
                if cur_flat >= geom.x_subcols && geom.total_data_flat_cols > 0 {
                    let data_flat = cur_flat - geom.x_subcols;
                    let (jr, jf) = jump_boundary_step(ds, cur_row.min(geom.row_count - 1), data_flat, geom.row_count, geom.total_data_flat_cols, dir);
                    (jr, jf + geom.x_subcols)
                } else {
                    jump_x_boundary_step(ds, geom, cur_row.min(geom.row_count - 1), cur_flat.min(geom.total_flat_cols - 1), dir)
                }
            } else {
                (
                    cur_row.saturating_add_signed(dy).min(geom.row_count.saturating_sub(1)),
                    cur_flat.saturating_add_signed(dx).min(geom.total_flat_cols.saturating_sub(1)),
                )
            };
            if next_flat < geom.x_subcols {
                if km.shift {
                    fstate.aux.extend_x_selection((next_row, next_flat));
                } else {
                    fstate.aux.set_single_x((next_row, next_flat));
                }
                let anchor = fstate.aux.selected_x_anchor.unwrap_or((next_row, next_flat));
                push_select_x_range_if_needed(app, &ds.id, anchor, (next_row, next_flat), fstate.intents);
                ui.ctx().request_repaint();
            } else if let Some((nc, ns)) = geom.flat_data_to_coord(next_flat - geom.x_subcols) {
                fstate.aux.clear_x_selection();
                let coord = GridCellCoord::new(next_row, nc, ns);
                if km.shift {
                    fstate.intents.push(UiIntent::ExtendGridSelection { sheet_id: Some(ds.id.clone()), coord });
                } else {
                    fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord });
                }
                if jump {
                    fstate.state.scroll_to_cell(next_row, nc, ns);
                }
                ui.ctx().request_repaint();
            }
            return;
        }
    }

    if let Some(km) = pressed_key_event_modifiers(ui, Key::Enter) {
        if geom.row_count == 0 {
            return;
        }
        let dy: isize = if km.shift { -1 } else { 1 };
        if let Some((xr, xs)) = fstate.aux.selected_x_cell {
            let next_row = xr.saturating_add_signed(dy).min(geom.row_count - 1);
            fstate.aux.set_single_x((next_row, xs));
            push_select_x_if_needed(app, &ds.id, next_row, xs, fstate.intents);
            ui.ctx().request_repaint();
        } else if let Some(c) = active_for_sheet {
            let next_row = c.row.saturating_add_signed(dy).min(geom.row_count - 1);
            fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord: GridCellCoord::new(next_row, c.col, c.subcol) });
            ui.ctx().request_repaint();
        }
        return;
    }

    if let Some(km) = pressed_key_event_modifiers(ui, Key::Tab) {
        let (is_x, nc_opt, x_opt) = step_cell_horiz(geom, active_for_sheet, fstate.aux.selected_x_cell, km.shift);
        if is_x {
            if let Some((xr, xs)) = x_opt {
                fstate.aux.set_single_x((xr, xs));
                push_select_x_if_needed(app, &ds.id, xr, xs, fstate.intents);
            }
            ui.ctx().request_repaint();
        } else if let Some(nc) = nc_opt {
            fstate.aux.clear_x_selection();
            fstate.intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord: nc });
            ui.ctx().request_repaint();
        }
    }
}

pub(super) fn step_cell_horiz(
    geom: &MultiGridGeom,
    active_y: Option<GridCellCoord>,
    active_x: Option<(usize, usize)>,
    backward: bool,
) -> (bool, Option<GridCellCoord>, Option<(usize, usize)>) {
    if geom.total_flat_cols == 0 || geom.row_count == 0 {
        return (false, None, None);
    }
    let row = active_x.map(|(r, _)| r).or_else(|| active_y.map(|c| c.row)).unwrap_or(0);
    let cur = match (active_x, active_y) {
        (Some((_, xs)), _) => xs,
        (None, Some(c)) => geom.coord_to_flat_all(false, c.col, c.subcol),
        (None, None) => 0,
    };
    let next = if backward { cur.saturating_sub(1) } else { (cur + 1).min(geom.total_flat_cols - 1) };
    if next < geom.x_subcols {
        (true, None, Some((row, next)))
    } else {
        (false, geom.flat_data_to_coord(next - geom.x_subcols).map(|(c, s)| GridCellCoord::new(row, c, s)), None)
    }
}

fn jump_x_boundary_step(ds: &DataSheet, geom: &MultiGridGeom, row: usize, flat: usize, dir: MoveDirection) -> (usize, usize) {
    let step = |r: usize, f: usize| -> Option<(usize, usize)> {
        match dir {
            MoveDirection::Up => (r > 0).then(|| (r - 1, f)),
            MoveDirection::Down => (r + 1 < geom.row_count).then(|| (r + 1, f)),
            MoveDirection::Left => (f > 0).then(|| (r, f - 1)),
            MoveDirection::Right => (f + 1 < geom.total_flat_cols).then(|| (r, f + 1)),
        }
    };
    let is_filled = |r: usize, f: usize| -> bool {
        if f < geom.x_subcols {
            crate::grid_view::effective_x_or_time_cell(&ds.archetype, r, f).is_some_and(|c| !c.is_empty())
        } else {
            geom.flat_data_to_coord(f - geom.x_subcols).and_then(|(c, s)| ds.cell(CellCoord::new(r, c, s))).is_some_and(|c| !c.is_empty())
        }
    };
    let Some((mut cur_r, mut cur_f)) = step(row, flat) else {
        return (row, flat);
    };
    if is_filled(row, flat) && is_filled(cur_r, cur_f) {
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
