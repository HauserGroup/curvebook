//! Front-end UI command dispatcher and top-level command routing.

mod dialog_params;
mod sheet_dialogs;
pub(crate) mod table_and_graph;
mod text_and_analyze;
mod view_toggles;

use curvebook_doc::ErrorCode;
use curvebook_engine::EngineError;
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::error::UiError;

use super::dispatch::dispatch_gui_action;
use super::params::{opt_bool_param, opt_non_empty_str_param, reject_unknown_keys, require_params_object_or_null, resolve_sheet_id_param};
use super::{ControlCallError, map_ui_err};

#[cfg(test)]
pub(super) use sheet_dialogs::dispatch_ui_edit_params_open;
pub(super) use sheet_dialogs::{active_dialog_name, lookup_sheet_dialog};
pub(crate) use text_and_analyze::{SelectedTextToolbarState, selected_text_toolbar_state, selected_text_toolbar_state_with_views};
pub(super) use view_toggles::{active_pane_name, physical_unit_name, theme_mode_name};
pub(crate) use view_toggles::{
    apply_row_titles_collapsed, collect_downstream_sheets_in_nav_order, open_graph_inspector_direct, resolve_source_sheet_for,
};

type UiCommandHandler = fn(&mut UiApp, &Value) -> Result<Value, ControlCallError>;

const SHEET_ID_KEYS: &[&str] = &["sheet_id", "sheetId"];
const TEXT_TARGET_KEYS: &[&str] = &["sheet_id", "sheetId", "annotation_index", "item_index", "panel_index"];
const TABLE_CLEAR_KEYS: &[&str] = &[
    "sheet_id",
    "sheetId",
    "cells",
    "all",
    "clear_x",
    "range",
    "row",
    "col",
    "subcol",
    "coord",
    "row_start",
    "row_end",
    "col_start",
    "col_end",
    "subcol_start",
    "subcol_end",
    "unlink",
    "region_id",
];

