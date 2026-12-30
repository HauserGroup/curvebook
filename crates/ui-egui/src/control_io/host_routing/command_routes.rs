//! Desktop host command route resolution, interactive dialog openers, and shortcut routing.

use std::path::Path;

use curvebook_doc::{CellCoord, CellValue, ProjectDocument, SheetId, SheetSection, TableArchetype, VariableSource};
use curvebook_engine::cmd;
use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::data_grid::resolve_grid_selection;
use crate::import_state::ImportOriginKind;
use crate::interaction::{InlineEditorTarget, KeyModifiers, build_shortcut_candidates};
use crate::menus::{TOOLBAR_BUTTONS, is_desktop_host_routed_command};
use crate::workspace_nav::WelcomeMode;

use super::classify::split_variant_command;
use super::context_params::{
    build_brush_point_params, build_canvas_preset_params, build_shared_sheet_engine_params, build_sort_rows_params, cycling_ui_command_params,
    default_info_create_params, shared_engine_to_ui_route,
};
use super::sheet_targets::{
    active_data_sheet_id, resolve_any_sheet_id, resolve_data_sheet_id, resolve_graph_sheet_id, resolve_info_sheet_id, resolve_layout_sheet_id,
    resolve_mv_sheet_id, resolve_renderable_sheet_id, resolve_result_sheet_id, sheet_id_obj_or_empty,
};

/// Interactive dialog, wizard, or inline editor opened directly on [`UiApp`] when a menu/shortcut
/// command needs user-supplied parameters rather than executing a headless engine command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostDialogOpener {
    WelcomeEmptyTable,
    WelcomeOpenProject,
    WelcomeFromTemplate,
    ImportWizardPaste,
    ImportWizardPasteLink,
    ImportDataPreview,
    VariablesDialog,
    EditAnalysisParameters,
    ChangeDataAnalyzed,
    ApplyStyleFrom,
    ApplyPipeline,
    InfoNotesEditor,
    InfoConstantHookPicker,
    Checkpoints,
    CommandPalette,
    Preferences,
    DeleteSheetConfirm,
}

/// Resolved desktop command dispatch plan produced by [`resolve_host_command_route`].
#[derive(Debug, Clone, PartialEq)]
pub enum HostCommandRoute {
    /// Window lifecycle or host clipboard command handled directly by the host runtime.
    HostAction { action: &'static str },
    /// UI command executed through [`crate::dispatch_ui_command`].
    UiCommand { ui_command_id: String, params: Value },
    /// Interactive UI dialog, wizard, or inline editor opened directly on [`UiApp`].
    UiDialogOpener { kind: HostDialogOpener, target_sheet_id: Option<String>, query: Option<String> },
    /// Engine command executed with non-null context parameters synthesized from active [`UiApp`] state.
    EngineCommand { engine_command_id: String, params: Value },
}

impl HostCommandRoute {
    const fn host(action: &'static str) -> Self {
        Self::HostAction { action }
    }

    fn ui(id: &str, params: Value) -> Self {
        Self::UiCommand { ui_command_id: id.to_owned(), params }
    }

    fn ui_sheet(id: &str, target: Option<SheetId>) -> Self {
        Self::ui(id, sheet_id_obj_or_empty(target))
    }

    fn engine(id: &str, params: Value) -> Self {
        Self::EngineCommand { engine_command_id: id.to_owned(), params }
    }

    fn dialog(kind: HostDialogOpener, target: Option<SheetId>, query: Option<&str>) -> Self {
        Self::UiDialogOpener { kind, target_sheet_id: target.map(|id| id.as_str().to_owned()), query: query.map(str::to_owned) }
    }
}

fn required_sheet_engine_route(target: Option<SheetId>, missing_msg: impl FnOnce() -> String, cmd: &str) -> Result<Option<HostCommandRoute>, String> {
    let id = target.ok_or_else(missing_msg)?;
    Ok(Some(HostCommandRoute::engine(cmd, json!({ "sheet_id": id.as_str() }))))
}

/// Resolve how a menu bar, toolbar, context menu, or shortcut command ID should be dispatched in
/// the desktop shell without passing `Value::Null` to schema-validated commands.
///
/// Supports optional `:variant` suffixes for submenu choices such as `ui.theme.set:dark`,
/// `ui.locale.set:de`, `ui.previewFilter.set:deuteranopia`, and `ui.canvas.applyPreset:Slide16x9`.
///
/// # Errors
/// Returns a descriptive error string when `command_id` is empty or lacks a required active target
/// sheet/cell in the current document.
pub fn resolve_host_command_route(app: &UiApp, session_file_path: Option<&Path>, command_id: &str) -> Result<HostCommandRoute, String> {
    let trimmed = command_id.trim();
    if trimmed.is_empty() {
        return Err(String::from("command_id must not be empty"));
    }
    let (base_cmd, variant) = split_variant_command(trimmed);
    if let Some(btn) = TOOLBAR_BUTTONS.iter().find(|b| b.id == base_cmd) {
        return resolve_host_command_route(app, session_file_path, btn.command_id);
    }
    let doc = app.document();

    if let Some(route) = resolve_host_or_ui_route(app, doc, base_cmd, variant)? {
        return Ok(route);
    }
    if let Some((ui_cmd, params)) = shared_engine_to_ui_route(doc, base_cmd, variant) {
        return Ok(HostCommandRoute::UiCommand { ui_command_id: ui_cmd, params });
    }
    if let Some(params) = build_shared_sheet_engine_params(doc, base_cmd, true)? {
        return Ok(HostCommandRoute::engine(base_cmd, params));
    }
    if let Some(route) = resolve_project_or_sheet_route(doc, session_file_path, base_cmd)? {
        return Ok(route);
    }
    if let Some(route) = resolve_table_route(app, doc, base_cmd)? {
        return Ok(route);
    }
    if let Some(route) = resolve_analysis_export_graph_layout_info_route(doc, base_cmd)? {
        return Ok(route);
    }

    Ok(HostCommandRoute::engine(base_cmd, json!({})))
}

/// Sheet whose external source the relink dialog should show: the active one, else the first with such a link.
fn resolve_external_linked_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    let has_external = |ds: &&curvebook_doc::DataSheet| ds.linked_regions.iter().any(|r| r.spec.source.is_external());
    let active = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).filter(has_external);
    active.or_else(|| doc.data_sheets.iter().find(has_external)).map(|ds| ds.id.clone()).or_else(|| active_data_sheet_id(doc))
}

