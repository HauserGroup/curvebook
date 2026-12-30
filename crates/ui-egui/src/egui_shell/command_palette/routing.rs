//! Command Palette and shell action routing helpers (`R15-GUI-30`, `R36.6`).

use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_engine::cmd as engine_cmd;
use serde_json::{Value, json};

use crate::UiApp;
use crate::control_io::host_routing::{
    active_data_sheet_id, active_graph_sheet_id, active_layout_sheet_id, active_mv_sheet_id, active_renderable_sheet_id, build_brush_point_params,
    build_canvas_preset_params, build_shared_sheet_engine_params, build_sort_rows_params, cycling_ui_command_params, is_stage_hidden_by_overlay,
    resolve_data_sheet_id, resolve_graph_sheet_id, resolve_result_sheet_id, resolve_sheet_target, shared_engine_to_ui_route,
    sheet_id_obj_or_empty as sheet_id_param, ui_command_sheet_target,
};
use crate::egui_shell::app_modals::PreferencesCategory;
use crate::egui_shell::transform_modals::TransformModalKind;
use crate::egui_shell::{PendingUiIntents, UiIntent};
use crate::grid_view::ImportOriginKind;
use crate::search_engine::{UnifiedSearchAction, UnifiedSearchItem};

pub(crate) enum PaletteCommandRoute {
    UiCommand { command_id: String, params: Value },
    EngineCommand { command_id: String, params: Value },
    DirectIntent(UiIntent),
}

fn resolve_palette_ui_route(app: &UiApp, command_id: &str, allow_inactive_ui_dispatch: bool) -> Option<PaletteCommandRoute> {
    if is_stage_hidden_by_overlay(app) && crate::menus::tooltips::command_requires_visible_stage(command_id) {
        return None;
    }
    let doc = app.document();
    if let Some(params) = cycling_ui_command_params(app, command_id, None, false) {
        return Some(PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params });
    }
    if let Some(target_kind) = ui_command_sheet_target(command_id) {
        let target = resolve_sheet_target(doc, target_kind);
        if !allow_inactive_ui_dispatch && target_kind.is_active_only() && (target.is_none() || !crate::menus::ui_command_enabled(app, command_id)) {
            return None;
        }
        let params = sheet_id_param(target);
        return Some(PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params });
    }
    match command_id {
        "ui.event.dispatch" | "ui.screenshot" | "ui.result.applyRemediation" => None,
        "ui.canvas.applyPreset" => {
            let sid = active_renderable_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id))?;
            Some(PaletteCommandRoute::UiCommand {
                command_id: String::from("ui.canvas.applyPreset"),
                params: build_canvas_preset_params(Some(sid), None, "SingleColumn88mm"),
            })
        }
        "ui.table.randomSampleRows" | "ui.graph.compactLetterDisplay" | "ui.info.removeConstant" | "ui.analyze.quick" => {
            crate::menus::ui_command_enabled(app, command_id)
                .then(|| PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params: json!({}) })
        }
        "ui.shortcut.set" => {
            Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenPreferences { category: Some(PreferencesCategory::KeyboardShortcuts) }))
        }
        "app.preferences" => Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenPreferences { category: None })),
        "ui.brush.point" => {
            Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.brush.point"), params: build_brush_point_params(app, false) })
        }
        "ui.table.sortRowsAsc" | "ui.table.sortRowsDesc" | "ui.table.sortByRowTitles" => {
            Some(PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params: build_sort_rows_params(app, command_id, None) })
        }
        "ui.import.data.open" => Some(PaletteCommandRoute::DirectIntent(UiIntent::RequestSpreadsheetImport(
            crate::SpreadsheetImportRequest::choose_file(crate::SpreadsheetImportTrigger::CommandPalette),
        ))),
        "ui.sheet.find" => {
            let split_target = if app.split.enabled {
                let (prim, sec) = app.split.resolve_sheets(doc);
                let sec_focused = app.focus_widget_id.as_deref().is_some_and(|f| f.starts_with("secondary."))
                    || app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
                if sec_focused { sec.or(prim) } else { prim.or(sec) }
            } else {
                None
            };
            let target_id = split_target.as_ref().or(doc.active_sheet_id.as_ref());
            let searchable = target_id.is_some_and(|id| doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some());
            searchable.then(|| PaletteCommandRoute::UiCommand { command_id: String::from("ui.sheet.find"), params: json!({}) })
        }
        _ => Some(PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params: json!({}) }),
    }
}