pub(super) fn lookup_ui_command_handler(command_id: &str) -> Option<(Option<&'static [&'static str]>, UiCommandHandler)> {
    match command_id {
        "ui.sheet.find" => Some((Some(SHEET_ID_KEYS), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_sheet_find(app, p)))),
        "ui.editParams.open" => {
            Some((Some(&["result_sheet_id", "sheet_id", "sheetId", "tab"]), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_edit_params_open(app, p))))
        }
        "ui.formatPoints.open" => Some((Some(&["sheet_id", "sheetId", "graph_id", "graph_sheet_id", "points"]), |app, p| {
            map_ui_err(sheet_dialogs::dispatch_ui_format_points_open(app, p))
        })),
        "ui.clonePipeline.open" => Some((Some(SHEET_ID_KEYS), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_clone_pipeline_open(app, p)))),
        "ui.screenshot" => Some((None, |app, p| dispatch_gui_action(app, "ui.screenshot", p.clone()).map_err(ControlCallError::from))),
        "ui.event.dispatch" => Some((None, view_toggles::dispatch_ui_event_cmd)),
        "ui.split.toggle" => Some((Some(&["preset", "enabled", "ratio", "auto_pin_graph", "primary_sheet_id", "secondary_sheet_id"]), |app, p| {
            map_ui_err(view_toggles::dispatch_ui_split_toggle(app, p))
        })),
        "ui.brush.point" => Some((Some(&["sheet_id", "sheetId", "row", "col", "subcol", "clear"]), view_toggles::dispatch_ui_brush_point)),
        "ui.result.copyMethodsReport" => Some((
            Some(&["result_sheet_id", "sheet_id", "sheetId", "format", "scope", "skip_os_clipboard"]),
            text_and_analyze::dispatch_ui_result_copy_methods_report,
        )),
        "ui.result.applyRemediation" => {
            Some((Some(&["result_sheet_id", "sheet_id", "sheetId"]), |app, p| text_and_analyze::dispatch_ui_result_apply_remediation(app, p)))
        }
        "ui.result.copyAiBundle" => {
            Some((Some(&["result_sheet_id", "sheet_id", "sheetId", "skip_os_clipboard"]), text_and_analyze::dispatch_ui_result_copy_ai_bundle))
        }
        "ui.result.inspectDiagnostics" => {
            Some((Some(&["result_sheet_id", "sheet_id", "sheetId", "tab_id", "tab_index", "preserve_tab"]), |app, p| {
                text_and_analyze::dispatch_ui_result_inspect_diagnostics(app, p, false)
            }))
        }
        "ui.canvas.applyPreset" => Some((Some(&["sheet_id", "sheetId", "preset", "resize_mode"]), table_and_graph::dispatch_ui_canvas_apply_preset)),
        "ui.canvas.preflight" => Some((Some(SHEET_ID_KEYS), table_and_graph::dispatch_ui_canvas_preflight)),
        "ui.workspace.preset" => Some((Some(&["preset", "mode", "value"]), view_toggles::dispatch_ui_workspace_preset)),
        "ui.workspace.reset" => Some((Some(&[]), |app, _| Ok(view_toggles::dispatch_ui_workspace_reset(app)))),
        "ui.family.selectInNavigator" => {
            Some((Some(SHEET_ID_KEYS), |app, p| map_ui_err(view_toggles::dispatch_ui_family_select_in_navigator(app, p))))
        }
        "ui.family.goToSource" => Some((Some(SHEET_ID_KEYS), |app, p| map_ui_err(view_toggles::dispatch_ui_family_go_to_source(app, p)))),
        "ui.family.goToDownstream" => Some((Some(&["sheet_id", "sheetId", "target_sheet_id", "downstream_sheet_id"]), |app, p| {
            map_ui_err(view_toggles::dispatch_ui_family_go_to_downstream(app, p))
        })),
        "ui.grid.excludeWithReason" => Some((
            Some(&["sheet_id", "sheetId", "source_sheet_id", "reason_tag", "note", "commit"]),
            table_and_graph::dispatch_ui_grid_exclude_with_reason,
        )),
        "ui.table.sortRowsAsc" => Some((None, |app, p| table_and_graph::dispatch_ui_sort_rows(app, "ui.table.sortRowsAsc", p))),
        "ui.table.sortRowsDesc" => Some((None, |app, p| table_and_graph::dispatch_ui_sort_rows(app, "ui.table.sortRowsDesc", p))),
        "ui.table.sortByRowTitles" => Some((None, |app, p| table_and_graph::dispatch_ui_sort_rows(app, "ui.table.sortByRowTitles", p))),
        "ui.table.reverseRows" => Some((
            Some(&["sheet_id", "sheetId", "source_sheet_id", "start_row", "row_start", "end_row", "row_end"]),
            table_and_graph::dispatch_ui_reverse_rows,
        )),
        "ui.table.deleteRows" => Some((Some(&["sheet_id", "sheetId", "rows", "start_row", "count"]), table_and_graph::dispatch_ui_delete_rows)),
        "ui.table.deleteColumns" => Some((Some(&["sheet_id", "sheetId", "cols", "col"]), table_and_graph::dispatch_ui_delete_columns)),
        "ui.table.openFormulaBar" => Some((Some(&["sheet_id", "sheetId", "source_sheet_id", "column", "col", "title"]), |app, p| {
            map_ui_err(table_and_graph::dispatch_ui_open_formula_bar(app, p))
        })),
        "ui.result.appendClusterColumn" => {
            Some((Some(&["result_sheet_id", "sheet_id", "sheetId", "column_title", "title"]), table_and_graph::dispatch_ui_append_cluster_column))
        }
        "ui.applyStyleFrom.open" => {
            Some((Some(&["sheet_id", "sheetId", "target_sheet_ids"]), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_apply_style_from_open(app, p))))
        }
        "ui.applyPipeline.open" => {
            Some((Some(&["sheet_id", "sheetId", "target_sheet_ids"]), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_apply_pipeline_open(app, p))))
        }
        "ui.graph.updateFigureStyle" => Some((Some(&["sheet_id", "all_graphs"]), |app, p| {
            let mut params = if p.is_object() { p.clone() } else { json!({}) };
            let explicit = params.as_object().is_some_and(|obj| obj.contains_key("all_graphs") || obj.contains_key("sheet_id"));
            if !explicit {
                if !super::host_routing::is_sheet_stage_interactive(app) {
                    return Ok(json!({ "applied": false, "reason": "stage is covered by an overlay or modal" }));
                }
                let active_id =
                    super::host_routing::active_renderable_sheet_id(app.session.document()).filter(|id| !app.session.document().is_sheet_frozen(id));
                let Some(active) = active_id else {
                    return Ok(json!({
                        "applied": false,
                        "reason": crate::menus::tooltips::command_disabled_reason_for_app(app, "ui.graph.updateFigureStyle"),
                    }));
                };
                if let Some(obj) = params.as_object_mut() {
                    obj.insert(String::from("sheet_id"), json!(active.as_str()));
                }
            }
            app.execute_command("graph.updateFigureStyle", params).map(|o| o.payload).map_err(ControlCallError::from)
        })),
        "ui.export.tableCsv.open" => Some((Some(&["sheet_id", "sheetId", "source_sheet_id"]), |app, p| {
            map_ui_err(sheet_dialogs::dispatch_ui_csv_export_open(app, p, sheet_dialogs::CsvExportOpenMode::DataTable))
        })),
        "ui.export.resultsCsv.open" => Some((Some(&["result_sheet_id", "sheet_id", "sheetId"]), |app, p| {
            map_ui_err(sheet_dialogs::dispatch_ui_csv_export_open(app, p, sheet_dialogs::CsvExportOpenMode::ResultSheet))
        })),
        "ui.export.allTablesCsv.open" => Some((Some(&[]), |app, p| {
            map_ui_err(sheet_dialogs::dispatch_ui_csv_export_open(app, p, sheet_dialogs::CsvExportOpenMode::AllDataTables))
        })),
        "ui.export.allTablesCsv" => Some((Some(&["delimiter", "decimal_separator", "on_existing"]), |app, p| {
            map_ui_err(sheet_dialogs::dispatch_ui_export_all_tables_csv_fallback(app, p))
        })),
        "ui.export.pzfx.open" => Some((Some(&[]), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_pzfx_export_open(app, p)))),
        "ui.export.archive.open" => Some((Some(&[]), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_archive_export_open(app, p)))),
        "ui.print.open" | "file.print" => Some((
            Some(&["sheet_id", "sheetId", "copies", "printer", "scale_percent", "crop_marks", "bleed_pt", "spool", "submit_to_os"]),
            |app, p| map_ui_err(sheet_dialogs::dispatch_ui_print_open(app, p)),
        )),
        "app.feedback" => Some((Some(&[]), dispatch_ui_app_feedback)),
        "help.copy_troubleshooting_info" => Some((Some(&[]), dispatch_ui_copy_troubleshooting_info)),
        "app.preferences" => Some((Some(&[]), |app, _p| {
            let shortcuts = app.shortcuts.clone();
            app.egui_views.app_modals.open_preferences(&shortcuts, None);
            Ok(json!({ "dialog": "Preferences", "open": app.egui_views.app_modals.preferences_open }))
        })),
        "ui.embeddedTable.format.open" => Some((Some(&["sheet_id", "sheetId", "annotation_index", "panel_index", "item_index"]), |app, p| {
            map_ui_err(sheet_dialogs::dispatch_ui_embedded_object_format_open(app, p, false))
        })),
        "ui.image.format.open" => Some((Some(&["sheet_id", "sheetId", "annotation_index", "panel_index", "item_index"]), |app, p| {
            map_ui_err(sheet_dialogs::dispatch_ui_embedded_object_format_open(app, p, true))
        })),
        "ui.clipboard.copyForSlides" => Some((Some(&["sheet_id", "sheetId", "dpi"]), table_and_graph::dispatch_ui_copy_for_slides)),
        "ui.project.openExample" => Some((Some(&["example_id", "mode", "force"]), dispatch_ui_open_example)),
        "ui.table.clear" => Some((Some(TABLE_CLEAR_KEYS), |app, p| map_ui_err(table_and_graph::dispatch_ui_table_clear(app, p)))),
        "ui.select.all" => Some((Some(SHEET_ID_KEYS), table_and_graph::dispatch_ui_select_all)),
        "ui.select.row" => Some((Some(&["sheet_id", "sheetId", "row"]), table_and_graph::dispatch_ui_select_row)),
        "ui.select.column" => Some((Some(&["sheet_id", "sheetId", "col", "column", "subcol"]), table_and_graph::dispatch_ui_select_column)),
        "ui.select.xColumn" => Some((Some(SHEET_ID_KEYS), table_and_graph::dispatch_ui_select_x_column)),
        "ui.select.excludedCells" => Some((Some(SHEET_ID_KEYS), table_and_graph::dispatch_ui_select_excluded_cells)),
        "ui.sheet.reorder.open" => Some((Some(&[]), |app, _| Ok(sheet_dialogs::dispatch_ui_sheet_reorder_open(app)))),
        "ui.sheet.rename.open" => Some((Some(SHEET_ID_KEYS), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_sheet_rename_open(app, p)))),
        "ui.table.decimalFormat.open" => {
            Some((Some(&["sheet_id", "sheetId", "col"]), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_decimal_format_open(app, p))))
        }
        "ui.table.recodeLevels.open" => {
            Some((Some(&["sheet_id", "sheetId", "col"]), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_recode_levels_open(app, p))))
        }
        "ui.info.create" => Some((Some(&["sheet_id", "title", "preseeded", "linked_data_sheet_id", "notes", "select"]), |app, p| {
            map_ui_err(table_and_graph::dispatch_ui_info_create(app, p))
        })),
        "ui.info.removeConstant" => {
            Some((Some(&["sheet_id", "sheetId", "name"]), |app, p| map_ui_err(table_and_graph::dispatch_ui_info_remove_constant(app, p))))
        }
        "ui.graph.compactLetterDisplay" => {
            Some((Some(&["sheet_id", "sheetId", "enabled", "result_sheet_id"]), table_and_graph::dispatch_ui_compact_letter_display))
        }
        "ui.layout.bringToFront" => {
            Some((Some(&["sheet_id", "sheetId", "panel_index"]), |app, p| table_and_graph::dispatch_ui_layout_order(app, p, "bring_to_front")))
        }
        "ui.layout.bringForward" => {
            Some((Some(&["sheet_id", "sheetId", "panel_index"]), |app, p| table_and_graph::dispatch_ui_layout_order(app, p, "bring_forward")))
        }
        "ui.layout.sendBackward" => {
            Some((Some(&["sheet_id", "sheetId", "panel_index"]), |app, p| table_and_graph::dispatch_ui_layout_order(app, p, "send_backward")))
        }
        "ui.layout.sendToBack" => {
            Some((Some(&["sheet_id", "sheetId", "panel_index"]), |app, p| table_and_graph::dispatch_ui_layout_order(app, p, "send_to_back")))
        }
        "ui.layout.distribute" => Some((Some(&["sheet_id", "sheetId", "axis", "mode", "gap_pt", "panel_indices"]), |app, p| {
            map_ui_err(table_and_graph::dispatch_ui_layout_distribute(app, p))
        })),
        "edit.copyGraphStyle" => Some((Some(SHEET_ID_KEYS), |app, p| map_ui_err(table_and_graph::dispatch_ui_copy_graph_style(app, p)))),
        "edit.pasteGraphStyle" => Some((Some(SHEET_ID_KEYS), |app, p| map_ui_err(table_and_graph::dispatch_ui_paste_graph_style(app, p)))),
        "ui.table.insertColumnOrRows.open" => {
            Some((Some(&["sheet_id", "sheetId", "column"]), |app, p| map_ui_err(sheet_dialogs::dispatch_ui_insert_col_or_rows_open(app, p))))
        }
        "ui.table.fillSeries.open" => Some((Some(&["sheet_id", "sheetId", "target", "col", "subcol", "start_row", "count"]), |app, p| {
            map_ui_err(sheet_dialogs::dispatch_ui_fill_series_open(app, p))
        })),
        "ui.graph.goToSourceData" => Some((Some(SHEET_ID_KEYS), |app, p| map_ui_err(table_and_graph::dispatch_ui_graph_go_to_source_data(app, p)))),
        "ui.graph.linkConstant.open" => {
            Some((Some(SHEET_ID_KEYS), |app, p| map_ui_err(table_and_graph::dispatch_ui_graph_link_constant_open(app, p))))
        }
        "ui.text.setFont" => {
            Some((Some(&["sheet_id", "sheetId", "annotation_index", "item_index", "panel_index", "font_family", "font"]), |app, p| {
                text_and_analyze::dispatch_ui_text_style(app, "ui.text.setFont", p)
            }))
        }
        "ui.text.setSize" => {
            Some((Some(&["sheet_id", "sheetId", "annotation_index", "item_index", "panel_index", "font_size_pt", "size_pt", "size"]), |app, p| {
                text_and_analyze::dispatch_ui_text_style(app, "ui.text.setSize", p)
            }))
        }
        "ui.text.larger" => Some((Some(TEXT_TARGET_KEYS), |app, p| text_and_analyze::dispatch_ui_text_style(app, "ui.text.larger", p))),
        "ui.text.smaller" => Some((Some(TEXT_TARGET_KEYS), |app, p| text_and_analyze::dispatch_ui_text_style(app, "ui.text.smaller", p))),
        "ui.text.toggleBold" => Some((Some(TEXT_TARGET_KEYS), |app, p| text_and_analyze::dispatch_ui_text_style(app, "ui.text.toggleBold", p))),
        "ui.text.toggleItalic" => Some((Some(TEXT_TARGET_KEYS), |app, p| text_and_analyze::dispatch_ui_text_style(app, "ui.text.toggleItalic", p))),
        "ui.text.toggleUnderline" => {
            Some((Some(TEXT_TARGET_KEYS), |app, p| text_and_analyze::dispatch_ui_text_style(app, "ui.text.toggleUnderline", p)))
        }
        "ui.text.setColor" => Some((Some(&["sheet_id", "sheetId", "annotation_index", "item_index", "panel_index", "color"]), |app, p| {
            text_and_analyze::dispatch_ui_text_style(app, "ui.text.setColor", p)
        })),
        "ui.text.setAlign" => Some((Some(&["sheet_id", "sheetId", "annotation_index", "item_index", "panel_index", "align"]), |app, p| {
            text_and_analyze::dispatch_ui_text_style(app, "ui.text.setAlign", p)
        })),
        "ui.analyze.quick" => {
            Some((Some(&["sheet_id", "sheetId", "source_sheet_id", "preset", "kind"]), text_and_analyze::dispatch_ui_analyze_quick))
        }
        "ui.links.refreshExternal" => Some((Some(&[]), dispatch_ui_links_refresh_external)),
        "ui.links.authorizeExternal" => Some((Some(&[]), dispatch_ui_links_authorize_external)),
        "ui.links.relinkExternal" => Some((Some(&["sheet_id", "sheetId", "region_id"]), dispatch_ui_links_relink_external)),
        "ui.links.unlinkRegion" => Some((Some(&["sheet_id", "sheetId", "region_id"]), dispatch_ui_links_unlink_region)),
        "app.manual" => Some((Some(&[]), |app, _| Ok(sheet_dialogs::dispatch_ui_app_manual(app)))),
        "file.open" => {
            Some((Some(&[]), |_, _| Err(UiError::DialogBlocked(String::from("file.open requires the native desktop host file picker")).into())))
        }
        "file.save_as" => {
            Some((Some(&[]), |_, _| Err(UiError::DialogBlocked(String::from("file.save_as requires the native desktop host save dialog")).into())))
        }
        "file.open_unpacked_dir" => Some((Some(&[]), |_, _| {
            Err(UiError::DialogBlocked(String::from("file.open_unpacked_dir requires the native desktop host folder picker")).into())
        })),
        _ => None,
    }
}

