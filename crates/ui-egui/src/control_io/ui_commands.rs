//! Front-end UI command handlers, sheet dialog descriptors, and workspace toggle/setter specs.

use curvebook_doc::{
    AnalysisKind, CanvasResizeMode, ErrorCode, FigureCanvasPreset, MultipleVariablesTable, MultivariateSpec, ProjectDocument, ResultCell,
    ResultSheet, SheetFolderKind, SheetId, TableArchetype,
};
use curvebook_engine::EngineError;
use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_render::TiffCompression;
use curvebook_tools::{GridCellCoord, PhysicalUnit};
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, ActiveInspector, AssumptionDiagnosticBanner, ExportFigureFormat};
use crate::grid_view::ImportReshapeMode;
use crate::i18n::{locale_display_name, normalize_locale};
use crate::interaction::{UiInputEvent, ViewportMetrics, dispatch_ui_event};
use crate::theme::UiThemeMode;
use crate::workspace_nav::{ActiveWorkspacePane, WelcomeMode};

use super::dispatch::dispatch_gui_action;
use super::host_routing;
use super::params::{
    opt_bool_param, opt_finite_f64_param, opt_non_empty_str_param, opt_str_param, opt_u16_bounded_param, opt_usize_param,
    parse_selected_points_with_subcols, require_params_object_or_null, resolve_renderable_sheet_id, resolve_sheet_id_param, resolve_target_data_id,
    resolve_target_graph_id, resolve_target_layout_id, resolve_target_result_sheet_id, resolve_target_sheet_matching,
};
use super::{ControlCallError, map_ui_err};

type UiCommandHandler = fn(&mut UiApp, &Value) -> Result<Value, ControlCallError>;

pub(super) fn lookup_ui_command_handler(command_id: &str) -> Option<UiCommandHandler> {
    match command_id {
        "ui.sheet.find" => Some(|app, p| map_ui_err(dispatch_ui_sheet_find(app, p))),
        "ui.editParams.open" => Some(|app, p| map_ui_err(dispatch_ui_edit_params_open(app, p))),
        "ui.formatPoints.open" => Some(|app, p| map_ui_err(dispatch_ui_format_points_open(app, p))),
        "ui.clonePipeline.open" => Some(|app, p| map_ui_err(dispatch_ui_clone_pipeline_open(app, p))),
        "ui.screenshot" => Some(|app, p| dispatch_gui_action(app, "ui.screenshot", p.clone()).map_err(ControlCallError::from)),
        "ui.event.dispatch" => Some(|app, p| map_ui_err(dispatch_ui_event_cmd(app, p))),
        "ui.split.toggle" => Some(|app, p| map_ui_err(dispatch_ui_split_toggle(app, p))),
        "ui.brush.point" => Some(|app, p| map_ui_err(dispatch_ui_brush_point(app, p))),
        "ui.result.copyMethodsReport" => Some(dispatch_ui_result_copy_methods_report),
        "ui.result.applyRemediation" => Some(|app, p| dispatch_ui_result_apply_remediation(app, p)),
        "ui.result.inspectDiagnostics" => Some(|app, p| map_ui_err(dispatch_ui_result_inspect_diagnostics(app, p, false))),
        "ui.canvas.applyPreset" => Some(dispatch_ui_canvas_apply_preset),
        "ui.canvas.preflight" => Some(dispatch_ui_canvas_preflight),
        "ui.workspace.preset" => Some(|app, p| map_ui_err(dispatch_ui_workspace_preset(app, p))),
        "ui.workspace.reset" => Some(|app, _| Ok(dispatch_ui_workspace_reset(app))),
        "ui.family.selectInNavigator" => Some(|app, p| map_ui_err(dispatch_ui_family_select_in_navigator(app, p))),
        "ui.family.goToSource" => Some(|app, p| map_ui_err(dispatch_ui_family_go_to_source(app, p))),
        "ui.family.goToDownstream" => Some(|app, p| map_ui_err(dispatch_ui_family_go_to_downstream(app, p))),
        "ui.grid.excludeWithReason" => Some(dispatch_ui_grid_exclude_with_reason),
        "ui.table.sortRowsAsc" => Some(|app, p| dispatch_ui_sort_rows(app, "ui.table.sortRowsAsc", p)),
        "ui.table.sortRowsDesc" => Some(|app, p| dispatch_ui_sort_rows(app, "ui.table.sortRowsDesc", p)),
        "ui.table.sortByRowTitles" => Some(|app, p| dispatch_ui_sort_rows(app, "ui.table.sortByRowTitles", p)),
        "ui.table.openFormulaBar" => Some(|app, p| map_ui_err(dispatch_ui_open_formula_bar(app, p))),
        "ui.result.appendClusterColumn" => Some(dispatch_ui_append_cluster_column),
        "ui.applyStyleFrom.open" => Some(|app, p| map_ui_err(dispatch_ui_apply_style_from_open(app, p))),
        "ui.export.tableCsv.open" => Some(|app, p| map_ui_err(dispatch_ui_csv_export_open(app, p, CsvExportOpenMode::DataTable))),
        "ui.export.resultsCsv.open" => Some(|app, p| map_ui_err(dispatch_ui_csv_export_open(app, p, CsvExportOpenMode::ResultSheet))),
        "ui.export.allTablesCsv.open" => Some(|app, p| map_ui_err(dispatch_ui_csv_export_open(app, p, CsvExportOpenMode::AllDataTables))),
        "ui.export.allTablesCsv" => Some(|app, p| map_ui_err(dispatch_ui_export_all_tables_csv_fallback(app, p))),
        "ui.export.pzfx.open" => Some(|app, p| map_ui_err(dispatch_ui_pzfx_export_open(app, p))),
        "ui.export.archive.open" => Some(|app, p| map_ui_err(dispatch_ui_archive_export_open(app, p))),
        "ui.print.open" | "file.print" => Some(|app, p| map_ui_err(dispatch_ui_print_open(app, p))),
        "app.feedback" => Some(dispatch_ui_app_feedback),
        "app.preferences" => Some(|app, _p| {
            let shortcuts = app.shortcuts.clone();
            app.egui_views.app_modals.open_preferences(&shortcuts, None);
            Ok(json!({ "dialog": "Preferences", "open": app.egui_views.app_modals.preferences_open }))
        }),
        "ui.embeddedTable.format.open" => Some(|app, p| map_ui_err(dispatch_ui_embedded_object_format_open(app, p, false))),
        "ui.image.format.open" => Some(|app, p| map_ui_err(dispatch_ui_embedded_object_format_open(app, p, true))),
        "ui.clipboard.copyForSlides" => Some(dispatch_ui_copy_for_slides),
        "ui.project.openExample" => Some(dispatch_ui_open_example),
        "ui.table.clear" => Some(|app, p| map_ui_err(dispatch_ui_table_clear(app, p))),
        "ui.sheet.reorder.open" => Some(|app, _| Ok(dispatch_ui_sheet_reorder_open(app))),
        "ui.sheet.rename.open" => Some(|app, p| map_ui_err(dispatch_ui_sheet_rename_open(app, p))),
        "ui.table.decimalFormat.open" => Some(|app, p| map_ui_err(dispatch_ui_decimal_format_open(app, p))),
        "ui.table.recodeLevels.open" => Some(|app, p| map_ui_err(dispatch_ui_recode_levels_open(app, p))),
        "ui.info.removeConstant" => Some(|app, p| map_ui_err(dispatch_ui_info_remove_constant(app, p))),
        "ui.graph.compactLetterDisplay" => Some(|app, p| map_ui_err(dispatch_ui_compact_letter_display(app, p))),
        "ui.layout.bringToFront" => Some(|app, p| map_ui_err(dispatch_ui_layout_order(app, p, "bring_to_front"))),
        "ui.layout.bringForward" => Some(|app, p| map_ui_err(dispatch_ui_layout_order(app, p, "bring_forward"))),
        "ui.layout.sendBackward" => Some(|app, p| map_ui_err(dispatch_ui_layout_order(app, p, "send_backward"))),
        "ui.layout.sendToBack" => Some(|app, p| map_ui_err(dispatch_ui_layout_order(app, p, "send_to_back"))),
        "ui.table.insertColumnOrRows.open" => Some(|app, p| map_ui_err(dispatch_ui_insert_col_or_rows_open(app, p))),
        "ui.graph.goToSourceData" => Some(|app, p| map_ui_err(dispatch_ui_graph_go_to_source_data(app, p))),
        "ui.graph.linkConstant.open" => Some(|app, p| map_ui_err(dispatch_ui_graph_link_constant_open(app, p))),
        "ui.text.setFont" => Some(|app, p| map_ui_err(dispatch_ui_text_style(app, "ui.text.setFont", p))),
        "ui.text.setSize" => Some(|app, p| map_ui_err(dispatch_ui_text_style(app, "ui.text.setSize", p))),
        "ui.text.larger" => Some(|app, p| map_ui_err(dispatch_ui_text_style(app, "ui.text.larger", p))),
        "ui.text.smaller" => Some(|app, p| map_ui_err(dispatch_ui_text_style(app, "ui.text.smaller", p))),
        "ui.text.toggleBold" => Some(|app, p| map_ui_err(dispatch_ui_text_style(app, "ui.text.toggleBold", p))),
        "ui.text.toggleItalic" => Some(|app, p| map_ui_err(dispatch_ui_text_style(app, "ui.text.toggleItalic", p))),
        "ui.text.toggleUnderline" => Some(|app, p| map_ui_err(dispatch_ui_text_style(app, "ui.text.toggleUnderline", p))),
        "ui.text.setColor" => Some(|app, p| map_ui_err(dispatch_ui_text_style(app, "ui.text.setColor", p))),
        "ui.text.setAlign" => Some(|app, p| map_ui_err(dispatch_ui_text_style(app, "ui.text.setAlign", p))),
        "ui.analyze.quick" => Some(|app, p| map_ui_err(dispatch_ui_analyze_quick(app, p))),
        "app.manual" => Some(|app, _| Ok(dispatch_ui_app_manual(app))),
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

fn dispatch_ui_sort_rows(app: &mut UiApp, command_id: &str, params: &Value) -> Result<Value, ControlCallError> {
    let overrides = (!params.is_null()).then_some(params);
    if !host_routing::sort_rows_has_explicit_scope(overrides)
        && let Some(reason) = crate::menus::tooltips::sort_rows_disabled_reason(app.document())
    {
        return Err(ControlCallError::from(EngineError::with_code(ErrorCode::Conflict, reason)));
    }
    let sort_params = host_routing::build_sort_rows_params(app, command_id, overrides);
    let outcome = app.execute_session_ui_cmd("table.sortRows", sort_params)?;
    app.sync_views();
    Ok(outcome.payload)
}

fn dispatch_ui_app_feedback(app: &mut UiApp, _params: &Value) -> Result<Value, ControlCallError> {
    let status = app.open_feedback_on_github().map_err(ControlCallError::from)?;
    let availability = match status.availability {
        crate::os_integration::OsAdapterAvailability::Submitted => "submitted",
        crate::os_integration::OsAdapterAvailability::Read => "read",
        crate::os_integration::OsAdapterAvailability::Cancelled => "cancelled",
        crate::os_integration::OsAdapterAvailability::Unavailable => "unavailable",
    };
    Ok(json!({
        "url": crate::GITHUB_FEEDBACK_URL,
        "opened": status.available,
        "availability": availability,
        "detail": status.detail,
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
        return map_ui_err(dispatch_ui_edit_params_open(app, params)).map(Some);
    }
    if command_id == "ui.result.inspectDiagnostics" {
        require_params_object_or_null(params, command_id).map_err(ControlCallError::from)?;
        return map_ui_err(dispatch_ui_result_inspect_diagnostics(app, params, from_ui)).map(Some);
    }
    if let Some(spec) = lookup_sheet_dialog(command_id) {
        require_params_object_or_null(params, command_id).map_err(ControlCallError::from)?;
        return map_ui_err(open_sheet_dialog_spec(app, params, spec)).map(Some);
    }
    if let Some(run) = lookup_ui_toggle_or_setter(command_id) {
        require_params_object_or_null(params, command_id).map_err(ControlCallError::from)?;
        return map_ui_err(run(app, params)).map(Some);
    }
    let Some(handler) = lookup_ui_command_handler(command_id) else {
        return Ok(None);
    };
    require_params_object_or_null(params, command_id).map_err(ControlCallError::from)?;
    handler(app, params).map(Some)
}

const CREATE_GRAPH_ID_KEYS: &[&str] = &["data_sheet_id", "source_sheet_id", "sheet_id", "sheetId"];

#[derive(Clone, Copy)]
enum SheetDialogTarget {
    None,
    Data,
    DataSource,
    Analyzable,
    Graph,
    Layout,
    Renderable,
}

impl SheetDialogTarget {
    const fn kind_label(self) -> &'static str {
        match self {
            Self::None => "dialog",
            Self::Data | Self::DataSource => "data sheet",
            Self::Analyzable => "data or analyzable sheet",
            Self::Graph => "graph sheet",
            Self::Layout => "layout sheet",
            Self::Renderable => "graph or layout sheet",
        }
    }

    const fn default_response_id_key(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Data | Self::Renderable => Some("sheet_id"),
            Self::DataSource | Self::Analyzable => Some("source_sheet_id"),
            Self::Graph => Some("graph_sheet_id"),
            Self::Layout => Some("layout_sheet_id"),
        }
    }

    fn resolve(self, doc: &ProjectDocument, params: &Value) -> Result<Option<SheetId>, String> {
        match self {
            Self::None => Ok(None),
            Self::Data | Self::DataSource => resolve_target_data_id(doc, params).map(Some),
            Self::Analyzable => resolve_target_sheet_matching(
                doc,
                params,
                &[],
                "data or analyzable sheet",
                false,
                |d, id| {
                    d.data_sheet(id).is_some()
                        || d.result_sheet(id).is_some_and(|rs| {
                            rs.analyzable_data.is_some() || rs.tabs.iter().any(|t| !t.column_headers.is_empty() && !t.rows.is_empty())
                        })
                },
                |d| d.data_sheets.first().map(|ds| ds.id.clone()),
            )
            .map(Some),
            Self::Graph => resolve_target_graph_id(doc, params).map(Some),
            Self::Layout => resolve_target_layout_id(doc, params).map(Some),
            Self::Renderable => resolve_renderable_sheet_id(doc, params).map(Some),
        }
    }
}

enum DialogOpenAction {
    Sheet(fn(&mut UiApp, &ProjectDocument, &SheetId) -> bool),
    Custom(fn(&mut UiApp, &ProjectDocument, Option<&SheetId>, &Value) -> Result<(), String>),
}

type SheetDialogExtraFn = fn(&UiApp) -> Value;

pub(super) struct SheetDialogSpec {
    command_id: &'static str,
    dialog_name: &'static str,
    target: SheetDialogTarget,
    open: DialogOpenAction,
    extra: Option<SheetDialogExtraFn>,
}

impl SheetDialogSpec {
    const fn new(command_id: &'static str, dialog_name: &'static str, target: SheetDialogTarget, open: DialogOpenAction) -> Self {
        Self { command_id, dialog_name, target, open, extra: None }
    }
    const fn sheet(cmd: &'static str, dlg: &'static str, t: SheetDialogTarget, f: fn(&mut UiApp, &ProjectDocument, &SheetId) -> bool) -> Self {
        Self::new(cmd, dlg, t, DialogOpenAction::Sheet(f))
    }
    const fn custom(
        cmd: &'static str,
        dlg: &'static str,
        t: SheetDialogTarget,
        f: fn(&mut UiApp, &ProjectDocument, Option<&SheetId>, &Value) -> Result<(), String>,
    ) -> Self {
        Self::new(cmd, dlg, t, DialogOpenAction::Custom(f))
    }
    const fn extra(mut self, f: SheetDialogExtraFn) -> Self {
        self.extra = Some(f);
        self
    }
}

fn require_open_ok(opened: bool, target: SheetDialogTarget, id: Option<&SheetId>) -> Result<(), String> {
    if opened { Ok(()) } else { Err(format!("{} `{}` not found", target.kind_label(), id.map_or("", SheetId::as_str))) }
}

const IMPORT_RESHAPE_MODES: &[(ImportReshapeMode, &[&str])] = &[
    (ImportReshapeMode::Plate96, &["plate96", "plate_96", "96"]),
    (ImportReshapeMode::Plate384, &["plate384", "plate_384", "384"]),
    (ImportReshapeMode::TidyLongPivot, &["tidylongpivot", "tidy_long_pivot", "tidylong", "tidy"]),
];

const SHEET_DIALOGS: &[SheetDialogSpec] = &[
    SheetDialogSpec::custom("ui.palette.open", "CommandPalette", SheetDialogTarget::None, |a, _, _, _| {
        a.canvas_dialogs.open_command_palette();
        a.canvas_dialogs.command_palette.sync_shortcuts(&a.shortcuts);
        Ok(())
    })
    .extra(|a| json!({ "palette_open": matches!(a.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette) })),
    SheetDialogSpec::custom("app.about", "About", SheetDialogTarget::None, |a, _, _, _| {
        a.canvas_dialogs.active_dialog = ActiveDialog::About;
        Ok(())
    })
    .extra(|_| json!({ "version": env!("CARGO_PKG_VERSION") })),
    SheetDialogSpec::custom("app.cite", "Cite", SheetDialogTarget::None, |a, _, _, _| {
        a.canvas_dialogs.active_dialog = ActiveDialog::Cite;
        Ok(())
    })
    .extra(|_| {
        let ver = env!("CARGO_PKG_VERSION");
        json!({
            "version": ver,
            "reference": curvebook_doc::CURVEBOOK_CITATION.plain_text_reference(Some(ver)),
            "bibtex": curvebook_doc::CURVEBOOK_CITATION.bibtex(Some(ver)),
            "doi": curvebook_doc::CURVEBOOK_CITATION.concept_doi,
            "url": curvebook_doc::CURVEBOOK_CITATION.primary_citation_url(),
        })
    }),
    SheetDialogSpec::custom("ui.analyze.open", "AnalyzeSheet", SheetDialogTarget::Analyzable, |a, d, id, _| {
        let sid = id.ok_or_else(|| String::from("no data or analyzable sheet available"))?;
        if a.canvas_dialogs.open_analyze_dialog(d, sid) {
            Ok(())
        } else {
            Err(format!("sheet `{}` is not a data sheet or tabular result sheet", sid.as_str()))
        }
    })
    .extra(|a| json!({ "extracted_result_tab_id": a.canvas_dialogs.analyze.extracted_result_tab_id })),
    SheetDialogSpec::custom("ui.powerWizard.open", "PowerAndSampleSize", SheetDialogTarget::None, |a, _, _, _| {
        a.canvas_dialogs.open_power_wizard();
        Ok(())
    })
    .extra(|a| json!({ "stage": a.canvas_dialogs.power_wizard.stage.label(), "stage_index": a.canvas_dialogs.power_wizard.stage.index() })),
    SheetDialogSpec::sheet("ui.changeGraphType.open", "ChangeGraphType", SheetDialogTarget::Graph, |a, d, sid| {
        let Some(graph) = d.graph_sheet(sid) else { return false };
        a.canvas_dialogs.change_graph_type.open_for_graph(graph, d);
        a.canvas_dialogs.active_dialog = ActiveDialog::ChangeGraphType { graph_sheet_id: sid.clone() };
        true
    }),
    SheetDialogSpec::sheet("ui.table.convertArchetype.open", "ConvertArchetype", SheetDialogTarget::Data, |a, d, sid| {
        a.canvas_dialogs.open_convert_archetype(d, sid)
    }),
    SheetDialogSpec::sheet("ui.graph.bubblePlot.open", "BubblePlotInspector", SheetDialogTarget::Graph, |a, d, sid| {
        a.canvas_dialogs.open_bubble_plot(d, sid)
    }),
    SheetDialogSpec::sheet("ui.graph.pairwise.open", "PairwiseComparisons", SheetDialogTarget::Graph, |a, d, sid| {
        a.canvas_dialogs.open_pairwise_comparisons(d, sid)
    }),
    SheetDialogSpec::sheet("ui.layout.composer.open", "PageLayoutComposer", SheetDialogTarget::Layout, |a, d, sid| {
        let _ = a.canvas_dialogs.open_page_layout_composer(d, sid);
        true
    }),
    SheetDialogSpec::sheet("ui.layout.equalizeScaling.open", "EqualizeScaling", SheetDialogTarget::Layout, |a, d, sid| {
        a.canvas_dialogs.open_equalize_scaling(d, sid)
    }),
    SheetDialogSpec::custom("ui.table.randomizeGroups", "RandomizeGroups", SheetDialogTarget::None, |a, d, _, _| {
        a.canvas_dialogs.open_randomize_groups(d);
        Ok(())
    })
    .extra(|a| json!({ "groups": a.canvas_dialogs.randomize_groups.groups, "subject_count": a.canvas_dialogs.randomize_groups.subject_count })),
    SheetDialogSpec::sheet("ui.table.randomSampleRows", "RandomSampleRows", SheetDialogTarget::DataSource, |a, d, sid| {
        a.canvas_dialogs.open_random_sample_rows(d, Some(sid))
    })
    .extra(|a| json!({ "sample_size": a.canvas_dialogs.random_sample_rows.sample_size })),
    SheetDialogSpec::custom("ui.table.simulateDistributions", "SimulateDistributions", SheetDialogTarget::None, |a, _, _, _| {
        a.canvas_dialogs.open_simulate_distributions();
        Ok(())
    })
    .extra(|a| json!({ "n_rows": a.canvas_dialogs.simulate_distributions.n_rows, "column_count": a.canvas_dialogs.simulate_distributions.columns.len() })),
    SheetDialogSpec::sheet("ui.graph.insertModelEquation", "InsertModelEquation", SheetDialogTarget::Graph, |a, d, sid| {
        a.canvas_dialogs.open_insert_model_equation(d, sid)
    })
    .extra(|a| json!({ "result_sheet_id": a.canvas_dialogs.insert_model_equation.result_sheet_id.as_ref().map(SheetId::as_str), "mode": a.canvas_dialogs.insert_model_equation.mode })),
    SheetDialogSpec::custom("ui.graph.create.open", "CreateGraph", SheetDialogTarget::None, |a, d, _, params| {
        let preferred = opt_non_empty_str_param(params, CREATE_GRAPH_ID_KEYS)?.map(SheetId::new);
        if a.canvas_dialogs.open_create_graph(d, preferred.as_ref()) {
            Ok(())
        } else {
            Err(String::from("no source data sheet available to create a graph"))
        }
    })
    .extra(|a| json!({ "source_sheet_id": a.canvas_dialogs.create_graph.source_sheet_id.as_ref().map(SheetId::as_str) })),
    SheetDialogSpec::custom("ui.export.figure.open", "ExportFigure", SheetDialogTarget::Renderable, |a, _, id, params| {
        let Some(sid) = id else { return require_open_ok(false, SheetDialogTarget::Renderable, None) };
        let mut parsed_format = None;
        let mut emf_selected = false;
        if let Some(raw_fmt) = opt_non_empty_str_param(params, &["format"])? {
            match raw_fmt.trim().to_ascii_lowercase().as_str() {
                "svg" => parsed_format = Some(ExportFigureFormat::Svg),
                "pdf" => parsed_format = Some(ExportFigureFormat::Pdf),
                "png" => parsed_format = Some(ExportFigureFormat::Png),
                "tiff" | "tif" | "tiff_deflate" | "deflate" => parsed_format = Some(ExportFigureFormat::Tiff(TiffCompression::Deflate)),
                "tiff_lzw" | "lzw" => parsed_format = Some(ExportFigureFormat::Tiff(TiffCompression::Lzw)),
                "tiff_none" => parsed_format = Some(ExportFigureFormat::Tiff(TiffCompression::None)),
                "emf" => emf_selected = true,
                other => return Err(format!("unsupported export format `{other}`; expected svg, pdf, png, tiff, or emf")),
            }
        }
        let mut parsed_dpi = None;
        if let Some(dpi_val) = params.get("dpi").filter(|v| !v.is_null()) {
            let dpi_num = dpi_val
                .as_u64()
                .or_else(|| dpi_val.as_f64().filter(|v| v.is_finite() && *v > 0.0).map(|v| v.round() as u64))
                .ok_or_else(|| String::from("ui.export.figure.open 'dpi' must be a positive number between 72 and 2400"))?;
            if !(72..=2400).contains(&dpi_num) {
                return Err(format!("ui.export.figure.open 'dpi' must be between 72 and 2400 (got {dpi_num})"));
            }
            parsed_dpi = Some(dpi_num as u16);
        }
        let doc_snap = a.document().clone();
        if let Some(fmt) = parsed_format {
            a.canvas_dialogs.export_figure.format = fmt;
        }
        a.egui_views.app_modals.export_emf_selected = emf_selected;
        if let Some(dpi) = parsed_dpi {
            a.canvas_dialogs.export_figure.dpi = dpi;
        }
        a.canvas_dialogs.open_export_figure_for_doc(&doc_snap, sid);
        Ok(())
    })
    .extra(|a| {
        if a.egui_views.app_modals.export_emf_selected {
            return json!({ "format": "Emf" });
        }
        json!({ "format": a.canvas_dialogs.export_figure.format })
    }),
    SheetDialogSpec::custom("ui.import.data.open", "ImportDataPreview", SheetDialogTarget::None, |a, _, _, params| {
        let req = crate::import_state::SpreadsheetImportRequest::from_command_params(
            params,
            crate::import_state::SpreadsheetImportTrigger::MenuOrCommand,
        );
        a.open_spreadsheet_import_request(&req)
    })
    .extra(|a| {
        json!({
            "open": true,
            "path": a.grid.import.file_path,
            "file_kind": format!("{:?}", a.grid.import.file_kind),
            "sheets": a.grid.import.xlsx_sheets.len(),
        })
    }),
    SheetDialogSpec::custom("ui.import.warnings.open", "ImportWarnings", SheetDialogTarget::None, |a, _, _, _| {
        a.import_warnings.panel_open = true;
        a.canvas_dialogs.active_dialog = ActiveDialog::ImportWarnings;
        Ok(())
    })
    .extra(|a| json!({ "open": true, "count": a.import_warnings.warnings.len(), "command_id": a.import_warnings.command_id, "source_label": a.import_warnings.source_label })),
    SheetDialogSpec::custom("ui.import.reshape.open", "ImportReshape", SheetDialogTarget::None, |a, _, _, params| {
        if let Some(raw) = opt_non_empty_str_param(params, &["mode"])? {
            let norm = raw.to_ascii_lowercase();
            a.grid.import_reshape.mode = IMPORT_RESHAPE_MODES
                .iter()
                .find_map(|(m, aliases)| aliases.contains(&norm.as_str()).then_some(*m))
                .ok_or_else(|| format!("unknown import reshape mode `{norm}`"))?;
        }
        a.canvas_dialogs.open_import_reshape();
        Ok(())
    })
    .extra(|a| json!({ "mode": format!("{:?}", a.grid.import_reshape.mode) })),
];

pub(super) fn lookup_sheet_dialog(command_id: &str) -> Option<&'static SheetDialogSpec> {
    SHEET_DIALOGS.iter().find(|spec| spec.command_id == command_id)
}

fn open_sheet_dialog_spec(app: &mut UiApp, params: &Value, spec: &SheetDialogSpec) -> Result<Value, String> {
    let doc = app.document().clone();
    let sheet_id = spec.target.resolve(&doc, params)?;
    match spec.open {
        DialogOpenAction::Sheet(f) => require_open_ok(sheet_id.as_ref().is_some_and(|sid| f(app, &doc, sid)), spec.target, sheet_id.as_ref())?,
        DialogOpenAction::Custom(f) => f(app, &doc, sheet_id.as_ref(), params)?,
    }
    let mut obj = Map::new();
    obj.insert(String::from("dialog"), Value::String(spec.dialog_name.to_owned()));
    if let (Some(id_key), Some(sid)) = (spec.target.default_response_id_key(), sheet_id.as_ref()) {
        obj.insert(id_key.to_owned(), Value::String(sid.as_str().to_owned()));
    }
    if let Some(extra_fn) = spec.extra
        && let Value::Object(extra_map) = extra_fn(app)
    {
        obj.extend(extra_map);
    }
    Ok(Value::Object(obj))
}

fn dispatch_ui_format_points_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let has_explicit_target = params.get("sheet_id").and_then(Value::as_str).is_some()
        || params.get("graph_id").and_then(Value::as_str).is_some()
        || params.get("graph_sheet_id").and_then(Value::as_str).is_some();
    let graph_id = if !has_explicit_target
        && let Some(active_id) = &doc.active_sheet_id
        && let Some(ds) = doc.data_sheet(active_id)
    {
        doc.graph_sheets
            .iter()
            .find(|g| g.spec.primary_source_sheet_id == ds.id || g.spec.series.iter().any(|s| s.source_sheet_id == ds.id))
            .map(|g| g.id.clone())
            .ok_or_else(|| String::from("Create or link a graph for this data table first"))?
    } else {
        resolve_target_graph_id(&doc, params)?
    };
    let _graph = doc.graph_sheet(&graph_id).ok_or_else(|| format!("graph sheet `{}` not found", graph_id.as_str()))?;
    let mut points: Vec<(usize, usize, Option<usize>)> = match params.get("points") {
        Some(v) if !v.is_null() => parse_selected_points_with_subcols(v, "points")?,
        _ => crate::modal_predicates::resolve_format_points_targets_for_graph(app, &graph_id),
    };
    points.sort_unstable();
    points.dedup();
    app.canvas_dialogs.open_format_selected_points_with_subcols(&doc, &graph_id, points);
    Ok(json!({
        "dialog": "FormatSelectedPoints",
        "graph_sheet_id": graph_id.as_str(),
        "selected_count": app.canvas_dialogs.format_points.selected_points.len(),
    }))
}