fn resolve_palette_dialog_engine_route(doc: &ProjectDocument, command_id: &str) -> Option<PaletteCommandRoute> {
    let ui_route =
        |ui_cmd: &str, sheet: Option<SheetId>| Some(PaletteCommandRoute::UiCommand { command_id: ui_cmd.to_owned(), params: sheet_id_param(sheet) });
    match command_id {
        "table.excludeCellsWithReason" => {
            return active_data_sheet_id(doc)
                .filter(|id| !doc.is_sheet_frozen(id))
                .map(|_| PaletteCommandRoute::UiCommand { command_id: String::from("ui.grid.excludeWithReason"), params: json!({}) });
        }
        "table.setCalculatedVariable" => {
            return active_mv_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)).map(|sid| PaletteCommandRoute::UiCommand {
                command_id: String::from("ui.table.openFormulaBar"),
                params: sheet_id_param(Some(sid)),
            });
        }
        "table.convertArchetype" | "table.setSubcolumnMode" => {
            return active_data_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)).map(|sid| PaletteCommandRoute::UiCommand {
                command_id: String::from("ui.table.convertArchetype.open"),
                params: sheet_id_param(Some(sid)),
            });
        }
        "table.randomSampleRows" => {
            return active_data_sheet_id(doc).map(|sid| PaletteCommandRoute::UiCommand {
                command_id: String::from("ui.table.randomSampleRows"),
                params: json!({ "source_sheet_id": sid.as_str() }),
            });
        }
        "layout.equalizeScaling" => {
            return active_layout_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)).map(|sid| PaletteCommandRoute::UiCommand {
                command_id: String::from("ui.layout.equalizeScaling.open"),
                params: sheet_id_param(Some(sid)),
            });
        }
        _ => {}
    }
    if let Some((ui_cmd, params)) = shared_engine_to_ui_route(doc, command_id, None) {
        return Some(PaletteCommandRoute::UiCommand { command_id: ui_cmd, params });
    }
    match command_id {
        "transform.run" => match resolve_data_sheet_id(doc) {
            Some(sheet_id) => {
                Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenTransformModal { sheet_id, kind: TransformModalKind::TransformValues }))
            }
            None => ui_route("ui.analyze.open", None),
        },
        "analysis.updateParams" => ui_route("ui.editParams.open", resolve_result_sheet_id(doc)),
        "analysis.retargetData" => match resolve_result_sheet_id(doc) {
            Some(result_sheet_id) => {
                Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenRetargetDialog { result_sheet_id, target_data_sheet_id: None }))
            }
            None => ui_route("ui.editParams.open", None),
        },
        "graph.applyStyleFrom" => ui_route("ui.applyStyleFrom.open", resolve_graph_sheet_id(doc)),
        "sheet.applyPipeline" => ui_route("ui.applyPipeline.open", resolve_data_sheet_id(doc)),
        "table.setVariableRole" | "table.recodeLevels" | "table.setCategoricalOrder" => active_mv_sheet_id(doc)
            .filter(|id| !doc.is_sheet_frozen(id))
            .map(|sheet_id| PaletteCommandRoute::DirectIntent(UiIntent::OpenManageVariables { sheet_id, column: None })),
        "table.paste" => active_data_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)).map(|sid| {
            PaletteCommandRoute::DirectIntent(UiIntent::OpenImportWizard {
                origin: ImportOriginKind::Clipboard,
                is_live_link: false,
                target_sheet_id: Some(sid),
            })
        }),
        "table.pasteTranspose" => active_data_sheet_id(doc)
            .filter(|id| !doc.is_sheet_frozen(id))
            .map(|_| PaletteCommandRoute::DirectIntent(UiIntent::GridPasteTransposeFromClipboard { start_coord: None })),
        "table.sortRows" => Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.table.sortRowsAsc"), params: json!({}) }),
        "table.reverseRows" => Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.table.reverseRows"), params: json!({}) }),
        "table.deleteRows" => Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.table.deleteRows"), params: json!({}) }),
        "table.deleteColumns" => Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.table.deleteColumns"), params: json!({}) }),
        "table.fillSeries" => Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.table.fillSeries.open"), params: json!({}) }),
        "table.pasteLink" => active_data_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)).map(|sid| {
            PaletteCommandRoute::DirectIntent(UiIntent::OpenImportWizard {
                origin: ImportOriginKind::Clipboard,
                is_live_link: true,
                target_sheet_id: Some(sid),
            })
        }),
        "ui.import.data.open" | "table.importCsv" | "table.importXlsx" => Some(PaletteCommandRoute::DirectIntent(
            UiIntent::RequestSpreadsheetImport(crate::SpreadsheetImportRequest::choose_file(crate::SpreadsheetImportTrigger::CommandPalette)),
        )),
        "project.instantiateTemplate" | "sheet.createData" => Some(PaletteCommandRoute::DirectIntent(UiIntent::SetLauncherOpen { open: true })),
        "project.createCheckpoint" | "project.listCheckpoints" | "project.restoreCheckpoint" | "project.deleteCheckpoint" => {
            Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenCheckpointsDialog))
        }
        "project.exportPzfx" => Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.export.pzfx.open"), params: json!({}) }),
        "project.exportPrism" => Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.export.archive.open"), params: json!({}) }),
        _ => None,
    }
}