pub(crate) fn open_example_project_in_app(
    app: &mut UiApp,
    example_id: curvebook_engine::ExampleProjectId,
    mode: curvebook_engine::ExampleOpenMode,
    force: bool,
) -> Result<Value, EngineError> {
    if app.session.is_dirty() && !force {
        app.egui_views.app_modals.unsaved_changes_context =
            crate::egui_shell::app_modals::UnsavedChangesPromptContext::OpenExample { id: example_id, mode };
        app.egui_views.app_modals.unsaved_changes_open = true;
        return Ok(json!({
            "example_id": example_id.slug(),
            "mode": mode.as_wire(),
            "prompted_unsaved": true,
        }));
    }
    let session = curvebook_engine::build_example_session_with_mode(example_id, mode)?;
    let active_sheet_id = session.document().active_sheet_id.as_ref().map(|id| id.as_str().to_owned());
    app.replace_session_preserving_policies(session);
    app.egui_views.launcher_open = false;
    app.sync_views();
    Ok(json!({
        "example_id": example_id.slug(),
        "mode": mode.as_wire(),
        "active_sheet_id": active_sheet_id,
        "opened": true,
    }))
}

fn dispatch_ui_open_example(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let example_id = match opt_non_empty_str_param(params, &["example_id"]).map_err(ControlCallError::from)? {
        Some(slug) => curvebook_engine::ExampleProjectId::from_slug(slug)
            .ok_or_else(|| ControlCallError::from(EngineError::with_code(ErrorCode::NotFound, format!("unknown example project `{slug}`"))))?,
        None => curvebook_engine::ExampleProjectId::DoseResponse4pl,
    };
    let mode = match opt_non_empty_str_param(params, &["mode"]).map_err(ControlCallError::from)? {
        Some(raw) => curvebook_engine::ExampleOpenMode::from_wire(raw).ok_or_else(|| {
            ControlCallError::from(EngineError::with_code(
                ErrorCode::BadInput,
                format!("unknown example open mode `{raw}` (use `complete` or `starter`)"),
            ))
        })?,
        None => curvebook_engine::ExampleOpenMode::CompleteProject,
    };
    let force = opt_bool_param(params, &["force"]).map_err(ControlCallError::from)?.unwrap_or(false);
    open_example_project_in_app(app, example_id, mode, force).map_err(ControlCallError::from)
}