fn dispatch_ui_clone_pipeline_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document();
    let target = if let Some(id) = resolve_sheet_id_param(params)? {
        let ds = doc.data_sheet(&id).ok_or_else(|| format!("data sheet `{}` not found for clone pipeline", id.as_str()))?;
        Some((ds.id.clone(), ds.title.clone()))
    } else {
        doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).or_else(|| doc.data_sheets.first()).map(|ds| (ds.id.clone(), ds.title.clone()))
    };
    if let Some((source_id, title)) = target {
        app.nav.welcome.trigger_clone_pipeline(source_id.clone(), title);
        Ok(json!({ "dialog": "ClonePipeline", "open": true, "source_sheet_id": source_id.as_str() }))
    } else {
        app.nav.welcome.open = true;
        app.nav.welcome.mode = WelcomeMode::ClonePipeline;
        Ok(json!({ "dialog": "ClonePipeline", "open": true, "source_sheet_id": Value::Null }))
    }
}

fn dispatch_ui_event_cmd(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let ev_val = params.get("event").unwrap_or(params);
    let event: UiInputEvent = serde_json::from_value(ev_val.clone()).map_err(|err| format!("invalid ui.event.dispatch payload: {err}"))?;
    let metrics: ViewportMetrics = if let Some(m) = params.get("metrics") {
        serde_json::from_value(m.clone()).map_err(|err| format!("invalid viewport metrics: {err}"))?
    } else {
        ViewportMetrics::default()
    };
    let outcome = dispatch_ui_event(app, event, metrics)?;
    serde_json::to_value(outcome).map_err(|err| format!("failed to serialize ui event outcome: {err}"))
}