fn resolve_host_or_ui_route(app: &UiApp, doc: &ProjectDocument, base_cmd: &str, variant: Option<&str>) -> Result<Option<HostCommandRoute>, String> {
    if let Some(params) = cycling_ui_command_params(app, base_cmd, variant, false) {
        return Ok(Some(HostCommandRoute::ui(base_cmd, params)));
    }
    let route = match base_cmd {
        "window.new" | "file.newWindow" => HostCommandRoute::host("window.new"),
        "window.close" | "file.close" => HostCommandRoute::host("window.close"),
        "file.quit" | "app.quit" => HostCommandRoute::host("app.quit"),
        "edit.cut" => HostCommandRoute::host("edit.cut"),
        "edit.copy" => HostCommandRoute::host("edit.copy"),
        "ui.clipboard.copyForSlides" => HostCommandRoute::host("ui.clipboard.copyForSlides"),
        "edit.paste" => HostCommandRoute::host("edit.paste"),
        "edit.copyGraphStyle" | "edit.pasteGraphStyle" => HostCommandRoute::ui_sheet(base_cmd, resolve_graph_sheet_id(doc)),
        "ui.links.refreshExternal" | "ui.links.authorizeExternal" => HostCommandRoute::ui(base_cmd, json!({})),
        "ui.links.relinkExternal" => HostCommandRoute::ui_sheet(base_cmd, resolve_external_linked_sheet_id(doc)),
        "ui.links.unlinkRegion" => HostCommandRoute::ui_sheet(base_cmd, active_data_sheet_id(doc)),
        "table.pasteTranspose" => HostCommandRoute::host("table.pasteTranspose"),
        "toolbar.format" => HostCommandRoute::ui_sheet("ui.inspector.open", resolve_graph_sheet_id(doc)),
        "file.print" => HostCommandRoute::ui_sheet("ui.print.open", resolve_any_sheet_id(doc)),
        "ui.import.data.open" => HostCommandRoute::dialog(HostDialogOpener::ImportDataPreview, None, None),
        "ui.export.allTablesCsv" => HostCommandRoute::ui("ui.export.allTablesCsv.open", json!({})),
        "ui.workspace.reset" => HostCommandRoute::ui("ui.workspace.reset", json!({})),
        "ui.split.toggle" => match variant {
            Some(v) if !v.eq_ignore_ascii_case("toggle") => HostCommandRoute::ui("ui.split.toggle", json!({ "preset": v })),
            _ => HostCommandRoute::ui("ui.split.toggle", json!({})),
        },
        "ui.inspector.openAxes" => HostCommandRoute::ui_sheet("ui.inspector.openAxes", resolve_graph_sheet_id(doc)),
        "ui.graph.updateFigureStyle" => HostCommandRoute::ui_sheet("ui.graph.updateFigureStyle", resolve_renderable_sheet_id(doc)),
        "ui.canvas.applyPreset" => {
            HostCommandRoute::ui("ui.canvas.applyPreset", build_canvas_preset_params(resolve_renderable_sheet_id(doc), variant, "SingleColumn88mm"))
        }
        "ui.shortcut.set" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, None, Some("shortcut")),
        "ui.brush.point" => HostCommandRoute::ui("ui.brush.point", build_brush_point_params(app, false)),
        "ui.result.applyRemediation" => HostCommandRoute::ui_sheet("ui.result.inspectDiagnostics", resolve_result_sheet_id(doc)),
        "ui.table.openFormulaBar" => HostCommandRoute::ui_sheet("ui.table.openFormulaBar", resolve_mv_sheet_id(doc)),
        "ui.event.dispatch" => HostCommandRoute::ui(
            "ui.event.dispatch",
            json!({
                "event": { "PointerMove": { "x": 0.0, "y": 0.0, "modifiers": { "shift": false, "ctrl": false, "alt": false, "meta": false } } },
                "metrics": { "logical_width": 1024.0, "logical_height": 640.0, "scale_factor": 1.0 }
            }),
        ),
        "app.preferences" => HostCommandRoute::dialog(HostDialogOpener::Preferences, None, None),
        cmd if cmd.starts_with("ui.")
            || matches!(cmd, "app.about" | "app.cite" | "app.feedback" | "app.manual" | "help.copy_troubleshooting_info" | "view.zoomActualSize") =>
        {
            HostCommandRoute::ui(cmd, json!({}))
        }
        _ => return Ok(None),
    };
    Ok(Some(route))
}