fn dispatch_ui_links_refresh_external(app: &mut UiApp, _params: &Value) -> Result<Value, ControlCallError> {
    let outcome = app.execute_command("project.recalculate", json!({ "include_external_links": true })).map_err(ControlCallError::from)?;
    Ok(outcome.payload)
}

fn dispatch_ui_links_authorize_external(app: &mut UiApp, _params: &Value) -> Result<Value, ControlCallError> {
    let Some(modal) = crate::egui_shell::app_modals::build_authorize_external_links_modal(app) else {
        return Ok(json!({ "dialog": "AuthorizeExternalLinks", "open": false, "unauthorized_count": 0 }));
    };
    let count = match &modal {
        crate::egui_shell::app_modals::ShellActionModal::AuthorizeExternalLinks(st) => st.entries.len(),
        _ => 0,
    };
    app.canvas_dialogs.active_dialog = crate::dialogs_canvas::ActiveDialog::None;
    app.egui_views.app_modals.shell_action = Some(modal);
    Ok(json!({ "dialog": "AuthorizeExternalLinks", "open": true, "unauthorized_count": count }))
}

fn dispatch_ui_links_relink_external(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let (target_sid, region_id) = resolve_target_linked_region(app, params, true)?;
    let modal =
        crate::egui_shell::app_modals::build_relink_external_source_modal(app.document(), &target_sid, Some(&region_id)).ok_or_else(|| {
            ControlCallError::from(EngineError::with_code(ErrorCode::NotFound, format!("no external linked region found on `{target_sid}`")))
        })?;
    app.canvas_dialogs.active_dialog = crate::dialogs_canvas::ActiveDialog::None;
    app.egui_views.app_modals.shell_action = Some(modal);
    Ok(json!({ "dialog": "RelinkExternalSource", "open": true, "sheet_id": target_sid.as_str(), "region_id": region_id }))
}

