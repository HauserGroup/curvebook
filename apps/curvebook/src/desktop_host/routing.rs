#![forbid(unsafe_code)]

//! Desktop command routing, interactive dialog openers, and keyboard shortcut matching.

use std::path::Path;

use curvebook_doc::{CellCoord, CellValue, ProjectDocument, SheetId, SheetSection, TableArchetype, VariableSource};
use curvebook_engine::cmd as engine_cmd;
use curvebook_ui_egui::grid_view::ImportOriginKind;
use curvebook_ui_egui::control_io::host_routing::{
    active_data_sheet_id, build_sort_rows_params, next_locale_code, next_preview_filter_name, next_theme_mode_name, resolve_any_sheet_id,
    resolve_data_sheet_id, resolve_graph_sheet_id, resolve_info_sheet_id, resolve_layout_sheet_id, resolve_mv_sheet_id,
    resolve_renderable_sheet_id, resolve_result_sheet_id, resolve_uninit_or_graph_sheet_id, resolve_xy_or_data_sheet_id, sheet_id_obj_or_empty,
    split_variant_command,
};
use curvebook_ui_egui::interaction::{InlineEditorTarget, KeyModifiers, build_shortcut_candidates};
use curvebook_ui_egui::menus::{TOOLBAR_BUTTONS, is_desktop_host_routed_command};
use curvebook_ui_egui::workspace_nav::WelcomeMode;
use curvebook_ui_egui::UiApp;
use serde_json::{Value, json};

/// Interactive dialog, wizard, or inline editor opened directly on [`UiApp`] when a menu/shortcut
/// command needs user-supplied parameters rather than executing a headless engine command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopDialogOpener {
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
    InfoNotesEditor,
    InfoConstantHookPicker,
    Checkpoints,
    CommandPalette,
    Preferences,
}

/// Resolved desktop command dispatch plan produced by [`resolve_desktop_command_route`].
#[derive(Debug, Clone, PartialEq)]
pub enum DesktopCommandRoute {
    /// Window lifecycle or host clipboard command handled directly by [`DesktopHostRuntime`].
    HostAction { action: &'static str },
    /// UI command executed through [`curvebook_ui_egui::dispatch_ui_command`].
    UiCommand { ui_command_id: String, params: Value },
    /// Interactive UI dialog, wizard, or inline editor opened directly on [`UiApp`].
    UiDialogOpener { kind: DesktopDialogOpener, target_sheet_id: Option<String>, query: Option<String> },
    /// Engine command executed with non-null context parameters synthesized from active [`UiApp`] state.
    EngineCommand { engine_command_id: String, params: Value },
}

impl DesktopCommandRoute {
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