fn dispatch_ui_split_toggle(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let preset_opt = opt_non_empty_str_param(params, &["preset"])?;
    let mut enabled_opt = opt_bool_param(params, &["enabled"])?;
    let mut ratio_opt = opt_finite_f64_param(params, &["ratio"])?;
    let mut auto_pin_graph_opt = opt_bool_param(params, &["auto_pin_graph"])?;
    let mut primary_opt = opt_non_empty_str_param(params, &["primary_sheet_id"])?.map(SheetId::try_new).transpose().map_err(|e| e.to_string())?;
    let mut secondary_opt = opt_non_empty_str_param(params, &["secondary_sheet_id"])?.map(SheetId::try_new).transpose().map_err(|e| e.to_string())?;

    if let Some(preset_raw) = preset_opt {
        let doc = app.session.document();
        match preset_raw.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "toggle" => {}
            "data_graph" | "datagraph" => {
                let ds = doc
                    .active_sheet_id
                    .as_ref()
                    .filter(|id| doc.data_sheet(id).is_some())
                    .cloned()
                    .or_else(|| doc.data_sheets.first().map(|s| s.id.clone()))
                    .ok_or_else(|| String::from("Data + Graph split requires a DataSheet"))?;
                let gs = doc
                    .active_sheet_id
                    .as_ref()
                    .filter(|id| doc.graph_sheet(id).is_some())
                    .cloned()
                    .or_else(|| doc.graph_sheets.iter().find(|g| g.spec.primary_source_sheet_id == ds).map(|g| g.id.clone()))
                    .or_else(|| doc.graph_sheets.first().map(|s| s.id.clone()))
                    .ok_or_else(|| String::from("Data + Graph split requires a GraphSheet"))?;
                enabled_opt.get_or_insert(true);
                ratio_opt.get_or_insert(crate::dialogs_canvas::SplitWorkspaceState::DATA_GRAPH_DEFAULT_RATIO);
                auto_pin_graph_opt.get_or_insert(true);
                primary_opt.get_or_insert(ds);
                secondary_opt.get_or_insert(gs);
            }
            "data_results" | "dataresults" => {
                let ds = doc
                    .active_sheet_id
                    .as_ref()
                    .filter(|id| doc.data_sheet(id).is_some())
                    .cloned()
                    .or_else(|| doc.data_sheets.first().map(|s| s.id.clone()))
                    .ok_or_else(|| String::from("Data + Results split requires a DataSheet"))?;
                let rs = doc
                    .active_sheet_id
                    .as_ref()
                    .filter(|id| doc.result_sheet(id).is_some())
                    .cloned()
                    .or_else(|| doc.result_sheets.iter().find(|r| r.analysis.source_sheet_id.as_ref() == Some(&ds)).map(|r| r.id.clone()))
                    .or_else(|| doc.result_sheets.first().map(|s| s.id.clone()))
                    .ok_or_else(|| String::from("Data + Results split requires a ResultSheet"))?;
                enabled_opt.get_or_insert(true);
                ratio_opt.get_or_insert(0.5);
                auto_pin_graph_opt.get_or_insert(false);
                primary_opt.get_or_insert(ds);
                secondary_opt.get_or_insert(rs);
            }
            "two_up" | "2_up" | "twoup" | "2up" => {
                let ids: Vec<SheetId> = doc
                    .data_sheets
                    .iter()
                    .map(|s| s.id.clone())
                    .chain(doc.result_sheets.iter().map(|s| s.id.clone()))
                    .chain(doc.graph_sheets.iter().map(|s| s.id.clone()))
                    .chain(doc.layout_sheets.iter().map(|s| s.id.clone()))
                    .collect();
                if ids.len() < 2 {
                    return Err(String::from("2-Up split requires at least two sheets"));
                }
                let p = doc
                    .active_sheet_id
                    .as_ref()
                    .filter(|id| ids.contains(id))
                    .or(app.split.primary_sheet_id.as_ref().filter(|id| ids.contains(id)))
                    .cloned()
                    .unwrap_or_else(|| ids[0].clone());
                let s = ids.iter().find(|id| *id != &p).cloned().unwrap_or_else(|| ids[1].clone());
                enabled_opt.get_or_insert(true);
                ratio_opt.get_or_insert(0.5);
                auto_pin_graph_opt.get_or_insert(false);
                primary_opt.get_or_insert(p);
                secondary_opt.get_or_insert(s);
            }
            other => return Err(format!("unknown split preset `{other}`; expected toggle, data_graph, data_results, or two_up")),
        }
    }

    let was_enabled = app.split.enabled;
    let prev_primary = app.split.primary_sheet_id.clone();
    let prev_secondary = app.split.secondary_sheet_id.clone();
    let is_swap = was_enabled
        && enabled_opt != Some(false)
        && primary_opt.is_some()
        && secondary_opt.is_some()
        && primary_opt == prev_secondary
        && secondary_opt == prev_primary;

    app.split.enabled = enabled_opt.unwrap_or(!app.split.enabled);
    if let Some(ratio) = ratio_opt {
        app.split.set_ratio(ratio);
    }
    if let Some(p_id) = primary_opt {
        app.split.primary_sheet_id = Some(p_id);
    }
    if let Some(s_id) = secondary_opt {
        app.split.secondary_sheet_id = Some(s_id);
    }

    let doc = app.session.document().clone();
    let (primary, secondary) = if app.split.enabled {
        let (p, s) = app.split.materialize_sheets(&doc);
        let is_data_graph_pair =
            p.as_ref().is_some_and(|id| doc.data_sheet(id).is_some()) && s.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some());
        if !is_swap && (auto_pin_graph_opt == Some(true) || (!was_enabled && is_data_graph_pair && auto_pin_graph_opt != Some(false))) {
            if ratio_opt.is_none() {
                app.split.set_ratio(crate::dialogs_canvas::SplitWorkspaceState::DATA_GRAPH_DEFAULT_RATIO);
            }
            if let Some(graph_id) = s.as_ref().filter(|id| doc.graph_sheet(id).is_some()) {
                app.split.inspector_target_sheet_id = Some(graph_id.clone());
                app.split.inspector_pinned = true;
                app.nav.inspector_open = true;
                app.egui_views.trailing_collapsed_rail = false;
            }
        } else if !is_swap && auto_pin_graph_opt == Some(false) {
            app.split.inspector_pinned = false;
            app.split.inspector_target_sheet_id = doc.active_sheet_id.clone();
        }
        if !is_swap {
            app.split.sync_pin_invariants(&doc);
        }
        (p, s)
    } else {
        app.split.sync_pin_invariants(&doc);
        app.split.resolve_sheets(&doc)
    };

    Ok(json!({
        "enabled": app.split.enabled,
        "ratio": app.split.ratio,
        "primary_sheet_id": primary.as_ref().map(SheetId::as_str),
        "secondary_sheet_id": secondary.as_ref().map(SheetId::as_str),
        "inspector_target_sheet_id": app.split.effective_inspector_target(&doc).map(SheetId::as_str),
        "inspector_pinned": app.split.inspector_pinned,
    }))
}

fn dispatch_ui_brush_point(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    if opt_bool_param(params, &["clear"])? == Some(true) {
        app.clear_brush();
        return Ok(json!({ "brushed_cell": Value::Null }));
    }
    let sheet_id = resolve_target_sheet_matching(
        app.document(),
        params,
        &[],
        "data sheet",
        true,
        |d, id| d.data_sheet(id).is_some(),
        |d| d.data_sheets.first().map(|s| s.id.clone()),
    )?;
    let row = opt_usize_param(params, &["row"])?.unwrap_or(0);
    let col = opt_usize_param(params, &["col"])?.unwrap_or(0);
    let subcol = opt_usize_param(params, &["subcol"])?.unwrap_or(0);
    app.brush_from_grid_cell(&sheet_id, GridCellCoord::new(row, col, subcol));
    Ok(json!({ "brushed_cell": app.brushed_cell }))
}

fn dispatch_ui_result_copy_methods_report(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let rs_id = resolve_target_result_sheet_id(app.document(), params)?;
    if let Some(fmt) = opt_non_empty_str_param(params, &["format"])? {
        app.canvas_dialogs.result_view.report_format = fmt.to_owned();
    }
    if let Some(scope) = opt_non_empty_str_param(params, &["scope"])? {
        app.canvas_dialogs.result_view.report_scope = scope.to_owned();
    }
    let skip_os_clipboard = opt_bool_param(params, &["skip_os_clipboard"])? == Some(true);
    let intent = app.canvas_dialogs.result_view.generate_report_intent(&rs_id);
    let outcome = app.execute_command(&intent.command_id, intent.params)?;
    if let Some(canon_fmt) = outcome.payload.get("format").and_then(Value::as_str) {
        app.canvas_dialogs.result_view.report_format = canon_fmt.to_owned();
    }
    if let Some(canon_scope) = outcome.payload.get("scope").and_then(Value::as_str) {
        app.canvas_dialogs.result_view.report_scope = canon_scope.to_owned();
    }
    let report = outcome.payload.get("report").and_then(Value::as_str).unwrap_or_default().to_owned();
    app.canvas_dialogs.result_view.last_methods_report = Some(report.clone());

    let clipboard_status = if skip_os_clipboard {
        Value::Null
    } else {
        let status = app.write_clipboard_text(&report).map_err(|err| ControlCallError::from(format!("clipboard write failed: {err}")))?;
        serde_json::to_value(status).map_err(|err| ControlCallError::from(format!("failed to serialize clipboard status: {err}")))?
    };
    Ok(json!({
        "sheet_id": rs_id.as_str(),
        "format": app.canvas_dialogs.result_view.effective_report_format(),
        "scope": app.canvas_dialogs.result_view.effective_report_scope(),
        "report": report,
        "clipboard_status": clipboard_status,
    }))
}

pub(super) fn dispatch_ui_edit_params_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let has_explicit = params.get("result_sheet_id").and_then(Value::as_str).is_some() || resolve_sheet_id_param(params)?.is_some();
    let rs_id = if has_explicit {
        resolve_target_result_sheet_id(&doc, params)?
    } else if let Some(focused_or_active) = crate::interaction::resolve_result_sheet_for_shortcut(app, true) {
        focused_or_active
    } else {
        resolve_target_result_sheet_id(&doc, params)?
    };
    if doc.result_sheet(&rs_id).is_some_and(curvebook_doc::ResultSheet::is_imported) {
        return Err(format!(
            "result sheet `{}` is a read-only imported snapshot; re-run it as a CurveBook analysis to edit parameters",
            rs_id.as_str()
        ));
    }
    if !app.canvas_dialogs.open_edit_parameters(&doc, &rs_id) {
        return Err(format!("result sheet `{}` not found", rs_id.as_str()));
    }
    if let Some(tab) = params.get("tab").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        app.canvas_dialogs.edit_params.active_tab = tab.to_owned();
    }
    Ok(json!({ "dialog": "EditAnalysisParameters", "result_sheet_id": rs_id.as_str(), "opened": true }))
}

fn dispatch_ui_result_apply_remediation(app: &UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let _ = opt_non_empty_str_param(params, &["result_sheet_id"])?;
    let _ = resolve_sheet_id_param(params)?;
    let rs_id = resolve_target_result_sheet_id(app.document(), params).ok();
    Err(EngineError::with_code(
        ErrorCode::Conflict,
        "automatic assumption remediation is disabled under QOL-7 diagnostics-only policy (diagnostics_only_policy); zero document mutation performed",
    )
    .with_details(json!({
        "code": "diagnostics_only_policy",
        "policy": "QOL-7",
        "result_sheet_id": rs_id.as_ref().map(SheetId::as_str),
        "mutated": false,
    }))
    .with_remediation("Use `ui.result.inspectDiagnostics` to inspect Residuals/Diagnostics tabs or press Cmd+Alt+P to change test parameters explicitly.")
    .into())
}

fn dispatch_ui_result_inspect_diagnostics(app: &mut UiApp, params: &Value, from_ui: bool) -> Result<Value, String> {
    let doc = app.document().clone();
    let rs_id = resolve_target_result_sheet_id(&doc, params)?;
    let rs = doc.result_sheet(&rs_id).ok_or_else(|| format!("result sheet `{}` not found", rs_id.as_str()))?;
    app.canvas_dialogs.result_view.sync_with_result(rs);
    let banner = AssumptionDiagnosticBanner::from_result(rs);

    let requested_tab = opt_non_empty_str_param(params, &["tab_id"])?;
    let requested_tab_index = opt_usize_param(params, &["tab_index"])?;
    let mut detail_tab_ids: Vec<String> = banner.as_ref().map(|b| b.detail_tab_ids.clone()).unwrap_or_else(|| {
        rs.tabs
            .iter()
            .filter(|t| {
                matches!(
                    t.kind,
                    curvebook_doc::ResultTabKind::Diagnostics
                        | curvebook_doc::ResultTabKind::NormalQq
                        | curvebook_doc::ResultTabKind::Residuals
                        | curvebook_doc::ResultTabKind::CovarianceMatrix
                        | curvebook_doc::ResultTabKind::LogMinusLog
                )
            })
            .map(|t| t.id.clone())
            .collect()
    });
    if detail_tab_ids.is_empty() {
        detail_tab_ids = rs.tabs.iter().map(|t| t.id.clone()).collect();
    }

    if let Some(tab_id) = requested_tab {
        if !app.canvas_dialogs.result_view.select_tab_by_id(rs, tab_id) {
            return Err(format!("result sheet `{}` has no tab `{tab_id}`", rs_id.as_str()));
        }
    } else if let Some(idx) = requested_tab_index {
        if idx >= rs.tabs.len() {
            return Err(format!("tab_index {idx} out of range (sheet has {} tabs)", rs.tabs.len()));
        }
        app.canvas_dialogs.result_view.select_tab(idx, rs.tabs.len());
    } else if let Some(first_detail) = detail_tab_ids.first() {
        let _ = app.canvas_dialogs.result_view.select_tab_by_id(rs, first_detail);
    }
    let active_tab_id = app.canvas_dialogs.result_view.active_tab(rs).map(|t| t.id.clone());

    if from_ui {
        if app.document().active_sheet_id.as_ref() != Some(&rs_id) {
            if app.split.enabled {
                app.split.inspector_target_sheet_id = Some(rs_id.clone());
                app.split.sync_pin_invariants(&doc);
            } else {
                let prev_active = app.document().active_sheet_id.clone();
                app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": rs_id.as_str() })).map_err(|err| err.to_string())?;
                app.sync_split_after_sheet_select(prev_active.as_ref());
            }
        }
        app.nav.inspector_open = true;
        app.egui_views.trailing_collapsed_rail = false;
        app.egui_views.trailing_studio.results_tab = crate::egui_shell::trailing_studio::ResultsStudioTab::Assumptions;
        app.canvas_dialogs.active_inspector = ActiveInspector::ResultDetails;
        app.nav.active_pane = ActiveWorkspacePane::Inspector;
    }

    Ok(json!({
        "result_sheet_id": rs_id.as_str(),
        "active_tab_index": app.canvas_dialogs.result_view.active_tab_index,
        "tab_id": active_tab_id,
        "active_tab_id": active_tab_id,
        "detail_tab_ids": detail_tab_ids,
        "banner": banner,
        "inspector_open": app.nav.inspector_open && !app.egui_views.trailing_collapsed_rail,
        "mutated": false,
    }))
}

fn dispatch_ui_canvas_apply_preset(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let sheet_id = resolve_renderable_sheet_id(app.document(), params)?;
    let preset_raw = opt_non_empty_str_param(params, &["preset"])?.ok_or_else(|| String::from("missing required `preset` string parameter"))?;
    let preset = FigureCanvasPreset::from_name(preset_raw).ok_or_else(|| format!("unknown canvas preset `{preset_raw}`"))?;
    if let Some(mode_raw) = opt_non_empty_str_param(params, &["resize_mode"])? {
        app.canvas_dialogs.canvas_resize_mode =
            CanvasResizeMode::from_name(mode_raw).ok_or_else(|| format!("unknown canvas resize_mode `{mode_raw}`"))?;
    }
    let is_layout = app.document().layout_sheet(&sheet_id).is_some();
    let intent = app.canvas_dialogs.apply_canvas_preset_intent(&sheet_id, is_layout, preset);
    app.execute_command(&intent.command_id, intent.params)?;
    if let Ok(scene) = app.session().render_sheet_scene(&sheet_id) {
        app.canvas_dialogs.refresh_preflight(&scene);
    }
    Ok(json!({
        "sheet_id": sheet_id.as_str(),
        "preset": format!("{preset:?}"),
        "resize_mode": format!("{:?}", app.canvas_dialogs.canvas_resize_mode),
        "preflight_issues": app.canvas_dialogs.preflight_issues,
    }))
}