fn resolve_project_or_sheet_route(
    doc: &ProjectDocument,
    session_file_path: Option<&Path>,
    base_cmd: &str,
) -> Result<Option<HostCommandRoute>, String> {
    let route = match base_cmd {
        "edit.undo" | "edit.redo" | "file.new" | "project.new" | "project.inspect" | "project.audit" | "project.recalculate" | "layout.create" => {
            HostCommandRoute::engine(base_cmd, json!({}))
        }
        "project.open" | "project.merge" | "file.open" | "file.open_unpacked_dir" => {
            HostCommandRoute::dialog(HostDialogOpener::WelcomeOpenProject, None, None)
        }
        "project.instantiateTemplate" => HostCommandRoute::dialog(HostDialogOpener::WelcomeFromTemplate, None, None),
        "project.save" | "file.save" | "project.saveAs" | "file.save_as" => {
            let params = match session_file_path {
                Some(path) => json!({ "path": path.to_string_lossy(), "unpacked": curvebook_format::is_unpacked_project_dir(path) }),
                None => json!({ "return_bytes": true }),
            };
            HostCommandRoute::engine("project.save", params)
        }
        "project.saveTemplate" | "project.exportPzfx" | "project.exportPrism" => HostCommandRoute::engine(base_cmd, json!({ "return_bytes": true })),
        "project.createCheckpoint" | "project.listCheckpoints" | "project.restoreCheckpoint" | "project.deleteCheckpoint" => {
            HostCommandRoute::dialog(HostDialogOpener::Checkpoints, None, None)
        }
        "sheet.rename" | "sheet.updateFloatingNote" | "sheet.deleteFloatingNote" => {
            HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_any_sheet_id(doc), Some(base_cmd))
        }
        "sheet.createData" => HostCommandRoute::dialog(HostDialogOpener::WelcomeEmptyTable, None, None),
        "sheet.reorder" => HostCommandRoute::engine("sheet.reorder", build_sheet_reorder_params(doc)?),
        "sheet.delete" => {
            let Some(active_id) = doc.active_sheet_id.clone() else {
                return Err(String::from("no active sheet available for `sheet.delete`"));
            };
            HostCommandRoute::dialog(HostDialogOpener::DeleteSheetConfirm, Some(active_id), None)
        }
        _ => return Ok(None),
    };
    Ok(Some(route))
}

fn build_sheet_reorder_params(doc: &ProjectDocument) -> Result<Value, String> {
    let sheet_id = resolve_any_sheet_id(doc).ok_or_else(|| String::from("no active sheet available for `sheet.reorder`"))?;
    let (current_idx, len) = match doc.sheet_section(&sheet_id) {
        Some(SheetSection::Data) => (doc.data_sheets.iter().position(|s| s.id == sheet_id).unwrap_or(0), doc.data_sheets.len()),
        Some(SheetSection::Info) => (doc.info_sheets.iter().position(|s| s.id == sheet_id).unwrap_or(0), doc.info_sheets.len()),
        Some(SheetSection::Analyses) => (doc.result_sheets.iter().position(|s| s.id == sheet_id).unwrap_or(0), doc.result_sheets.len()),
        Some(SheetSection::Graphs) => (doc.graph_sheets.iter().position(|s| s.id == sheet_id).unwrap_or(0), doc.graph_sheets.len()),
        Some(SheetSection::Layouts) => (doc.layout_sheets.iter().position(|s| s.id == sheet_id).unwrap_or(0), doc.layout_sheets.len()),
        None => (0, 1),
    };
    let next_idx = if len > 1 { (current_idx + 1) % len } else { current_idx };
    Ok(json!({ "sheet_id": sheet_id.as_str(), "index": next_idx }))
}

fn resolve_table_route(app: &UiApp, doc: &ProjectDocument, base_cmd: &str) -> Result<Option<HostCommandRoute>, String> {
    let route = match base_cmd {
        "table.exclusionAuditReport" | "table.simulateXy" => HostCommandRoute::engine(base_cmd, json!({})),
        "table.setCell" | "table.setCells" | "table.setXCells" | "table.clearCells" | "table.excludeCells" | "table.duplicateColumn" => {
            HostCommandRoute::engine(base_cmd, build_table_context_params(app, doc, base_cmd)?)
        }
        "table.insertRows" | "table.insertColumn" => HostCommandRoute::ui_sheet("ui.table.insertColumnOrRows.open", resolve_data_sheet_id(doc)),
        "table.fillSeries" => HostCommandRoute::ui_sheet("ui.table.fillSeries.open", resolve_data_sheet_id(doc)),
        "table.deleteRows" => HostCommandRoute::ui_sheet("ui.table.deleteRows", active_data_sheet_id(doc)),
        "table.deleteColumns" => HostCommandRoute::ui_sheet("ui.table.deleteColumns", active_data_sheet_id(doc)),
        "table.reverseRows" => HostCommandRoute::ui_sheet("ui.table.reverseRows", active_data_sheet_id(doc)),
        "table.unlinkCalculatedVariable" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_mv_sheet_id(doc), Some(base_cmd)),
        "table.setVariableRole" | "table.recodeLevels" | "table.setCategoricalOrder" => {
            HostCommandRoute::dialog(HostDialogOpener::VariablesDialog, resolve_mv_sheet_id(doc), None)
        }
        "table.paste" => HostCommandRoute::dialog(HostDialogOpener::ImportWizardPaste, active_data_sheet_id(doc), None),
        "table.sortRows" => {
            let Some(ds) = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) else {
                return Err(String::from("Select a Data table first"));
            };
            if ds.frozen {
                return Err(String::from("Data sheet is frozen (read-only)."));
            }
            if ds.archetype.row_count() < 2 {
                return Err(String::from("At least 2 rows are required to sort."));
            }
            HostCommandRoute::engine("table.sortRows", build_sort_rows_params(app, "table.sortRows", None))
        }
        "table.pasteLink" => HostCommandRoute::dialog(HostDialogOpener::ImportWizardPasteLink, active_data_sheet_id(doc), None),
        "table.relinkSource" => HostCommandRoute::ui_sheet("ui.links.relinkExternal", resolve_external_linked_sheet_id(doc)),
        "table.importXlsx" | "table.importCsv" => HostCommandRoute::dialog(HostDialogOpener::ImportDataPreview, active_data_sheet_id(doc), None),
        "table.importPrism" | "table.importPzfx" => {
            HostCommandRoute::dialog(HostDialogOpener::CommandPalette, active_data_sheet_id(doc), Some(base_cmd))
        }
        "table.setRowTitles"
        | "table.setGroupTitles"
        | "table.setTitles"
        | "table.setSubcolumnTitles"
        | "table.setRowTitlesExpanded"
        | "table.setColumnDesignHint"
        | "table.setXyMode"
        | "table.setGroupedStructure" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_data_sheet_id(doc), Some(base_cmd)),
        "table.setDisplayDecimals" => {
            return required_sheet_engine_route(
                resolve_data_sheet_id(doc),
                || String::from("no data sheet available for `table.setDisplayDecimals`"),
                "table.setDisplayDecimals",
            );
        }
        _ => return Ok(None),
    };
    Ok(Some(route))
}

