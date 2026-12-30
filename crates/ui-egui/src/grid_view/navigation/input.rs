//! Boundary-aware navigation steps, X-cell typing/pasting, and keyboard/text dispatch.

use curvebook_doc::{CellCoord, DataSheet, SheetCellRange, SheetId, TableArchetype, XColumnMode};
use curvebook_tools::GridCellCoord;
use serde_json::{Value, json};

use super::super::GridViewState;
use super::super::formatting::{cell_existing_text, parse_grid_scalar_value, parse_x_cell_widget_id};
use super::coords::{data_set_subcolumn_count, resolve_flat_coord};
use super::{GridClipboardTarget, MoveDirection};

// ============================================================================
// Boundary-Aware Range Navigation Helpers
// ============================================================================

pub(super) fn single_step(row: usize, flat_col: usize, total_rows: usize, total_flat: usize, dir: MoveDirection) -> (usize, usize) {
    match dir {
        MoveDirection::Up => (row.saturating_sub(1), flat_col),
        MoveDirection::Down => ((row + 1).min(total_rows.saturating_sub(1)), flat_col),
        MoveDirection::Left => (row, flat_col.saturating_sub(1)),
        MoveDirection::Right => (row, (flat_col + 1).min(total_flat.saturating_sub(1))),
    }
}

pub(crate) fn jump_boundary_step(
    sheet: &DataSheet,
    row: usize,
    flat_col: usize,
    total_rows: usize,
    total_flat: usize,
    dir: MoveDirection,
) -> (usize, usize) {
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

pub(in crate::grid_view) fn grid_disabled_err(reason: impl Into<String>) -> curvebook_engine::EngineError {
    let msg = reason.into();
    curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::Conflict, msg.clone())
        .with_remediation("Satisfy the control precondition or select a compatible mode/sheet first.")
        .with_details(json!({ "disabled": true, "disabled_reason": msg }))
}

/// Input parameters for [`apply_type_text_to_x_cell`].
pub(crate) struct TypeTextXCellInput<'a> {
    pub(crate) sheet_id: &'a SheetId,
    pub(crate) wid: Option<&'a str>,
    pub(crate) x_row: usize,
    pub(crate) x_subcol: usize,
    pub(crate) text: &'a str,
    pub(crate) clear_existing: bool,
    pub(crate) commit_enter: bool,
}

/// Engine commands, in order, that paste multi-line or multi-column text at an X/Time cell.
#[derive(Debug, Clone, PartialEq)]
pub struct XPastePlan {
    /// Commands to run as one undo step; the last one is always `table.setXCells`.
    pub commands: Vec<(&'static str, Value)>,
    /// Whether columns to the right of X spill into the Y data sets.
    pub multi_col_spill: bool,
}

/// Plan a paste of `text` with its top-left token at X/Time cell `(x_row, x_subcol)` of `ds`:
/// add the rows the X values need, spill further columns into Y, then write the X values.
///
/// # Errors
/// Returns an error when the text is larger than 16 MiB or would reach past `MAX_ROWS`.
pub fn plan_x_column_paste(
    ds: &DataSheet,
    x_row: usize,
    x_subcol: usize,
    text: &str,
    preset: &crate::i18n::LocalePreset,
) -> Result<XPastePlan, curvebook_engine::EngineError> {
    const MAX_X_PASTE_BYTES: usize = 16 * 1024 * 1024;
    let too_large = |msg: String| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::BadInput, msg);
    if text.len() > MAX_X_PASTE_BYTES {
        return Err(too_large(format!("X-column paste payload ({} bytes) exceeds maximum allowed size ({MAX_X_PASTE_BYTES} bytes)", text.len())));
    }
    let reached_row = x_row.saturating_add(text.lines().count());
    if reached_row > curvebook_doc::MAX_ROWS {
        return Err(too_large(format!("X-column paste would reach row {reached_row} exceeding MAX_ROWS ({})", curvebook_doc::MAX_ROWS)));
    }
    let x_subcol_count = match &ds.archetype {
        TableArchetype::Xy(xy) => xy.x_cells.first().map_or(1, Vec::len).max(1),
        _ => 1,
    };
    let avail_x_cols = x_subcol_count.saturating_sub(x_subcol);
    let mut x_values: Vec<(usize, usize, Value)> = Vec::new();
    let mut y_lines = Vec::new();
    let mut multi_col_spill = false;
    for (dr, line) in text.lines().enumerate() {
        let mut tokens = line.split('\t');
        for (dc, token) in tokens.by_ref().take(avail_x_cols).enumerate() {
            x_values.push((x_row + dr, x_subcol + dc, parse_grid_scalar_value(token, preset)));
        }
        let rest: Vec<&str> = tokens.collect();
        multi_col_spill |= !rest.is_empty();
        y_lines.push(rest.join("\t"));
    }