fn resolve_palette_sheet_engine_route(doc: &ProjectDocument, command_id: &str) -> Option<PaletteCommandRoute> {
    if command_id == "sheet.delete" {
        return doc.active_sheet_id.clone().map(|sheet_id| PaletteCommandRoute::DirectIntent(UiIntent::RequestDeleteSheet { sheet_id }));
    }
    if command_id == "info.create" {
        return Some(PaletteCommandRoute::EngineCommand {
            command_id: String::from("info.create"),
            params: crate::control_io::host_routing::default_info_create_params(doc),
        });
    }
    if command_id == "layout.alignOrigins" {
        return active_layout_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)).map(|id| PaletteCommandRoute::EngineCommand {
            command_id: String::from("layout.alignOrigins"),
            params: json!({ "sheet_id": id.as_str(), "align": true, "normalize_bounds": true }),
        });
    }
    if let Ok(Some(params)) = build_shared_sheet_engine_params(doc, command_id, false) {
        return Some(PaletteCommandRoute::EngineCommand { command_id: command_id.to_owned(), params });
    }
    if crate::menus::is_desktop_host_routed_command(command_id) {
        return Some(PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params: json!({}) });
    }
    None
}

fn is_palette_hidden_engine_command(command_id: &str) -> bool {
    matches!(
        command_id,
        "sheet.rename"
            | "sheet.reorder"
            | "project.saveTemplate"
            | "table.setCell"
            | "table.setCells"
            | "table.setXCells"
            | "table.clearCells"
            | "table.excludeCells"
            | "table.setRowTitles"
            | "table.setGroupTitles"
            | "table.setTitles"
            | "table.setSubcolumnTitles"
            | "info.linkToDataSheet"
            | "info.setNote"
            | "info.setConstant"
            | "info.removeConstant"
            | "edit.pasteImage"
            | "edit.pasteResultTable"
            | "graph.insertImage"
            | "graph.updateImage"
            | "layout.insertImage"
            | "layout.updateImage"
            | "layout.reorderPanel"
    )
}