/// Pick the linked region a menu or palette action means: the named one, else the one under the
/// selection, else the only one on the sheet. Never guesses between several and never leaves the active sheet.
fn resolve_target_linked_region(app: &UiApp, params: &Value, external_only: bool) -> Result<(curvebook_doc::SheetId, String), ControlCallError> {
    let not_found = |message: String| ControlCallError::from(EngineError::with_code(ErrorCode::NotFound, message));
    let doc = app.document();
    let sheet_id = resolve_sheet_id_param(params)
        .map_err(ControlCallError::from)?
        .or_else(|| doc.active_sheet_id.clone())
        .ok_or_else(|| not_found(String::from("no active data sheet")))?;
    let ds = doc.data_sheet(&sheet_id).ok_or_else(|| not_found(format!("`{sheet_id}` is not a data sheet")))?;
    let regions: Vec<_> = ds.linked_regions.iter().filter(|r| !external_only || r.spec.source.is_external()).collect();
    if let Some(named) = opt_non_empty_str_param(params, &["region_id"]).map_err(ControlCallError::from)? {
        let region = regions.iter().find(|r| r.id == named).ok_or_else(|| not_found(format!("linked region `{named}` not found on `{sheet_id}`")))?;
        return Ok((sheet_id, region.id.clone()));
    }
    let selected = app.grid.active_cell_for_sheet(&sheet_id).map(curvebook_doc::CellCoord::from);
    let under_selection = selected.and_then(|coord| regions.iter().find(|r| r.owns_coord(coord)));
    match (under_selection, regions.as_slice()) {
        (Some(region), _) | (None, [region]) => Ok((sheet_id, region.id.clone())),
        (None, []) => Err(not_found(format!("sheet \"{}\" has no matching linked region", ds.title))),
        (None, several) => {
            let ids: Vec<&str> = several.iter().map(|r| r.id.as_str()).collect();
            Err(EngineError::with_code(ErrorCode::BadInput, format!("sheet \"{}\" has {} linked regions", ds.title, several.len()))
                .with_remediation("Select a cell inside the linked region you mean, then try again.")
                .with_details(json!({ "sheet_id": sheet_id.as_str(), "region_ids": ids }))
                .into())
        }
    }
}