    let sheet_id = ds.id.as_str();
    let decimal_separator = if preset.decimal_separator == ',' { "," } else { "." };
    let mut commands = Vec::new();
    let row_count = ds.archetype.row_count();
    let rows_needed = x_values.iter().filter(|(_, _, value)| !value.is_null()).map(|(row, _, _)| row + 1).max().unwrap_or(0);
    if rows_needed > row_count {
        commands.push(("table.insertRows", json!({ "sheet_id": sheet_id, "count": rows_needed - row_count })));
    }
    if multi_col_spill {
        commands.push((
            "table.paste",
            json!({
                "sheet_id": sheet_id,
                "text": y_lines.join("\n"),
                "start_row": x_row,
                "start_col": 0,
                "start_subcol": 0,
                "delimiter": "\t",
                "decimal_separator": decimal_separator,
            }),
        ));
    }
    // Blank X values below the last row have nothing to clear.
    let rows_available = row_count.max(rows_needed);
    let edits: Vec<Value> = x_values
        .into_iter()
        .filter(|(row, _, _)| *row < rows_available)
        .map(|(row, subcol, value)| json!({ "row": row, "subcol": subcol, "value": value, "decimal_separator": decimal_separator }))
        .collect();
    commands.push(if edits.is_empty() {
        ("table.setXCells", json!({ "sheet_id": sheet_id, "start_row": x_row, "subcol": x_subcol, "values": [] }))
    } else {
        ("table.setXCells", json!({ "sheet_id": sheet_id, "edits": edits }))
    });
    Ok(XPastePlan { commands, multi_col_spill })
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
    apply_type_text_to_x_cell(app, TypeTextXCellInput { sheet_id, wid: None, x_row, x_subcol, text, clear_existing: true, commit_enter: false })
}