fn resolve_engine_route_with_policy(app: &UiApp, command_id: &str, allow_palette_hidden: bool) -> Option<PaletteCommandRoute> {
    if !allow_palette_hidden && is_palette_hidden_engine_command(command_id) {
        return None;
    }
    if is_stage_hidden_by_overlay(app) && crate::menus::tooltips::command_requires_visible_stage(command_id) {
        return None;
    }
    let doc = app.document();
    if matches!(
        command_id,
        "graph.restoreAdvisories"
            | "graph.dismissAdvisory"
            | "graph.setDirectLabelOffset"
            | "graph.linkAxes"
            | "graph.unlinkAxes"
            | "graph.applyStyle"
            | "graph.applyCanvasPreset"
            | "graph.addAnnotation"
            | "graph.insertImage"
    ) && active_graph_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)).is_none()
    {
        return None;
    }
    if command_id == "graph.updateFigureStyle" && active_renderable_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)).is_none() {
        return None;
    }
    if matches!(
        command_id,
        "layout.alignOrigins"
            | "layout.distribute"
            | "layout.equalizeScaling"
            | "layout.applyCanvasPreset"
            | "layout.removePanel"
            | "layout.reorderPanel"
            | "layout.addPanel"
            | "layout.insertImage"
    ) && active_layout_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id)).is_none()
    {
        return None;
    }
    if let Some(route) = resolve_palette_dialog_engine_route(doc, command_id) {
        return Some(route);
    }
    if let Some(route) = resolve_palette_sheet_engine_route(doc, command_id) {
        return Some(route);
    }
    if allow_palette_hidden {
        let eng = |params: Value| Some(PaletteCommandRoute::EngineCommand { command_id: command_id.to_owned(), params });
        match command_id {
            "project.saveTemplate" => return eng(json!({ "return_bytes": true })),
            "edit.pasteImage" => {
                return doc
                    .active_sheet_id
                    .as_ref()
                    .filter(|id| (doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()) && !doc.is_sheet_frozen(id))
                    .cloned()
                    .map(|target_sheet_id| {
                        PaletteCommandRoute::DirectIntent(UiIntent::PasteImageFromClipboard { target_sheet_id, anchor_pt: None })
                    });
            }
            "edit.pasteResultTable" => {
                if doc.result_sheets.is_empty() {
                    return None;
                }
                return doc
                    .active_sheet_id
                    .as_ref()
                    .filter(|id| (doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()) && !doc.is_sheet_frozen(id))
                    .cloned()
                    .map(|target_sheet_id| PaletteCommandRoute::DirectIntent(UiIntent::CanvasPaste { target_sheet_id, anchor_pt: None }));
            }
            "graph.insertImage" => return eng(sheet_id_param(active_graph_sheet_id(doc))),
            "layout.insertImage" => return eng(sheet_id_param(active_layout_sheet_id(doc))),
            "table.clearCells" => {
                if let Some(id) = active_data_sheet_id(doc).filter(|id| !doc.is_sheet_frozen(id))
                    && app.grid.active_x_range_for_sheet(&id).is_some()
                    && doc
                        .data_sheet(&id)
                        .is_some_and(|ds| matches!(ds.archetype, curvebook_doc::TableArchetype::Xy(_) | curvebook_doc::TableArchetype::Survival(_)))
                {
                    return Some(PaletteCommandRoute::UiCommand {
                        command_id: String::from("ui.table.clear"),
                        params: json!({ "sheet_id": id.as_str() }),
                    });
                }
                return crate::control_io::host_routing::build_table_context_params(app, doc, command_id).ok().and_then(eng);
            }
            "table.excludeCells" => {
                return crate::control_io::host_routing::build_table_context_params(app, doc, command_id).ok().and_then(eng);
            }
            _ => {}
        }
    }
    // Only surface remaining engine commands when their schema has no required parameters
    // (so they can safely execute from `{}` without failing due to missing fields).
    let spec = engine_cmd::registry().get(command_id)?;
    let has_required = (spec.input_schema)().get("required").and_then(Value::as_array).is_some_and(|arr| !arr.is_empty());
    if has_required { None } else { Some(PaletteCommandRoute::EngineCommand { command_id: command_id.to_owned(), params: json!({}) }) }
}

/// Return whether `command_id` should be listed in the Command Palette.
///
/// User-facing UI commands stay listed even when currently disabled for the active sheet so
/// disabled items still show with their localized disabled reason (`select_transpose_manage_vars`),
/// while `ui.sheet.find` hides on non-searchable sheets (`shell_chrome`) and engine commands are
/// listed only when they have a live palette route (keeping unlocalized low-level engine commands
/// out of the catalog parity sweep in `bilingual_search`).
pub(super) fn is_palette_command_listed(app: &UiApp, command_id: &str, is_ui_command: bool) -> bool {
    if is_ui_command {
        if matches!(command_id, "ui.event.dispatch" | "ui.screenshot" | "ui.result.applyRemediation") {
            return false;
        }
        if command_id == "ui.sheet.find" {
            return resolve_palette_ui_route(app, command_id, false).is_some();
        }
        return true;
    }
    resolve_engine_route_with_policy(app, command_id, false).is_some()
}