fn dispatch_ui_canvas_preflight(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let sheet_id = resolve_renderable_sheet_id(app.document(), params)?;
    let scene = app.session().render_sheet_scene(&sheet_id)?;
    app.canvas_dialogs.refresh_preflight(&scene);
    Ok(json!({
        "sheet_id": sheet_id.as_str(),
        "passed": app.canvas_dialogs.preflight_issues.is_empty(),
        "issue_count": app.canvas_dialogs.preflight_issues.len(),
        "issues": app.canvas_dialogs.preflight_issues,
    }))
}

fn dispatch_ui_workspace_preset(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let raw = opt_non_empty_str_param(params, &["preset", "mode", "value"])?
        .ok_or_else(|| String::from("ui.workspace.preset requires `preset` (default | data_prep | modeling | publication | compact)"))?;
    let preset = crate::WorkspacePreset::from_name(raw)
        .ok_or_else(|| format!("unknown workspace preset `{raw}`; expected default, data_prep, modeling, publication, or compact"))?;
    app.apply_workspace_preset(preset);
    let prefs = app.workspace_layout_preferences();
    Ok(json!({
        "preset": preset.as_str(),
        "navigator_open": prefs.navigator_open,
        "family_open": prefs.family_open,
        "inspector_open": prefs.inspector_open,
        "leading_collapsed_rail": prefs.leading_collapsed_rail,
        "trailing_collapsed_rail": prefs.trailing_collapsed_rail,
        "leading_width_pt": prefs.leading_width_pt,
        "trailing_width_pt": prefs.trailing_width_pt,
    }))
}

fn dispatch_ui_workspace_reset(app: &mut UiApp) -> Value {
    app.reset_workspace_layout();
    let prefs = app.workspace_layout_preferences();
    json!({
        "reset": true,
        "preset": crate::WorkspacePreset::Default.as_str(),
        "navigator_open": prefs.navigator_open,
        "family_open": prefs.family_open,
        "inspector_open": prefs.inspector_open,
        "leading_collapsed_rail": prefs.leading_collapsed_rail,
        "trailing_collapsed_rail": prefs.trailing_collapsed_rail,
        "leading_width_pt": prefs.leading_width_pt,
        "trailing_width_pt": prefs.trailing_width_pt,
    })
}

pub(crate) fn resolve_source_sheet_for(doc: &ProjectDocument, sheet_id: &SheetId) -> Option<SheetId> {
    let non_info_dep = || {
        doc.upstream_dependencies(sheet_id).into_iter().find(|id| doc.sheet_section(id).is_some_and(|sec| sec != curvebook_doc::SheetSection::Info))
    };
    if let Some(rs) = doc.result_sheet(sheet_id) {
        return rs.analysis.source_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some()).cloned().or_else(non_info_dep);
    }
    if let Some(gs) = doc.graph_sheet(sheet_id) {
        if doc.sheet_section(&gs.spec.primary_source_sheet_id).is_some() {
            return Some(gs.spec.primary_source_sheet_id.clone());
        }
        return non_info_dep();
    }
    if let Some(ls) = doc.layout_sheet(sheet_id) {
        for item in &ls.spec.items {
            match item {
                curvebook_doc::LayoutItem::LiveGraph { graph_sheet_id, .. } if doc.sheet_section(graph_sheet_id).is_some() => {
                    return Some(graph_sheet_id.clone());
                }
                curvebook_doc::LayoutItem::LiveTable { source_sheet_id, .. } if doc.sheet_section(source_sheet_id).is_some() => {
                    return Some(source_sheet_id.clone());
                }
                _ => {}
            }
        }
        return non_info_dep();
    }
    if let Some(ds) = doc.data_sheet(sheet_id) {
        return ds.linked_regions.iter().filter_map(|r| r.spec.source.upstream_sheet_id()).find(|id| doc.sheet_section(id).is_some()).cloned();
    }
    None
}

pub(crate) fn collect_downstream_sheets_in_nav_order(doc: &ProjectDocument, source_id: &SheetId) -> Vec<SheetId> {
    let mut out = Vec::new();
    let ordered = doc
        .data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(doc.info_sheets.iter().map(|s| &s.id))
        .chain(doc.result_sheets.iter().map(|s| &s.id))
        .chain(doc.graph_sheets.iter().map(|s| &s.id))
        .chain(doc.layout_sheets.iter().map(|s| &s.id));
    for cand_id in ordered {
        if cand_id != source_id && doc.upstream_dependencies(cand_id).contains(source_id) {
            out.push(cand_id.clone());
        }
    }
    out
}

fn resolve_family_command_sheet(doc: &ProjectDocument, params: &Value) -> Result<(Option<SheetId>, bool), String> {
    if let Some(explicit) = resolve_sheet_id_param(params)? {
        if doc.sheet_section(&explicit).is_none() {
            return Err(format!("sheet `{}` not found", explicit.as_str()));
        }
        return Ok((Some(explicit), true));
    }
    Ok((doc.active_sheet_id.clone(), false))
}

fn dispatch_ui_family_select_in_navigator(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let (target_opt, _) = resolve_family_command_sheet(&doc, params)?;
    let Some(target_id) = target_opt.or_else(|| doc.data_sheets.first().map(|s| s.id.clone())) else {
        return Ok(json!({ "navigator_open": app.nav.navigator_open, "selected_sheet_ids": [] }));
    };

    app.nav.navigator_open = true;
    app.egui_views.leading_collapsed_rail = false;
    app.nav.search_query.clear();
    app.egui_views.leading_dock.search_draft.clear();
    app.egui_views.leading_dock.last_synced_query.clear();
    app.egui_views.leading_dock.kind_chip = crate::egui_shell::leading_dock::NavigatorKindChip::All;
    app.sync_views();

    let mut family_ids: Vec<SheetId> = Vec::new();
    let mut push_unique = |id: SheetId| {
        if !family_ids.contains(&id) && doc.sheet_section(&id).is_some() {
            family_ids.push(id);
        }
    };
    push_unique(target_id.clone());
    let anchor = doc.family_anchor_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some()).unwrap_or(&target_id);
    if anchor == &target_id || app.nav.family_nodes.iter().any(|node| node.sheet_id == target_id) {
        for node in &app.nav.family_nodes {
            push_unique(node.sheet_id.clone());
        }
    } else {
        for dep in doc.upstream_dependencies(&target_id) {
            push_unique(dep);
        }
        for down in crate::workspace_nav::collect_downstream_dependents(&doc, &target_id) {
            push_unique(down);
        }
    }

    for id in &family_ids {
        if let Some(sec) = doc.sheet_section(id) {
            app.nav.collapsed_sections.retain(|s| *s != sec);
        }
    }
    app.egui_views.leading_dock.selected_sheet_ids = family_ids.iter().cloned().collect();
    app.egui_views.leading_dock.selection_anchor_sheet_id = Some(target_id.clone());
    app.egui_views.leading_dock.last_synced_active_sheet_id = doc.active_sheet_id.clone();
    app.egui_views.leading_dock.scroll_to_sheet = Some(target_id.clone());
    app.nav.active_pane = ActiveWorkspacePane::Navigator;
    app.sync_views();

    let selected: Vec<&str> = family_ids.iter().map(SheetId::as_str).collect();
    Ok(json!({
        "navigator_open": true,
        "sheet_id": target_id.as_str(),
        "selected_sheet_ids": selected,
    }))
}

fn dispatch_ui_family_go_to_source(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let (sheet_opt, explicit) = resolve_family_command_sheet(&doc, params)?;
    let Some(sheet_id) = sheet_opt else {
        return Ok(json!({ "navigated": false, "source_sheet_id": Value::Null }));
    };
    let Some(source_id) = resolve_source_sheet_for(&doc, &sheet_id) else {
        if explicit {
            return Err(format!("sheet `{}` has no upstream source sheet", sheet_id.as_str()));
        }
        return Ok(json!({ "navigated": false, "sheet_id": sheet_id.as_str(), "source_sheet_id": Value::Null }));
    };
    let mode = if doc.data_sheet(&source_id).is_some() { "navigator" } else { "family" };
    let prev_active = doc.active_sheet_id.clone();
    app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": source_id.as_str(), "mode": mode })).map_err(|err| err.to_string())?;
    app.sync_split_after_sheet_select(prev_active.as_ref());
    app.sync_views();
    Ok(json!({
        "navigated": true,
        "from_sheet_id": sheet_id.as_str(),
        "source_sheet_id": source_id.as_str(),
    }))
}

fn dispatch_ui_family_go_to_downstream(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let (sheet_opt, explicit) = resolve_family_command_sheet(&doc, params)?;
    let target_override =
        opt_non_empty_str_param(params, &["target_sheet_id", "downstream_sheet_id"])?.map(SheetId::try_new).transpose().map_err(|e| e.to_string())?;
    let Some(sheet_id) = sheet_opt else {
        return Ok(json!({ "navigated": false, "downstream_sheet_id": Value::Null }));
    };
    let downstream = collect_downstream_sheets_in_nav_order(&doc, &sheet_id);
    let target = match target_override {
        Some(t) => {
            if doc.sheet_section(&t).is_none() {
                return Err(format!("downstream sheet `{}` not found", t.as_str()));
            }
            if !downstream.contains(&t) {
                return Err(format!("sheet `{}` is not directly downstream of `{}`", t.as_str(), sheet_id.as_str()));
            }
            t
        }
        None => match downstream.first() {
            Some(first) => first.clone(),
            None => {
                if explicit {
                    return Err(format!("sheet `{}` has no downstream sheets", sheet_id.as_str()));
                }
                return Ok(json!({ "navigated": false, "sheet_id": sheet_id.as_str(), "downstream_sheet_id": Value::Null }));
            }
        },
    };
    let prev_active = doc.active_sheet_id.clone();
    app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": target.as_str(), "mode": "family" })).map_err(|err| err.to_string())?;
    app.sync_split_after_sheet_select(prev_active.as_ref());
    app.sync_views();
    Ok(json!({
        "navigated": true,
        "from_sheet_id": sheet_id.as_str(),
        "downstream_sheet_id": target.as_str(),
        "downstream_count": downstream.len(),
    }))
}

fn dispatch_ui_grid_exclude_with_reason(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let doc = app.document();
    let sheet_id = resolve_target_data_id(doc, params)?;
    let ds = doc.data_sheet(&sheet_id).ok_or_else(|| format!("data sheet `{}` not found", sheet_id.as_str()))?;
    let mut coords = app.grid.all_selected_coords(ds);
    if coords.is_empty()
        && let Some(active) = app.grid.tool.active
    {
        coords.push(active);
    }
    let tag_override = opt_non_empty_str_param(params, &["reason_tag"])?.map(str::to_owned);
    let note_override = opt_str_param(params, &["note"])?.map(str::to_owned);
    let should_commit = opt_bool_param(params, &["commit"])? == Some(true);
    app.canvas_dialogs.open_exclude_with_reason(sheet_id.clone(), coords.clone());
    if let Some(tag) = tag_override {
        app.canvas_dialogs.exclude_with_reason.reason_tag = tag;
    }
    if let Some(note) = note_override {
        app.canvas_dialogs.exclude_with_reason.note = note;
    }
    if should_commit {
        let intent = app.canvas_dialogs.exclude_with_reason.commit_intent()?;
        app.execute_command(&intent.command_id, intent.params)?;
        app.canvas_dialogs.close_dialog();
        return Ok(json!({
            "committed": true,
            "sheet_id": sheet_id.as_str(),
            "reason_tag": app.canvas_dialogs.exclude_with_reason.reason_tag,
            "count": coords.len(),
        }));
    }
    Ok(json!({ "dialog": "ExcludeWithReason", "sheet_id": sheet_id.as_str(), "coords_count": app.canvas_dialogs.exclude_with_reason.coords.len() }))
}

fn dispatch_ui_apply_style_from_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let multi_targets_response = |app: &UiApp| {
        json!({
            "dialog": "ApplyStyleFrom",
            "target_sheet_ids": app.canvas_dialogs.apply_style.target_graph_ids.iter().map(SheetId::as_str).collect::<Vec<_>>(),
        })
    };
    if let Some(arr) = params.get("target_sheet_ids").and_then(Value::as_array) {
        let targets: Vec<SheetId> = arr.iter().filter_map(Value::as_str).map(SheetId::new).collect();
        if !targets.is_empty() {
            if !app.canvas_dialogs.open_apply_style_from_targets(&doc, &targets) {
                return Err(String::from("none of the requested `target_sheet_ids` matched existing graph sheets"));
            }
            return Ok(multi_targets_response(app));
        }
    }
    let gallery_graphs: Vec<SheetId> = app.nav.selected_gallery_ids().into_iter().filter(|id| doc.graph_sheet(id).is_some()).collect();
    if gallery_graphs.len() >= 2 && params.get("sheet_id").is_none() && params.get("sheetId").is_none() {
        let _ = app.canvas_dialogs.open_apply_style_from_targets(&doc, &gallery_graphs);
        return Ok(multi_targets_response(app));
    }
    let graph_id = resolve_target_graph_id(&doc, params)?;
    require_open_ok(app.canvas_dialogs.open_apply_style_from(&doc, &graph_id), SheetDialogTarget::Graph, Some(&graph_id))?;
    Ok(json!({ "dialog": "ApplyStyleFrom", "graph_sheet_id": graph_id.as_str() }))
}

fn dispatch_ui_open_formula_bar(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let ds_id = resolve_target_data_id(&doc, params)?;
    let ds = doc.data_sheet(&ds_id).ok_or_else(|| format!("data sheet `{}` not found", ds_id.as_str()))?;
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return Err(format!("formula bar requires a Multiple Variables sheet (`{}` is {:?})", ds_id.as_str(), ds.kind()));
    };

    let req_title = opt_non_empty_str_param(params, &["title"])?;
    let req_col = opt_usize_param(params, &["column", "col"])?;

    match (req_col, req_title) {
        (Some(col), maybe_title) if col < mv.variables.len() => {
            app.grid.formula_bar.open_for_column(ds, col, Some(&doc));
            if let Some(t) = maybe_title {
                app.grid.formula_bar.target_title = t.to_owned();
            }
        }
        (Some(col), Some(t)) if col == mv.variables.len() => {
            app.grid.formula_bar.open_for_new_column(ds, t, Some(&doc));
        }
        (Some(col), _) => {
            return Err(format!("variable column {col} out of range (sheet has {} variables)", mv.variables.len()));
        }
        (None, Some(t)) => {
            if let Some(col) = mv.find_variable(t) {
                app.grid.formula_bar.open_for_column(ds, col, Some(&doc));
            } else {
                app.grid.formula_bar.open_for_new_column(ds, t, Some(&doc));
            }
        }
        (None, None) => {
            let fallback_col = app.grid.tool.active.map(|c| c.col).filter(|c| *c < mv.variables.len()).unwrap_or(0);
            if fallback_col < mv.variables.len() {
                app.grid.formula_bar.open_for_column(ds, fallback_col, Some(&doc));
            } else {
                return Err(String::from("MultipleVariables sheet has no variables to target"));
            }
        }
    }

    app.focus_widget_id = Some(String::from("formula_bar.input"));
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;

    Ok(json!({
        "sheet_id": ds_id.as_str(),
        "active": app.grid.formula_bar.active,
        "target_column": app.grid.formula_bar.target_column,
        "target_title": app.grid.formula_bar.target_title,
        "input": app.grid.formula_bar.input,
        "is_valid": app.grid.formula_bar.is_valid,
        "parse_error": app.grid.formula_bar.parse_error,
    }))
}