pub(crate) fn apply_type_text_to_x_cell(app: &mut crate::UiApp, input: TypeTextXCellInput<'_>) -> Result<Value, curvebook_engine::EngineError> {
    let TypeTextXCellInput { sheet_id, wid, x_row, x_subcol, text, clear_existing, commit_enter } = input;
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
        let Some(ds) = app.document().data_sheet(sheet_id) else {
            return Err(curvebook_engine::EngineError::with_code(
                curvebook_doc::ErrorCode::NotFound,
                format!("data sheet `{}` not found", sheet_id.as_str()),
            ));
        };
        let XPastePlan { commands, multi_col_spill } = plan_x_column_paste(ds, x_row, x_subcol, text, &app.locale_preset)?;
        let payload = app.execute_atomic_group(|app| {
            let mut payload = Value::Null;
            for (command_id, params) in commands {
                payload = app.execute_command(command_id, params)?.payload;
            }
            Ok::<_, curvebook_engine::EngineError>(payload)
        })?;
        app.grid.select_x_cell_for_sheet(sheet_id, x_row, x_subcol);
        app.shell.grid.refresh_selection_stats(app.session.document());
        return Ok(json!({
            "pasted": true,
            "x_col": true,
            "multi_col_spill": multi_col_spill,
            "sheet_id": sheet_id.as_str(),
            "row": x_row,
            "subcol": x_subcol,
            "payload": payload,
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
    app.shell.grid.refresh_selection_stats(app.session.document());
    Ok(json!({
        "sheet_id": sheet_id.as_str(),
        "x_col": true,
        "row": x_row,
        "subcol": x_subcol,
        "value": scalar,
        "mutated": out.mutated,
    }))
}

/// Return the [`curvebook_doc::LinkedDataRegion`] containing any owned subcolumn of domain cell `(row, col)`.
#[must_use]
pub fn linked_region_for_cell(ds: &DataSheet, row: usize, col: usize) -> Option<&curvebook_doc::LinkedDataRegion> {
    let subs = data_set_subcolumn_count(&ds.archetype, col).max(1);
    ds.linked_regions.iter().rev().find(|region| (0..subs).any(|sub| region.owns_coord(CellCoord::new(row, col, sub))))
}

/// Return the [`curvebook_doc::LinkedDataRegion`] containing domain cell `(row, col, subcol)`, if owned (`CB-164`).
#[must_use]
pub fn linked_region_for_cell_subcol(ds: &DataSheet, row: usize, col: usize, subcol: usize) -> Option<&curvebook_doc::LinkedDataRegion> {
    ds.linked_regions.iter().rev().find(|region| region.owns_coord(CellCoord::new(row, col, subcol)))
}

/// Resolve the visible data sheet targeted by keyboard navigation, clear, or direct typing (`F34`).
fn resolve_target_data_sheet_id(app: &crate::UiApp) -> Option<curvebook_doc::SheetId> {
    let doc = app.document();
    let candidate = if app.split.enabled {
        let (prim, sec) = app.split.resolve_pane_sheets(doc);
        let focused = app.focus_widget_id.as_deref().unwrap_or("");
        let sec_focused = focused.starts_with("secondary.")
            || focused.starts_with("result.sec.")
            || app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
        let use_sec = sec_focused || (prim.as_ref() != doc.active_sheet_id.as_ref() && sec.as_ref() == doc.active_sheet_id.as_ref());
        if use_sec { sec } else { prim }
    } else {
        doc.active_sheet_id.clone()
    };
    candidate.filter(|id| doc.data_sheet(id).is_some())
}

/// Block direct typing when the active grid cell sits inside a frozen sheet or [`curvebook_doc::LinkedDataRegion`].
#[must_use]
pub fn handle_grid_text_input(app: &crate::UiApp, text: &str) -> crate::interaction::UiEventOutcome {
    if text.is_empty() {
        return crate::interaction::UiEventOutcome::default();
    }
    let Some(target_id) = resolve_target_data_sheet_id(app) else {
        return crate::interaction::UiEventOutcome::default();
    };
    let Some(ds) = app.document().data_sheet(&target_id) else {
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
        GridClipboardTarget::Ranges(ranges) => {
            if ranges.iter().any(|range| first_overlapping_linked_cell(ds, *range)) {
                return ClearSelectionPlan::LinkBlocked;
            }
        }
        GridClipboardTarget::Cells(coords) => {
            if coords.iter().any(|coord| linked_region_for_cell_subcol(ds, coord.row, coord.col, coord.subcol).is_some()) {
                return ClearSelectionPlan::LinkBlocked;
            }
        }
        GridClipboardTarget::WholeSheetFallback | GridClipboardTarget::XCell { .. } | GridClipboardTarget::XRange { .. } => {
            return ClearSelectionPlan::NothingToClear;
        }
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
            grid.refresh_selection_stats_for_sheet(ds);
        } else if backward && before.row > 0 {
            let last_col = total_cols.saturating_sub(1);
            let last_sub = data_set_subcolumn_count(&ds.archetype, last_col).saturating_sub(1);
            grid.select_single_for_sheet(&ds.id, GridCellCoord::new(before.row - 1, last_col, last_sub));
            grid.refresh_selection_stats_for_sheet(ds);
        }
    }
}

fn apply_grid_nav_event(app: &mut crate::UiApp, event: GridNavEvent) -> Result<crate::interaction::UiEventOutcome, String> {
    let mut outcome = crate::interaction::UiEventOutcome { handled: true, action: String::from("grid_core.nav"), ..Default::default() };
    let Some(target_id) = resolve_target_data_sheet_id(app) else {
        return Ok(crate::interaction::UiEventOutcome::default());
    };

    if matches!(event, GridNavEvent::ClearSelection) {
        // An active X/Time cell is cleared through the same path as `ui.table.clear` (`CB-1026`, `F34`).
        let x_active = app.grid.active_x_cell_for_sheet(&target_id).is_some();
        if x_active {
            let payload = crate::control_io::ui_commands::table_and_graph::dispatch_ui_table_clear(
                app,
                &serde_json::json!({ "sheet_id": target_id.as_str() }),
            )?;
            outcome.action = String::from("grid_core.clear_selection");
            outcome.command_result = Some(payload);
            app.shell.grid.refresh_selection_stats(app.session.document());
            return Ok(outcome);
        }
        let prepared = {
            let doc = app.session.document();
            let Some(ds) = doc.data_sheet(&target_id) else {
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
        app.shell.grid.refresh_selection_stats(app.session.document());
        return Ok(outcome);
    }

    // Borrow `app.session` and `&mut app.grid` as disjoint fields so 1M-cell navigation never clones `DataSheet` or `ProjectDocument`.
    {
        let doc = app.session.document();
        let Some(ds) = doc.data_sheet(&target_id) else {
            return Ok(crate::interaction::UiEventOutcome::default());
        };
        match event {
            GridNavEvent::Arrow { dir, extend, jump } => {
                app.shell.grid.navigate(ds, dir, extend, jump);
                let cur = app.grid.active_cell_for_sheet(&ds.id).unwrap_or_default();
                if extend {
                    app.shell.grid.extend_shift_range(ds, cur);
                } else {
                    app.shell.grid.select_single_for_sheet(&ds.id, cur);
                }
                outcome.action = format!("grid_core.arrow:{dir:?}:extend={extend}:jump={jump}->({},{},{})", cur.row, cur.col, cur.subcol);
            }
            GridNavEvent::Tab { backward } => {
                step_tab_cell(&mut app.shell.grid, ds, backward);
                let cur = app.grid.active_cell_for_sheet(&ds.id).unwrap_or_default();
                app.shell.grid.select_single_for_sheet(&ds.id, cur);
                outcome.action = format!("grid_core.tab:backward={backward}->({},{},{})", cur.row, cur.col, cur.subcol);
            }
            GridNavEvent::Enter { backward } => {
                let dir = if backward { MoveDirection::Up } else { MoveDirection::Down };
                app.shell.grid.navigate(ds, dir, false, false);
                let cur = app.grid.active_cell_for_sheet(&ds.id).unwrap_or_default();
                app.shell.grid.select_single_for_sheet(&ds.id, cur);
                outcome.action = format!("grid_core.enter:backward={backward}->({},{},{})", cur.row, cur.col, cur.subcol);
            }
            GridNavEvent::ClearSelection => {}
        }
        app.shell.grid.refresh_selection_stats(doc);
    }

    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{DataSheet, ProjectDocument, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_engine::Session;

    #[test]
    fn cb773_apply_type_text_to_x_cell_rejects_rows_exceeding_max_rows_before_alloc() {
        let mut doc = ProjectDocument::new("X Paste Cap").unwrap();
        let xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
        doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).unwrap()).unwrap();
        let mut app = crate::UiApp::from_session(Session::from_document(doc));
        let sheet_id = SheetId::new("xy-1");
        let err = apply_type_text_to_x_cell(
            &mut app,
            TypeTextXCellInput {
                sheet_id: &sheet_id,
                wid: None,
                x_row: curvebook_doc::MAX_ROWS - 1,
                x_subcol: 0,
                text: "1\n2\n3",
                clear_existing: false,
                commit_enter: false,
            },
        );
        assert!(err.is_err(), "multi-line X paste exceeding MAX_ROWS must fail before allocating");
    }

    fn paste_into_x(app: &mut crate::UiApp, x_row: usize, text: &str) {
        let sheet_id = SheetId::new("xy-1");
        apply_type_text_to_x_cell(
            app,
            TypeTextXCellInput { sheet_id: &sheet_id, wid: None, x_row, x_subcol: 0, text, clear_existing: true, commit_enter: false },
        )
        .expect("paste into X");
    }

    fn xy_app(rows: usize) -> crate::UiApp {
        let mut doc = ProjectDocument::new("X Paste").unwrap();
        doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, rows).unwrap())).unwrap()).unwrap();
        crate::UiApp::from_session(Session::from_document(doc))
    }

    fn x_values(app: &crate::UiApp) -> Vec<Option<f64>> {
        let ds = app.document().data_sheet(&SheetId::new("xy-1")).unwrap();
        (0..ds.archetype.row_count()).map(|r| ds.x_or_time_cell(r, 0).and_then(curvebook_doc::Cell::active_number)).collect()
    }

    #[test]
    fn x_only_paste_longer_than_the_table_adds_rows() {
        let mut app = xy_app(4);
        paste_into_x(&mut app, 0, "1\n2\n3\n4\n5\n");
        assert_eq!(x_values(&app), (1..=5).map(|v| Some(f64::from(v))).collect::<Vec<_>>());
        app.execute_command("edit.undo", serde_json::json!({})).unwrap();
        assert_eq!(x_values(&app), vec![None; 4], "one undo removes the whole paste");
    }

    #[test]
    fn x_and_y_paste_longer_than_the_table_adds_rows() {
        let mut app = xy_app(2);
        paste_into_x(&mut app, 1, "1\t10\n2\t20\n3\t30");
        assert_eq!(x_values(&app), vec![None, Some(1.0), Some(2.0), Some(3.0)]);
        let ds = app.document().data_sheet(&SheetId::new("xy-1")).unwrap();
        assert_eq!(ds.cell(CellCoord::new(3, 0, 0)).and_then(curvebook_doc::Cell::active_number), Some(30.0));
    }
}