fn cell_value_to_json(val: &CellValue) -> Value {
    match val {
        CellValue::Empty => Value::Null,
        CellValue::Number(n) => json!(n),
        CellValue::Text(s) => json!(s),
    }
}

fn first_editable_col_idx(ds: &curvebook_doc::DataSheet) -> usize {
    if let TableArchetype::MultipleVariables(mv) = &ds.archetype
        && let Some(idx) = mv.variables.iter().position(|v| !matches!(v.source, VariableSource::Calculated { .. }))
    {
        return idx;
    }
    0
}

/// The data table on screen that a cell command acts on. A table that is not shown is never a target, because the
/// user could not see which cells change.
fn shown_table_for_cell_command(app: &UiApp, doc: &ProjectDocument, cmd: &str) -> Result<SheetId, String> {
    active_data_sheet_id(doc)
        .filter(|id| !doc.is_sheet_frozen(id))
        .ok_or_else(|| crate::menus::tooltips::command_disabled_reason_for_app(app, cmd).to_owned())
}

fn no_cells_selected_reason(app: &UiApp) -> String {
    crate::i18n::tr(&app.locale, "studio.disabled.select_cells_first").to_owned()
}

fn build_table_exclude_cells_params(app: &UiApp, doc: &ProjectDocument) -> Result<Value, String> {
    let id = shown_table_for_cell_command(app, doc, "table.excludeCells")?;
    let ds = doc.data_sheet(&id).ok_or_else(|| format!("data sheet `{id}` not found"))?;
    let total_rows = ds.archetype.row_count();
    let total_cols = ds.archetype.column_count();
    if total_rows == 0 || total_cols == 0 {
        return Err(format!("data sheet `{id}` has no data cells for `table.excludeCells`"));
    }
    if let Some((x_row, x_subcol)) = app.grid.active_x_cell_for_sheet(&id)
        && matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_))
    {
        let row = x_row.min(total_rows - 1);
        let cur_excl = ds.x_or_time_cell(row, x_subcol).is_some_and(|c| c.excluded);
        return Ok(json!({ "sheet_id": id.as_str(), "target": "x", "row": row, "subcol": x_subcol, "excluded": !cur_excl }));
    }
    if let Some(selection) = resolve_grid_selection(app, ds)
        && let Some(first) = selection.first_coord()
    {
        let next_excl = !ds.cell(first).is_some_and(|c| c.excluded);
        let (target, cells) = selection.command_target();
        return Ok(json!({ "sheet_id": id.as_str(), target: cells, "excluded": next_excl }));
    }
    Err(no_cells_selected_reason(app))
}

pub(crate) fn build_table_context_params(app: &UiApp, doc: &ProjectDocument, cmd: &str) -> Result<Value, String> {
    if cmd == "table.excludeCells" {
        return build_table_exclude_cells_params(app, doc);
    }
    if cmd == "table.setXCells" {
        let id = shown_table_for_cell_command(app, doc, cmd)?;
        let ds = doc.data_sheet(&id).ok_or_else(|| format!("data sheet `{id}` not found"))?;
        let row_limit = ds.archetype.row_count().max(1);
        let (raw_row, subcol) = app.grid.active_x_cell_for_sheet(&id).unwrap_or((0, 0));
        let row = raw_row.min(row_limit - 1);
        let existing = ds.x_or_time_cell(row, subcol).map_or(Value::Null, |c| cell_value_to_json(&c.value));
        return Ok(json!({ "sheet_id": id.as_str(), "row": row, "subcol": subcol, "value": existing }));
    }

    let id = shown_table_for_cell_command(app, doc, cmd)?;
    let ds = doc.data_sheet(&id).ok_or_else(|| format!("data sheet `{id}` not found"))?;
    let total_rows = ds.archetype.row_count();
    let total_cols = ds.archetype.column_count();
    if total_rows == 0 || total_cols == 0 {
        return Err(format!("data sheet `{id}` has no data cells for `{cmd}`"));
    }

    let fallback_col = first_editable_col_idx(ds).min(total_cols - 1);
    let active = app.grid.active_cell_for_sheet(&id).unwrap_or_default();
    let row = active.row.min(total_rows - 1);
    let col = if active.col < total_cols { active.col } else { fallback_col };
    let max_subcol = crate::grid_view::data_set_subcolumn_count(&ds.archetype, col).saturating_sub(1);
    let subcol = active.subcol.min(max_subcol);

    match cmd {
        "table.duplicateColumn" => Ok(json!({ "sheet_id": id.as_str(), "col": col })),
        "table.setCell" => {
            let existing = ds.cell(CellCoord::new(row, col, subcol)).map_or(Value::Null, |c| cell_value_to_json(&c.value));
            Ok(json!({ "sheet_id": id.as_str(), "row": row, "col": col, "subcol": subcol, "value": existing }))
        }
        "table.setCells" => {
            let existing = ds.cell(CellCoord::new(row, col, subcol)).map_or(Value::Null, |c| cell_value_to_json(&c.value));
            Ok(json!({ "sheet_id": id.as_str(), "edits": [{ "row": row, "col": col, "subcol": subcol, "value": existing }] }))
        }
        "table.clearCells" => {
            if let Some(selection) = resolve_grid_selection(app, ds) {
                let (target, cells) = selection.command_target();
                Ok(json!({ "sheet_id": id.as_str(), target: cells }))
            } else {
                Err(no_cells_selected_reason(app))
            }
        }
        _ => Ok(json!({ "sheet_id": id.as_str() })),
    }
}