pub(crate) fn resolve_palette_route(app: &UiApp, command_id: &str, is_ui_command: bool) -> Option<PaletteCommandRoute> {
    if is_ui_command { resolve_palette_ui_route(app, command_id, false) } else { resolve_engine_route_with_policy(app, command_id, false) }
}

/// Resolve a menu or shell command invocation into an interactive UI/dialog route or parameterized
/// engine command payload (`R15-GUI-30`).
pub(crate) fn resolve_shell_command_route(app: &UiApp, command_id: &str, is_ui_command: bool) -> Option<PaletteCommandRoute> {
    if is_ui_command { resolve_palette_ui_route(app, command_id, true) } else { resolve_engine_route_with_policy(app, command_id, true) }
}

/// Route a selected [`UnifiedSearchItem`] to its corresponding sheet, column, analysis, equation,
/// or command intent, record it in [`crate::search_engine::SearchRecents`], and close the Command
/// Palette.
pub(crate) fn commit_unified_search_item(app: &UiApp, item: &UnifiedSearchItem, intents: &mut PendingUiIntents) {
    commit_unified_search_item_with_live(app, None, item, intents);
}

/// Variant of [`commit_unified_search_item`] that consults a live [`crate::egui_shell::top_chrome::TopChromeLiveViews`]
/// snapshot while `app.egui_views` is temporarily moved out during `render_top_chrome`.
pub(crate) fn commit_unified_search_item_with_live(
    app: &UiApp,
    live: Option<crate::egui_shell::top_chrome::TopChromeLiveViews>,
    item: &UnifiedSearchItem,
    intents: &mut PendingUiIntents,
) {
    intents.push(UiIntent::SetPaletteOpen { open: false });
    if !matches!(item.action, UnifiedSearchAction::EasterEgg(_)) {
        intents.push(UiIntent::RecordSearchRecent(Box::new(item.clone())));
    }
    match &item.action {
        UnifiedSearchAction::ActivateSheet(sheet_id) => {
            intents.push(UiIntent::SetLauncherOpen { open: false });
            intents.push_engine("sheet.select", json!({ "sheet_id": sheet_id.as_str() }));
        }
        UnifiedSearchAction::JumpToColumn { sheet_id, col } => {
            intents.push(UiIntent::JumpToDataColumn { sheet_id: sheet_id.clone(), col: *col });
        }
        UnifiedSearchAction::OpenAnalysis { catalog_id } => {
            intents.push(UiIntent::OpenAnalyzeWithCatalog { catalog_id: (*catalog_id).to_owned() });
        }
        UnifiedSearchAction::OpenEquation { equation_id } => {
            intents.push(UiIntent::OpenFitWithEquation { equation_id: equation_id.clone() });
        }
        UnifiedSearchAction::RunCommand { command_id, is_ui_command } => {
            commit_palette_command(app, live, command_id, *is_ui_command, intents);
        }
        UnifiedSearchAction::EasterEgg(egg) => {
            intents.push(UiIntent::TriggerEasterEgg(*egg));
        }
    }
}

fn commit_palette_command(
    app: &UiApp,
    live: Option<crate::egui_shell::top_chrome::TopChromeLiveViews>,
    command_id: &str,
    is_ui_command: bool,
    intents: &mut PendingUiIntents,
) {
    let enabled =
        live.map_or_else(|| crate::menus::command_tooltip(app, command_id).is_none_or(|t| t.enabled), |lv| lv.ui_command_enabled(app, command_id));
    if !enabled {
        return;
    }
    if command_id == "ui.info.removeConstant" {
        intents.push_ui(String::from("ui.info.removeConstant"), json!({}));
        return;
    }
    match resolve_palette_route(app, command_id, is_ui_command) {
        Some(PaletteCommandRoute::UiCommand { command_id, params }) => intents.push_ui(command_id, params),
        Some(PaletteCommandRoute::EngineCommand { command_id, params }) => intents.push_engine(command_id, params),
        Some(PaletteCommandRoute::DirectIntent(intent)) => intents.push(intent),
        None => {}
    }
}