fn dispatch_ui_append_cluster_column(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let doc = app.document().clone();
    let rs_id = resolve_target_result_sheet_id(&doc, params)?;
    let rs = doc.result_sheet(&rs_id).ok_or_else(|| format!("result sheet `{}` not found", rs_id.as_str()))?.clone();
    if !matches!(rs.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. })) {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("result sheet `{}` is not a Cluster analysis", rs_id.as_str())).into());
    }
    let Some(source_id) = rs.analysis.source_sheet_id.clone() else {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("result sheet `{}` has no source data sheet", rs_id.as_str())).into());
    };
    let ds = doc.data_sheet(&source_id).ok_or_else(|| format!("source data sheet `{}` not found", source_id.as_str()))?;
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("cluster column append requires a MultipleVariables source table (`{}`)", source_id.as_str()),
        )
        .into());
    };
    let col_title = opt_non_empty_str_param(params, &["column_title", "title"])?.unwrap_or("Cluster");
    let (assigned, assigned_count) = resolve_cluster_assignment_column_labels(&rs, mv)?;
    if assigned_count == 0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "clustering `kmeans-assignments` tab has no cluster assignments").into());
    }

    let (column, updated_existing) = if let Some(col_idx) = mv.find_variable(col_title) {
        let edits: Vec<Value> =
            assigned.iter().enumerate().map(|(row, label_opt)| json!({ "row": row, "col": col_idx, "value": label_opt.as_deref() })).collect();
        app.execute_atomic_group(|a| {
            a.execute_command("table.setCells", json!({ "sheet_id": source_id.as_str(), "edits": edits }))?;
            a.execute_command("table.setVariableRole", json!({ "sheet_id": source_id.as_str(), "col": col_idx, "role": "categorical" }))?;
            Ok::<(), EngineError>(())
        })?;
        (col_idx, true)
    } else {
        let target_col = mv.variables.len();
        let rows: Vec<Vec<Value>> = assigned.iter().map(|opt| vec![opt.as_ref().map_or(Value::Null, |s| Value::String(s.clone()))]).collect();
        app.execute_atomic_group(|a| {
            a.execute_command("table.paste", json!({ "sheet_id": source_id.as_str(), "mode": "append_columns", "rows": rows }))?;
            a.execute_command("table.setGroupTitles", json!({ "sheet_id": source_id.as_str(), "col": target_col, "title": col_title }))?;
            a.execute_command("table.setVariableRole", json!({ "sheet_id": source_id.as_str(), "col": target_col, "role": "categorical" }))?;
            Ok::<(), EngineError>(())
        })?;
        (target_col, false)
    };
    Ok(json!({
        "result_sheet_id": rs_id.as_str(),
        "source_sheet_id": source_id.as_str(),
        "column": column,
        "title": col_title,
        "updated_existing": updated_existing,
        "assigned_rows": assigned_count,
    }))
}

fn resolve_cluster_assignment_column_labels(rs: &ResultSheet, mv: &MultipleVariablesTable) -> Result<(Vec<Option<String>>, usize), String> {
    let tab = rs
        .tabs
        .iter()
        .find(|t| t.id == "kmeans-assignments")
        .ok_or_else(|| String::from("Clustering result sheet has no `kmeans-assignments` tab; enable K-means (`k_means_k`) first"))?;
    let row_count = mv.row_count();
    let mut assigned = vec![None; row_count];
    let mut assigned_count = 0usize;
    for (k, row) in tab.rows.iter().enumerate() {
        let Some(cluster_label) = format_cluster_assignment_cell(row.first()) else {
            continue;
        };
        let Some(target_row) = map_cluster_row_label_to_mv_row(tab.row_labels.get(k).map(String::as_str), k, mv, &assigned) else {
            continue;
        };
        if let Some(slot) = assigned.get_mut(target_row) {
            if slot.is_none() {
                assigned_count += 1;
            }
            *slot = Some(cluster_label);
        }
    }
    Ok((assigned, assigned_count))
}

fn format_cluster_assignment_cell(cell: Option<&ResultCell>) -> Option<String> {
    match cell? {
        ResultCell::Integer(cluster_num) => (*cluster_num >= 1).then(|| format!("Cluster {cluster_num}")),
        ResultCell::Number { value, .. } if value.is_finite() => {
            let cluster_num = (*value).round() as i64;
            (cluster_num >= 1).then(|| format!("Cluster {cluster_num}"))
        }
        ResultCell::Text(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
        }
        _ => None,
    }
}

fn map_cluster_row_label_to_mv_row(
    label: Option<&str>,
    fallback_idx: usize,
    mv: &MultipleVariablesTable,
    assigned: &[Option<String>],
) -> Option<usize> {
    let row_count = mv.row_count();
    let is_unassigned = |idx: usize| idx < row_count && assigned.get(idx).is_some_and(Option::is_none);
    if let Some(lbl) = label.map(str::trim).filter(|s| !s.is_empty()) {
        if is_unassigned(fallback_idx) && mv.row_titles.get(fallback_idx).is_some_and(|t| t.trim() == lbl) {
            return Some(fallback_idx);
        }
        if let Some(pos) = mv.row_titles.iter().enumerate().position(|(idx, t)| is_unassigned(idx) && !t.trim().is_empty() && t.trim() == lbl) {
            return Some(pos);
        }
        if let Some(obs) = lbl.strip_prefix("Obs ").and_then(|s| s.trim().parse::<usize>().ok())
            && obs >= 1
            && obs <= row_count
        {
            return Some(obs - 1);
        }
    }
    if is_unassigned(fallback_idx) { Some(fallback_idx) } else { (fallback_idx < row_count).then_some(fallback_idx) }
}

fn resolve_target_embedded_index(doc: &ProjectDocument, sheet_id: &SheetId, explicit_idx: Option<usize>, want_image: bool) -> Option<usize> {
    let match_ann = |a: &curvebook_doc::GraphAnnotation| {
        if want_image {
            matches!(a, curvebook_doc::GraphAnnotation::EmbeddedImage { .. })
        } else {
            matches!(a, curvebook_doc::GraphAnnotation::EmbeddedResultTable { .. })
        }
    };
    let match_item = |it: &curvebook_doc::LayoutItem| {
        if want_image {
            matches!(it, curvebook_doc::LayoutItem::EmbeddedImage { .. })
        } else {
            matches!(it, curvebook_doc::LayoutItem::LiveTable { .. })
        }
    };
    if let Some(gs) = doc.graph_sheet(sheet_id) {
        return match explicit_idx {
            Some(idx) => gs.spec.annotations.get(idx).is_some_and(match_ann).then_some(idx),
            None => gs.spec.annotations.iter().rposition(match_ann),
        };
    }
    let ls = doc.layout_sheet(sheet_id)?;
    match explicit_idx {
        Some(idx) => ls.spec.items.get(idx).is_some_and(match_item).then_some(idx),
        None => ls.spec.items.iter().rposition(match_item),
    }
}

fn dispatch_ui_embedded_object_format_open(app: &mut UiApp, params: &Value, want_image: bool) -> Result<Value, String> {
    let doc = app.document().clone();
    let sheet_id = resolve_renderable_sheet_id(&doc, params)?;
    let explicit_idx = opt_usize_param(params, &["annotation_index", "panel_index", "item_index"])?;
    let (label, dialog_name) = if want_image { ("embedded image", "FormatImage") } else { ("embedded result table", "FormatEmbeddedTable") };
    let idx = resolve_target_embedded_index(&doc, &sheet_id, explicit_idx, want_image)
        .ok_or_else(|| format!("no {label} found on `{}`", sheet_id.as_str()))?;
    let opened = if want_image {
        app.canvas_dialogs.open_format_image(&doc, &sheet_id, idx)
    } else {
        app.canvas_dialogs.open_format_embedded_table(&doc, &sheet_id, idx)
    };
    if !opened {
        return Err(format!("failed opening {dialog_name} on `{}` index {idx}", sheet_id.as_str()));
    }
    let is_layout = if want_image { app.canvas_dialogs.format_image.is_layout } else { app.canvas_dialogs.format_embedded_table.is_layout };
    Ok(json!({ "dialog": dialog_name, "sheet_id": sheet_id.as_str(), "target_index": idx, "is_layout": is_layout }))
}

fn dispatch_ui_sheet_find(app: &mut UiApp, _params: &Value) -> Result<Value, String> {
    let doc = app.document();
    let active_sheet_id = doc
        .active_sheet_id
        .as_ref()
        .filter(|sid| doc.data_sheet(sid).is_some() || doc.result_sheet(sid).is_some())
        .or_else(|| doc.data_sheets.first().map(|s| &s.id))
        .or_else(|| doc.result_sheets.first().map(|s| &s.id))
        .map(|sid| sid.as_str().to_owned());
    let Some(sheet_id) = active_sheet_id else {
        return Err(String::from("no data or result sheet available to search"));
    };
    {
        if let Ok(sid) = SheetId::try_new(&sheet_id) {
            app.egui_views.sheet_find.open_for_sheet(Some(sid));
        }
    }
    Ok(json!({
        "sheet_find_open": true,
        "sheet_id": sheet_id,
    }))
}

#[derive(Clone, Copy)]
enum CsvExportOpenMode {
    DataTable,
    ResultSheet,
    AllDataTables,
}

fn dispatch_ui_csv_export_open(app: &mut UiApp, params: &Value, mode: CsvExportOpenMode) -> Result<Value, String> {
    use crate::dialogs_canvas::CsvExportTargetKind;

    let (target_kind, target_label, sheet_id_opt, table_count_opt) = match mode {
        CsvExportOpenMode::DataTable => {
            let id = resolve_target_data_id(app.document(), params)?;
            (CsvExportTargetKind::DataTable { sheet_id: id.clone() }, "DataTable", Some(id), None)
        }
        CsvExportOpenMode::ResultSheet => {
            let id = resolve_target_result_sheet_id(app.document(), params)?;
            (CsvExportTargetKind::ResultSheet { sheet_id: id.clone() }, "ResultSheet", Some(id), None)
        }
        CsvExportOpenMode::AllDataTables => {
            if app.document().data_sheets.is_empty() {
                return Err(String::from("no data tables available to export"));
            }
            (CsvExportTargetKind::AllDataTables, "AllDataTables", None, Some(app.document().data_sheets.len()))
        }
    };
    app.canvas_dialogs.csv_export.reset_for_locale(app.locale_preset.decimal_separator);
    app.canvas_dialogs.active_dialog = ActiveDialog::CsvExportOptions(target_kind);
    let mut payload = json!({
        "dialog": "CsvExportOptions",
        "target": target_label,
        "delimiter": app.canvas_dialogs.csv_export.delimiter.to_string(),
        "decimal_separator": app.canvas_dialogs.csv_export.decimal_separator.to_string(),
    });
    if let Some(obj) = payload.as_object_mut() {
        if let Some(id) = sheet_id_opt {
            obj.insert(String::from("sheet_id"), json!(id.as_str()));
        }
        if let Some(count) = table_count_opt {
            obj.insert(String::from("table_count"), json!(count));
        }
    }
    Ok(payload)
}

fn dispatch_ui_export_all_tables_csv_fallback(app: &mut UiApp, _params: &Value) -> Result<Value, String> {
    if app.document().data_sheets.is_empty() {
        return Err(String::from("no data tables available to export"));
    }
    Err(String::from("ui.export.allTablesCsv requires the native desktop host folder picker"))
}

fn dispatch_ui_interchange_export_open(app: &mut UiApp, is_archive: bool) -> Result<Value, String> {
    let preflight =
        if is_archive { curvebook_format::preflight_archive_export(app.document()) } else { curvebook_format::preflight_pzfx_export(app.document()) };
    let total_dropped = preflight.total_dropped_count();
    if total_dropped > 0 {
        let dialog_name = if is_archive {
            app.canvas_dialogs.active_dialog = ActiveDialog::ArchiveExportConfirm { preflight: preflight.clone() };
            "ArchiveExportConfirm"
        } else {
            app.canvas_dialogs.active_dialog = ActiveDialog::PzfxExportConfirm { preflight: preflight.clone() };
            "PzfxExportConfirm"
        };
        Ok(json!({ "dialog": dialog_name, "prompted": true, "total_dropped_count": total_dropped, "preflight": preflight }))
    } else {
        app.canvas_dialogs.active_dialog = ActiveDialog::None;
        Ok(json!({ "dialog": Value::Null, "prompted": false, "ready_to_export": true, "total_dropped_count": 0, "preflight": preflight }))
    }
}

fn dispatch_ui_pzfx_export_open(app: &mut UiApp, _params: &Value) -> Result<Value, String> {
    dispatch_ui_interchange_export_open(app, false)
}

fn dispatch_ui_archive_export_open(app: &mut UiApp, _params: &Value) -> Result<Value, String> {
    dispatch_ui_interchange_export_open(app, true)
}

/// Deprecated compatibility alias for ordinary figure Copy (`edit.copy`), retaining optional
/// `sheet_id` and `dpi` parameters (`PR121-01`).
fn dispatch_ui_copy_for_slides(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    require_params_object_or_null(params, "ui.clipboard.copyForSlides")?;
    let sheet_id = resolve_renderable_sheet_id(app.document(), params).map_err(ControlCallError::from)?;
    let dpi = opt_u16_bounded_param(params, "dpi", 72, 1200)?.unwrap_or(crate::os_integration::FIGURE_CLIPBOARD_DPI);
    let outcome = crate::interaction::copy_figure_sheet_bundle_dpi(app, &sheet_id, dpi).map_err(ControlCallError::from)?;
    let mut payload = outcome.command_result.unwrap_or_else(|| json!({ "sheet_id": sheet_id.as_str(), "dpi": dpi }));
    if let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from("deprecated_alias_for"), json!("edit.copy"));
    }
    Ok(payload)
}

fn dispatch_ui_print_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let sheet_override = resolve_sheet_id_param(params)?;
    let copies_opt = opt_usize_param(params, &["copies"])?;
    let printer_present = params.get("printer").is_some();
    let printer_opt =
        if printer_present { opt_str_param(params, &["printer"])?.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned) } else { None };
    let scale_opt = opt_finite_f64_param(params, &["scale_percent"])?;
    let crop_marks_opt = opt_bool_param(params, &["crop_marks"])?;
    let bleed_pt_opt = opt_finite_f64_param(params, &["bleed_pt"])?;
    let spool = opt_bool_param(params, &["spool"])?.unwrap_or(false);
    let submit = opt_bool_param(params, &["submit_to_os"])?.unwrap_or(false);

    let active = app.session.document().active_sheet_id.clone();
    app.open_print_dialog_for(sheet_override.as_ref().or(active.as_ref()));
    app.canvas_dialogs.print.submit_to_os = submit;

    if let Some(copies) = copies_opt {
        let clamped = u16::try_from(copies.clamp_or_lo(1, 999)).unwrap_or(999);
        app.update_print_dialog_copies(clamped);
    }
    if printer_present {
        app.select_print_dialog_printer(printer_opt);
    }
    if let Some(scale) = scale_opt {
        app.update_print_dialog_scale(scale);
    }
    if let Some(crop_marks) = crop_marks_opt {
        app.update_print_dialog_crop_marks(crop_marks, bleed_pt_opt);
    }

    if spool {
        let _ = app.execute_print_dialog_spool(submit)?;
    }

    let p = &app.canvas_dialogs.print;
    Ok(json!({
        "dialog": "Print",
        "sheet_ids": p.job.sheet_ids,
        "copies": p.copies,
        "scale_percent": p.job.scale_percent,
        "crop_marks": p.job.crop_marks,
        "selected_printer": p.selected_printer,
        "discovered_printers": p.discovered_printers,
        "last_spool_bytes": p.last_spool_bytes,
        "last_status": p.last_status,
    }))
}

const PHYSICAL_UNITS: &[(PhysicalUnit, &str, &[&str])] = &[
    (PhysicalUnit::Millimeters, "mm", &["mm", "millimeters", "millimeter"]),
    (PhysicalUnit::Inches, "in", &["in", "inch", "inches"]),
    (PhysicalUnit::Points, "pt", &["pt", "points", "point"]),
];