fn resolve_analysis_export_graph_layout_info_route(doc: &ProjectDocument, base_cmd: &str) -> Result<Option<HostCommandRoute>, String> {
    let route = match base_cmd {
        "analyze.run" => HostCommandRoute::engine("analyze.run", json!({})),
        "transform.run" => HostCommandRoute::ui_sheet("ui.analyze.open", resolve_data_sheet_id(doc)),
        "fit.listUserEquations" | "fit.getUserEquation" | "fit.saveUserEquation" | "fit.deleteUserEquation" | "fit.cloneBuiltinEquation" => {
            HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_data_sheet_id(doc), Some(base_cmd))
        }
        "analysis.updateParams" => HostCommandRoute::dialog(HostDialogOpener::EditAnalysisParameters, resolve_result_sheet_id(doc), None),
        "analysis.retargetData" => HostCommandRoute::dialog(HostDialogOpener::ChangeDataAnalyzed, resolve_result_sheet_id(doc), None),
        "file.export_svg" | "file.export_pdf" | "file.export_png" => {
            let engine_id = match base_cmd {
                "file.export_svg" => "export.svg",
                "file.export_pdf" => "export.pdf",
                _ => "export.png",
            };
            let params = build_shared_sheet_engine_params(doc, engine_id, true)?
                .ok_or_else(|| format!("no graph or layout sheet available for `{engine_id}`"))?;
            HostCommandRoute::engine(engine_id, params)
        }
        "export.pptx" => {
            let id = resolve_renderable_sheet_id(doc).ok_or_else(|| String::from("no graph or layout sheet available for `export.pptx`"))?;
            HostCommandRoute::engine("export.pptx", json!({ "sheet_ids": [id.as_str()] }))
        }
        "export.docx" => {
            if let Some(id) = resolve_renderable_sheet_id(doc) {
                HostCommandRoute::engine("export.docx", json!({ "figure_sheet_ids": [id.as_str()] }))
            } else if let Some(id) = resolve_result_sheet_id(doc) {
                HostCommandRoute::engine("export.docx", json!({ "result_sheet_ids": [id.as_str()] }))
            } else {
                return Err(String::from("no graph, layout, or result sheet available for `export.docx`"));
            }
        }
        "graph.applyStyle" => HostCommandRoute::ui_sheet("edit.pasteGraphStyle", resolve_graph_sheet_id(doc)),
        "graph.applyStyleFrom" => HostCommandRoute::dialog(HostDialogOpener::ApplyStyleFrom, resolve_graph_sheet_id(doc), None),
        "sheet.applyPipeline" => HostCommandRoute::dialog(HostDialogOpener::ApplyPipeline, resolve_data_sheet_id(doc), None),
        "graph.updateFigureStyle" | "graph.restoreAdvisories" => {
            let id = resolve_graph_sheet_id(doc).ok_or_else(|| format!("no graph sheet available for `{base_cmd}`"))?;
            HostCommandRoute::engine(base_cmd, json!({ "sheet_id": id.as_str() }))
        }
        "graph.dismissAdvisory" => {
            let id = resolve_graph_sheet_id(doc).ok_or_else(|| String::from("no graph sheet available for `graph.dismissAdvisory`"))?;
            HostCommandRoute::engine("graph.dismissAdvisory", json!({ "sheet_id": id.as_str(), "code": "advisory_overplotting" }))
        }
        "graph.setDirectLabelOffset" => {
            let id = resolve_graph_sheet_id(doc).ok_or_else(|| String::from("no graph sheet available for `graph.setDirectLabelOffset`"))?;
            HostCommandRoute::engine("graph.setDirectLabelOffset", json!({ "sheet_id": id.as_str(), "series_index": 0, "offset_pt": [0.0, 0.0] }))
        }
        "graph.linkAxes" => {
            let id = resolve_graph_sheet_id(doc).ok_or_else(|| String::from("no graph sheet available for `graph.linkAxes`"))?;
            HostCommandRoute::engine("graph.linkAxes", json!({ "axis": "y", "sheet_ids": [id.as_str()] }))
        }
        "graph.unlinkAxes" => {
            let id = resolve_graph_sheet_id(doc).ok_or_else(|| String::from("no graph sheet available for `graph.unlinkAxes`"))?;
            HostCommandRoute::engine("graph.unlinkAxes", json!({ "sheet_id": id.as_str(), "axis": "y" }))
        }
        "edit.pasteResultTable" => {
            let src = resolve_result_sheet_id(doc).ok_or_else(|| String::from("no result sheet available for `edit.pasteResultTable`"))?;
            let target =
                resolve_renderable_sheet_id(doc).ok_or_else(|| String::from("no graph or layout sheet available for `edit.pasteResultTable`"))?;
            HostCommandRoute::engine("edit.pasteResultTable", json!({ "source_sheet_id": src.as_str(), "target_sheet_id": target.as_str() }))
        }
        "edit.pasteImage" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_renderable_sheet_id(doc), Some(base_cmd)),
        "graph.insertImage" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_graph_sheet_id(doc), Some(base_cmd)),
        "graph.updateImage" => HostCommandRoute::ui_sheet("ui.image.format.open", resolve_graph_sheet_id(doc)),
        "layout.insertImage" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_layout_sheet_id(doc), Some(base_cmd)),
        "layout.updateImage" => HostCommandRoute::ui_sheet("ui.image.format.open", resolve_layout_sheet_id(doc)),
        "layout.distribute" => {
            let id = resolve_layout_sheet_id(doc).ok_or_else(|| String::from("no layout sheet available for `layout.distribute`"))?;
            HostCommandRoute::engine("layout.distribute", json!({ "sheet_id": id.as_str(), "axis": "horizontal", "mode": "even_span" }))
        }
        "layout.equalizeScaling" => {
            let id = resolve_layout_sheet_id(doc).ok_or_else(|| String::from("no layout sheet available for `layout.equalizeScaling`"))?;
            HostCommandRoute::engine("layout.equalizeScaling", json!({ "sheet_id": id.as_str(), "mode": "match_smallest" }))
        }
        "layout.reorderPanel" => {
            let id = resolve_layout_sheet_id(doc).ok_or_else(|| String::from("no layout sheet available for `layout.reorderPanel`"))?;
            HostCommandRoute::engine("layout.reorderPanel", json!({ "sheet_id": id.as_str(), "panel_index": 0, "action": "bring_to_front" }))
        }
        "layout.removePanel" => {
            let id = resolve_layout_sheet_id(doc).ok_or_else(|| String::from("no layout sheet available for `layout.removePanel`"))?;
            HostCommandRoute::engine("layout.removePanel", json!({ "sheet_id": id.as_str(), "panel_index": 0 }))
        }
        "info.create" => HostCommandRoute::engine("info.create", default_info_create_params(doc)),
        "info.linkToDataSheet" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_info_sheet_id(doc), Some(base_cmd)),
        "info.setNote" => HostCommandRoute::dialog(HostDialogOpener::InfoNotesEditor, resolve_info_sheet_id(doc), None),
        "info.setConstant" | "info.removeConstant" => {
            HostCommandRoute::dialog(HostDialogOpener::InfoConstantHookPicker, resolve_info_sheet_id(doc), None)
        }
        _ => return Ok(None),
    };
    Ok(Some(route))
}