    fn dialog(kind: DesktopDialogOpener, target: Option<SheetId>, query: Option<&str>) -> Self {
        Self::UiDialogOpener { kind, target_sheet_id: target.map(|id| id.as_str().to_owned()), query: query.map(str::to_owned) }
    }
}

fn canvas_preset_route(target: Option<SheetId>, variant: Option<&str>) -> DesktopCommandRoute {
    let mut params = sheet_id_obj_or_empty(target);
    if let Some(obj) = params.as_object_mut() {
        obj.insert(String::from("preset"), Value::String(variant.unwrap_or("SingleColumn88mm").to_owned()));
        obj.insert(String::from("resize_mode"), Value::String(String::from("KeepTypographyPt")));
    }
    DesktopCommandRoute::ui("ui.canvas.applyPreset", params)
}

fn inspector_tab_route(doc: &ProjectDocument, tab: &str) -> DesktopCommandRoute {
    let mut params = sheet_id_obj_or_empty(resolve_graph_sheet_id(doc));
    if let Some(obj) = params.as_object_mut() {
        obj.insert(String::from("tab"), Value::String(tab.to_owned()));
    }
    DesktopCommandRoute::ui("ui.inspector.open", params)
}

fn required_sheet_engine_route(
    target: Option<SheetId>,
    missing_msg: impl FnOnce() -> String,
    cmd: &str,
) -> Result<Option<DesktopCommandRoute>, String> {
    let id = target.ok_or_else(missing_msg)?;
    Ok(Some(DesktopCommandRoute::engine(cmd, json!({ "sheet_id": id.as_str() }))))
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
pub fn resolve_desktop_command_route(app: &UiApp, session_file_path: Option<&Path>, command_id: &str) -> Result<DesktopCommandRoute, String> {
    let trimmed = command_id.trim();
    if trimmed.is_empty() {
        return Err(String::from("command_id must not be empty"));
    }
    let (base_cmd, variant) = split_variant_command(trimmed);
    if let Some(btn) = TOOLBAR_BUTTONS.iter().find(|b| b.id == base_cmd) {
        return resolve_desktop_command_route(app, session_file_path, btn.command_id);
    }
    let doc = app.document();

    if let Some(route) = resolve_host_or_ui_route(app, doc, base_cmd, variant)? {
        return Ok(route);
    }
    if let Some(route) = resolve_project_or_sheet_route(doc, session_file_path, base_cmd)? {
        return Ok(route);
    }
    if let Some(route) = resolve_table_route(app, doc, base_cmd)? {
        return Ok(route);
    }
    if let Some(route) = resolve_analysis_export_graph_layout_info_route(doc, base_cmd, variant)? {
        return Ok(route);
    }

    Ok(DesktopCommandRoute::engine(base_cmd, json!({})))
}

fn resolve_host_or_ui_route(
    app: &UiApp,
    doc: &ProjectDocument,
    base_cmd: &str,
    variant: Option<&str>,
) -> Result<Option<DesktopCommandRoute>, String> {
    let route = match base_cmd {
        "window.new" | "file.newWindow" => DesktopCommandRoute::host("window.new"),
        "window.close" | "file.close" => DesktopCommandRoute::host("window.close"),
        "file.quit" | "app.quit" => DesktopCommandRoute::host("app.quit"),
        "edit.cut" => DesktopCommandRoute::host("edit.cut"),
        "edit.copy" => DesktopCommandRoute::host("edit.copy"),
        "ui.clipboard.copyForSlides" => DesktopCommandRoute::host("ui.clipboard.copyForSlides"),
        "edit.paste" => DesktopCommandRoute::host("edit.paste"),
        "table.pasteTranspose" => DesktopCommandRoute::host("table.pasteTranspose"),
        "toolbar.format" => DesktopCommandRoute::ui_sheet("ui.inspector.open", resolve_graph_sheet_id(doc)),
        "file.print" => DesktopCommandRoute::ui_sheet("ui.print.open", resolve_any_sheet_id(doc)),
        "ui.import.data.open" => DesktopCommandRoute::dialog(DesktopDialogOpener::ImportDataPreview, None, None),
        "ui.export.allTablesCsv" => DesktopCommandRoute::ui("ui.export.allTablesCsv.open", json!({})),
        "ui.theme.set" => DesktopCommandRoute::ui("ui.theme.set", json!({ "mode": variant.unwrap_or_else(|| next_theme_mode_name(app.theme.mode)) })),
        "ui.previewFilter.set" => DesktopCommandRoute::ui(
            "ui.previewFilter.set",
            json!({ "filter": variant.unwrap_or_else(|| next_preview_filter_name(app.preview_filter)) }),
        ),
        "ui.workspace.reset" => DesktopCommandRoute::ui("ui.workspace.reset", json!({})),
        "ui.locale.set" => DesktopCommandRoute::ui("ui.locale.set", json!({ "locale": variant.unwrap_or_else(|| next_locale_code(&app.locale)) })),
        "ui.canvas.applyPreset" => canvas_preset_route(resolve_renderable_sheet_id(doc), variant),
        "ui.shortcut.set" => DesktopCommandRoute::dialog(DesktopDialogOpener::CommandPalette, None, Some("shortcut")),
        "ui.brush.point" => {
            let params = match (resolve_data_sheet_id(doc), app.grid.tool.active, app.brushed_cell.as_ref()) {
                (Some(id), Some(c), _) => json!({ "sheet_id": id.as_str(), "row": c.row, "col": c.col, "subcol": c.subcol }),
                (_, None, Some(b)) => json!({ "sheet_id": b.sheet_id.as_str(), "row": b.row, "col": b.col, "subcol": b.subcol }),
                (Some(id), None, None) => json!({ "sheet_id": id.as_str(), "row": 0, "col": 0, "subcol": 0 }),
                (None, _, _) => json!({}),
            };
            DesktopCommandRoute::ui("ui.brush.point", params)
        }
        "ui.result.applyRemediation" => DesktopCommandRoute::ui_sheet("ui.result.inspectDiagnostics", resolve_result_sheet_id(doc)),
        "ui.table.openFormulaBar" => DesktopCommandRoute::ui_sheet("ui.table.openFormulaBar", resolve_mv_sheet_id(doc)),
        "ui.event.dispatch" => DesktopCommandRoute::ui(
            "ui.event.dispatch",
            json!({
                "event": { "PointerMove": { "x": 0.0, "y": 0.0, "modifiers": { "shift": false, "ctrl": false, "alt": false, "meta": false } } },
                "metrics": { "logical_width": 1024.0, "logical_height": 640.0, "scale_factor": 1.0 }
            }),
        ),
        "app.preferences" => DesktopCommandRoute::dialog(DesktopDialogOpener::Preferences, None, None),
        cmd if cmd.starts_with("ui.") || matches!(cmd, "app.about" | "app.cite" | "app.feedback") => DesktopCommandRoute::ui(cmd, json!({})),
        _ => return Ok(None),
    };
    Ok(Some(route))
}

fn resolve_project_or_sheet_route(
    doc: &ProjectDocument,
    session_file_path: Option<&Path>,
    base_cmd: &str,
) -> Result<Option<DesktopCommandRoute>, String> {
    let route = match base_cmd {
        "edit.undo" | "edit.redo" | "file.new" | "project.new" | "project.inspect" | "project.recalculate" | "layout.create" => {
            DesktopCommandRoute::engine(base_cmd, json!({}))
        }
        "project.open" | "project.merge" | "file.open" | "file.open_unpacked_dir" => {
            DesktopCommandRoute::dialog(DesktopDialogOpener::WelcomeOpenProject, None, None)
        }
        "project.instantiateTemplate" => DesktopCommandRoute::dialog(DesktopDialogOpener::WelcomeFromTemplate, None, None),
        "project.save" | "file.save" | "project.saveAs" | "file.save_as" => {
            let params = match session_file_path {
                Some(path) => json!({ "path": path.to_string_lossy(), "unpacked": false }),
                None => json!({ "return_bytes": true }),
            };
            DesktopCommandRoute::engine("project.save", params)
        }
        "project.saveTemplate" | "project.exportPzfx" | "project.exportPrism" => {
            DesktopCommandRoute::engine(base_cmd, json!({ "return_bytes": true }))
        }
        "project.createCheckpoint" | "project.listCheckpoints" | "project.restoreCheckpoint" | "project.deleteCheckpoint" => {
            DesktopCommandRoute::dialog(DesktopDialogOpener::Checkpoints, None, None)
        }
        "sheet.rename" | "sheet.updateFloatingNote" | "sheet.deleteFloatingNote" => {
            DesktopCommandRoute::dialog(DesktopDialogOpener::CommandPalette, resolve_any_sheet_id(doc), Some(base_cmd))
        }
        "sheet.createData" => DesktopCommandRoute::dialog(DesktopDialogOpener::WelcomeEmptyTable, None, None),
        "sheet.clonePipeline" => DesktopCommandRoute::ui_sheet("ui.clonePipeline.open", resolve_any_sheet_id(doc)),
        "sheet.extractResultTab" => {
            DesktopCommandRoute::ui_sheet("ui.analyze.open", resolve_result_sheet_id(doc).or_else(|| resolve_data_sheet_id(doc)))
        }
        "sheet.reorder" => DesktopCommandRoute::engine("sheet.reorder", build_sheet_reorder_params(doc)?),
        "sheet.delete"
        | "sheet.duplicate"
        | "sheet.duplicateFamily"
        | "sheet.freeze"
        | "sheet.unfreeze"
        | "sheet.select"
        | "sheet.clearOrigin"
        | "sheet.addFloatingNote" => {
            return required_sheet_engine_route(resolve_any_sheet_id(doc), || format!("no active sheet available for `{base_cmd}`"), base_cmd);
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

fn resolve_table_route(app: &UiApp, doc: &ProjectDocument, base_cmd: &str) -> Result<Option<DesktopCommandRoute>, String> {
    let route = match base_cmd {
        "table.exclusionAuditReport" | "table.simulateXy" => DesktopCommandRoute::engine(base_cmd, json!({})),
        "table.setCell" | "table.setCells" | "table.setXCells" | "table.clearCells" | "table.excludeCells" => {
            DesktopCommandRoute::engine(base_cmd, build_table_context_params(app, doc, base_cmd)?)
        }
        "table.excludeCellsWithReason" => DesktopCommandRoute::ui_sheet("ui.grid.excludeWithReason", resolve_data_sheet_id(doc)),
        "table.randomizeGroups" => DesktopCommandRoute::ui("ui.table.randomizeGroups", json!({})),
        "table.randomSampleRows" => {
            let params = resolve_data_sheet_id(doc).map_or_else(|| json!({}), |id| json!({ "source_sheet_id": id.as_str() }));
            DesktopCommandRoute::ui("ui.table.randomSampleRows", params)
        }
        "table.simulateDistributions" => DesktopCommandRoute::ui("ui.table.simulateDistributions", json!({})),
        "table.convertArchetype" => DesktopCommandRoute::ui_sheet("ui.table.convertArchetype.open", resolve_data_sheet_id(doc)),
        "table.importPlateMap" => DesktopCommandRoute::ui("ui.import.reshape.open", json!({ "mode": "Plate96" })),
        "table.importTidyLong" => DesktopCommandRoute::ui("ui.import.reshape.open", json!({ "mode": "TidyLongPivot" })),
        "table.setCalculatedVariable" => {
            DesktopCommandRoute::ui_sheet("ui.table.openFormulaBar", resolve_mv_sheet_id(doc).or_else(|| resolve_data_sheet_id(doc)))
        }
        "table.unlinkCalculatedVariable" => {
            DesktopCommandRoute::dialog(DesktopDialogOpener::CommandPalette, resolve_mv_sheet_id(doc), Some(base_cmd))
        }
        "table.setVariableRole" | "table.recodeLevels" | "table.setCategoricalOrder" => {
            DesktopCommandRoute::dialog(DesktopDialogOpener::VariablesDialog, resolve_mv_sheet_id(doc), None)
        }
        "table.paste" => DesktopCommandRoute::dialog(DesktopDialogOpener::ImportWizardPaste, active_data_sheet_id(doc), None),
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
            DesktopCommandRoute::engine("table.sortRows", build_sort_rows_params(app, "table.sortRows", None))
        }
        "table.pasteLink" => DesktopCommandRoute::dialog(DesktopDialogOpener::ImportWizardPasteLink, active_data_sheet_id(doc), None),
        "table.importXlsx" | "table.importCsv" => {
            DesktopCommandRoute::dialog(DesktopDialogOpener::ImportDataPreview, active_data_sheet_id(doc), None)
        }
        "table.importPrism" | "table.importPzfx" => {
            DesktopCommandRoute::dialog(DesktopDialogOpener::CommandPalette, active_data_sheet_id(doc), Some(base_cmd))
        }
        "table.setRowTitles" | "table.setGroupTitles" | "table.setTitles" | "table.setSubcolumnTitles" => {
            DesktopCommandRoute::dialog(DesktopDialogOpener::CommandPalette, resolve_data_sheet_id(doc), Some(base_cmd))
        }
        "table.exportCsv" => {
            let target = doc
                .active_sheet_id
                .as_ref()
                .filter(|id| doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some())
                .cloned()
                .or_else(|| resolve_data_sheet_id(doc))
                .or_else(|| resolve_result_sheet_id(doc));
            return required_sheet_engine_route(
                target,
                || String::from("no data or result sheet available for `table.exportCsv`"),
                "table.exportCsv",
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

fn build_table_context_params(app: &UiApp, doc: &ProjectDocument, cmd: &str) -> Result<Value, String> {
    if cmd == "table.setXCells" {
        let id = resolve_xy_or_data_sheet_id(doc).ok_or_else(|| format!("no data sheet available for `{cmd}`"))?;
        let ds = doc.data_sheet(&id).ok_or_else(|| format!("data sheet `{id}` not found"))?;
        let row_limit = ds.archetype.row_count().max(1);
        let (raw_row, subcol) = app.grid.active_x_cell.unwrap_or((0, 0));
        let row = raw_row.min(row_limit - 1);
        let existing = ds.x_or_time_cell(row, subcol).map_or(Value::Null, |c| cell_value_to_json(&c.value));
        return Ok(json!({ "sheet_id": id.as_str(), "row": row, "subcol": subcol, "value": existing }));
    }

    let id = resolve_data_sheet_id(doc).ok_or_else(|| format!("no data sheet available for `{cmd}`"))?;
    let ds = doc.data_sheet(&id).ok_or_else(|| format!("data sheet `{id}` not found"))?;
    let total_rows = ds.archetype.row_count();
    let total_cols = ds.archetype.column_count();
    if total_rows == 0 || total_cols == 0 {
        return Err(format!("data sheet `{id}` has no data cells for `{cmd}`"));
    }

    if cmd == "table.excludeCells"
        && let Some((x_row, x_subcol)) = app.grid.active_x_cell
        && matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_))
    {
        let row = x_row.min(total_rows - 1);
        let cur_excl = ds.x_or_time_cell(row, x_subcol).is_some_and(|c| c.excluded);
        return Ok(json!({ "sheet_id": id.as_str(), "target": "x", "row": row, "subcol": x_subcol, "excluded": !cur_excl }));
    }

    let bounds = app.grid.tool.selection_bounds();
    let fallback_col = first_editable_col_idx(ds).min(total_cols - 1);
    let active = app.grid.tool.active.unwrap_or_default();
    let row = active.row.min(total_rows - 1);
    let col = if active.col < total_cols { active.col } else { fallback_col };
    let subcol = active.subcol;

    match cmd {
        "table.setCell" => {
            let existing = ds.cell(CellCoord::new(row, col, subcol)).map_or(Value::Null, |c| cell_value_to_json(&c.value));
            Ok(json!({ "sheet_id": id.as_str(), "row": row, "col": col, "subcol": subcol, "value": existing }))
        }
        "table.setCells" => {
            let existing = ds.cell(CellCoord::new(row, col, subcol)).map_or(Value::Null, |c| cell_value_to_json(&c.value));
            Ok(json!({ "sheet_id": id.as_str(), "edits": [{ "row": row, "col": col, "subcol": subcol, "value": existing }] }))
        }
        "table.clearCells" => {
            if let Some(first_req) = app.grid.clipboard_target(ds).clear_cells_requests(ds).into_iter().next() {
                Ok(first_req)
            } else {
                Ok(json!({ "sheet_id": id.as_str(), "row": row, "col": col, "subcol": subcol }))
            }
        }
        "table.excludeCells" => {
            let probe = bounds.map_or_else(
                || CellCoord::new(row, col, subcol),
                |(a, _)| CellCoord::new(a.row.min(total_rows - 1), a.col.min(total_cols - 1), a.subcol),
            );
            let next_excl = !ds.cell(probe).is_some_and(|c| c.excluded);
            if let Some((a, b)) = bounds {
                let start_row = a.row.min(total_rows - 1);
                let end_row = b.row.min(total_rows - 1);
                let start_col = a.col.min(total_cols - 1);
                let end_col = b.col.min(total_cols - 1);
                Ok(json!({
                    "sheet_id": id.as_str(),
                    "excluded": next_excl,
                    "range": {
                        "start": { "row": start_row, "col": start_col, "subcol": a.subcol },
                        "end": { "row": end_row, "col": end_col, "subcol": b.subcol }
                    }
                }))
            } else {
                Ok(json!({ "sheet_id": id.as_str(), "row": row, "col": col, "subcol": subcol, "excluded": next_excl }))
            }
        }
        _ => Ok(json!({ "sheet_id": id.as_str() })),
    }
}

fn resolve_analysis_export_graph_layout_info_route(
    doc: &ProjectDocument,
    base_cmd: &str,
    variant: Option<&str>,
) -> Result<Option<DesktopCommandRoute>, String> {
    let route = match base_cmd {
        "analyze.run" => DesktopCommandRoute::engine("analyze.run", json!({})),
        "analysis.add" | "analysis.run" | "stats.run" | "transform.run" | "fit.run" | "stats.pvalueStack" => {
            DesktopCommandRoute::ui_sheet("ui.analyze.open", resolve_data_sheet_id(doc))
        }
        "fit.listUserEquations" | "fit.getUserEquation" | "fit.saveUserEquation" | "fit.deleteUserEquation" | "fit.cloneBuiltinEquation" => {
            DesktopCommandRoute::dialog(DesktopDialogOpener::CommandPalette, resolve_data_sheet_id(doc), Some(base_cmd))
        }
        "analysis.updateParams" => DesktopCommandRoute::dialog(DesktopDialogOpener::EditAnalysisParameters, resolve_result_sheet_id(doc), None),
        "analysis.retargetData" => DesktopCommandRoute::dialog(DesktopDialogOpener::ChangeDataAnalyzed, resolve_result_sheet_id(doc), None),
        "analysis.exportJson" | "analysis.exportCsv" => {
            return required_sheet_engine_route(resolve_result_sheet_id(doc), || format!("no result sheet available for `{base_cmd}`"), base_cmd);
        }
        "result.generateReport" => {
            let id = resolve_result_sheet_id(doc).ok_or_else(|| String::from("no result sheet available for `result.generateReport`"))?;
            DesktopCommandRoute::engine("result.generateReport", json!({ "result_sheet_id": id.as_str() }))
        }
        "export.svg" | "file.export_svg" | "export.pdf" | "file.export_pdf" | "export.png" | "file.export_png" | "export.tiff" => {
            let engine_id = match base_cmd {
                "file.export_svg" => "export.svg",
                "file.export_pdf" => "export.pdf",
                "file.export_png" => "export.png",
                other => other,
            };
            return required_sheet_engine_route(
                resolve_renderable_sheet_id(doc),
                || format!("no graph or layout sheet available for `{engine_id}`"),
                engine_id,
            );
        }
        "graph.exportSvg" | "graph.exportPdf" | "graph.exportPng" | "graph.exportEmf" => {
            return required_sheet_engine_route(resolve_graph_sheet_id(doc), || format!("no graph sheet available for `{base_cmd}`"), base_cmd);
        }
        "layout.exportEmf" => {
            return required_sheet_engine_route(
                resolve_layout_sheet_id(doc),
                || String::from("no layout sheet available for `layout.exportEmf`"),
                "layout.exportEmf",
            );
        }
        _ => return resolve_graph_layout_info_only_route(doc, base_cmd, variant),
    };
    Ok(Some(route))
}

fn resolve_graph_layout_info_only_route(doc: &ProjectDocument, base_cmd: &str, variant: Option<&str>) -> Result<Option<DesktopCommandRoute>, String> {
    let route = match base_cmd {
        "graph.create" => {
            let ds_id = resolve_data_sheet_id(doc).ok_or_else(|| String::from("no data sheet available for `graph.create`"))?;
            DesktopCommandRoute::engine("graph.create", json!({ "data_sheet_id": ds_id.as_str() }))
        }
        "graph.initialize" => {
            return required_sheet_engine_route(
                resolve_uninit_or_graph_sheet_id(doc),
                || String::from("no graph sheet available for `graph.initialize`"),
                "graph.initialize",
            );
        }
        "graph.setKind" => DesktopCommandRoute::ui_sheet("ui.changeGraphType.open", resolve_graph_sheet_id(doc)),
        "graph.setSpec" | "graph.setSeries" => inspector_tab_route(doc, "data"),
        "graph.setAxes" | "graph.setAdditionalTicks" => inspector_tab_route(doc, "axes"),
        "graph.addComparisonBrackets" | "graph.setCompactLetterDisplay" => {
            DesktopCommandRoute::ui_sheet("ui.graph.pairwise.open", resolve_graph_sheet_id(doc))
        }
        "graph.setRegressionOverlay" | "graph.addAnnotation" => {
            DesktopCommandRoute::ui_sheet("ui.graph.insertModelEquation", resolve_graph_sheet_id(doc))
        }
        "graph.formatSelectedPoints" => DesktopCommandRoute::ui_sheet("ui.formatPoints.open", resolve_graph_sheet_id(doc)),
        "graph.applyStyleFrom" => DesktopCommandRoute::dialog(DesktopDialogOpener::ApplyStyleFrom, resolve_graph_sheet_id(doc), None),
        "graph.applyCanvasPreset" => canvas_preset_route(resolve_graph_sheet_id(doc), variant),
        "graph.preflightCheck" => DesktopCommandRoute::ui_sheet("ui.canvas.preflight", resolve_renderable_sheet_id(doc)),
        "layout.setSpec" | "layout.addPanel" => DesktopCommandRoute::ui_sheet("ui.layout.composer.open", resolve_layout_sheet_id(doc)),
        "layout.alignOrigins" => {
            let id = resolve_layout_sheet_id(doc).ok_or_else(|| String::from("no layout sheet available for `layout.alignOrigins`"))?;
            DesktopCommandRoute::engine("layout.alignOrigins", json!({ "sheet_id": id.as_str(), "align": true, "normalize_bounds": true }))
        }
        "layout.applyCanvasPreset" => canvas_preset_route(resolve_layout_sheet_id(doc), variant),
        "edit.pasteResultTable" => {
            let src = resolve_result_sheet_id(doc).ok_or_else(|| String::from("no result sheet available for `edit.pasteResultTable`"))?;
            let target =
                resolve_renderable_sheet_id(doc).ok_or_else(|| String::from("no graph or layout sheet available for `edit.pasteResultTable`"))?;
            DesktopCommandRoute::engine("edit.pasteResultTable", json!({ "source_sheet_id": src.as_str(), "target_sheet_id": target.as_str() }))
        }
        "edit.pasteImage" => DesktopCommandRoute::dialog(DesktopDialogOpener::CommandPalette, resolve_renderable_sheet_id(doc), Some(base_cmd)),
        "graph.insertImage" => DesktopCommandRoute::dialog(DesktopDialogOpener::CommandPalette, resolve_graph_sheet_id(doc), Some(base_cmd)),
        "graph.updateImage" => DesktopCommandRoute::ui_sheet("ui.image.format.open", resolve_graph_sheet_id(doc)),
        "layout.insertImage" => DesktopCommandRoute::dialog(DesktopDialogOpener::CommandPalette, resolve_layout_sheet_id(doc), Some(base_cmd)),
        "layout.updateImage" => DesktopCommandRoute::ui_sheet("ui.image.format.open", resolve_layout_sheet_id(doc)),
        "layout.equalizeScaling" => {
            let id = resolve_layout_sheet_id(doc).ok_or_else(|| String::from("no layout sheet available for `layout.equalizeScaling`"))?;
            DesktopCommandRoute::engine("layout.equalizeScaling", json!({ "sheet_id": id.as_str(), "mode": "match_smallest" }))
        }
        "layout.reorderPanel" => {
            let id = resolve_layout_sheet_id(doc).ok_or_else(|| String::from("no layout sheet available for `layout.reorderPanel`"))?;
            DesktopCommandRoute::engine("layout.reorderPanel", json!({ "sheet_id": id.as_str(), "panel_index": 0, "action": "bring_to_front" }))
        }
        "info.setNote" => DesktopCommandRoute::dialog(DesktopDialogOpener::InfoNotesEditor, resolve_info_sheet_id(doc), None),
        "info.setConstant" | "info.removeConstant" => {
            DesktopCommandRoute::dialog(DesktopDialogOpener::InfoConstantHookPicker, resolve_info_sheet_id(doc), None)
        }
        _ => return Ok(None),
    };
    Ok(Some(route))
}

pub(super) fn open_desktop_dialog(app: &mut UiApp, opener: DesktopDialogOpener, target_sheet_id: Option<&str>, query: Option<&str>) -> Result<Value, String> {
    let doc = app.document().clone();
    let parsed_target = target_sheet_id.and_then(|raw| SheetId::try_new(raw).ok());
    let open_welcome = |app: &mut UiApp, mode: WelcomeMode, label: &str| {
        app.nav.welcome.open = true;
        app.nav.welcome.mode = mode;
        Ok(json!({ "dialog": "WelcomeWizard", "mode": label }))
    };
    match opener {
        DesktopDialogOpener::WelcomeEmptyTable => open_welcome(app, WelcomeMode::EmptyTypedTable, "EmptyTypedTable"),
        DesktopDialogOpener::WelcomeOpenProject => open_welcome(app, WelcomeMode::TutorialSample, "TutorialSample"),
        DesktopDialogOpener::WelcomeFromTemplate => open_welcome(app, WelcomeMode::FromTemplate, "FromTemplate"),
        DesktopDialogOpener::ImportWizardPaste => {
            app.grid.import_wizard.open = true;
            app.grid.import_wizard.is_live_link = false;
            app.grid.import_wizard.origin_kind = ImportOriginKind::Clipboard;
            app.grid.import_wizard.target_sheet_id = parsed_target.or_else(|| active_data_sheet_id(&doc));
            Ok(json!({ "dialog": "ImportPasteWizard", "is_live_link": false }))
        }
        DesktopDialogOpener::ImportWizardPasteLink => {
            app.grid.import_wizard.open = true;
            app.grid.import_wizard.is_live_link = true;
            app.grid.import_wizard.target_sheet_id = parsed_target.or_else(|| active_data_sheet_id(&doc));
            Ok(json!({ "dialog": "ImportPasteWizard", "is_live_link": true }))
        }
        DesktopDialogOpener::ImportDataPreview => {
            app.open_spreadsheet_import_request(&curvebook_ui_egui::SpreadsheetImportRequest::choose_file(
                curvebook_ui_egui::SpreadsheetImportTrigger::MenuOrCommand,
            ))?;
            Ok(json!({ "dialog": "ImportDataPreview" }))
        }
        DesktopDialogOpener::VariablesDialog => {
            let sid = parsed_target
                .or_else(|| resolve_mv_sheet_id(&doc))
                .ok_or_else(|| String::from("Variables dialog requires a MultipleVariables table"))?;
            let ds = doc.data_sheet(&sid).ok_or_else(|| format!("data sheet `{sid}` not found"))?;
            let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
                return Err(format!("sheet `{sid}` is not a MultipleVariables table"));
            };
            let col = app.grid.tool.active.map_or(0, |c| c.col).min(mv.variables.len().saturating_sub(1));
            app.grid.variables_dialog.open_for_column(ds, col);
            Ok(json!({ "dialog": "VariablesDialog", "sheet_id": sid.as_str(), "column": col }))
        }
        DesktopDialogOpener::EditAnalysisParameters => {
            let sid = parsed_target
                .or_else(|| resolve_result_sheet_id(&doc))
                .ok_or_else(|| String::from("no result sheet available to edit analysis parameters"))?;
            if !app.canvas_dialogs.open_edit_parameters(&doc, &sid) {
                return Err(format!("result sheet `{sid}` not found"));
            }
            Ok(json!({ "dialog": "EditAnalysisParameters", "result_sheet_id": sid.as_str() }))
        }
        DesktopDialogOpener::ChangeDataAnalyzed => {
            let sid = parsed_target
                .or_else(|| resolve_result_sheet_id(&doc))
                .ok_or_else(|| String::from("no result sheet available to retarget analyzed data"))?;
            if !app.canvas_dialogs.open_change_data_analyzed(&doc, &sid) {
                return Err(format!("result sheet `{sid}` not found"));
            }
            Ok(json!({ "dialog": "ChangeDataAnalyzed", "result_sheet_id": sid.as_str() }))
        }
        DesktopDialogOpener::ApplyStyleFrom => {
            let gid =
                parsed_target.or_else(|| resolve_graph_sheet_id(&doc)).ok_or_else(|| String::from("no graph sheet available to copy style onto"))?;
            if !app.canvas_dialogs.open_apply_style_from(&doc, &gid) {
                return Err(format!("graph sheet `{gid}` not found"));
            }
            Ok(json!({ "dialog": "ApplyStyleFrom", "target_graph_id": gid.as_str() }))
        }
        DesktopDialogOpener::InfoNotesEditor => {
            let iid = parsed_target.or_else(|| resolve_info_sheet_id(&doc)).ok_or_else(|| String::from("no info sheet available to edit notes"))?;
            let notes = doc.info_sheet(&iid).map_or_else(String::new, |i| i.notes_markdown.clone());
            app.inline_editor.begin(InlineEditorTarget::InfoNotes { sheet_id: iid.clone() }, notes);
            Ok(json!({ "editor": "InfoNotes", "sheet_id": iid.as_str() }))
        }
        DesktopDialogOpener::InfoConstantHookPicker => {
            let iid = parsed_target
                .or_else(|| resolve_info_sheet_id(&doc))
                .or_else(|| resolve_any_sheet_id(&doc))
                .ok_or_else(|| String::from("no info or target sheet available for constant picker"))?;
            app.canvas_dialogs.open_hook_picker(&doc, &iid, None);
            Ok(json!({ "dialog": "ConstantHookPicker", "target_sheet_id": iid.as_str() }))
        }
        DesktopDialogOpener::Checkpoints => {
            app.canvas_dialogs.open_checkpoints(&doc);
            Ok(json!({ "dialog": "Checkpoints", "count": doc.checkpoints.len() }))
        }
        DesktopDialogOpener::CommandPalette => {
            app.canvas_dialogs.open_command_palette();
            if let Some(q) = query {
                app.canvas_dialogs.command_palette.query = q.to_owned();
            }
            Ok(json!({ "dialog": "CommandPalette", "query": app.canvas_dialogs.command_palette.query }))
        }
        DesktopDialogOpener::Preferences => {
            let shortcuts = app.shortcuts.clone();
            app.egui_views.app_modals.open_preferences(&shortcuts, None);
            Ok(json!({ "dialog": "Preferences" }))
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
                | "app.preferences"
                | "app.quit"
                | "file.quit"
                | "ui.theme.set"
                | "ui.locale.set"
                | "ui.previewFilter.set"
                | "ui.workspace.reset"
                | "ui.canvas.applyPreset"
                | "ui.shortcut.set"
                | "ui.result.applyRemediation"
                | "ui.event.dispatch"
        )
    {
        return true;
    }
    engine_cmd::registry()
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
pub fn match_routed_desktop_shortcut(app: &UiApp, key: &str, modifiers: KeyModifiers) -> Option<String> {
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