const ACTIVE_PANES: &[(ActiveWorkspacePane, &str)] = &[
    (ActiveWorkspacePane::Navigator, "Navigator"),
    (ActiveWorkspacePane::FamilyStrip, "FamilyStrip"),
    (ActiveWorkspacePane::MainCanvasOrGrid, "MainCanvasOrGrid"),
    (ActiveWorkspacePane::Inspector, "Inspector"),
    (ActiveWorkspacePane::FloatingNotes, "FloatingNotes"),
];

const SHEET_FOLDER_KINDS: &[(SheetFolderKind, &str, &[&str])] = &[
    (SheetFolderKind::Data, "data", &["data"]),
    (SheetFolderKind::Info, "info", &["info"]),
    (SheetFolderKind::Results, "results", &["results", "analyses", "analysis"]),
    (SheetFolderKind::Graphs, "graphs", &["graphs", "graph"]),
    (SheetFolderKind::Layouts, "layouts", &["layouts", "layout"]),
];

const THEME_MODES: &[(UiThemeMode, &str, &[&str])] = &[
    (UiThemeMode::Light, "light", &["light"]),
    (UiThemeMode::Dark, "dark", &["dark"]),
    (UiThemeMode::HighContrast, "high_contrast", &["high_contrast", "highcontrast"]),
];

const SUPPORTED_LOCALE_PRIMARIES: &[&str] = &["en", "de", "es", "fr", "ja", "ko", "pt", "zh", "it", "nl", "pl", "ru", "tr", "da", "ar", "he", "iw"];

fn enum_canonical_name<T: Copy + PartialEq>(table: &[(T, &'static str, &[&str])], val: T) -> &'static str {
    table.iter().find_map(|(v, name, _)| (*v == val).then_some(*name)).unwrap_or("")
}

fn parse_enum_alias<T: Copy>(table: &[(T, &str, &[&str])], raw: &str) -> Option<T> {
    table.iter().find_map(|(v, _, aliases)| aliases.contains(&raw).then_some(*v))
}

pub(super) fn physical_unit_name(unit: PhysicalUnit) -> &'static str {
    enum_canonical_name(PHYSICAL_UNITS, unit)
}

pub(super) fn active_pane_name(pane: ActiveWorkspacePane) -> &'static str {
    ACTIVE_PANES.iter().find_map(|(p, name)| (*p == pane).then_some(*name)).unwrap_or("MainCanvasOrGrid")
}

fn sheet_folder_kind_name(folder: SheetFolderKind) -> &'static str {
    enum_canonical_name(SHEET_FOLDER_KINDS, folder)
}

pub(super) fn theme_mode_name(mode: UiThemeMode) -> &'static str {
    enum_canonical_name(THEME_MODES, mode)
}

type UiToggleFn = fn(&mut UiApp, &Value) -> Result<Value, String>;

const fn graph_studio_tab_slug(tab: crate::egui_shell::trailing_studio::GraphStudioTab) -> &'static str {
    use crate::egui_shell::trailing_studio::GraphStudioTab;
    match tab {
        GraphStudioTab::Data => "data",
        GraphStudioTab::Axes => "axes",
        GraphStudioTab::Legends => "legends",
        GraphStudioTab::Annotations => "annotations",
        GraphStudioTab::Canvas => "canvas",
    }
}

const fn graph_axis_label(axis: u8) -> &'static str {
    match axis {
        0 => "X",
        2 => "Y2",
        _ => "Y",
    }
}

/// Open and focus the Graph Format Inspector drawer directly on `app`, expanding it if collapsed
/// and optionally targeting a specific graph sheet, tab, axis (`0=X, 1=Y, 2=Y2`), or series index.
pub(crate) fn open_graph_inspector_direct(
    app: &mut UiApp,
    sheet_id: Option<&SheetId>,
    tab: Option<crate::egui_shell::trailing_studio::GraphStudioTab>,
    axis: Option<u8>,
    series_index: Option<usize>,
) -> Result<Value, EngineError> {
    let tab_str = tab.map(graph_studio_tab_slug);
    let axis_str = axis.map(|a| match a {
        0 => "x",
        2 => "y2",
        _ => "y",
    });
    open_graph_inspector_impl(app, sheet_id, tab_str, axis_str, series_index).map_err(|msg| EngineError::with_code(ErrorCode::BadInput, msg))
}

fn open_graph_inspector_impl(
    app: &mut UiApp,
    sheet_id: Option<&SheetId>,
    tab_raw: Option<&str>,
    axis_raw: Option<&str>,
    series_index: Option<usize>,
) -> Result<Value, String> {
    let target_gid = {
        let doc = app.document();
        if let Some(sid) = sheet_id {
            if doc.graph_sheet(sid).is_none() {
                return Err(format!("graph sheet `{sid}` not found"));
            }
            sid.clone()
        } else if let Some(active) = doc.active_sheet_id.as_ref().filter(|id| doc.graph_sheet(id).is_some()) {
            active.clone()
        } else if let Some(insp) = app.split.effective_inspector_target(doc).filter(|id| doc.graph_sheet(id).is_some()) {
            insp.clone()
        } else if let Some(first) = doc.graph_sheets.first() {
            first.id.clone()
        } else {
            return Err(String::from("no graph sheet available to inspect"));
        }
    };

    let parsed_axis: Option<u8> = match axis_raw {
        None => None,
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "x" => Some(0),
            "y" => Some(1),
            "y2" => Some(2),
            other => return Err(format!("unsupported axis `{other}`; expected x, y, or y2")),
        },
    };

    let parsed_tab: Option<&'static str> = match tab_raw {
        None => {
            if parsed_axis.is_some() {
                Some("axes")
            } else if series_index.is_some() {
                Some("data")
            } else {
                None
            }
        }
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "data" => Some("data"),
            "axes" => Some("axes"),
            "legends" | "legend" => Some("legends"),
            "annotations" | "annotation" => Some("annotations"),
            "canvas" => Some("canvas"),
            other => return Err(format!("unsupported tab `{other}`; expected data, axes, legends, annotations, or canvas")),
        },
    };

    let series_len = app.document().graph_sheet(&target_gid).map_or(0, |gs| gs.spec.series.len());
    let clamped_series = series_index.map(|idx| if series_len == 0 { 0 } else { idx.min(series_len.saturating_sub(1)) });

    if app.document().active_sheet_id.as_ref() != Some(&target_gid) {
        if app.split.enabled && app.split.inspector_pinned {
            app.split.inspector_target_sheet_id = Some(target_gid.clone());
        } else {
            app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": target_gid.as_str() })).map_err(|err| err.to_string())?;
            if app.split.enabled {
                app.split.inspector_target_sheet_id = Some(target_gid.clone());
            }
        }
    }

    // Clear point drill-back brush so the Graph Inspector surface is shown immediately.
    app.brushed_cell = None;
    app.brushed_points.clear();
    app.nav.inspector_open = true;
    app.nav.active_pane = ActiveWorkspacePane::Inspector;
    app.canvas_dialogs.active_inspector = ActiveInspector::GraphInspector;

    let (active_tab_slug, active_axis_label, active_series_idx) = {
        use crate::egui_shell::trailing_studio::GraphStudioTab;
        app.egui_views.trailing_collapsed_rail = false;
        app.egui_views.trailing_studio.graph_inspector.active_popup = None;
        if let Some(tab_slug) = parsed_tab {
            app.egui_views.trailing_studio.graph_tab = match tab_slug {
                "axes" => GraphStudioTab::Axes,
                "legends" => GraphStudioTab::Legends,
                "annotations" => GraphStudioTab::Annotations,
                "canvas" => GraphStudioTab::Canvas,
                _ => GraphStudioTab::Data,
            };
        }
        if let Some(ax) = parsed_axis {
            app.egui_views.trailing_studio.graph_axis_target = ax;
        }
        if let Some(s_idx) = clamped_series {
            app.egui_views.trailing_studio.graph_series_index = s_idx;
            app.egui_views.trailing_studio.graph_inspector.apply_all_series = false;
        } else if series_len > 0 && app.egui_views.trailing_studio.graph_series_index >= series_len {
            app.egui_views.trailing_studio.graph_series_index = 0;
        }
        (
            graph_studio_tab_slug(app.egui_views.trailing_studio.graph_tab),
            graph_axis_label(app.egui_views.trailing_studio.graph_axis_target),
            app.egui_views.trailing_studio.graph_series_index,
        )
    };

    Ok(json!({
        "inspector_open": true,
        "sheet_id": target_gid.as_str(),
        "tab": active_tab_slug,
        "axis": active_axis_label,
        "series_index": active_series_idx,
    }))
}

fn handle_ui_inspector_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let sheet_id = opt_non_empty_str_param(params, &["sheet_id"])?.map(SheetId::new);
    let tab_raw = opt_non_empty_str_param(params, &["tab"])?;
    let axis_raw = opt_non_empty_str_param(params, &["axis", "target_axis"])?;
    let series_index = opt_usize_param(params, &["series_index"])?;
    open_graph_inspector_impl(app, sheet_id.as_ref(), tab_raw, axis_raw, series_index)
}

fn handle_ui_inspector_open_axes(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let sheet_id = opt_non_empty_str_param(params, &["sheet_id"])?.map(SheetId::new);
    let axis_raw = opt_non_empty_str_param(params, &["axis", "target_axis"])?;
    open_graph_inspector_impl(app, sheet_id.as_ref(), Some("axes"), axis_raw, None)
}

fn step_canvas_zoom(app: &mut UiApp, factor: f64) -> Result<Value, String> {
    let next = crate::egui_shell::canvas_view::step_focused_manual_zoom(app, factor);
    Ok(json!({ "zoom": next, "fit": false }))
}

const UI_TOGGLE_AND_SETTER_SPECS: &[(&str, UiToggleFn)] = &[
    ("ui.navigator.toggle", |a, _| Ok(json!({ "navigator_open": a.toggle_navigator_pane() }))),
    ("ui.inspector.toggle", |a, _| Ok(json!({ "inspector_open": a.toggle_inspector_pane() }))),
    ("ui.inspector.open", handle_ui_inspector_open),
    ("ui.inspector.openAxes", handle_ui_inspector_open_axes),
    ("ui.family.toggle", |a, _| Ok(json!({ "family_open": a.toggle_family_pane() }))),
    ("ui.zoom.in", |a, _| step_canvas_zoom(a, 1.25)),
    ("ui.zoom.out", |a, _| step_canvas_zoom(a, 1.0 / 1.25)),
    ("ui.zoom.fitSheet", |a, _| {
        crate::egui_shell::canvas_view::reset_focused_zoom_to_fit(a);
        Ok(json!({ "zoom": a.canvas_dialogs.canvas.zoom, "fit": true }))
    }),
    ("ui.gridOverlay.toggle", |a, p| {
        if let Some(spacing) = opt_finite_f64_param(p, &["spacing_pt"])? {
            if spacing <= 1.0 || spacing > 200.0 {
                return Err(String::from("`spacing_pt` must be in (1.0, 200.0]"));
            }
            a.canvas_dialogs.grid_overlay_spacing_pt = spacing;
        }
        a.canvas_dialogs.grid_overlay_visible = opt_bool_param(p, &["visible"])?.unwrap_or(!a.canvas_dialogs.grid_overlay_visible);
        Ok(json!({ "grid_overlay_visible": a.canvas_dialogs.grid_overlay_visible, "spacing_pt": a.canvas_dialogs.grid_overlay_spacing_pt }))
    }),
    ("ui.view.rowTitles.toggle", |a, p| {
        let explicit = opt_bool_param(p, &["collapsed"])?;
        let fallback = a.egui_views.column_grid.row_titles_collapsed;
        let next = explicit.unwrap_or(!a.grid.row_titles_collapsed_override.unwrap_or(fallback));
        a.grid.row_titles_collapsed_override = Some(next);
        a.egui_views.column_grid.row_titles_collapsed = next;
        Ok(json!({ "row_titles_collapsed": next, "row_titles_expanded": !next }))
    }),
    ("ui.rulers.toggle", |a, p| {
        let unit_override = opt_non_empty_str_param(p, &["unit"])?
            .map(|raw| {
                let norm = raw.to_ascii_lowercase();
                parse_enum_alias(PHYSICAL_UNITS, &norm).ok_or_else(|| format!("unsupported ruler unit `{norm}`; expected pt, in, or mm"))
            })
            .transpose()?;
        let visible_override = opt_bool_param(p, &["visible"])?;
        if let Some(unit) = unit_override {
            a.canvas_dialogs.ruler_unit = unit;
        }
        a.canvas_dialogs.rulers_visible = visible_override.unwrap_or(!a.canvas_dialogs.rulers_visible);
        Ok(json!({ "rulers_visible": a.canvas_dialogs.rulers_visible, "unit": physical_unit_name(a.canvas_dialogs.ruler_unit) }))
    }),
    ("ui.gallery.toggle", |a, p| {
        if let Some(folder_val) = p.get("folder") {
            let folder =
                match folder_val {
                    Value::Null => None,
                    Value::String(raw) => {
                        let norm = raw.trim().to_ascii_lowercase();
                        if norm.is_empty() || norm == "all" {
                            None
                        } else {
                            Some(parse_enum_alias(SHEET_FOLDER_KINDS, &norm).ok_or_else(|| {
                                format!("unsupported gallery folder `{norm}`; expected data, info, results, graphs, layouts, or all")
                            })?)
                        }
                    }
                    other => return Err(format!("ui.gallery.toggle 'folder' must be a string, got {other}")),
                };
            a.nav.set_gallery_filter(folder, a.session.document());
        } else {
            a.nav.sync_gallery(a.session.document());
        }
        match opt_bool_param(p, &["open"])? {
            None => {
                let _ = a.nav.toggle_gallery();
            }
            Some(explicit) => a.nav.gallery.open = explicit,
        }
        Ok(json!({
            "gallery_open": a.nav.gallery.open,
            "filter_folder": a.nav.gallery.filter_folder.map(sheet_folder_kind_name),
            "card_count": a.nav.gallery.cards.len(),
        }))
    }),
    ("ui.pane.cycle", |a, p| {
        let reverse = opt_bool_param(p, &["reverse"])?.unwrap_or(false);
        Ok(json!({ "active_pane": active_pane_name(a.cycle_focus_pane(reverse)), "reverse": reverse }))
    }),
    ("ui.previewFilter.set", |a, p| {
        let raw = opt_non_empty_str_param(p, &["filter"])?.ok_or_else(|| String::from("missing non-empty `filter` string"))?;
        a.preview_filter = CanvasPreviewFilter::from_name(raw).ok_or_else(|| format!("unknown preview filter `{raw}`"))?;
        Ok(json!({ "preview_filter": a.preview_filter.as_str() }))
    }),
    ("ui.locale.set", |a, p| {
        let raw = opt_non_empty_str_param(p, &["locale"])?.ok_or_else(|| String::from("ui.locale.set requires non-empty string 'locale'"))?;
        let lower = raw.replace('_', "-").to_ascii_lowercase();
        if !SUPPORTED_LOCALE_PRIMARIES.contains(&lower.split('-').next().unwrap_or("")) {
            return Err(format!(
                "unsupported locale `{raw}`; expected one of en, de, es, fr, ja, ko, pt-BR, zh-CN, zh-TW, it, nl, pl, ru, tr, da, ar, he"
            ));
        }
        a.set_locale(normalize_locale(raw));
        Ok(json!({
            "locale": a.locale,
            "display_name": locale_display_name(&a.locale),
            "decimal_separator": a.locale_preset.decimal_separator.to_string(),
            "csv_delimiter": a.locale_preset.csv_delimiter.to_string(),
        }))
    }),
    ("ui.theme.set", |a, p| {
        let raw = opt_non_empty_str_param(p, &["mode", "theme"])?
            .ok_or_else(|| String::from("ui.theme.set requires non-empty 'mode' (light | dark | high_contrast)"))?;
        let norm = raw.replace(['-', ' '], "_").to_ascii_lowercase();
        let mode =
            parse_enum_alias(THEME_MODES, &norm).ok_or_else(|| format!("unsupported theme mode `{norm}`; expected light, dark, or high_contrast"))?;
        a.set_theme_mode(mode);
        Ok(json!({ "mode": theme_mode_name(a.theme.mode), "wcag_aa": a.theme.meets_wcag_aa() }))
    }),
    ("ui.shortcut.set", |a, p| {
        let cmd_id = opt_non_empty_str_param(p, &["command_id", "id"])?
            .ok_or_else(|| String::from("ui.shortcut.set requires non-empty string 'command_id'"))?;
        let shortcut = opt_str_param(p, &["shortcut", "combo"])?.ok_or_else(|| String::from("ui.shortcut.set requires string 'shortcut'"))?;
        a.shortcuts.set_shortcut(cmd_id, shortcut)?;
        a.canvas_dialogs.command_palette.sync_shortcuts(&a.shortcuts);
        Ok(json!({ "command_id": cmd_id, "shortcut": a.shortcuts.active_combo(cmd_id).unwrap_or("") }))
    }),
    ("ui.shortcut.reset", |a, p| {
        if let Some(cmd_id) = opt_non_empty_str_param(p, &["command_id", "id"])? {
            a.shortcuts.reset_shortcut(cmd_id)?;
            a.canvas_dialogs.command_palette.sync_shortcuts(&a.shortcuts);
            Ok(json!({ "command_id": cmd_id, "shortcut": a.shortcuts.active_combo(cmd_id).unwrap_or(""), "reset_all": false }))
        } else {
            a.shortcuts.reset_all();
            a.canvas_dialogs.command_palette.sync_shortcuts(&a.shortcuts);
            Ok(json!({ "reset_all": true }))
        }
    }),
];