pub fn open_host_dialog(app: &mut UiApp, opener: HostDialogOpener, target_sheet_id: Option<&str>, query: Option<&str>) -> Result<Value, String> {
    let parsed_target = target_sheet_id.and_then(|raw| SheetId::try_new(raw).ok());
    let open_welcome = |app: &mut UiApp, mode: WelcomeMode, label: &str| {
        app.nav.welcome.open = true;
        app.nav.welcome.mode = mode;
        Ok(json!({ "dialog": "WelcomeWizard", "mode": label }))
    };
    match opener {
        HostDialogOpener::WelcomeEmptyTable => open_welcome(app, WelcomeMode::EmptyTypedTable, "EmptyTypedTable"),
        HostDialogOpener::WelcomeOpenProject => open_welcome(app, WelcomeMode::TutorialSample, "TutorialSample"),
        HostDialogOpener::WelcomeFromTemplate => open_welcome(app, WelcomeMode::FromTemplate, "FromTemplate"),
        HostDialogOpener::ImportWizardPaste => {
            let target = parsed_target.or_else(|| active_data_sheet_id(app.session.document()));
            app.shell.grid.import.open = true;
            app.shell.grid.import.is_live_link = false;
            app.shell.grid.import.origin_kind = ImportOriginKind::Clipboard;
            app.shell.grid.import.target_sheet_id = target;
            Ok(json!({ "dialog": "ImportPasteWizard", "is_live_link": false }))
        }
        HostDialogOpener::ImportWizardPasteLink => {
            let target = parsed_target.or_else(|| active_data_sheet_id(app.session.document()));
            app.shell.grid.import.open = true;
            app.shell.grid.import.is_live_link = true;
            app.shell.grid.import.target_sheet_id = target;
            Ok(json!({ "dialog": "ImportPasteWizard", "is_live_link": true }))
        }
        HostDialogOpener::ImportDataPreview => {
            app.open_spreadsheet_import_request(&crate::SpreadsheetImportRequest::choose_file(crate::SpreadsheetImportTrigger::MenuOrCommand))?;
            Ok(json!({ "dialog": "ImportDataPreview" }))
        }
        HostDialogOpener::VariablesDialog => {
            let doc = app.session.document();
            let sid = parsed_target
                .or_else(|| resolve_mv_sheet_id(doc))
                .ok_or_else(|| String::from("Variables dialog requires a MultipleVariables table"))?;
            let ds = doc.data_sheet(&sid).ok_or_else(|| format!("data sheet `{sid}` not found"))?;
            let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
                return Err(format!("sheet `{sid}` is not a MultipleVariables table"));
            };
            let col = app.shell.grid.active_cell_for_sheet(&sid).map_or(0, |c| c.col).min(mv.variables.len().saturating_sub(1));
            app.shell.grid.variables_dialog.open_for_column(ds, col);
            Ok(json!({ "dialog": "VariablesDialog", "sheet_id": sid.as_str(), "column": col }))
        }
        HostDialogOpener::EditAnalysisParameters => {
            let doc = app.session.document();
            let sid = parsed_target
                .or_else(|| resolve_result_sheet_id(doc))
                .ok_or_else(|| String::from("no result sheet available to edit analysis parameters"))?;
            if !app.shell.canvas_dialogs.open_edit_parameters(doc, &sid) {
                return Err(format!("result sheet `{sid}` not found"));
            }
            Ok(json!({ "dialog": "EditAnalysisParameters", "result_sheet_id": sid.as_str() }))
        }
        HostDialogOpener::ChangeDataAnalyzed => {
            let doc = app.session.document();
            let sid = parsed_target
                .or_else(|| resolve_result_sheet_id(doc))
                .ok_or_else(|| String::from("no result sheet available to retarget analyzed data"))?;
            if !app.shell.canvas_dialogs.open_change_data_analyzed(doc, &sid) {
                return Err(format!("result sheet `{sid}` not found"));
            }
            Ok(json!({ "dialog": "ChangeDataAnalyzed", "result_sheet_id": sid.as_str() }))
        }
        HostDialogOpener::ApplyStyleFrom => {
            let doc = app.session.document();
            let gid =
                parsed_target.or_else(|| resolve_graph_sheet_id(doc)).ok_or_else(|| String::from("no graph sheet available to copy style onto"))?;
            if !app.shell.canvas_dialogs.open_apply_style_from(doc, &gid) {
                return Err(format!("graph sheet `{gid}` not found"));
            }
            Ok(json!({ "dialog": "ApplyStyleFrom", "target_graph_id": gid.as_str() }))
        }
        HostDialogOpener::ApplyPipeline => {
            let doc = app.session.document();
            let targets: Vec<SheetId> = parsed_target.or_else(|| resolve_data_sheet_id(doc)).into_iter().collect();
            if !app.shell.canvas_dialogs.open_apply_pipeline_targets(doc, &targets) {
                return Err(String::from("no data sheet available to apply a pipeline onto"));
            }
            Ok(json!({
                "dialog": "ApplyPipeline",
                "target_sheet_ids": app.shell.canvas_dialogs.apply_pipeline.target_sheet_ids.iter().map(SheetId::as_str).collect::<Vec<_>>()
            }))
        }
        HostDialogOpener::InfoNotesEditor => {
            let doc = app.session.document();
            let iid = parsed_target.or_else(|| resolve_info_sheet_id(doc)).ok_or_else(|| String::from("no info sheet available to edit notes"))?;
            let notes = doc.info_sheet(&iid).map_or_else(String::new, |i| i.notes_markdown.clone());
            app.shell.inline_editor.begin(InlineEditorTarget::InfoNotes { sheet_id: iid.clone() }, notes);
            Ok(json!({ "editor": "InfoNotes", "sheet_id": iid.as_str() }))
        }
        HostDialogOpener::InfoConstantHookPicker => {
            let doc = app.session.document();
            let iid = parsed_target
                .or_else(|| resolve_info_sheet_id(doc))
                .or_else(|| resolve_any_sheet_id(doc))
                .ok_or_else(|| String::from("no info or target sheet available for constant picker"))?;
            app.shell.canvas_dialogs.open_hook_picker_with_locale(doc, &iid, None, &app.shell.locale_preset);
            Ok(json!({ "dialog": "ConstantHookPicker", "target_sheet_id": iid.as_str() }))
        }
        HostDialogOpener::Checkpoints => {
            let doc = app.session.document();
            app.shell.canvas_dialogs.open_checkpoints(doc);
            Ok(json!({ "dialog": "Checkpoints", "count": doc.checkpoints.len() }))
        }
        HostDialogOpener::CommandPalette => {
            app.canvas_dialogs.open_command_palette();
            if let Some(q) = query {
                app.canvas_dialogs.command_palette.query = q.to_owned();
            }
            Ok(json!({ "dialog": "CommandPalette", "query": app.canvas_dialogs.command_palette.query }))
        }
        HostDialogOpener::Preferences => {
            let shortcuts = app.shortcuts.clone();
            app.egui_views.app_modals.open_preferences(&shortcuts, None);
            Ok(json!({ "dialog": "Preferences" }))
        }
        HostDialogOpener::DeleteSheetConfirm => {
            let sid = parsed_target
                .or_else(|| app.session.document().active_sheet_id.clone())
                .ok_or_else(|| String::from("no active sheet available for `sheet.delete`"))?;
            let mut intents = crate::egui_shell::PendingUiIntents::default();
            intents.push(crate::egui_shell::UiIntent::RequestDeleteSheet { sheet_id: sid.clone() });
            intents.commit_if_settled(app, false).map_err(|err| err.to_string())?;
            let confirmation_required = app.egui_views.leading_dock.delete_confirm.is_some();
            Ok(json!({
                "dialog": if confirmation_required { "NavigatorDeleteConfirm" } else { "DeletedSheet" },
                "sheet_id": sid.as_str(),
                "confirmation_required": confirmation_required,
            }))
        }
    }
}