fn dispatch_ui_links_unlink_region(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let doc = app.document();
    let named = resolve_sheet_id_param(params).map_err(ControlCallError::from)?;
    let target = named.or_else(|| doc.active_sheet_id.clone()).and_then(|id| doc.data_sheet(&id));
    if params.get("region_id").is_none_or(Value::is_null) && target.is_some_and(|ds| ds.linked_regions.is_empty()) {
        return Ok(json!({ "unlinked": false }));
    }
    let (sheet_id, region_id) = resolve_target_linked_region(app, params, false)?;
    let cmd_params = json!({ "sheet_id": sheet_id.as_str(), "cells": [], "unlink": true, "region_id": region_id });
    let outcome = app.execute_command("table.clearCells", cmd_params).map_err(ControlCallError::from)?;
    Ok(outcome.payload)
}

fn dispatch_ui_app_feedback(app: &mut UiApp, _params: &Value) -> Result<Value, ControlCallError> {
    app.canvas_dialogs.active_dialog = crate::dialogs_canvas::ActiveDialog::None;
    app.egui_views.app_modals.shell_action = Some(crate::egui_shell::app_modals::ShellActionModal::HelpLinks);
    Ok(json!({
        "dialog": "HelpAndFeedback",
        "open": true,
        "url": crate::GITHUB_FEEDBACK_URL,
    }))
}