fn lookup_ui_toggle_or_setter(command_id: &str) -> Option<UiToggleFn> {
    UI_TOGGLE_AND_SETTER_SPECS.iter().find_map(|(id, run)| (*id == command_id).then_some(*run))
}

pub(super) const fn active_dialog_name(dialog: &ActiveDialog) -> &'static str {
    match dialog {
        ActiveDialog::None => "None",
        ActiveDialog::AnalyzeSheet { .. } => "AnalyzeSheet",
        ActiveDialog::DuplicateAnalysisPrompt { .. } => "DuplicateAnalysisPrompt",
        ActiveDialog::EditAnalysisParameters { .. } => "EditAnalysisParameters",
        ActiveDialog::ChangeDataAnalyzed { .. } => "ChangeDataAnalyzed",
        ActiveDialog::ResultViewer { .. } => "ResultViewer",
        ActiveDialog::ConstantHookPicker { .. } => "ConstantHookPicker",
        ActiveDialog::ChangeGraphType { .. } => "ChangeGraphType",
        ActiveDialog::PairwiseComparisons { .. } => "PairwiseComparisons",
        ActiveDialog::BubblePlotInspector { .. } => "BubblePlotInspector",
        ActiveDialog::ApplyStyleFrom { .. } => "ApplyStyleFrom",
        ActiveDialog::PageLayoutComposer { .. } => "PageLayoutComposer",
        ActiveDialog::ExportFigure { .. } => "ExportFigure",
        ActiveDialog::ConvertArchetype { .. } => "ConvertArchetype",
        ActiveDialog::ImportReshape => "ImportReshape",
        ActiveDialog::ImportDataPreview => "ImportDataPreview",
        ActiveDialog::ExcludeWithReason { .. } => "ExcludeWithReason",
        ActiveDialog::FormatSelectedPoints { .. } => "FormatSelectedPoints",
        ActiveDialog::PowerAndSampleSize => "PowerAndSampleSize",
        ActiveDialog::Print { .. } => "Print",
        ActiveDialog::RandomizeGroups => "RandomizeGroups",
        ActiveDialog::RandomSampleRows { .. } => "RandomSampleRows",
        ActiveDialog::SimulateDistributions => "SimulateDistributions",
        ActiveDialog::InsertModelEquation { .. } => "InsertModelEquation",
        ActiveDialog::CreateGraph { .. } => "CreateGraph",
        ActiveDialog::EqualizeScaling { .. } => "EqualizeScaling",
        ActiveDialog::FormatEmbeddedTable { .. } => "FormatEmbeddedTable",
        ActiveDialog::FormatImage { .. } => "FormatImage",
        ActiveDialog::CommandPalette => "CommandPalette",
        ActiveDialog::Checkpoints => "Checkpoints",
        ActiveDialog::About => "About",
        ActiveDialog::Cite => "Cite",
        ActiveDialog::ImportWarnings => "ImportWarnings",
        ActiveDialog::ImportProjectMode { .. } => "ImportProjectMode",
        ActiveDialog::CsvExportOptions(_) => "CsvExportOptions",
        ActiveDialog::ExportAllTablesExistingFiles { .. } => "ExportAllTablesExistingFiles",
        ActiveDialog::PzfxExportConfirm { .. } => "PzfxExportConfirm",
        ActiveDialog::ArchiveExportConfirm { .. } => "ArchiveExportConfirm",
    }
}

fn open_shell_action_modal(app: &mut UiApp, modal: crate::egui_shell::app_modals::ShellActionModal) {
    app.canvas_dialogs.active_dialog = ActiveDialog::None;
    app.egui_views.app_modals.close_all();
    app.egui_views.app_modals.shell_action = Some(modal);
    app.mutation_seq.0 = app.mutation_seq.0.wrapping_add(1);
}

fn dispatch_ui_app_manual(app: &mut UiApp) -> Value {
    open_shell_action_modal(app, crate::egui_shell::app_modals::ShellActionModal::UserManual { section: 0 });
    json!({ "dialog": "UserManual", "open": true })
}

fn dispatch_ui_sheet_reorder_open(app: &mut UiApp) -> Value {
    let modal = crate::egui_shell::app_modals::build_reorder_sheets_modal(app.document());
    open_shell_action_modal(app, modal);
    json!({ "dialog": "ReorderSheets", "open": true })
}

fn dispatch_ui_sheet_rename_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let sheet_id = match resolve_sheet_id_param(params)? {
        Some(id) => id,
        None => match doc.active_sheet_id.clone() {
            Some(id) => id,
            None => return Ok(json!({ "applied": false, "reason": "no active sheet to rename" })),
        },
    };
    let modal =
        crate::egui_shell::app_modals::build_rename_sheet_modal(&doc, &sheet_id).ok_or_else(|| format!("sheet `{}` not found", sheet_id.as_str()))?;
    open_shell_action_modal(app, modal);
    Ok(json!({ "dialog": "RenameSheet", "sheet_id": sheet_id.as_str() }))
}

fn dispatch_ui_decimal_format_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let sheet_id = match resolve_sheet_id_param(params)? {
        Some(id) => id,
        None => match doc
            .active_sheet_id
            .clone()
            .filter(|id| doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some())
            .or_else(|| doc.data_sheets.first().map(|s| s.id.clone()))
            .or_else(|| doc.result_sheets.first().map(|s| s.id.clone()))
        {
            Some(id) => id,
            None => return Ok(json!({ "applied": false, "reason": "no data or result sheet available" })),
        },
    };
    let preferred_col = params
        .get("col")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .or_else(|| app.grid.active_cell_for_sheet(&sheet_id).map(|c| c.col));
    let Some(modal) = crate::egui_shell::app_modals::build_decimal_format_modal(&doc, &sheet_id, preferred_col) else {
        return Err(format!("sheet `{}` does not support Decimal Format", sheet_id.as_str()));
    };
    open_shell_action_modal(app, modal);
    Ok(json!({ "dialog": "DecimalFormat", "sheet_id": sheet_id.as_str() }))
}

fn dispatch_ui_recode_levels_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let sheet_id = match resolve_sheet_id_param(params)? {
        Some(id) => id,
        None => match doc
            .active_sheet_id
            .clone()
            .filter(|id| doc.data_sheet(id).is_some_and(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_))))
            .or_else(|| doc.data_sheets.iter().find(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_))).map(|ds| ds.id.clone()))
        {
            Some(id) => id,
            None => return Ok(json!({ "applied": false, "reason": "no Multiple Variables table available" })),
        },
    };
    let preferred_col = params
        .get("col")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .or_else(|| app.grid.active_cell_for_sheet(&sheet_id).map(|c| c.col));
    let Some(modal) = crate::egui_shell::app_modals::build_recode_levels_modal(&doc, &sheet_id, preferred_col) else {
        return Err(format!("sheet `{}` is not an editable Multiple Variables table", sheet_id.as_str()));
    };
    open_shell_action_modal(app, modal);
    Ok(json!({ "dialog": "RecodeLevels", "sheet_id": sheet_id.as_str() }))
}

fn dispatch_ui_insert_col_or_rows_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let sheet_id = match resolve_sheet_id_param(params)? {
        Some(id) => id,
        None => match doc.active_sheet_id.clone().filter(|id| doc.data_sheet(id).is_some()).or_else(|| doc.data_sheets.first().map(|s| s.id.clone()))
        {
            Some(id) => id,
            None => return Ok(json!({ "applied": false, "reason": "no data sheet available" })),
        },
    };
    let default_column = params.get("column").and_then(Value::as_bool).unwrap_or(false);
    let active_cell = app.grid.active_cell_for_sheet(&sheet_id);
    let at_row = active_cell.map(|c| c.row).or_else(|| app.grid.active_x_cell_for_sheet(&sheet_id).map(|(r, _)| r));
    let at_col = active_cell.map(|c| c.col);
    let modal = crate::egui_shell::app_modals::build_insert_col_or_rows_modal(&doc, &sheet_id, default_column, at_row, at_col)
        .ok_or_else(|| format!("data sheet `{}` not found", sheet_id.as_str()))?;
    open_shell_action_modal(app, modal);
    Ok(json!({ "dialog": "InsertColumnOrRows", "sheet_id": sheet_id.as_str() }))
}

fn dispatch_ui_table_clear(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let explicit_sheet = resolve_sheet_id_param(params)?;
    let ds_id = match explicit_sheet {
        Some(id) => id,
        None => match doc.active_sheet_id.clone().filter(|id| doc.data_sheet(id).is_some()) {
            Some(id) => id,
            None => return Ok(json!({ "applied": false, "reason": "select a data table first" })),
        },
    };
    if let Some(obj) = params.as_object()
        && (obj.contains_key("cells") || obj.contains_key("all") || obj.contains_key("row_start") || obj.contains_key("range"))
    {
        let mut m = obj.clone();
        m.entry("sheet_id").or_insert_with(|| json!(ds_id.as_str()));
        let out = app.execute_command("table.clearCells", Value::Object(m)).map_err(|e| e.message().to_owned())?;
        return Ok(out.payload);
    }
    let Some(ds) = doc.data_sheet(&ds_id) else {
        return Err(format!("data sheet `{}` not found", ds_id.as_str()));
    };
    if let Some((xr, xs)) = app.grid.active_x_cell_for_sheet(&ds.id) {
        if crate::egui_shell::data_grid::is_x_column_readonly(ds) {
            return Ok(json!({ "applied": false, "reason": "X/Time column is read-only" }));
        }
        let sheet_rows = app.grid.selected_rows_for_sheet(&ds.id);
        let mut rows: Vec<usize> = if sheet_rows.is_empty() { vec![xr] } else { sheet_rows.to_vec() };
        if !rows.contains(&xr) {
            rows.push(xr);
        }
        rows.sort_unstable();
        rows.dedup();
        let is_contiguous = rows.len() > 1 && rows.windows(2).all(|w| w[1] == w[0] + 1);
        if rows.len() == 1 {
            let out = app
                .execute_command("table.setXCells", json!({ "sheet_id": ds.id.as_str(), "row": xr, "subcol": xs, "value": Value::Null }))
                .map_err(|e| e.message().to_owned())?;
            return Ok(out.payload);
        }
        if is_contiguous {
            let r0 = rows[0];
            let null_values = vec![Value::Null; rows.len()];
            let out = app
                .execute_command("table.setXCells", json!({ "sheet_id": ds.id.as_str(), "start_row": r0, "subcol": xs, "values": null_values }))
                .map_err(|e| e.message().to_owned())?;
            return Ok(out.payload);
        }
        let last = app
            .execute_atomic_group(|app| {
                let mut last: Option<curvebook_engine::CommandOutcome> = None;
                for row in &rows {
                    let out = app
                        .execute_command("table.setXCells", json!({ "sheet_id": ds.id.as_str(), "row": row, "subcol": xs, "value": Value::Null }))?;
                    last = Some(out);
                }
                Ok::<_, curvebook_engine::EngineError>(last)
            })
            .map_err(|e| e.message().to_owned())?;
        return Ok(last.map(|o| o.payload).unwrap_or_else(|| json!({ "applied": false, "reason": "no grid cells selected to clear" })));
    }
    let Some(selection) = crate::egui_shell::data_grid::resolve_grid_selection(app, ds) else {
        return Ok(json!({ "applied": false, "reason": "no grid cells selected to clear" }));
    };
    match selection {
        crate::egui_shell::data_grid::ResolvedGridSelection::Discontiguous(coords) => {
            let cells: Vec<Value> = coords.iter().map(|c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol })).collect();
            let out =
                app.execute_command("table.clearCells", json!({ "sheet_id": ds.id.as_str(), "cells": cells })).map_err(|e| e.message().to_owned())?;
            Ok(out.payload)
        }
        crate::egui_shell::data_grid::ResolvedGridSelection::Ranges(ranges) => match ranges.as_slice() {
            [] => Ok(json!({ "applied": false, "reason": "no grid cells selected to clear" })),
            [single] => {
                let out = app
                    .execute_command("table.clearCells", json!({ "sheet_id": ds.id.as_str(), "range": single }))
                    .map_err(|e| e.message().to_owned())?;
                Ok(out.payload)
            }
            many => {
                let last = app
                    .execute_atomic_group(|app| {
                        let mut last: Option<curvebook_engine::CommandOutcome> = None;
                        for range in many {
                            let out = app.execute_command("table.clearCells", json!({ "sheet_id": ds.id.as_str(), "range": range }))?;
                            last = Some(out);
                        }
                        Ok::<_, curvebook_engine::EngineError>(last)
                    })
                    .map_err(|e| e.message().to_owned())?;
                Ok(last.map(|o| o.payload).unwrap_or_else(|| json!({ "applied": false, "reason": "no grid cells selected to clear" })))
            }
        },
    }
}

fn dispatch_ui_info_remove_constant(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let explicit_sheet = resolve_sheet_id_param(params)?;
    let explicit_name = opt_non_empty_str_param(params, &["name"])?;
    let info_id = match explicit_sheet {
        Some(id) => id,
        None => match doc.active_sheet_id.clone().filter(|id| doc.info_sheet(id).is_some()) {
            Some(id) => id,
            None => return Ok(json!({ "applied": false, "reason": "select an Info sheet with a constant first" })),
        },
    };
    let Some(info) = doc.info_sheet(&info_id) else {
        return Err(format!("info sheet `{}` not found", info_id.as_str()));
    };
    let name = match explicit_name {
        Some(n) => n.to_owned(),
        None => {
            let selected = app.egui_views.info_view.selected_row.and_then(|r| info.constants.get(r)).or_else(|| info.constants.last());
            match selected {
                Some(c) => c.name.clone(),
                None => return Ok(json!({ "applied": false, "reason": "no constant on Info sheet" })),
            }
        }
    };
    let out =
        app.execute_command("info.removeConstant", json!({ "sheet_id": info_id.as_str(), "name": name })).map_err(|e| e.message().to_owned())?;
    app.egui_views.info_view.selected_row = None;
    Ok(out.payload)
}