fn shortcut_uses_desktop_routing(command_id: &str) -> bool {
    if is_desktop_host_routed_command(command_id)
        || matches!(
            command_id,
            "sheet.createData"
                | "ui.analyze.open"
                | "ui.editParams.open"
                | "ui.print.open"
                | "ui.changeGraphType.open"
                | "ui.zoom.in"
                | "ui.zoom.out"
                | "ui.zoom.fitSheet"
                | "view.zoomActualSize"
                | "app.preferences"
                | "app.quit"
                | "file.quit"
                | "ui.theme.set"
                | "ui.locale.set"
                | "ui.previewFilter.set"
                | "ui.workspace.preset"
                | "ui.workspace.reset"
                | "ui.canvas.applyPreset"
                | "ui.shortcut.set"
                | "ui.result.applyRemediation"
                | "ui.event.dispatch"
        )
    {
        return true;
    }
    cmd::registry()
        .get(command_id)
        .is_some_and(|spec| (spec.input_schema)().get("required").and_then(Value::as_array).is_some_and(|arr| !arr.is_empty()))
}

fn zoom_step_shortcut_targets_canvas(app: &UiApp, command_id: &str) -> bool {
    let doc = app.document();
    let active_is_canvas = !app.nav.welcome.open
        && !app.nav.gallery.open
        && doc.active_sheet_id.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some());
    let default_combo = if command_id == "ui.zoom.in" { "Cmd+=" } else { "Cmd+-" };
    let custom = app.shortcuts.active_combo(command_id).is_some_and(|c| c != default_combo);
    active_is_canvas || custom
}