fn dispatch_ui_copy_troubleshooting_info(app: &mut UiApp, _params: &Value) -> Result<Value, ControlCallError> {
    let summary = format!(
        "CurveBook Troubleshooting Info (privacy-clean)\nversion: {}\nos: {}\narch: {}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    let copied = app.write_clipboard_text(&summary).is_ok_and(|status| status.available);
    app.interaction.last_clipboard_text = Some(summary.clone());
    Ok(json!({
        "copied": copied,
        "summary": summary,
    }))
}

pub(super) fn dispatch_ui_command_detailed(app: &mut UiApp, command_id: &str, params: &Value) -> Result<Option<Value>, ControlCallError> {
    dispatch_ui_command_detailed_with_caller(app, command_id, params, false)
}

pub(super) fn dispatch_ui_command_detailed_with_caller(
    app: &mut UiApp,
    command_id: &str,
    params: &Value,
    from_ui: bool,
) -> Result<Option<Value>, ControlCallError> {
    if command_id == "analysis.updateParams" && (params.is_null() || params.as_object().is_some_and(Map::is_empty)) {
        return map_ui_err(sheet_dialogs::dispatch_ui_edit_params_open(app, params)).map(Some);
    }
    if command_id == "ui.result.inspectDiagnostics" {
        reject_unknown_keys(params, command_id, &["result_sheet_id", "sheet_id", "sheetId", "tab_id", "tab_index", "preserve_tab"])?;
        return text_and_analyze::dispatch_ui_result_inspect_diagnostics(app, params, from_ui).map(Some);
    }
    if let Some(spec) = lookup_sheet_dialog(command_id) {
        require_params_object_or_null(params, command_id).map_err(ControlCallError::from)?;
        return map_ui_err(sheet_dialogs::open_sheet_dialog_spec(app, params, spec)).map(Some);
    }
    if let Some((allowed, run)) = view_toggles::lookup_ui_toggle_or_setter(command_id) {
        reject_unknown_keys(params, command_id, allowed)?;
        return run(app, params).map(Some);
    }
    let Some((allowed_opt, handler)) = lookup_ui_command_handler(command_id) else {
        return Ok(None);
    };
    if let Some(allowed) = allowed_opt {
        reject_unknown_keys(params, command_id, allowed)?;
    } else {
        require_params_object_or_null(params, command_id).map_err(ControlCallError::from)?;
    }
    handler(app, params).map(Some)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::{UiApp, dispatch_ui_command};

    #[test]
    fn copy_troubleshooting_info_writes_summary_to_clipboard_state() {
        let mut app = UiApp::new();
        assert!(app.interaction.last_clipboard_text.is_none());
        let val = dispatch_ui_command(&mut app, "help.copy_troubleshooting_info", &json!({})).expect("dispatch ok").expect("known command");
        let summary = val["summary"].as_str().expect("summary string");
        assert!(!summary.is_empty());
        assert_eq!(app.interaction.last_clipboard_text.as_deref(), Some(summary));
    }
}