fn dispatch_ui_compact_letter_display(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let has_explicit = resolve_sheet_id_param(params)?.is_some();
    let graph_id = match resolve_target_graph_id(&doc, params) {
        Ok(id) => id,
        Err(msg) => {
            if has_explicit {
                return Err(msg);
            }
            return Ok(json!({ "applied": false, "reason": msg }));
        }
    };
    let Some(gs) = doc.graph_sheet(&graph_id) else {
        return Err(format!("graph sheet `{}` not found", graph_id.as_str()));
    };
    let is_cat_graph =
        matches!(gs.spec.kind, curvebook_doc::GraphKind::Column | curvebook_doc::GraphKind::Grouped | curvebook_doc::GraphKind::MultipleVariables);
    if !is_cat_graph && !has_explicit {
        return Ok(json!({ "applied": false, "reason": "select a categorical graph (Column or Grouped) for Compact Letter Display" }));
    }
    let currently_enabled = gs.spec.compact_letter_display.is_some();
    let desired = params.get("enabled").and_then(Value::as_bool).unwrap_or(!currently_enabled);
    if !desired {
        let out = app
            .execute_command("graph.setCompactLetterDisplay", json!({ "sheet_id": graph_id.as_str(), "enabled": false }))
            .map_err(|e| e.message().to_owned())?;
        return Ok(out.payload);
    }
    let result_id = match opt_non_empty_str_param(params, &["result_sheet_id"])? {
        Some(id) => Some(id.to_owned()),
        None => gs.spec.compact_letter_display.as_ref().map(|c| c.result_sheet_id.as_str().to_owned()).or_else(|| {
            doc.result_sheets
                .iter()
                .find(|rs| {
                    rs.analysis.source_sheet_id.as_ref() == Some(&gs.spec.primary_source_sheet_id)
                        && matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::OneWayAnova(_) | curvebook_doc::AnalysisKind::FactorialAnova(_))
                })
                .map(|rs| rs.id.as_str().to_owned())
        }),
    };
    if let Some(res_id) = result_id {
        let out = app
            .execute_command(
                "graph.setCompactLetterDisplay",
                json!({
                    "sheet_id": graph_id.as_str(),
                    "enabled": true,
                    "result_sheet_id": res_id,
                    "pairwise_display_mode": "compact_letter_display_only",
                }),
            )
            .map_err(|e| e.message().to_owned())?;
        Ok(out.payload)
    } else if !has_explicit {
        app.canvas_dialogs.open_pairwise_comparisons(&doc, &graph_id);
        Ok(json!({ "dialog": "PairwiseComparisons", "graph_sheet_id": graph_id.as_str(), "opened_for_cld": true }))
    } else {
        Err(String::from("no compatible ANOVA result sheet found for compact letter display"))
    }
}

fn dispatch_ui_layout_order(app: &mut UiApp, params: &Value, action: &'static str) -> Result<Value, String> {
    let doc = app.document().clone();
    let explicit_sheet = resolve_sheet_id_param(params)?;
    let has_explicit_sheet = explicit_sheet.is_some();
    let layout_id = if let Some(id) = explicit_sheet {
        if doc.layout_sheet(&id).is_none() {
            return Err(format!("layout sheet `{}` not found", id.as_str()));
        }
        id
    } else {
        let (focused_sheet, _) = crate::egui_shell::canvas_view::focused_pane_sheet_and_slot(app);
        match focused_sheet.filter(|id| doc.layout_sheet(id).is_some()) {
            Some(id) => id,
            None => return Ok(json!({ "applied": false, "reason": "focus a layout sheet first" })),
        }
    };
    let Some(ls) = doc.layout_sheet(&layout_id) else {
        return Err(format!("layout sheet `{}` not found", layout_id.as_str()));
    };
    if ls.spec.items.len() < 2 && !has_explicit_sheet {
        return Ok(json!({ "applied": false, "reason": "layout requires at least 2 items to change stacking order" }));
    }
    let explicit_panel_index = params.get("panel_index").and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok());
    let selected_panel_index = {
        let (_, is_secondary) = crate::egui_shell::canvas_view::focused_pane_sheet_and_slot(app);
        let focused_view = if is_secondary { &app.egui_views.center_stage.secondary_canvas_view } else { &app.egui_views.canvas_view };
        focused_view.selection_for_sheet(Some(&layout_id)).0.or_else(|| app.egui_views.canvas_view.selection_for_sheet(Some(&layout_id)).0)
    };
    let Some(panel_index) = explicit_panel_index.or(selected_panel_index) else {
        return Ok(json!({ "applied": false, "reason": "select a layout item first" }));
    };
    if panel_index >= ls.spec.items.len() {
        return if has_explicit_sheet || explicit_panel_index.is_some() {
            Err(format!("panel_index {panel_index} out of bounds"))
        } else {
            Ok(json!({ "applied": false, "reason": "select a layout item first" }))
        };
    }
    let out = app
        .execute_command("layout.reorderPanel", json!({ "sheet_id": layout_id.as_str(), "panel_index": panel_index, "action": action }))
        .map_err(|e| e.message().to_owned())?;
    Ok(out.payload)
}

fn dispatch_ui_graph_go_to_source_data(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let has_explicit = resolve_sheet_id_param(params)?.is_some();
    let graph_id = match resolve_target_graph_id(&doc, params) {
        Ok(id) => id,
        Err(msg) => {
            if has_explicit {
                return Err(msg);
            }
            return Ok(json!({ "applied": false, "reason": msg }));
        }
    };
    let Some(gs) = doc.graph_sheet(&graph_id) else {
        return Err(format!("graph sheet `{}` not found", graph_id.as_str()));
    };
    let source_id = std::iter::once(&gs.spec.primary_source_sheet_id)
        .chain(gs.spec.series.iter().map(|s| &s.source_sheet_id))
        .find(|sid| doc.data_sheet(sid).is_some() || doc.result_sheet(sid).is_some())
        .cloned();
    let Some(src) = source_id else {
        return Ok(json!({ "applied": false, "reason": "graph has no existing source sheet" }));
    };
    let out = app.execute_command("sheet.select", json!({ "sheet_id": src.as_str() })).map_err(|e| e.message().to_owned())?;
    Ok(out.payload)
}

fn dispatch_ui_graph_link_constant_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let explicit = resolve_sheet_id_param(params)?;
    let target_id = match explicit {
        Some(id) => {
            if doc.graph_sheet(&id).is_none() && doc.layout_sheet(&id).is_none() {
                return Err(format!("sheet `{}` is neither a graph nor a layout", id.as_str()));
            }
            id
        }
        None => match doc
            .active_sheet_id
            .clone()
            .filter(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some())
            .or_else(|| doc.graph_sheets.first().map(|g| g.id.clone()))
            .or_else(|| doc.layout_sheets.first().map(|l| l.id.clone()))
        {
            Some(id) => id,
            None => return Ok(json!({ "applied": false, "reason": "no graph or layout sheet available" })),
        },
    };
    app.canvas_dialogs.open_hook_picker(&doc, &target_id, None);
    Ok(json!({ "dialog": "ConstantHookPicker", "target_sheet_id": target_id.as_str() }))
}

#[derive(Clone)]
enum SelectedTextTarget {
    GraphTextBox { sheet_id: SheetId, ann_index: usize },
    LayoutCallout { sheet_id: SheetId, item_index: usize },
}

fn resolve_selected_text_target(app: &UiApp, params: &Value) -> Option<SelectedTextTarget> {
    let doc = app.document();
    let sheet_id = resolve_sheet_id_param(params).ok().flatten().or_else(|| doc.active_sheet_id.clone())?;
    if let Some(gs) = doc.graph_sheet(&sheet_id) {
        let idx = params
            .get("annotation_index")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .or_else(|| app.egui_views.canvas_view.selection_for_sheet(Some(&sheet_id)).1)?;
        if matches!(gs.spec.annotations.get(idx), Some(curvebook_doc::GraphAnnotation::TextBox { .. })) {
            return Some(SelectedTextTarget::GraphTextBox { sheet_id, ann_index: idx });
        }
        return None;
    }
    if let Some(ls) = doc.layout_sheet(&sheet_id) {
        let idx = params
            .get("item_index")
            .or_else(|| params.get("panel_index"))
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .or_else(|| app.egui_views.canvas_view.selection_for_sheet(Some(&sheet_id)).0)?;
        if matches!(ls.spec.items.get(idx), Some(curvebook_doc::LayoutItem::TextCallout { .. })) {
            return Some(SelectedTextTarget::LayoutCallout { sheet_id, item_index: idx });
        }
    }
    None
}

/// Return whether a Graph `TextBox` or Layout `TextCallout` is currently selected for text formatting.
#[must_use]
pub(crate) fn has_selected_text_annotation(app: &UiApp) -> bool {
    resolve_selected_text_target(app, &json!({})).is_some()
}

fn parse_hex_color_arg(raw: &str) -> Option<curvebook_palette::Rgba8> {
    let hex = raw.trim().strip_prefix('#')?;
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(hex.get(0..2)?, 16).ok()?;
            let g = u8::from_str_radix(hex.get(2..4)?, 16).ok()?;
            let b = u8::from_str_radix(hex.get(4..6)?, 16).ok()?;
            Some(curvebook_palette::Rgba8::rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(hex.get(0..2)?, 16).ok()?;
            let g = u8::from_str_radix(hex.get(2..4)?, 16).ok()?;
            let b = u8::from_str_radix(hex.get(4..6)?, 16).ok()?;
            let a = u8::from_str_radix(hex.get(6..8)?, 16).ok()?;
            Some(curvebook_palette::Rgba8::rgba(r, g, b, a))
        }
        _ => None,
    }
}

fn build_text_style_patch(cmd_id: &str, params: &Value) -> Result<curvebook_text::TextBoxStylePatch, String> {
    let mut patch = curvebook_text::TextBoxStylePatch::default();
    match cmd_id {
        "ui.text.setFont" => {
            let font = params.get("font_family").or_else(|| params.get("font")).and_then(Value::as_str).unwrap_or("ChartSans");
            patch.font_family = Some(font.to_owned());
        }
        "ui.text.setSize" => {
            let pt =
                params.get("font_size_pt").or_else(|| params.get("size_pt")).or_else(|| params.get("size")).and_then(Value::as_f64).unwrap_or(10.0);
            if !pt.is_finite() || pt <= 0.0 {
                return Err(String::from("`font_size_pt` must be a finite positive number"));
            }
            patch.font_size_pt = Some(curvebook_math::SafeClamp::clamp_or_lo(pt, 4.0, 96.0));
        }
        "ui.text.larger" => patch.delta_size_pt = Some(2.0),
        "ui.text.smaller" => patch.delta_size_pt = Some(-2.0),
        "ui.text.toggleBold" => patch.toggle_bold = true,
        "ui.text.toggleItalic" => patch.toggle_italic = true,
        "ui.text.toggleUnderline" => patch.toggle_underline = true,
        "ui.text.setColor" => {
            let raw = params.get("color").and_then(Value::as_str).unwrap_or("#000000");
            let rgba = parse_hex_color_arg(raw).ok_or_else(|| String::from("`color` must be #RRGGBB or #RRGGBBAA"))?;
            patch.color = Some(rgba);
        }
        "ui.text.setAlign" => {
            let raw = params.get("align").and_then(Value::as_str).unwrap_or("left");
            patch.align = Some(match raw.to_ascii_lowercase().as_str() {
                "center" => curvebook_text::TextBoxAlign::Center,
                "right" => curvebook_text::TextBoxAlign::Right,
                "left" => curvebook_text::TextBoxAlign::Left,
                _ => return Err(String::from("`align` must be left, center, or right")),
            });
        }
        _ => {}
    }
    Ok(patch)
}

fn dispatch_ui_text_style(app: &mut UiApp, cmd_id: &str, params: &Value) -> Result<Value, String> {
    let has_explicit = resolve_sheet_id_param(params)?.is_some();
    let Some(target) = resolve_selected_text_target(app, params) else {
        return if has_explicit {
            Err(String::from("target text box or layout callout not found"))
        } else {
            Ok(json!({ "applied": false, "reason": "select a graph text box or layout callout first" }))
        };
    };
    let patch = build_text_style_patch(cmd_id, params)?;
    let doc = app.document().clone();
    match target {
        SelectedTextTarget::GraphTextBox { sheet_id, ann_index } => {
            let Some(gs) = doc.graph_sheet(&sheet_id) else {
                return Err(String::from("graph sheet not found"));
            };
            let mut annotations = gs.spec.annotations.clone();
            let Some(curvebook_doc::GraphAnnotation::TextBox { markdown, .. }) = annotations.get_mut(ann_index) else {
                return Err(String::from("annotation is not a TextBox"));
            };
            let (next_md, _) = curvebook_text::apply_text_box_style_patch(markdown, 8.5, &patch);
            *markdown = next_md;
            let out = app
                .execute_command("graph.setSpec", json!({ "sheet_id": sheet_id.as_str(), "spec": { "annotations": annotations } }))
                .map_err(|e| e.message().to_owned())?;
            Ok(out.payload)
        }
        SelectedTextTarget::LayoutCallout { sheet_id, item_index } => {
            let Some(ls) = doc.layout_sheet(&sheet_id) else {
                return Err(String::from("layout sheet not found"));
            };
            let mut items = ls.spec.items.clone();
            let Some(curvebook_doc::LayoutItem::TextCallout { markdown, font_size_pt, .. }) = items.get_mut(item_index) else {
                return Err(String::from("layout item is not a TextCallout"));
            };
            let (next_md, resolved_pt) = curvebook_text::apply_text_box_style_patch(markdown, *font_size_pt, &patch);
            *markdown = next_md;
            if let Some(pt) = resolved_pt {
                *font_size_pt = pt;
            }
            let out = app
                .execute_command("layout.setSpec", json!({ "sheet_id": sheet_id.as_str(), "spec": { "items": items } }))
                .map_err(|e| e.message().to_owned())?;
            Ok(out.payload)
        }
    }
}

fn quick_analysis_preset_for_sheet(ds: &curvebook_doc::DataSheet) -> &'static str {
    let entries = crate::dialogs_canvas::curated_entry_ids_for_table_kind(ds.kind());
    let _first = entries.first().copied().unwrap_or("");
    match ds.kind() {
        curvebook_doc::TableKind::Xy => "linear_regression",
        curvebook_doc::TableKind::Column => {
            if ds.archetype.column_count() == 2 {
                let is_paired = matches!(
                    &ds.archetype,
                    curvebook_doc::TableArchetype::Column(t)
                        if t.design_hint == curvebook_doc::ColumnDesignHint::PairedRepeatedMeasures
                            && t.subcolumn_mode == curvebook_doc::SubcolumnMode::Single
                );
                if is_paired { "paired_t" } else { "unpaired_t" }
            } else if ds.archetype.column_count() >= 3 {
                "one_way_anova"
            } else {
                "descriptive_stats"
            }
        }
        curvebook_doc::TableKind::Grouped => "two_way_anova",
        curvebook_doc::TableKind::Contingency | curvebook_doc::TableKind::PartsOfWhole => "contingency",
        curvebook_doc::TableKind::Survival => "kaplan_meier",
        curvebook_doc::TableKind::MultipleVariables => {
            let cont_count = match &ds.archetype {
                curvebook_doc::TableArchetype::MultipleVariables(mv) => {
                    mv.variables.iter().filter(|v| v.role == curvebook_doc::VariableRole::Continuous).count()
                }
                _ => 0,
            };
            if cont_count >= 2 { "correlation_matrix" } else { "descriptive_stats" }
        }
        curvebook_doc::TableKind::Nested => {
            if ds.archetype.column_count() == 2 {
                "nested_t"
            } else {
                "nested_anova"
            }
        }
    }
}

fn dispatch_ui_analyze_quick(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let has_explicit = resolve_sheet_id_param(params)?.is_some();
    let ds_id = match resolve_target_data_id(&doc, params) {
        Ok(id) => id,
        Err(msg) => {
            return if has_explicit { Err(msg) } else { Ok(json!({ "applied": false, "reason": msg })) };
        }
    };
    let Some(ds) = doc.data_sheet(&ds_id) else {
        return Err(format!("data sheet `{}` not found", ds_id.as_str()));
    };
    let preset = match opt_non_empty_str_param(params, &["preset", "kind"])? {
        Some(raw) => raw.to_owned(),
        None => quick_analysis_preset_for_sheet(ds).to_owned(),
    };
    let out =
        app.execute_command("analysis.run", json!({ "source_sheet_id": ds_id.as_str(), "kind": preset })).map_err(|e| e.message().to_owned())?;
    Ok(out.payload)
}