/// Match a customized key combination in `app.shortcuts` to a desktop-routed command ID.
#[must_use]
pub fn match_routed_host_shortcut(app: &UiApp, key: &str, modifiers: KeyModifiers) -> Option<String> {
    if (modifiers.meta || modifiers.ctrl) && !modifiers.alt && !modifiers.shift && key.eq_ignore_ascii_case("v") {
        // Let clipboard paste shortcut use host pasteboard instead of opening Paste Special wizard.
        return None;
    }
    let on_result_sheet = app.is_result_sheet_shortcut_context();
    for candidate in build_shortcut_candidates(key, modifiers) {
        if let Some(matched) = app.shortcuts.handle_key_combo_for_context(&candidate, on_result_sheet)
            && shortcut_uses_desktop_routing(&matched.command_id)
        {
            if matches!(matched.command_id.as_str(), "ui.zoom.in" | "ui.zoom.out") && !zoom_step_shortcut_targets_canvas(app, &matched.command_id) {
                return None;
            }
            return Some(matched.command_id);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, TableArchetype};
    use curvebook_engine::Session;
    use curvebook_tools::GridCellCoord;

    use super::resolve_host_command_route;
    use crate::UiApp;
    use crate::control_io::host_routing::HostCommandRoute;

    #[test]
    fn native_menu_exclude_cells_honors_discontiguous_selection_cb1876() {
        let mut doc = ProjectDocument::default();
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 4).expect("column table");
        for r in 0..4 {
            col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        }
        doc.add_data_sheet(DataSheet::new("d1", "Data 1", TableArchetype::Column(col)).expect("sheet")).expect("add");
        doc.select_in_navigator(&SheetId::new("d1")).expect("select");
        let mut app = UiApp::from_session(Session::from_document(doc));
        app.sync_views();

        app.grid.set_selected_coords_for_sheet(&SheetId::new("d1"), vec![GridCellCoord::new(0, 0, 0), GridCellCoord::new(2, 0, 0)]);

        let route = resolve_host_command_route(&app, None, "table.excludeCells").expect("route");
        let HostCommandRoute::EngineCommand { engine_command_id, params } = route else {
            panic!("expected engine command route for table.excludeCells");
        };
        assert_eq!(engine_command_id, "table.excludeCells");
        assert!(params.get("cells").is_some(), "discontiguous selection must emit `cells`, got {params}");
        assert!(params.get("range").is_none(), "discontiguous selection must not emit bounding `range`");

        app.execute_command(&engine_command_id, params).expect("execute excludeCells");
        let ds = app.document().data_sheet(&SheetId::new("d1")).expect("d1");
        assert!(ds.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| c.excluded), "row 0 must be excluded");
        assert!(!ds.cell(CellCoord::new(1, 0, 0)).is_some_and(|c| c.excluded), "unselected row 1 must NOT be excluded");
        assert!(ds.cell(CellCoord::new(2, 0, 0)).is_some_and(|c| c.excluded), "row 2 must be excluded");
    }

    #[test]
    fn cell_commands_act_only_on_a_table_that_is_shown_and_selected() {
        use crate::control_io::host_routing::contextual_command_params;
        use crate::egui_shell::UiIntent;
        use crate::menus::tooltips::{command_disabled_reason_for_app, command_tooltip};
        use serde_json::json;

        let mut app = UiApp::new();
        for (cmd, params) in [
            ("sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false })),
            ("table.setCell", json!({ "sheet_id": "d", "row": 1, "col": 0, "subcol": 0, "value": 5.0 })),
            ("graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d" })),
        ] {
            app.execute_command(cmd, params).expect("setup");
        }
        let d = SheetId::new("d");
        let commands = ["table.excludeCells", "table.clearCells", "table.duplicateColumn", "table.setCell", "table.setXCells"];
        let ui_exclude = "ui.grid.excludeWithReason";
        for selected in [false, true] {
            if selected {
                app.grid.select_single_for_sheet(&d, GridCellCoord::new(1, 0, 0));
            } else {
                app.grid.clear_selection();
            }
            app.execute_command("sheet.select", json!({ "sheet_id": "g" })).expect("show graph");
            let reason = command_disabled_reason_for_app(&app, "ui.table.clear");
            for cmd in commands {
                assert_eq!(command_tooltip(&app, cmd).map(|t| t.enabled), Some(false), "{cmd}");
                assert_eq!(command_disabled_reason_for_app(&app, cmd), reason, "{cmd}");
                assert_eq!(resolve_host_command_route(&app, None, cmd), Err(reason.to_owned()), "{cmd}");
            }
            for cmd in ["table.excludeCells", "table.clearCells", ui_exclude] {
                assert!(!contextual_command_params(&app, cmd).to_string().contains("\"d\""), "{cmd}");
            }
            assert_eq!(command_tooltip(&app, ui_exclude).map(|t| t.enabled), Some(false));
            assert_eq!(command_disabled_reason_for_app(&app, ui_exclude), reason);
            let seq = app.mutation_seq();
            assert!(crate::dispatch_ui_command(&mut app, ui_exclude, &json!({ "commit": true })).is_err());
            for (cmd, is_ui) in
                [("table.excludeCells", false), ("table.clearCells", false), ("table.excludeCellsWithReason", false), (ui_exclude, true)]
            {
                let route = crate::egui_shell::command_palette::resolve_shell_command_route(&app, cmd, is_ui);
                let mut intents = crate::egui_shell::PendingUiIntents::new();
                match route {
                    Some(crate::egui_shell::command_palette::PaletteCommandRoute::EngineCommand { command_id, params }) => {
                        intents.push(UiIntent::EngineCommand { command_id, params });
                    }
                    Some(crate::egui_shell::command_palette::PaletteCommandRoute::UiCommand { command_id, params }) => {
                        intents.push_ui(command_id, params)
                    }
                    _ => {}
                }
                let _ = intents.commit_all_if_settled(&mut app, false);
            }
            assert_eq!(app.mutation_seq(), seq, "nothing may change while the table is hidden");
            assert!(!matches!(app.canvas_dialogs.active_dialog, crate::ActiveDialog::ExcludeWithReason { .. }));

            app.execute_command("sheet.select", json!({ "sheet_id": "d" })).expect("show table");
            assert_eq!(command_tooltip(&app, "table.excludeCells").map(|t| t.enabled), Some(true));
            let route = resolve_host_command_route(&app, None, "table.excludeCells");
            if selected {
                let Ok(HostCommandRoute::EngineCommand { engine_command_id, params }) = route else { panic!("{route:?}") };
                app.execute_command(&engine_command_id, params).expect("exclude");
                let ds = app.document().data_sheet(&d).expect("d");
                assert!(ds.cell(CellCoord::new(1, 0, 0)).is_some_and(|c| c.excluded));
                assert!(!ds.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| c.excluded));
            } else {
                assert_eq!(route, Err(super::no_cells_selected_reason(&app)));
            }
        }
    }
}
