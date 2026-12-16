//! Consolidated Data Grid, Ingestion/Import, Variable Management, and UI-Core integration suite
//! (re-homed from `r15_2_column_grid`, `r15_4_grids_and_ingestion`, `r15_6_wave_b_grid_vars`,
//! `r17_1_xlsx_and_paste`, `r17_7_plate_auc_gui`, `audit_p6_sec13`, `audit_p6_sec15`,
//! `r10_23_beta_desktop_gaps`, and `r10_w7_mv_ui`).
#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufReader, Cursor};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AucBaseline, Cell, CellCoord, CellValue, CiBound, ColorChannelMapping, ColumnDesignHint, ColumnTable, ConstantValue,
    ContingencySpec, ContingencyTable, DataSheet, DescriptiveSpec, ErrorBarMetric, ErrorCode, ErrorPropagationMode, GlmFamily, GlmSpec, GraphKind,
    GraphSheet, GraphSpec, GraphicalDataObject, GroupedArrangement, GroupedTable, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoSheet,
    InternalLinkKind, LayoutSheet, LayoutSpec, LevelOrderKind, LinkSource, LinkedDataRegion, MathTransformPreset, MultipleVariablesTable,
    MultivariatePlotMode, MultivariateSpec, NestedGroupColumn, NestedTable, NonlinearFitSpec, PlacementMode, PlateGeometry, PlateWellRole,
    ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTabKind, SheetCellRange, SheetFolderKind, SheetId, SimulationNoise,
    SizeChannelMapping, SourceCellId, SubcolumnMode, SummaryMeasure, SurvivalTable, TableArchetype, TableKind, TransformAnalysisSpec, VariableRole,
    VariableSource, XColumnMode, XyTable,
};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::zip::ZipWriter;
use curvebook_format::{PLATE_MAP_EXTENSION, load_cbplate_file};
use curvebook_platform::WorkdirGuard;
use curvebook_tools::GridCellCoord;
use curvebook_ui_egui::control_io::host_routing::build_sort_rows_params;
use curvebook_ui_egui::control_io::serve_control_stream_with_quit_and_token;
use curvebook_ui_egui::dialogs_canvas::{ActiveDialog, DuplicateChoice, VariableRoleFilter};
use curvebook_ui_egui::egui_shell::data_grid::{
    ColumnGridEguiState, ColumnGridFrameReport, ColumnGridRenderContext, DataGridEguiState, DataGridRenderContext, GridInlineEditTarget,
    ResolvedGridSelection, build_duplicate_column_intent_for_col, column_design_hint_tag, commit_standard_inline_edit, push_clear_selection_intent,
    render_column_grid, render_data_grid, render_data_grid_for_sheet, resolve_grid_selection, selected_visual_subranges,
};
use curvebook_ui_egui::egui_shell::driver::{
    AccessKitRoleBounds, BETA_LOCALE_CODES, EguiHumanPathDriver, TextBleedPolicy, accesskit_accessible_name, build_driver_font_definitions,
    check_role_bounds_scrollbar_non_overlap, collect_tooltip_texts_from_accesskit,
};
use curvebook_ui_egui::egui_shell::import_wizard::{ImportWizardStep, wizard_preview_cache_builds};
use curvebook_ui_egui::egui_shell::inspect_bridge::prepare_grid_type_text_target;
use curvebook_ui_egui::egui_shell::status_footer::{QuickStatsCache, compute_cached_quick_stats};
use curvebook_ui_egui::egui_shell::transform_modals::TransformModalKind;
use curvebook_ui_egui::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use curvebook_ui_egui::grid_view::{
    GridViewState, ImportOriginKind, ImportState, handle_grid_key_down, handle_grid_text_input, linked_region_for_cell_subcol,
    parse_localized_number_input,
};
use curvebook_ui_egui::i18n::{CATALOG, LOCALES, all_keys, catalog_len, is_rtl_locale, missing_translations, tr};
use curvebook_ui_egui::import_state::commit_import_paste_dialog;
use curvebook_ui_egui::import_state::{
    MAX_PREVIEW_PARSE_BYTES, MAX_PREVIEW_PARSE_ROWS, SpreadsheetImportDestination, SpreadsheetImportRequest, SpreadsheetImportTrigger,
    UnstackGridOptions, UnstackGroupOrder, normalize_text_for_encoding, unstack_cell_grid,
};
use curvebook_ui_egui::interaction::{
    KeyModifiers, TextFieldEditState, UiInputEvent, ViewportMetrics, VirtualWorkspaceFolder, clear_modal_text_buffers, dispatch_ui_event,
};
use curvebook_ui_egui::modal_predicates::{evaluate_dialog_button_for_app, evaluate_dialog_widget};
use curvebook_ui_egui::os_integration::{ClipboardBundle, OsAdapterStatus, PlatformClipboardAdapter, StubPlatformClipboardAdapter};
use curvebook_ui_egui::theme::{UiThemeMode, UiThemeSpec};
use curvebook_ui_egui::workspace_nav::{ActiveWorkspacePane, WorkspaceNavState};
use curvebook_ui_egui::{
    ImportReshapeMode, ImportWarningItem, PointerButton, RenderTargetSpec, ScreenshotRegionTarget, UiApp, dispatch_gui_action, handle_control_line,
    inspect_ui_tree,
};
use egui::epaint::{ClippedShape, Shape};
use egui::{Event, Key, Modifiers, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::{Value, json};

use crate::common::{
    ShellFixture, ShellTestState, TestRes, assert_clean_parity, assert_close_res, call_control, cell_number, commit_shell_intents, decode_base64,
    double_click_and_commit, ensure, key_down, make_doc_driver, make_shell_driver, make_shell_driver_with_state, open_import_wizard,
    open_transform_modal, push_and_commit_intent, replace_focused_text, seed_xy_data_and_graph_app, seed_xy_doc,
    select_sheet_and_settle as select_sheet, set_textbox, temp_dir, text_input, widget_center, widget_selected,
};
use crate::helpers::{exec, gui, make_commit_driver, make_result_tab, run_egui_pass_with_ctx, seed_column_app, seed_xy_app};
use crate::human_wf_common::workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun};
use crate::human_wf_common::{EguiWfHarness, assert_input_to_paint_budget, assert_zero_shortcut_compliance, default_viewport};

fn err_s(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn cmd_mod() -> Modifiers {
    Modifiers { command: true, mac_cmd: true, ..Modifiers::NONE }
}

fn cmd_key() -> KeyModifiers {
    KeyModifiers { meta: true, ..Default::default() }
}

fn ds<'a>(app: &'a UiApp, id: &str) -> Result<&'a DataSheet, String> {
    app.document().data_sheet(&SheetId::from(id)).ok_or_else(|| format!("missing data sheet `{id}`"))
}

fn col_tbl<'a>(app: &'a UiApp, id: &str) -> Result<&'a ColumnTable, String> {
    match &ds(app, id)?.archetype {
        TableArchetype::Column(c) => Ok(c),
        other => Err(format!("expected Column on `{id}`, got {other:?}")),
    }
}

fn xy_tbl<'a>(app: &'a UiApp, id: &str) -> Result<&'a XyTable, String> {
    match &ds(app, id)?.archetype {
        TableArchetype::Xy(xy) => Ok(xy),
        other => Err(format!("expected Xy on `{id}`, got {other:?}")),
    }
}

fn mv_tbl<'a>(app: &'a UiApp, id: &str) -> Result<&'a MultipleVariablesTable, String> {
    match &ds(app, id)?.archetype {
        TableArchetype::MultipleVariables(mv) => Ok(mv),
        other => Err(format!("expected MV on `{id}`, got {other:?}")),
    }
}

fn has_wid<S>(d: &EguiHumanPathDriver<'_, S>, w: &str) -> bool {
    d.frame_meta().find_by_widget_id(w).is_some()
}

fn wid_enabled<S>(d: &EguiHumanPathDriver<'_, S>, w: &str) -> Result<bool, String> {
    Ok(d.frame_meta().find_by_widget_id(w).ok_or_else(|| format!("missing {w}"))?.enabled)
}

fn wid_label<S>(d: &EguiHumanPathDriver<'_, S>, w: &str) -> Result<String, String> {
    Ok(d.frame_meta().find_by_widget_id(w).ok_or_else(|| format!("missing {w}"))?.label.clone())
}

fn wid_rect<S>(d: &EguiHumanPathDriver<'_, S>, w: &str) -> Result<egui::Rect, String> {
    Ok(d.frame_meta().find_by_widget_id(w).ok_or_else(|| format!("missing {w}"))?.clipped_rect)
}

fn cell_excl(s: &DataSheet, r: usize, c: usize) -> bool {
    s.cell(CellCoord::new(r, c, 0)).is_some_and(|cell| cell.excluded)
}

fn cell_empty(s: &DataSheet, r: usize, c: usize) -> bool {
    s.cell(CellCoord::new(r, c, 0)).is_some_and(Cell::is_empty)
}

fn push_ui_commit(app: &mut UiApp, cmd: &str, params: Value) -> TestRes {
    let mut intents = PendingUiIntents::new();
    intents.push_ui(cmd, params);
    intents.commit_if_settled(app, false).map_err(err_s)?;
    Ok(())
}

fn col_sheet(id: &str, title: &str, cols: usize, rows: usize) -> Result<DataSheet, String> {
    DataSheet::new(id, title, TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols, rows).map_err(err_s)?))
        .map_err(err_s)
}

fn app_from(doc: ProjectDocument) -> UiApp {
    UiApp::from_session(Session::from_document(doc))
}

fn select_s(app: &mut UiApp, id: &str) -> TestRes {
    exec(app, "sheet.select", json!({ "sheet_id": id }))?;
    Ok(())
}

fn undo(app: &mut UiApp) -> TestRes {
    exec(app, "edit.undo", json!({}))?;
    Ok(())
}

fn create_data(app: &mut UiApp, id: &str, kind: &str, cols: usize, rows: usize) -> TestRes {
    exec(app, "sheet.createData", json!({ "sheet_id": id, "kind": kind, "cols": cols, "rows": rows, "auto_graph": false }))?;
    Ok(())
}

fn run_analysis(app: &mut UiApp, src: &SheetId, kind: &AnalysisKind) -> Result<SheetId, String> {
    let r = exec(app, "analysis.run", json!({ "source_sheet_id": src.as_str(), "kind": serde_json::to_value(kind).map_err(err_s)? }))?;
    Ok(SheetId::new(r.payload["sheet_id"].as_str().ok_or("missing result sheet_id")?))
}

fn glm_spec(resp: usize, preds: Vec<usize>, vif: bool) -> AnalysisKind {
    AnalysisKind::GeneralizedLinearModel(GlmSpec {
        family: GlmFamily::Linear,
        response_column: resp,
        predictor_columns: preds,
        reference_levels: Vec::new(),
        compute_vif: vif,
        ..Default::default()
    })
}

fn math_spec(y_transform: Option<MathTransformPreset>, error_propagation: ErrorPropagationMode) -> AnalysisKind {
    AnalysisKind::Transform(TransformAnalysisSpec::Math {
        x_transform: None,
        y_transform,
        error_propagation,
        pharmacology_preset: None,
        interchange_xy: false,
        zero_x_substitute: None,
        asymmetric_ci_policy: Default::default(),
    })
}

fn click_all<S>(driver: &mut EguiHumanPathDriver<'_, S>, wids: &[&str]) -> TestRes {
    for &wid in wids {
        driver.click_widget_id(wid)?;
    }
    Ok(())
}

fn click_ws<S>(driver: &mut EguiHumanPathDriver<'_, S>, wids: &str) -> TestRes {
    for wid in wids.split_whitespace() {
        driver.click_widget_id(wid)?;
    }
    Ok(())
}

fn right_click<S>(driver: &mut EguiHumanPathDriver<'_, S>, wid: &str) -> TestRes {
    let pos = widget_center(driver, wid)?;
    driver.click_at_button(pos, PointerButton::Secondary, KeyModifiers::default())
}

fn assert_widgets<S>(driver: &EguiHumanPathDriver<'_, S>, wids: &[&str]) -> TestRes {
    for &wid in wids {
        ensure(has_wid(driver, wid), format!("missing widget `{wid}`"))?;
    }
    Ok(())
}

fn assert_ws<S>(driver: &EguiHumanPathDriver<'_, S>, wids: &str) -> TestRes {
    for wid in wids.split_whitespace() {
        ensure(has_wid(driver, wid), format!("missing widget `{wid}`"))?;
    }
    Ok(())
}

fn h_clicks_ws(h: &mut EguiWfHarness, wids: &str) -> TestRes {
    for wid in wids.split_whitespace() {
        h.click(wid)?;
    }
    Ok(())
}

fn request_import(d: &mut EguiHumanPathDriver<'_, ShellTestState>, path: &Path, trigger: SpreadsheetImportTrigger) -> TestRes {
    push_and_commit_intent(d, UiIntent::RequestSpreadsheetImport(SpreadsheetImportRequest::for_path(path.to_string_lossy(), trigger)))
}

fn wf_clicks(run: &mut WorkflowRun, wids: &[&str]) -> TestRes {
    for &w in wids {
        run.click(w)?;
    }
    Ok(())
}

fn wf_texts(run: &mut WorkflowRun, pairs: &[(&str, &str)]) -> TestRes {
    for &(w, v) in pairs {
        run.replace_textbox(w, v)?;
    }
    Ok(())
}

fn h_clicks(h: &mut EguiWfHarness, wids: &[&str]) -> TestRes {
    for &w in wids {
        h.click(w)?;
    }
    Ok(())
}

fn new_shell_app(doc: ProjectDocument) -> UiApp {
    let mut app = app_from(doc);
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.sync_views();
    app
}

fn add_init_graph(doc: &mut ProjectDocument, ds_id: &SheetId, gid: &str, kind: GraphKind) -> Result<SheetId, String> {
    let sheet = doc.data_sheet(ds_id).ok_or_else(|| format!("missing `{ds_id}`"))?.clone();
    let id = SheetId::try_new(gid).map_err(err_s)?;
    let mut gs = GraphSheet::new_uninitialized_for_data(id.clone(), &sheet).map_err(err_s)?;
    gs.initialized = true;
    gs.spec.kind = kind;
    doc.add_graph_sheet(gs).map_err(err_s)?;
    Ok(id)
}

fn build_mv_sheet(
    id: &str,
    title: &str,
    cols: &[(&str, VariableRole)],
    rows: usize,
    fill: impl FnOnce(&mut MultipleVariablesTable),
) -> Result<DataSheet, String> {
    let mut mv = MultipleVariablesTable::new(cols.len(), rows).map_err(err_s)?;
    for (c, &(col_title, role)) in cols.iter().enumerate() {
        mv.variables[c].title = col_title.to_owned();
        mv.variables[c].role = role;
        mv.variables[c].role_inferred = false;
    }
    fill(&mut mv);
    DataSheet::new(SheetId::try_new(id).map_err(err_s)?, title, TableArchetype::MultipleVariables(mv)).map_err(err_s)
}

fn linked_region(id: &str, src_sheet: &str, src_range: SheetCellRange, target_range: SheetCellRange, summary: &str) -> LinkedDataRegion {
    LinkedDataRegion {
        id: id.to_owned(),
        spec: ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: SheetId::from(src_sheet),
                kind: InternalLinkKind::DataSheet,
                tab_id: None,
                range: src_range,
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range,
        owned_cells: None,
        provenance_summary: summary.to_owned(),
    }
}

fn build_xlsx_zip(entries: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let mut zw = ZipWriter::new();
    for (name, xml) in entries {
        zw.add_file(name, xml.as_bytes().to_vec()).map_err(|e| format!("add zip `{name}`: {e}"))?;
    }
    zw.finish().map_err(|e| format!("finish zip: {e}"))
}

fn xlsx_wb_xml(sheets: &[&str]) -> String {
    let items: String =
        sheets.iter().enumerate().map(|(i, name)| format!(r#"<sheet name="{name}" sheetId="{}" r:id="rId{}"/>"#, i + 1, i + 1)).collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>{items}</sheets></workbook>"#
    )
}

fn xlsx_rels_xml(entries: &[(&str, &str, &str)]) -> String {
    let items: String = entries
        .iter()
        .map(|(id, kind, target)| {
            format!(
                r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{items}</Relationships>"#
    )
}

// ---------------------------------------------------------------------------
// Standalone Data Grid Harness (for `r15_2_column_grid` coverage)
// ---------------------------------------------------------------------------

struct GridHarnessState {
    app: UiApp,
    grid: ColumnGridEguiState,
    last_report: ColumnGridFrameReport,
    multi_grid: bool,
    discard_once: bool,
    discarded_passes: usize,
    committed_engine_commands: Vec<(String, Value)>,
    outside_clicks_blocked: usize,
    last_commit_err: Option<String>,
}

impl GridHarnessState {
    fn new(app: UiApp, multi_grid: bool) -> Self {
        Self {
            app,
            grid: ColumnGridEguiState::default(),
            last_report: ColumnGridFrameReport::default(),
            multi_grid,
            discard_once: false,
            discarded_passes: 0,
            committed_engine_commands: Vec::new(),
            outside_clicks_blocked: 0,
            last_commit_err: None,
        }
    }
}

fn render_grid_harness(ui: &mut egui::Ui, meta: &mut FrameInspectMeta, state: &mut GridHarnessState) {
    if state.discard_once {
        state.discard_once = false;
        ui.ctx().request_discard("r15_2 test multi-pass");
    }
    let tokens = Tokens::from_theme_spec(&state.app.theme, &state.app.locale);
    tokens.apply_to_ctx(ui.ctx());
    let modal_blocked = state.app.canvas_dialogs.active_dialog != ActiveDialog::None;
    let mut intents = PendingUiIntents::new();
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
        let ctx = ColumnGridRenderContext::new(&tokens, modal_blocked);
        state.last_report = if state.multi_grid {
            render_data_grid(ui, &state.app, &mut state.grid, ctx, meta, &mut intents)
        } else {
            render_column_grid(ui, &state.app, &mut state.grid, ctx, meta, &mut intents)
        };
    });
    if state.last_report.outside_click_blocked {
        state.outside_clicks_blocked += 1;
    }
    let will_discard = ui.ctx().will_discard();
    if will_discard {
        state.discarded_passes += 1;
    } else if !state.multi_grid {
        for intent in intents.intents() {
            if let UiIntent::EngineCommand { command_id, params } = intent {
                state.committed_engine_commands.push((command_id.clone(), params.clone()));
            }
        }
    }
    if let Err(err) = intents.commit_if_settled(&mut state.app, will_discard) {
        state.last_commit_err = Some(err.to_string());
    }
}

fn make_grid_driver(mut app: UiApp, w: f64, h: f64, tokens: Tokens, multi_grid: bool) -> EguiHumanPathDriver<'static, GridHarnessState> {
    app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::new()));
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        GridHarnessState::new(app, multi_grid),
        ViewportMetrics::new(w, h, 1.0),
        tokens,
        build_driver_font_definitions(),
        render_grid_harness,
    );
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver
}

fn capture_grid_shapes(state: &mut GridHarnessState, width: f32, height: f32) -> Vec<ClippedShape> {
    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let mut meta = FrameInspectMeta::new();
    let out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(width, height))), ..Default::default() },
        |ui| {
            meta.begin_pass(ui.ctx());
            render_grid_harness(ui, &mut meta, state);
        },
    );
    let shapes = out.shapes.clone();
    out.drop_without_applying_deltas();
    shapes
}

fn build_column_doc(cols: usize, rows: usize, mode: SubcolumnMode) -> Result<ProjectDocument, String> {
    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, mode, cols, rows).map_err(err_s)?;
    let subs = mode.subcolumn_count();
    for c in 0..cols {
        col.data_sets[c].title = format!("Group {}", c + 1);
        for r in 0..rows {
            if c == 0 {
                col.row_titles[r] = format!("Subject {}", r + 1);
            }
            for s in 0..subs {
                col.data_sets[c].cells[r][s] = Cell::number(((r + 1) as f64) * 1.5 + (c as f64) * 0.25 + (s as f64) * 0.05);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("col-main", "Column Assay", TableArchetype::Column(col)).map_err(err_s)?).map_err(err_s)?;
    doc.select_in_navigator(&SheetId::from("col-main")).map_err(err_s)?;
    Ok(doc)
}

fn build_column_driver(
    cols: usize,
    rows: usize,
    mode: SubcolumnMode,
    w: f64,
    h: f64,
) -> Result<EguiHumanPathDriver<'static, GridHarnessState>, String> {
    Ok(make_grid_driver(app_from(build_column_doc(cols, rows, mode)?), w, h, Tokens::default(), false))
}

fn make_xy_app(id: &str, title: &str, xs: &[f64], rows: &[&[f64]]) -> Result<UiApp, String> {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": id, "title": title, "kind": "xy", "cols": 2, "rows": rows.len(), "auto_graph": false }))?;
    exec(&mut app, "table.setXCells", json!({ "sheet_id": id, "values": xs }))?;
    exec(&mut app, "table.setCells", json!({ "sheet_id": id, "rows": rows }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": id }))?;
    app.sync_views();
    Ok(app)
}

fn main_cell<'a>(driver: &'a EguiHumanPathDriver<'_, GridHarnessState>, row: usize, col: usize) -> Result<&'a Cell, String> {
    ds(&driver.state().app, "col-main")?.cell(CellCoord::new(row, col, 0)).ok_or_else(|| format!("missing cell ({row},{col})"))
}

fn dbl_click_set_draft(driver: &mut EguiHumanPathDriver<'_, GridHarnessState>, wid: &str, draft: &str) -> TestRes {
    let pos = widget_center(driver, wid)?;
    driver.click_at(pos)?;
    driver.click_at(pos)?;
    driver.state_mut().grid.inline_edit.as_mut().ok_or_else(|| format!("inline_edit not open for `{wid}`"))?.draft = draft.to_owned();
    Ok(())
}

fn has_strikethrough_italic_text(shapes: &[ClippedShape], needle: &str) -> bool {
    fn visit(shape: &Shape, needle: &str) -> bool {
        match shape {
            Shape::Text(ts) => {
                ts.galley.text().contains(needle)
                    && ts.galley.job.sections.iter().any(|sec| sec.format.italics && sec.format.strikethrough != egui::Stroke::NONE)
            }
            Shape::Vec(children) => children.iter().any(|c| visit(c, needle)),
            _ => false,
        }
    }
    shapes.iter().any(|cs| visit(&cs.shape, needle))
}

// ===========================================================================
// Section 1: Virtualized Column & Multi-Archetype Data Grid (r15_2_column_grid)
// ===========================================================================

#[test]
fn frozen_two_tier_headers_pane_trigger_and_row_titles_toggle() -> TestRes {
    let mut driver = build_column_driver(18, 80, SubcolumnMode::Single, 1280.0, 800.0)?;
    assert_clean_parity(&driver, "initial column grid")?;
    assert!(!has_wid(&driver, "grid.corner.archetype"));
    assert!(!has_wid(&driver, "grid.col_super.0"));
    assert!(!has_wid(&driver, "grid.subcol_title.0.0"));
    assert!(!has_wid(&driver, "grid.row_titles.toggle"));
    let col0 = driver.frame_meta().find_by_widget_id("grid.col_title.0").ok_or("missing grid.col_title.0")?;
    assert!(col0.label == "Group 1" && (col0.clipped_rect.height() - 24.0).abs() < 0.1);
    assert!((wid_rect(&driver, "grid.row_titles.band")?.width() - 112.0).abs() < 0.5);
    right_click(&mut driver, "grid.col_title.0")?;
    driver.click_widget_id("grid.col_hdr.toggle_row_titles")?;
    assert!(driver.state().grid.row_titles_collapsed && has_wid(&driver, "grid.row_title_collapsed.0"));
    right_click(&mut driver, "grid.col_title.0")?;
    driver.click_widget_id("grid.col_hdr.toggle_row_titles")?;
    assert!(!driver.state().grid.row_titles_collapsed && (wid_rect(&driver, "grid.row_titles.band")?.width() - 112.0).abs() < 0.5);
    let (cell0_pos, col0_top, row0_left) =
        (widget_center(&driver, "grid.cell.2.1.0")?, wid_rect(&driver, "grid.col_title.0")?.top(), wid_rect(&driver, "grid.row_num.0")?.left());
    driver.wheel_at(cell0_pos, egui::vec2(-500.0, -720.0))?;
    assert!(
        driver.state().grid.scroll_offset_pt.y > 200.0
            && driver.state().grid.scroll_offset_pt.x > 100.0
            && has_wid(&driver, "grid.cell.35.6.0")
            && (wid_rect(&driver, "grid.col_title.6")?.top() - col0_top).abs() < 0.5
            && (wid_rect(&driver, "grid.row_num.35")?.left() - row0_left).abs() < 0.5
    );
    for (mode, expected) in [
        (SubcolumnMode::MeanSdN, ["Mean", "SD", "N"]),
        (SubcolumnMode::MeanSemN, ["Mean", "SEM", "N"]),
        (SubcolumnMode::MeanCvN, ["Mean", "%CV", "N"]),
    ] {
        let sub_drv = build_column_driver(3, 6, mode, 1024.0, 600.0)?;
        for (sub_idx, label) in expected.iter().enumerate() {
            assert_eq!(wid_label(&sub_drv, &format!("grid.subcol_title.0.{sub_idx}"))?, *label);
        }
    }
    Ok(())
}

#[test]
fn buffered_single_commit_edit_undo_journal_and_request_discard_safety() -> TestRes {
    let mut driver = build_column_driver(4, 10, SubcolumnMode::Single, 1024.0, 640.0)?;
    assert_eq!(driver.state().app.session().undo_depth(), 0);
    let c00 = widget_center(&driver, "grid.cell.0.0.0")?;
    for _ in 0..2 {
        driver.click_at(c00)?;
    }
    assert!(driver.state().grid.inline_edit.is_some());
    for _ in 0..9 {
        driver.press_key("Backspace", KeyModifiers::default())?;
    }
    driver.type_text("314.15")?;
    assert_eq!(driver.state().app.session().undo_depth(), 0);
    driver.press_key("Enter", KeyModifiers::default())?;
    assert!(
        driver.state().grid.inline_edit.is_none()
            && driver.state().app.session().undo_depth() == 1
            && main_cell(&driver, 0, 0)?.value == CellValue::Number(314.15)
            && driver.state().committed_engine_commands.len() == 1
            && driver.state().committed_engine_commands[0].0 == "table.setCell"
            && driver.state().app.grid.tool.active == Some(GridCellCoord::new(1, 0, 0))
    );
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    assert_eq!(main_cell(&driver, 0, 0)?.value, CellValue::Number(1.5));
    dbl_click_set_draft(&mut driver, "grid.cell.0.1.0", "55.5")?;
    driver.press_key("Tab", KeyModifiers::default())?;
    assert!(main_cell(&driver, 0, 1)?.value == CellValue::Number(55.5) && driver.state().app.grid.tool.active == Some(GridCellCoord::new(0, 2, 0)));
    dbl_click_set_draft(&mut driver, "grid.cell.1.0.0", "88.25")?;
    let c20 = widget_center(&driver, "grid.cell.2.0.0")?;
    driver.click_at(c20)?;
    assert!(main_cell(&driver, 1, 0)?.value == CellValue::Number(88.25) && driver.state().app.grid.tool.active == Some(GridCellCoord::new(2, 0, 0)));
    let undo_before_esc = driver.state().app.session().undo_depth();
    dbl_click_set_draft(&mut driver, "grid.cell.2.0.0", "9999.0")?;
    driver.press_key("Escape", KeyModifiers::default())?;
    assert!(
        driver.state().grid.inline_edit.is_none()
            && driver.state().app.session().undo_depth() == undo_before_esc
            && main_cell(&driver, 2, 0)?.value == CellValue::Number(4.5)
    );
    for (wid, draft) in [("grid.col_title.0", "Vehicle Control"), ("grid.row_title.0", "Mouse A1")] {
        dbl_click_set_draft(&mut driver, wid, draft)?;
        driver.press_key("Enter", KeyModifiers::default())?;
    }
    let col_t = col_tbl(&driver.state().app, "col-main")?;
    assert_eq!((col_t.data_sets[0].title.as_str(), col_t.row_titles[0].as_str()), ("Vehicle Control", "Mouse A1"));
    let undo_before_discard = driver.state().app.session().undo_depth();
    dbl_click_set_draft(&mut driver, "grid.cell.0.0.0", "777.0")?;
    driver.state_mut().discard_once = true;
    driver.press_key("Enter", KeyModifiers::default())?;
    assert!(
        driver.state().discarded_passes >= 1
            && driver.state().app.session().undo_depth() == undo_before_discard + 1
            && main_cell(&driver, 0, 0)?.value == CellValue::Number(777.0)
    );
    Ok(())
}

#[test]
fn excluded_cell_styling_reason_tooltip_and_cmd_e_shortcut() -> TestRes {
    let mut doc = build_column_doc(3, 8, SubcolumnMode::Single)?;
    doc.data_sheet_mut(&SheetId::from("col-main"))
        .ok_or("missing col-main")?
        .set_excluded_with_reason(CellCoord::new(1, 0, 0), "rout_outlier", "Pipetting bubble", "2026-11-19T12:00:00Z")
        .map_err(err_s)?;
    let mut driver = make_grid_driver(app_from(doc), 1024.0, 640.0, Tokens::default(), false);
    assert!(has_strikethrough_italic_text(&capture_grid_shapes(driver.state_mut(), 1024.0, 640.0), "3"));
    driver.hover_widget_id("grid.cell.1.0.0")?;
    assert!(driver.visible_tooltip_texts().iter().any(|t| t.contains("rout_outlier") && t.contains("Pipetting bubble")));
    driver.click_widget_id("grid.cell.0.0.0")?;
    driver.press_key("e", cmd_key())?;
    assert!(main_cell(&driver, 0, 0)?.excluded && driver.state().app.session().undo_depth() == 1);
    Ok(())
}

#[test]
fn linked_data_region_border_readonly_guard_and_actions() -> TestRes {
    let mut doc = build_column_doc(3, 8, SubcolumnMode::Single)?;
    let mut upstream = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).map_err(err_s)?;
    upstream.data_sets[0].cells[0][0] = Cell::number(99.0);
    doc.add_data_sheet(DataSheet::new("raw-plate", "Raw Plate", TableArchetype::Column(upstream)).map_err(err_s)?).map_err(err_s)?;
    let rng = SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 1, 0));
    doc.data_sheet_mut(&SheetId::from("col-main"))
        .ok_or("col-main")?
        .add_linked_region(linked_region("link-plate", "raw-plate", rng, rng, "Raw Plate › A1:B3"))
        .map_err(err_s)?;
    doc.select_in_navigator(&SheetId::from("col-main")).map_err(err_s)?;
    let mut driver = make_grid_driver(app_from(doc), 1024.0, 640.0, Tokens::default(), false);
    driver.click_widget_id("grid.cell.1.0.0")?;
    driver.type_text("9")?;
    assert!(
        driver.state().grid.active_link_popover.is_some()
            && driver.state().last_report.rendered_modal_guard_open
            && driver.state().app.session().undo_depth() == 0
            && has_wid(&driver, "grid.link_popover.panel")
    );
    let blocked_before = driver.state().outside_clicks_blocked;
    driver.click_at(widget_center(&driver, "grid.cell.5.2.0")?)?;
    assert!(driver.state().outside_clicks_blocked > blocked_before && driver.state().app.grid.tool.active == Some(GridCellCoord::new(1, 0, 0)));
    driver.click_widget_id("grid.link_popover.unlink")?;
    assert!(driver.state().grid.active_link_popover.is_none() && ds(&driver.state().app, "col-main")?.linked_regions.is_empty());
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    assert_eq!(ds(&driver.state().app, "col-main")?.linked_regions.len(), 1);
    driver.run_settled();
    driver.click_widget_id("grid.link_badge.0")?;
    let goto_node = driver.frame_meta().find_by_widget_id("grid.link_popover.goto").ok_or("missing grid.link_popover.goto")?;
    assert!(driver.state().grid.active_link_popover.is_some() && goto_node.role == "link" && goto_node.unclipped_rect.height() >= 24.0);
    driver.click_widget_id("grid.link_popover.goto")?;
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("raw-plate")));
    Ok(())
}

#[test]
fn cjk_ime_beta_locales_themes_ellipsis_and_kittest_scrollbar_non_overlap() -> TestRes {
    let non_rtl: Vec<&'static str> = LOCALES.iter().copied().filter(|l| !is_rtl_locale(l)).collect();
    assert_eq!(non_rtl.as_slice(), &BETA_LOCALE_CODES);
    let full_col_title = "Very Long Experimental Treatment Group Header Label That Must Ellipsize Cleanly";
    for &locale in &BETA_LOCALE_CODES {
        for mode in UiThemeMode::ALL {
            let mut ds_doc = build_column_doc(8, 30, SubcolumnMode::Single)?;
            if let Some(sheet) = ds_doc.data_sheet_mut(&SheetId::from("col-main"))
                && let TableArchetype::Column(col) = &mut sheet.archetype
            {
                col.data_sets[0].title = full_col_title.to_owned();
            }
            let mut app = app_from(ds_doc);
            assert_eq!(app.set_locale(locale), locale);
            app.set_theme_mode(mode);
            app.sync_views();
            let mut driver = make_grid_driver(app, 1440.0, 600.0, Tokens::from_theme_spec(&UiThemeSpec::for_mode(mode), locale), false);
            assert_clean_parity(&driver, &format!("{locale}/{mode:?} 1440x600"))?;
            driver.verify_ellipsis_tooltip_and_accesskit("grid.col_title.0", full_col_title)?;
            let ak = driver.accesskit_tree().ok_or("missing accesskit")?;
            assert!(collect_tooltip_texts_from_accesskit(&ak.nodes).iter().any(|t| t == full_col_title));
            let hdr_meta = driver.frame_meta().find_by_widget_id("grid.col_title.0").ok_or("col_title.0")?;
            assert!(hdr_meta.ellipsized);
            let ak_node = ak.nodes.iter().find(|(id, _)| *id == hdr_meta.accesskit_id).map(|(_, n)| n).ok_or("ak node")?;
            assert_eq!(accesskit_accessible_name(ak_node), Some(full_col_title));
            driver.set_viewport(ViewportMetrics::new(640.0, 420.0, 2.0));
            assert_clean_parity(&driver, &format!("{locale}/{mode:?} 640x420@2x"))?;
        }
    }
    let mut ime_driver = build_column_driver(3, 6, SubcolumnMode::Single, 900.0, 560.0)?;
    assert_eq!(ime_driver.state_mut().app.set_locale("ja"), "ja");
    dbl_click_set_draft(&mut ime_driver, "grid.cell.0.0.0", "")?;
    ime_driver.ime_preedit("たいしょう", Some(0..5));
    assert_eq!(ime_driver.state().grid.inline_edit.as_ref().map(|e| e.draft.as_str()), Some("たいしょう"));
    assert!(ime_driver.last_ime_output().is_some());
    ime_driver.ime_commit("対照群");
    assert_eq!(ime_driver.state().grid.inline_edit.as_ref().map(|e| e.draft.as_str()), Some("対照群"));
    ime_driver.press_key("Enter", KeyModifiers::default())?;
    assert_eq!(main_cell(&ime_driver, 0, 0)?.value, CellValue::Text(String::from("対照群")));
    for (w, h) in [(640.0_f32, 420.0), (1440.0, 600.0)] {
        let app = app_from(build_column_doc(20, 60, SubcolumnMode::Single)?);
        let mut harness = Harness::builder().with_size(egui::vec2(w, h)).allow_missing_glyphs().build_ui_state(
            |ui, state: &mut GridHarnessState| {
                let mut meta = FrameInspectMeta::new();
                meta.begin_pass(ui.ctx());
                render_grid_harness(ui, &mut meta, state);
            },
            GridHarnessState::new(app, false),
        );
        harness.ctx.set_fonts(build_driver_font_definitions());
        harness.run();
        harness.check_accessibility();
        assert_eq!(harness.query_all_by_role(egui::accesskit::Role::ScrollBar).count(), 2);
        let bounds: Vec<AccessKitRoleBounds> = harness
            .root()
            .children_recursive()
            .filter_map(|n| {
                let ak = n.accesskit_node();
                (!ak.is_hidden() && ak.bounding_box().is_some()).then(|| AccessKitRoleBounds {
                    id: ak.locate().0,
                    role: ak.role(),
                    label: ak.label().or_else(|| ak.value()).unwrap_or_else(|| String::from("<unnamed>")),
                    rect: n.rect(),
                })
            })
            .collect();
        assert!(check_role_bounds_scrollbar_non_overlap(&bounds).is_empty());
        let _ = tr("en", "table.column");
    }
    Ok(())
}

#[test]
fn column_grid_1m_cells_virtualization_and_release_frame_budget() -> TestRes {
    let mut driver = build_column_driver(1_000, 1_000, SubcolumnMode::Single, 1280.0, 800.0)?;
    driver.run_settled();
    let cell0 = widget_center(&driver, "grid.cell.0.0.0")?;
    let frames = 24usize;
    let (mut total_ms, mut max_ms) = (0.0_f64, 0.0_f64);
    for step in 0..frames {
        let t0 = Instant::now();
        if step > 0 {
            driver.wheel_at(cell0, egui::vec2(-48.0, -48.0))?;
        } else {
            driver.run_settled();
        }
        let dt_ms = t0.elapsed().as_secs_f64() * 1_000.0;
        total_ms += dt_ms;
        max_ms = max_ms.max(dt_ms);
        assert!(driver.state().last_report.rendered_cells < 600);
    }
    let mean_ms = total_ms / (frames as f64);
    let max_input_ms = driver.max_input_to_paint_ms();
    let steady_budget_ms = if cfg!(debug_assertions) { 120.0 } else { 16.67 };
    let input_budget_ms = if cfg!(debug_assertions) { 250.0 } else { 50.0 };
    assert!(mean_ms <= steady_budget_ms, "1M-cell Column grid mean={mean_ms:.2}ms max={max_ms:.2}ms > {steady_budget_ms:.2}ms");
    assert!(max_input_ms <= input_budget_ms, "1M-cell input-to-paint={max_input_ms:.2}ms > {input_budget_ms:.2}ms");
    Ok(())
}

#[test]
fn column_grid_cmd_ctrl_cut_and_paste_roundtrip() -> TestRes {
    let mut driver = build_column_driver(4, 10, SubcolumnMode::Single, 1024.0, 640.0)?;
    let src_val = main_cell(&driver, 0, 0)?.value.finite_f64().ok_or("missing (0,0,0) value")?;
    driver.click_widget_id("grid.cell.0.0.0")?;
    driver.press_key("x", cmd_key())?;
    assert!(main_cell(&driver, 0, 0)?.value.is_empty());
    driver.click_widget_id("grid.cell.1.1.0")?;
    let before_paste = main_cell(&driver, 1, 1)?.value.finite_f64();
    driver.press_key("v", KeyModifiers { ctrl: true, ..Default::default() })?;
    if cfg!(target_os = "macos") {
        // On macOS Cmd is the only primary modifier; Ctrl+V must not paste.
        assert_eq!(main_cell(&driver, 1, 1)?.value.finite_f64(), before_paste);
        driver.press_key("v", cmd_key())?;
    }
    assert_eq!(main_cell(&driver, 1, 1)?.value.finite_f64(), Some(src_val));
    Ok(())
}

#[test]
fn da_05_03_right_click_x_cut_and_multi_y_exclude_with_linked_guard() -> TestRes {
    let app = make_xy_app("xy-ctx", "XY Context", &[10.0, 20.0, 30.0, 40.0], &[&[1.0, 2.0], &[3.0, 4.0], &[5.0, 6.0], &[7.0, 8.0]])?;
    let mut driver = make_grid_driver(app, 1024.0, 640.0, Tokens::default(), true);
    driver.click_widget_id("grid.cell.0.0.0")?;
    right_click(&mut driver, "grid.xcell.1.0")?;
    driver.click_widget_id("grid.ctx.cut")?;
    let sheet = ds(&driver.state().app, "xy-ctx")?;
    assert!(sheet.archetype.x_or_time_cell(1, 0).is_some_and(|c| c.value.is_empty()));
    assert_eq!(cell_number(sheet, 0, 0), Some(1.0));
    let (c00, c11) = (widget_center(&driver, "grid.cell.0.0.0")?, widget_center(&driver, "grid.cell.1.1.0")?);
    driver.drag(c00, c11)?;
    driver.click_at_button(c11, PointerButton::Secondary, KeyModifiers::default())?;
    driver.click_widget_id("grid.ctx.exclude")?;
    let sheet2 = ds(&driver.state().app, "xy-ctx")?;
    for (r, c) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        assert!(sheet2.cell(CellCoord::new(r, c, 0)).is_some_and(|cell| cell.excluded));
    }
    let mut doc = driver.state().app.document().clone();
    doc.data_sheet_mut(&SheetId::from("xy-ctx"))
        .ok_or("xy-ctx")?
        .add_linked_region(linked_region(
            "link-xy",
            "xy-ctx",
            SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
            SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(3, 0, 0)),
            "Linked Source › A3:A4",
        ))
        .map_err(err_s)?;
    *driver.state_mut().app.session_mut() = Session::from_document(doc);
    driver.state_mut().app.sync_views();
    driver.run_settled();
    let (c20, c31) = (widget_center(&driver, "grid.cell.2.0.0")?, widget_center(&driver, "grid.cell.3.1.0")?);
    driver.drag(c20, c31)?;
    driver.click_at_button(c31, PointerButton::Secondary, KeyModifiers::default())?;
    driver.click_widget_id("grid.ctx.exclude")?;
    assert!(driver.state().grid.active_link_popover.is_some());
    assert!(!ds(&driver.state().app, "xy-ctx")?.cell(CellCoord::new(2, 0, 0)).is_some_and(|c| c.excluded));
    driver.state_mut().grid.active_link_popover = None;
    driver.run_settled();
    driver.click_at_button(c31, PointerButton::Secondary, KeyModifiers::default())?;
    driver.click_widget_id("grid.ctx.cut")?;
    assert!(driver.state().grid.active_link_popover.is_some());
    assert_eq!(cell_number(ds(&driver.state().app, "xy-ctx")?, 2, 0), Some(5.0));
    Ok(())
}

#[test]
fn da_05_04_shift_tab_from_y_col0_inline_editor_focuses_x_cell() -> TestRes {
    let app = make_xy_app("xy-tab", "XY Tab", &[1.0, 2.0, 3.0], &[&[10.0, 20.0], &[30.0, 40.0], &[50.0, 60.0]])?;
    let mut driver = make_grid_driver(app, 1024.0, 640.0, Tokens::default(), true);
    dbl_click_set_draft(&mut driver, "grid.cell.1.0.0", "35.5")?;
    driver.run_settled();
    driver.press_egui_key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(cell_number(ds(&driver.state().app, "xy-tab")?, 1, 0), Some(35.5));
    driver.press_egui_key(Key::Delete, Modifiers::NONE);
    let ds_after = ds(&driver.state().app, "xy-tab")?;
    assert!(ds_after.archetype.x_or_time_cell(1, 0).is_some_and(|c| c.value.is_empty()));
    assert_eq!(cell_number(ds_after, 1, 0), Some(35.5));
    Ok(())
}

#[test]
fn aud_07_and_09_grid_selection_linked_subcol_paste_dup_and_discard_regressions() -> TestRes {
    let (mut app, ds_id) = seed_column_app(&[("A", &[1.0, 2.0, 3.0]), ("B", &[11.0, 12.0, 13.0])], ColumnDesignHint::UnpairedReplicates);
    let sheet = app.document().data_sheet(&ds_id).ok_or("col-1")?.clone();
    app.grid.select_single_for_sheet(&ds_id, GridCellCoord::new(0, 0, 0));
    let __doc_snap = app.document().clone();
    app.grid.refresh_selection_stats(&__doc_snap);
    assert!(app.grid.quick_stats.is_some());
    app.grid.set_selected_coords_for_sheet(&ds_id, vec![GridCellCoord::new(0, 99, 0), GridCellCoord::new(0, 0, 5)]);
    assert!(app.grid.all_selected_coords(&sheet).is_empty() && app.grid.selected_graph_point_targets(&sheet, 2).is_empty());
    let __doc_snap = app.document().clone();
    app.grid.refresh_selection_stats(&__doc_snap);
    assert!(app.grid.quick_stats.is_none());
    app.grid.set_selected_coords_for_sheet(&ds_id, vec![GridCellCoord::new(0, 0, 0), GridCellCoord::new(2, 1, 0)]);
    let ex_raw = handle_control_line(
        &mut app,
        &json!({ "id": "ex", "method": "ui.grid.excludeWithReason", "params": { "sheet_id": ds_id.as_str(), "reason_tag": "outlier", "commit": true } })
            .to_string(),
    );
    let ds_ex = app.document().data_sheet(&ds_id).ok_or("col-1")?;
    assert!(ex_raw.contains("\"ok\":true") && cell_excl(ds_ex, 0, 0) && cell_excl(ds_ex, 2, 1) && !cell_excl(ds_ex, 1, 0));
    let mut gdoc = ProjectDocument::new("LinkSub").map_err(err_s)?;
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3).map_err(err_s)?;
    for c in 0..2 {
        for r in 0..3 {
            (grp.data_sets[c].cells[r][0], grp.data_sets[c].cells[r][1]) = (Cell::number((r + 1) as f64), Cell::number((r + 10) as f64));
        }
    }
    let mut gds = DataSheet::new("grp-1", "Grp", TableArchetype::Grouped(grp)).map_err(err_s)?;
    gds.linked_regions.push(LinkedDataRegion {
        id: "link-sub0".into(),
        spec: ImportLinkSpec { source: LinkSource::Clipboard {}, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        owned_cells: None,
        provenance_summary: "sub0".into(),
    });
    gdoc.data_sheets.push(gds);
    gdoc.active_sheet_id = Some(SheetId::new("grp-1"));
    let mut gapp = app_from(gdoc);
    let gref = ds(&gapp, "grp-1")?;
    assert!(linked_region_for_cell_subcol(gref, 0, 0, 0).is_some() && linked_region_for_cell_subcol(gref, 0, 0, 1).is_none());
    let grp_id = SheetId::new("grp-1");
    gapp.grid.select_single_for_sheet(&grp_id, GridCellCoord::new(0, 0, 0));
    assert!(
        handle_grid_text_input(&gapp, "5").action == "grid_core.link_read_only_prompt"
            && prepare_grid_type_text_target(&mut gapp, Some("grid.cell.0.0.0"), None, false, false).is_err()
    );
    gapp.grid.select_single_for_sheet(&grp_id, GridCellCoord::new(0, 0, 1));
    assert!(
        !handle_grid_text_input(&gapp, "5").handled && prepare_grid_type_text_target(&mut gapp, Some("grid.cell.0.0.1"), None, false, false).is_ok()
    );
    let discontig = vec![GridCellCoord::new(0, 0, 1), GridCellCoord::new(2, 1, 0)];
    gapp.grid.set_selected_coords_for_sheet(&grp_id, discontig.clone());
    let u0 = gapp.session().undo_depth();
    assert_eq!(handle_grid_key_down(&mut gapp, "Delete", KeyModifiers::default())?.action, "grid_core.clear_selection");
    assert_eq!(gapp.session().undo_depth(), u0 + 1);
    let _ = gapp.session_mut().undo().map_err(err_s)?;
    gapp.grid.set_selected_coords_for_sheet(&grp_id, discontig);
    let (ue, ctrl) = (gapp.session().undo_depth(), KeyModifiers { ctrl: true, ..Default::default() });
    assert!(key_down(&mut gapp, "e", ctrl)?.action == "shortcut:grid.toggle_exclude" && gapp.session().undo_depth() == ue + 1);
    app.save_to_virtual_workspace("p.curvebook").map_err(err_s)?;
    app.import_warnings.warnings.push(ImportWarningItem { kind: "w".into(), source: "t".into(), message: "stale".into() });
    app.canvas_dialogs.active_dialog = ActiveDialog::About;
    app.brush_from_grid_cell(&ds_id, GridCellCoord::new(0, 0, 0));
    app.load_from_virtual_workspace("p.curvebook").map_err(err_s)?;
    assert!(app.import_warnings.warnings.is_empty() && app.canvas_dialogs.active_dialog == ActiveDialog::None && app.brushed_points.is_empty());
    app.set_locale("de");
    let stub = Arc::new(StubPlatformClipboardAdapter::new());
    stub.seed_text("1,5\n2,25");
    app.set_clipboard_adapter(stub);
    app.grid.select_single_for_sheet(&ds_id, GridCellCoord::new(0, 0, 0));
    assert_eq!(key_down(&mut app, "v", ctrl)?.action, "shortcut:table.paste");
    let ds_de = app.document().data_sheet(&ds_id).ok_or("col-1")?;
    assert_eq!((cell_number(ds_de, 0, 0), cell_number(ds_de, 1, 0)), (Some(1.5), Some(2.25)));
    app.shortcuts.set_shortcut("ui.export.figure.open", "F9").map_err(err_s)?;
    assert!(
        dispatch_ui_event(&mut app, UiInputEvent::KeyDown { key: "F9".into(), modifiers: KeyModifiers::default() }, ViewportMetrics::default())
            .is_err()
    );
    let mut cdoc = ProjectDocument::new("Collide").map_err(err_s)?;
    for id in ["exp.1", "exp+1"] {
        cdoc.data_sheets.push(col_sheet(id, id, 1, 1)?);
    }
    let mut vf = VirtualWorkspaceFolder::default();
    let _ = vf.save_unpacked_snapshot(&cdoc).map_err(err_s)?;
    assert_eq!((vf.files.keys().filter(|k| k.starts_with("sheets/")).count(), vf.open_unpacked_snapshot().map_err(err_s)?.data_sheets.len()), (2, 2));
    Ok(())
}

#[test]
fn aud_09_grid_subranges_german_inline_edit_dup_columns_and_factor_discard() -> TestRes {
    let (mut app, ds_id) = seed_column_app(&[("A", &[1.0, 2.0, 3.0]), ("B", &[11.0, 12.0, 13.0])], ColumnDesignHint::UnpairedReplicates);
    app.set_locale("de");
    let mut grp3 = UiApp::new();
    let p = json!({ "sheet_id": "dg", "kind": "grouped", "cols": 2, "rows": 4, "subcolumn_mode": { "RawReplicates": 3 }, "auto_graph": false });
    exec(&mut grp3, "sheet.createData", p)?;
    let ranges = selected_visual_subranges(ds(&grp3, "dg")?, GridCellCoord::new(0, 0, 1), GridCellCoord::new(2, 1, 1));
    assert_eq!((ranges.len(), ranges[0].start.subcol, ranges[0].end.subcol, ranges[1].start.subcol, ranges[1].end.subcol), (2, 1, 2, 0, 1));
    grp3.grid.set_selected_coords_for_sheet(&SheetId::new("dg"), vec![GridCellCoord::new(0, 0, 0), GridCellCoord::new(3, 1, 2)]);
    let dgr2 = ds(&grp3, "dg")?;
    let res = resolve_grid_selection(&grp3, dgr2).ok_or("resolve_grid_selection")?;
    let mut ci = PendingUiIntents::new();
    push_clear_selection_intent(dgr2, &res, &mut ci);
    assert!(matches!(res, ResolvedGridSelection::Discontiguous(ref v) if v.len() == 2) && ci.intents().len() == 1);
    assert_eq!(column_design_hint_tag(&ColumnTable::new(ColumnDesignHint::PrecomputedError, 2, 3).map_err(err_s)?), "Summary");
    assert_eq!(column_design_hint_tag(&ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(err_s)?), "Unpaired");
    for (draft, excl) in [("10,5*", true), ("10,5", false)] {
        let mut ie = PendingUiIntents::new();
        let sheet = app.document().data_sheet(&ds_id).ok_or("col-1")?.clone();
        commit_standard_inline_edit(&app, &sheet, GridInlineEditTarget::Cell(GridCellCoord::new(0, 0, 0)), draft.into(), &mut ie);
        ie.commit_if_settled(&mut app, false).map_err(err_s)?;
        assert_eq!(ds(&app, ds_id.as_str())?.cell(CellCoord::new(0, 0, 0)), Some(&Cell { value: CellValue::Number(10.5), excluded: excl }));
    }
    let mut dapp = UiApp::new();
    create_data(&mut dapp, "dc", "column", 1, 2)?;
    exec(&mut dapp, "table.setCell", json!({ "sheet_id": "dc", "row": 0, "col": 0, "value": 42.0, "excluded": true }))?;
    let dc_dup = build_duplicate_column_intent_for_col(&ds(&dapp, "dc")?.clone(), 0).ok_or("dup col")?;
    commit_single(&mut dapp, dc_dup);
    assert_eq!(ds(&dapp, "dc")?.cell(CellCoord::new(0, 1, 0)), Some(&Cell { value: CellValue::Number(42.0), excluded: true }));
    undo(&mut dapp)?;
    assert_eq!(ds(&dapp, "dc")?.archetype.column_count(), 1);
    let mut napp = UiApp::new();
    exec(&mut napp, "sheet.createData", json!({ "sheet_id": "dn", "kind": "nested", "cols": 2, "rows": 2, "replicates": 3, "auto_graph": false }))?;
    exec(&mut napp, "table.setSubcolumnTitles", json!({ "sheet_id": "dn", "col": 0, "subcol": 2, "title": "MouseC" }))?;
    exec(&mut napp, "table.setCell", json!({ "sheet_id": "dn", "row": 0, "col": 0, "subcol": 2, "value": 99.0, "excluded": true }))?;
    let dn_dup = build_duplicate_column_intent_for_col(&ds(&napp, "dn")?.clone(), 0).ok_or("dup nested")?;
    commit_single(&mut napp, dn_dup);
    if let TableArchetype::Nested(nt) = &ds(&napp, "dn")?.archetype {
        assert_eq!((nt.groups.len(), nt.groups[2].biological_unit_count(), nt.groups[2].subcolumn_titles[2].as_str()), (3, 3, "MouseC"));
        assert_eq!(nt.groups[2].cells[0][2], Cell { value: CellValue::Number(99.0), excluded: true });
    }
    let groups = vec![NestedGroupColumn::new("G0", 2, 2).map_err(err_s)?, NestedGroupColumn::new("G1", 4, 2).map_err(err_s)?];
    let nt_u = NestedTable { row_titles: vec![String::new(); 2], row_titles_expanded: false, groups };
    assert!(build_duplicate_column_intent_for_col(&DataSheet::new("u", "U", TableArchetype::Nested(nt_u)).map_err(err_s)?, 1).is_none());
    let mut mvapp = UiApp::new();
    let vars = json!([{ "title": "Val", "role": "continuous" }, { "title": "Arm", "role": "categorical" }]);
    exec(
        &mut mvapp,
        "sheet.createData",
        json!({ "sheet_id": "dm", "kind": "multiple_variables", "cols": 2, "rows": 2, "variables": vars, "auto_graph": false }),
    )?;
    exec(&mut mvapp, "table.setCell", json!({ "sheet_id": "dm", "row": 0, "col": 0, "value": 4.0 }))?;
    exec(&mut mvapp, "table.setCell", json!({ "sheet_id": "dm", "row": 0, "col": 1, "value": "Treat" }))?;
    exec(&mut mvapp, "table.setCalculatedVariable", json!({ "sheet_id": "dm", "title": "Doubled", "formula": "Val * 2" }))?;
    let dsmv = ds(&mvapp, "dm")?.clone();
    let mut mvi = PendingUiIntents::new();
    for col in [1, 2] {
        mvi.push(build_duplicate_column_intent_for_col(&dsmv, col).ok_or("dup mv")?);
    }
    mvi.commit_all_if_settled(&mut mvapp, false);
    let m = mv_tbl(&mvapp, "dm")?;
    assert!(m.variables[3].role == VariableRole::Categorical && m.variables[4].source == VariableSource::Calculated { formula: "Val * 2".into() });
    let mut fapp = UiApp::new();
    exec(&mut fapp, "sheet.createData", json!({ "sheet_id": "df", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2, "auto_graph": false }))?;
    exec(&mut fapp, "table.setTitles", json!({ "sheet_id": "df", "row_factor_title": "Time" }))?;
    fapp.sync_views();
    let (tok, ctx_f, mut gst) = (Tokens::from_theme_spec(&fapp.theme, &fapp.locale), egui::Context::default(), DataGridEguiState::default());
    let (mut m0, df_id) = (FrameInspectMeta::default(), SheetId::new("df"));
    let rctx = || DataGridRenderContext::new(&tok, false);
    run_egui_pass_with_ctx(&ctx_f, egui::vec2(900.0, 500.0), Default::default(), true, |c, ui| {
        m0.begin_pass(c);
        render_data_grid_for_sheet(ui, &fapp, Some(&df_id), &mut gst, rctx(), &mut m0, &mut PendingUiIntents::new());
    })?;
    let p = m0.find_by_widget_id("grid.row_titles.band").ok_or("row_titles.band")?.clipped_rect.center();
    let btn = |pressed| Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let dbl = egui::RawInput { events: vec![Event::PointerMoved(p), btn(true), btn(false), btn(true), btn(false)], ..Default::default() };
    for input in [dbl, egui::RawInput { events: vec![Event::Text("_Upd".into())], ..Default::default() }] {
        run_egui_pass_with_ctx(&ctx_f, egui::vec2(900.0, 500.0), input, true, |_, ui| {
            render_data_grid_for_sheet(ui, &fapp, Some(&df_id), &mut gst, rctx(), &mut FrameInspectMeta::default(), &mut PendingUiIntents::new());
        })?;
    }
    let key_ev = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let (mut pass_idx, mut p0_intents, mut idisc) = (0usize, usize::MAX, PendingUiIntents::new());
    run_egui_pass_with_ctx(&ctx_f, egui::vec2(900.0, 500.0), egui::RawInput { events: vec![key_ev], ..Default::default() }, true, |c, ui| {
        idisc = PendingUiIntents::new();
        if pass_idx == 0 {
            c.request_discard("test");
        }
        render_data_grid_for_sheet(ui, &fapp, Some(&df_id), &mut gst, rctx(), &mut FrameInspectMeta::default(), &mut idisc);
        if pass_idx == 0 {
            p0_intents = idisc.intents().len();
        }
        pass_idx += 1;
    })?;
    let has_title = idisc.intents().iter().any(|i| {
        matches!(i, UiIntent::EngineCommand { command_id, params } if command_id == "table.setTitles" && params.get("row_factor_title").is_some())
    });
    assert!(pass_idx >= 2 && p0_intents == 0 && has_title);
    Ok(())
}

type ColSortSnapshot = (Vec<Option<f64>>, Vec<Option<f64>>, Vec<String>, Vec<CellCoord>);

fn build_r10_32_row_sorting_driver() -> Result<EguiHumanPathDriver<'static, ShellTestState>, String> {
    let mut doc = ProjectDocument::new("R10.32 Row Sorting").map_err(err_s)?;
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).map_err(err_s)?;
    col.row_titles = vec!["Delta".into(), "Alpha".into(), "Charlie".into(), "Bravo".into()];
    col.row_titles_expanded = true;
    col.data_sets[0].title = "Score".into();
    col.data_sets[1].title = "Weight".into();
    for (r, (v0, v1)) in [(Some(30.0), 300.0), (None, 999.0), (Some(10.0), 100.0), (Some(20.0), 200.0)].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = v0.map_or_else(Cell::empty, Cell::number);
        col.data_sets[1].cells[r][0] = Cell::number(v1);
    }
    doc.add_data_sheet(DataSheet::new("ds-sort-col", "Sort Column", TableArchetype::Column(col)).map_err(err_s)?).map_err(err_s)?;
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::Single, 1, 3).map_err(err_s)?;
    xy.x_title = "Dose".into();
    xy.row_titles = vec!["High".into(), "Low".into(), "Mid".into()];
    xy.row_titles_expanded = true;
    xy.data_sets[0].title = "Response".into();
    for (r, (xv, yv)) in [(30.0, 3.0), (10.0, 1.0), (20.0, 2.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(xv);
        xy.data_sets[0].cells[r][0] = Cell::number(yv);
    }
    doc.add_data_sheet(DataSheet::new("ds-sort-xy", "Sort XY", TableArchetype::Xy(xy)).map_err(err_s)?).map_err(err_s)?;
    doc.select_in_navigator(&SheetId::from("ds-sort-col")).map_err(err_s)?;
    let mut app = new_shell_app(doc);
    app.host_draws_menu_bar = false;
    app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::new()));
    exec(
        &mut app,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "ds-sort-col", "row": 2, "col": 0, "subcol": 0, "reason_tag": "qc_outlier", "note": "sensor spike" }),
    )?;
    app.sync_views();
    Ok(make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0)))
}

fn col_sort_snapshot(drv: &EguiHumanPathDriver<'_, ShellTestState>) -> Result<ColSortSnapshot, String> {
    let sheet = ds(&drv.state().app, "ds-sort-col")?;
    let c = col_tbl(&drv.state().app, "ds-sort-col")?;
    let col0 = (0..4).map(|r| c.data_sets[0].cells[r][0].value.finite_f64()).collect();
    let col1 = (0..4).map(|r| c.data_sets[1].cells[r][0].value.finite_f64()).collect();
    let notes = sheet.exclusion_notes.iter().map(|n| n.coord).collect();
    Ok((col0, col1, c.row_titles.clone(), notes))
}

fn assert_r10_32_xy_sort_and_guards(driver: &mut EguiHumanPathDriver<'_, ShellTestState>) -> TestRes {
    exec(&mut driver.state_mut().app, "sheet.select", json!({ "sheet_id": "ds-sort-xy" }))?;
    driver.run_settled();
    right_click(driver, "grid.x_title.0")?;
    assert!(has_wid(driver, "popup.grid.col_hdr_ctx"));
    driver.click_widget_id("grid.col_hdr.sort_asc")?;
    {
        let xy_t = xy_tbl(&driver.state().app, "ds-sort-xy")?;
        assert_eq!((0..3).map(|r| xy_t.x_cells[r][0].value.finite_f64()).collect::<Vec<_>>(), vec![Some(10.0), Some(20.0), Some(30.0)]);
        assert_eq!((0..3).map(|r| xy_t.data_sets[0].cells[r][0].value.finite_f64()).collect::<Vec<_>>(), vec![Some(1.0), Some(2.0), Some(3.0)]);
        assert_eq!(xy_t.row_titles, vec!["Low", "Mid", "High"]);
    }
    driver.press_egui_key(Key::Z, cmd_mod());
    {
        let xy_t = xy_tbl(&driver.state().app, "ds-sort-xy")?;
        assert_eq!((0..3).map(|r| xy_t.x_cells[r][0].value.finite_f64()).collect::<Vec<_>>(), vec![Some(30.0), Some(10.0), Some(20.0)]);
        assert_eq!(xy_t.row_titles, vec!["High", "Low", "Mid"]);
    }
    exec(&mut driver.state_mut().app, "sheet.freeze", json!({ "sheet_id": "ds-sort-xy" }))?;
    driver.run_settled();
    right_click(driver, "grid.x_title.0")?;
    let asc_frozen = driver.frame_meta().find_by_widget_id("grid.col_hdr.sort_asc").ok_or("missing frozen sort_asc")?;
    assert!(
        !asc_frozen.enabled
            && asc_frozen.disabled_reason.as_deref().is_some_and(|r| r.to_lowercase().contains("frozen"))
            && !wid_enabled(driver, "grid.col_hdr.sort_desc")?
    );
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.click_widget_id("menu.edit")?;
    assert!(!wid_enabled(driver, "menu.edit.sort_rows")?);
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    exec(&mut driver.state_mut().app, "sheet.unfreeze", json!({ "sheet_id": "ds-sort-xy" }))?;
    let mut doc_linked = driver.state().app.document().clone();
    let r01 = SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0));
    doc_linked
        .data_sheet_mut(&SheetId::from("ds-sort-xy"))
        .ok_or("ds-sort-xy")?
        .add_linked_region(linked_region("link-sort-guard", "ds-sort-col", r01, r01, "Linked Sort Guard"))
        .map_err(err_s)?;
    *driver.state_mut().app.session_mut() = Session::from_document(doc_linked);
    driver.state_mut().app.sync_views();
    driver.run_settled();
    right_click(driver, "grid.x_title.0")?;
    let asc_linked = driver.frame_meta().find_by_widget_id("grid.col_hdr.sort_asc").ok_or("missing linked sort_asc")?;
    assert!(!asc_linked.enabled && asc_linked.disabled_reason.as_deref().is_some_and(|r| r.to_lowercase().contains("linked")));
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.click_widget_id("menu.edit")?;
    assert!(!wid_enabled(driver, "menu.edit.sort_rows")?);
    Ok(())
}

#[test]
fn r10_32_interactive_row_sorting_col_header_context_menu_and_data_menu() -> TestRes {
    let mut driver = build_r10_32_row_sorting_driver()?;
    let snap = |c0: [Option<f64>; 4], c1: [Option<f64>; 4], t: [&str; 4], note_r: usize| -> ColSortSnapshot {
        (c0.to_vec(), c1.to_vec(), t.into_iter().map(String::from).collect(), vec![CellCoord::new(note_r, 0, 0)])
    };
    let (s10, s20, s30, s100, s200, s300, s999) = (Some(10.0), Some(20.0), Some(30.0), Some(100.0), Some(200.0), Some(300.0), Some(999.0));
    right_click(&mut driver, "grid.col_title.0")?;
    assert!(
        has_wid(&driver, "popup.grid.col_hdr_ctx")
            && wid_enabled(&driver, "grid.col_hdr.sort_asc")?
            && wid_enabled(&driver, "grid.col_hdr.sort_desc")?
    );
    driver.click_widget_id("grid.col_hdr.sort_asc")?;
    assert_eq!(col_sort_snapshot(&driver)?, snap([s10, s20, s30, None], [s100, s200, s300, s999], ["Charlie", "Bravo", "Delta", "Alpha"], 0));
    assert!(cell_excl(ds(&driver.state().app, "ds-sort-col")?, 0, 0));
    driver.press_egui_key(Key::Z, cmd_mod());
    assert_eq!(col_sort_snapshot(&driver)?, snap([s30, None, s10, s20], [s300, s999, s100, s200], ["Delta", "Alpha", "Charlie", "Bravo"], 2));
    right_click(&mut driver, "grid.col_title.0")?;
    driver.click_widget_id("grid.col_hdr.sort_desc")?;
    assert_eq!(col_sort_snapshot(&driver)?, snap([s30, s20, s10, None], [s300, s200, s100, s999], ["Delta", "Bravo", "Charlie", "Alpha"], 2));
    right_click(&mut driver, "grid.row_titles.band")?;
    driver.click_widget_id("grid.col_hdr.sort_asc")?;
    assert_eq!(col_sort_snapshot(&driver)?, snap([None, s20, s10, s30], [s999, s200, s100, s300], ["Alpha", "Bravo", "Charlie", "Delta"], 2));
    click_all(&mut driver, &["grid.cell.0.1.0", "menu.edit"])?;
    driver.hover_widget_id("menu.edit.sort_rows")?;
    for wid in ["menu.ui.table.sortRowsAsc", "menu.ui.table.sortRowsDesc", "menu.ui.table.sortByRowTitles"] {
        assert!(wid_enabled(&driver, wid)?);
    }
    driver.click_widget_id("menu.ui.table.sortRowsDesc")?;
    let (_, m_col1, m_titles, m_notes) = col_sort_snapshot(&driver)?;
    assert_eq!(m_col1, vec![Some(999.0), Some(300.0), Some(200.0), Some(100.0)]);
    assert_eq!((m_titles, m_notes), (vec!["Alpha".into(), "Delta".into(), "Bravo".into(), "Charlie".into()], vec![CellCoord::new(3, 0, 0)]));
    driver.click_widget_id("menu.edit")?;
    driver.hover_widget_id("menu.edit.sort_rows")?;
    driver.click_widget_id("menu.ui.table.sortByRowTitles")?;
    let (_, _, m_rt_titles, m_rt_notes) = col_sort_snapshot(&driver)?;
    assert_eq!((m_rt_titles, m_rt_notes), (vec!["Alpha".into(), "Bravo".into(), "Charlie".into(), "Delta".into()], vec![CellCoord::new(2, 0, 0)]));
    assert_r10_32_xy_sort_and_guards(&mut driver)
}

#[test]
fn r10_32_sort_rows_x_subcol_header_and_explicit_scope_overrides() -> TestRes {
    let mut doc = ProjectDocument::new("R10.32 X Subcol & Explicit Scope").map_err(err_s)?;
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) }, SubcolumnMode::Single, 1, 3)
        .map_err(err_s)?;
    (xy.x_title, xy.data_sets[0].title) = ("Dose".into(), "Signal".into());
    for (r, (x0, x1, y)) in [(10.0, 500.0, 0.0), (20.0, 300.0, 1.0), (400.0, 100.0, 2.0)].into_iter().enumerate() {
        (xy.x_cells[r][0], xy.x_cells[r][1], xy.data_sets[0].cells[r][0]) = (Cell::number(x0), Cell::number(x1), Cell::number(y));
    }
    doc.add_data_sheet(DataSheet::new("ds-xy-sub", "XY Multi-X", TableArchetype::Xy(xy)).map_err(err_s)?).map_err(err_s)?;
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 4).map_err(err_s)?;
    for (r, v) in [30.0, 10.0, 40.0, 20.0].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let mut ds_target = DataSheet::new("ds-target", "Target Column", TableArchetype::Column(col)).map_err(err_s)?;
    let rng = SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0));
    ds_target.add_linked_region(linked_region("link-top-rows", "ds-xy-sub", rng, rng, "Top Rows Linked")).map_err(err_s)?;
    doc.add_data_sheet(ds_target).map_err(err_s)?;
    doc.select_in_navigator(&SheetId::from("ds-xy-sub")).map_err(err_s)?;
    let mut app = new_shell_app(doc);
    app.host_draws_menu_bar = false;
    app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::new()));
    let built = build_sort_rows_params(&app, "ui.table.sortRowsAsc", Some(&json!({ "by": "x", "subcol": 1 })));
    assert_eq!((&built["by"], &built["subcol"], built.get("col").is_none()), (&json!("x"), &json!(1), true));
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    let xy_y_vals = |a: &UiApp| -> Result<Vec<Option<f64>>, String> {
        Ok((0..3).map(|r| xy_tbl(a, "ds-xy-sub").ok().and_then(|t| t.data_sets[0].cells[r][0].value.finite_f64())).collect())
    };
    let target_vals = |a: &UiApp| -> Result<Vec<Option<f64>>, String> {
        Ok((0..4).map(|r| col_tbl(a, "ds-target").ok().and_then(|c| c.data_sets[0].cells[r][0].value.finite_f64())).collect())
    };
    right_click(&mut driver, "grid.subcol_hdr.x.1")?;
    assert!(has_wid(&driver, "popup.grid.col_hdr_ctx"));
    driver.click_widget_id("grid.col_hdr.sort_asc")?;
    assert_eq!(xy_y_vals(&driver.state().app)?, vec![Some(2.0), Some(1.0), Some(0.0)]);
    driver.press_egui_key(Key::Z, cmd_mod());
    assert_eq!(xy_y_vals(&driver.state().app)?, vec![Some(0.0), Some(1.0), Some(2.0)]);
    right_click(&mut driver, "grid.x_title.0")?;
    driver.click_widget_id("grid.col_hdr.sort_asc")?;
    assert_eq!(xy_y_vals(&driver.state().app)?, vec![Some(1.0), Some(2.0), Some(0.0)]);
    driver.press_egui_key(Key::Z, cmd_mod());
    push_ui_commit(&mut driver.state_mut().app, "ui.table.sortRowsAsc", json!({ "by": "x", "subcol": 1 }))?;
    assert_eq!(xy_y_vals(&driver.state().app)?, vec![Some(2.0), Some(1.0), Some(0.0)]);
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    let _ = dispatch_gui_action(
        &mut driver.state_mut().app,
        "ui.invoke_menu",
        json!({ "command_id": "ui.table.sortRowsAsc", "params": { "by": "x", "subcol": 1 } }),
    )
    .map_err(err_s)?;
    assert_eq!(xy_y_vals(&driver.state().app)?, vec![Some(2.0), Some(1.0), Some(0.0)]);
    exec(&mut driver.state_mut().app, "sheet.freeze", json!({ "sheet_id": "ds-xy-sub" }))?;
    assert!(push_ui_commit(&mut driver.state_mut().app, "ui.table.sortRowsAsc", json!({})).is_err());
    assert!(dispatch_gui_action(&mut driver.state_mut().app, "ui.invoke_menu", json!({ "command_id": "ui.table.sortRowsAsc" })).is_err());
    let scope_23 = json!({ "sheet_id": "ds-target", "by": "column", "col": 0, "row_start": 2, "row_end": 3 });
    assert_eq!(target_vals(&driver.state().app)?, vec![Some(2.0), Some(1.0), Some(40.0), Some(20.0)]);
    push_ui_commit(&mut driver.state_mut().app, "ui.table.sortRowsAsc", scope_23.clone())?;
    assert_eq!(target_vals(&driver.state().app)?, vec![Some(2.0), Some(1.0), Some(20.0), Some(40.0)]);
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    assert_eq!(target_vals(&driver.state().app)?, vec![Some(2.0), Some(1.0), Some(40.0), Some(20.0)]);
    let _ = dispatch_gui_action(&mut driver.state_mut().app, "ui.invoke_menu", json!({ "command_id": "ui.table.sortRowsAsc", "params": scope_23 }))
        .map_err(err_s)?;
    assert_eq!(target_vals(&driver.state().app)?, vec![Some(2.0), Some(1.0), Some(20.0), Some(40.0)]);
    assert!(dispatch_gui_action(&mut driver.state_mut().app, "ui.invoke_menu", json!({ "command_id": "ui.table.sortRowsAsc", "params": { "sheet_id": "ds-target", "by": "column", "col": 0, "row_start": 0, "row_end": 3 } })).is_err());
    Ok(())
}

// ===========================================================================
// Section 2: All 8 Archetypes, Ingestion, Transforms & Paste Transpose (r15_4)
// ===========================================================================

#[test]
fn all_eight_archetypes_render_with_accesskit_cells_and_clean_parity() -> TestRes {
    let mut driver = ShellFixture::all_eight_archetypes().into_driver(1280.0, 800.0);
    for sheet_id in ["ds-xy", "ds-col", "ds-grp", "ds-cont", "ds-surv", "ds-pow", "ds-mv", "ds-nest"] {
        select_sheet(&mut driver, sheet_id)?;
        assert_clean_parity(&driver, sheet_id)?;
        let ak_nodes = &driver.accesskit_tree().ok_or("missing AccessKit tree")?.nodes;
        let grid_cells: Vec<_> =
            driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("grid.cell.") || e.widget_id.starts_with("grid.xcell.")).collect();
        assert!(!grid_cells.is_empty(), "expected rendered cells for `{sheet_id}`");
        for entry in grid_cells {
            let (_, node) =
                ak_nodes.iter().find(|(id, _)| *id == entry.accesskit_id).ok_or_else(|| format!("missing AK node for `{}`", entry.widget_id))?;
            assert_eq!(node.role(), egui::accesskit::Role::Cell);
            assert!(!accesskit_accessible_name(node).unwrap_or("").trim().is_empty());
        }
    }
    select_sheet(&mut driver, "ds-nest")?;
    assert!(
        driver.frame_meta().find_by_widget_id("grid.subcol_title.0.2").is_some()
            && driver.frame_meta().find_by_widget_id("grid.subcol_title.1.2").is_none()
    );
    select_sheet(&mut driver, "ds-mv")?;
    assert_widgets(&driver, &["mv_formula.role_badge.0", "mv_formula.role_badge.1", "mv_formula.role_badge.3"])?;
    click_all(&mut driver, &["mv_formula.role_badge.1", "mv_formula.role_opt.1.continuous"])?;
    assert_eq!(mv_tbl(&driver.state().app, "ds-mv")?.variables[1].role, VariableRole::Continuous);
    driver.click_widget_id("mv_formula.role_badge.3")?;
    assert!(driver.state().app.grid.formula_bar.active && driver.frame_meta().find_by_widget_id("grid.cell.0.3.0").is_some_and(|e| !e.enabled));
    Ok(())
}

#[test]
fn inline_edits_exclusions_clipboard_and_undo_parity_on_xy_and_nested() -> TestRes {
    let mut driver = ShellFixture::all_eight_archetypes().into_driver(1280.0, 800.0);
    let undo_before = driver.state().app.session().undo_depth();
    double_click_and_commit(&mut driver, "grid.xcell.0.0", "42.5")?;
    assert!(
        driver.state().app.session().undo_depth() == undo_before + 1
            && xy_tbl(&driver.state().app, "ds-xy")?.x_cells[0][0].active_number() == Some(42.5)
    );
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    assert_eq!(xy_tbl(&driver.state().app, "ds-xy")?.x_cells[0][0].active_number(), Some(10.0));
    select_sheet(&mut driver, "ds-xy-seq")?;
    assert!(!wid_enabled(&driver, "grid.xcell.0.0")?);
    select_sheet(&mut driver, "ds-xy")?;
    for (wid, text) in [("grid.x_title.0", "Dose (uM)"), ("grid.col_title.0", "WT Treated"), ("grid.row_title.0", "Replicate-Alpha")] {
        double_click_and_commit(&mut driver, wid, text)?;
    }
    let xy = xy_tbl(&driver.state().app, "ds-xy")?;
    assert_eq!((xy.x_title.as_str(), xy.data_sets[0].title.as_str(), xy.row_titles[0].as_str()), ("Dose (uM)", "WT Treated", "Replicate-Alpha"));
    select_sheet(&mut driver, "ds-nest")?;
    double_click_and_commit(&mut driver, "grid.subcol_title.0.2", "BioUnit-Gamma")?;
    let TableArchetype::Nested(nest) = &ds(&driver.state().app, "ds-nest")?.archetype else { return Err(String::from("expected Nested")) };
    assert_eq!(nest.groups[0].subcolumn_titles[2], "BioUnit-Gamma");
    select_sheet(&mut driver, "ds-xy")?;
    driver.click_widget_id("grid.cell.0.0.0")?;
    driver.press_egui_key(Key::E, Modifiers::COMMAND);
    let ds_xy = ds(&driver.state().app, "ds-xy")?;
    assert!(cell_excl(ds_xy, 0, 0));
    let val_10 = cell_number(ds_xy, 1, 0);
    driver.click_widget_id("grid.cell.1.0.0")?;
    driver.press_egui_key(Key::C, Modifiers::COMMAND);
    driver.click_widget_id("grid.cell.2.1.0")?;
    driver.press_egui_key(Key::V, Modifiers::COMMAND);
    assert_eq!(cell_number(ds(&driver.state().app, "ds-xy")?, 2, 1), val_10);
    driver.click_widget_id("toolbar.convert_archetype")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ConvertArchetype { .. }));
    Ok(())
}

#[test]
fn manage_variables_modal_master_detail_level_rename_merge_reorder_pin_and_backdrop() -> TestRes {
    let mut driver = ShellFixture::all_eight_archetypes().into_driver(1280.0, 800.0);
    select_sheet(&mut driver, "ds-mv")?;
    push_and_commit_intent(&mut driver, UiIntent::OpenManageVariables { sheet_id: SheetId::from("ds-mv"), column: Some(1) })?;
    assert!(has_wid(&driver, "mv_formula.vars.search"));
    assert_clean_parity(&driver, "ManageVariables")?;
    let before_active = driver.state().app.grid.tool.active;
    driver.click_at(Pos2::new(8.0, 760.0))?;
    assert_eq!(driver.state().app.grid.tool.active, before_active);
    driver.click_widget_id("mv_formula.vars.filter.calc")?;
    assert!(has_wid(&driver, "mv_formula.vars.col.3"));
    click_all(&mut driver, &["mv_formula.vars.filter.all", "mv_formula.vars.col.1"])?;
    set_textbox(&mut driver, "mv_formula.vars.unit_input", "arm")?;
    driver.click_widget_id("mv_formula.vars.meta.apply")?;
    assert_eq!(mv_tbl(&driver.state().app, "ds-mv")?.variables[1].title, "Treatment (arm)");
    driver.click_widget_id("mv_formula.vars.level.1")?;
    set_textbox(&mut driver, "mv_formula.vars.level_rename.1", "Medium")?;
    driver.click_widget_id("mv_formula.vars.level_merge.1")?;
    assert!(mv_tbl(&driver.state().app, "ds-mv")?.variables[1].cells.iter().any(|c| c.active_text() == Some("Medium")));
    set_textbox(&mut driver, "mv_formula.vars.level_rename.1", "High")?;
    driver.click_widget_id("mv_formula.vars.level_merge.1")?;
    let distinct: BTreeSet<&str> = mv_tbl(&driver.state().app, "ds-mv")?.variables[1].cells.iter().filter_map(Cell::active_text).collect();
    assert_eq!(distinct.len(), 2);
    driver.click_widget_id("mv_formula.vars.level_up.1")?;
    assert!(matches!(mv_tbl(&driver.state().app, "ds-mv")?.variables[1].level_order.order, LevelOrderKind::Explicit(_)));
    driver.click_widget_id("mv_formula.vars.level_ref.1")?;
    let LevelOrderKind::Explicit(levels) = &mv_tbl(&driver.state().app, "ds-mv")?.variables[1].level_order.order else {
        return Err(String::from("expected explicit order"));
    };
    assert!(!levels.is_empty());
    driver.click_widget_id("modal.ok")?;
    assert!(!driver.state().app.grid.variables_dialog.open);
    Ok(())
}

#[test]
fn five_stage_import_wizard_reshape_and_convert_archetype_single_commit() -> TestRes {
    let mut driver = ShellFixture::all_eight_archetypes().into_driver(1280.0, 800.0);
    open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, None)?;
    driver.click_widget_id("import_paste.input.csv")?;
    driver.state_mut().views.import_wizard.wizard.raw_source_draft = String::from("Dose,Control,Treated\n1,10*,15\n10,20,NA");
    driver.run_settled();
    assert_eq!(driver.state().views.import_wizard.wizard.active_step, ImportWizardStep::Source);
    assert_clean_parity(&driver, "ImportWizard")?;
    driver.click_widget_id("modal.next")?;
    assert!(driver.state().views.import_wizard.wizard.active_step == ImportWizardStep::Preview && has_wid(&driver, "import_paste.preview.summary"));
    driver.click_widget_id("modal.next")?;
    assert!(
        driver.state().views.import_wizard.wizard.active_step == ImportWizardStep::FilterAndUnstack
            && wid_enabled(&driver, "import_paste.input.col_start")?
    );
    driver.click_widget_id("import_paste.opt.unstack")?;
    assert!(!wid_enabled(&driver, "import_paste.input.col_start")?);
    click_all(&mut driver, &["import_paste.opt.unstack", "modal.next"])?;
    assert_eq!(driver.state().views.import_wizard.wizard.active_step, ImportWizardStep::PlacementAndReshape);
    click_all(&mut driver, &["import_paste.reshape.plate96", "modal.next"])?;
    assert_eq!(driver.state().views.import_wizard.wizard.active_step, ImportWizardStep::Metadata);
    driver.click_widget_id("modal.back")?;
    assert_eq!(driver.state().views.import_wizard.wizard.active_step, ImportWizardStep::PlacementAndReshape);
    click_all(&mut driver, &["import_paste.reshape.none", "modal.next"])?;
    let undo_before = driver.state().app.session().undo_depth();
    driver.click_widget_id("modal.ok")?;
    assert!(!driver.state().app.grid.import.open && driver.state().app.session().undo_depth() == undo_before + 1);
    driver.state_mut().intents.push_ui("ui.import.reshape.open", json!({ "mode": "plate_96" }));
    let _ = commit_shell_intents(&mut driver);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ImportReshape));
    let plate96_csv = (1..=96).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
    set_textbox(&mut driver, "import_paste.input.plate_values", &plate96_csv)?;
    click_all(&mut driver, &["import.subtract_blank_mean", "modal.ok"])?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None, "ImportReshape error: {:?}", driver.state().last_intent_error);
    select_sheet(&mut driver, "ds-col")?;
    driver.click_widget_id("toolbar.convert_archetype")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ConvertArchetype { .. }));
    click_all(&mut driver, &["convert.target.grouped", "convert.allow_lossy", "modal.ok"])?;
    assert_eq!(ds(&driver.state().app, "ds-col")?.kind(), TableKind::Grouped);
    Ok(())
}

#[test]
fn transform_baseline_mv_filter_extract_and_exclude_reason_modals() -> TestRes {
    let mut driver = ShellFixture::all_eight_archetypes().into_driver(1280.0, 800.0);
    open_transform_modal(&mut driver, "ds-xy", TransformModalKind::TransformValues)?;
    click_ws(
        &mut driver,
        "edit.transform.mode.pharmacology edit.transform.mode.standard edit.transform.x_transform.log10 edit.transform.y_transform.divide_k",
    )?;
    click_all(&mut driver, &["edit.transform.hook_k", "edit.transform.hook_item.0"])?;
    assert_eq!(driver.state().views.transform_modals.values.constant_k_draft, "12.5");
    driver.click_widget_id("modal.ok")?;
    let transform_rs_id = driver
        .state()
        .app
        .document()
        .result_sheets
        .iter()
        .find(|rs| matches!(rs.analysis.kind, AnalysisKind::Transform(_)))
        .map(|rs| rs.id.as_str().to_owned())
        .ok_or("missing Transform ResultSheet")?;
    select_sheet(&mut driver, &transform_rs_id)?;
    driver.state_mut().intents.push_ui("ui.editParams.open", json!({}));
    let _ = commit_shell_intents(&mut driver);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    click_all(&mut driver, &["edit.transform.y_transform.multiply_k", "modal.ok"])?;
    select_sheet(&mut driver, "ds-xy")?;
    open_transform_modal(&mut driver, "ds-xy", TransformModalKind::RemoveBaseline)?;
    click_all(&mut driver, &["edit.transform.baseline_operation.ratio", "modal.ok"])?;
    select_sheet(&mut driver, "ds-mv")?;
    open_transform_modal(&mut driver, "ds-mv", TransformModalKind::MvFilterAndTransform)?;
    set_textbox(&mut driver, "edit.transform.formula", "ln([")?;
    assert!(!wid_enabled(&driver, "modal.ok")?);
    set_textbox(&mut driver, "edit.transform.formula", "ln([Dose (mg)])")?;
    assert!(wid_enabled(&driver, "modal.ok")?);
    driver.click_widget_id("modal.ok")?;
    open_transform_modal(&mut driver, "ds-mv", TransformModalKind::ExtractAndRearrange)?;
    click_all(
        &mut driver,
        &[
            "edit.transform.target_archetype.xy",
            "edit.tab.data_arrangement",
            "edit.transform.extract.role.x",
            "edit.transform.extract.role.x.opt.0",
            "edit.transform.extract.role.response",
            "edit.transform.extract.role.response.opt.3",
            "modal.ok",
        ],
    )?;
    select_sheet(&mut driver, "ds-xy")?;
    driver.click_widget_id("grid.cell.0.0.0")?;
    driver.state_mut().intents.push_ui("ui.grid.excludeWithReason", json!({ "sheet_id": "ds-xy" }));
    let _ = commit_shell_intents(&mut driver);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }));
    driver.click_widget_id("exclude.preset.0")?;
    set_textbox(&mut driver, "exclude.note", "Pipette bubble verified")?;
    driver.click_widget_id("modal.ok")?;
    assert!(cell_excl(ds(&driver.state().app, "ds-xy")?, 0, 0));
    Ok(())
}

#[test]
fn responsive_viewports_themes_and_all_beta_locales() -> TestRes {
    let mut driver = ShellFixture::all_eight_archetypes().into_driver(1440.0, 600.0);
    for (w, h) in [(640.0, 420.0), (1440.0, 600.0)] {
        driver.set_viewport(ViewportMetrics::new(w, h, 1.0));
        for theme in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
            driver.state_mut().app.theme = UiThemeSpec::for_mode(theme);
            let mut toks = Tokens::from_theme_spec(&driver.state().app.theme, driver.tokens().locale);
            toks.ui_scale = 1.0;
            driver.set_tokens(toks);
            assert_clean_parity(&driver, &format!("viewport ({w}x{h}) {theme:?}"))?;
        }
    }
    driver.set_viewport(ViewportMetrics::new(1440.0, 600.0, 1.0));
    driver.state_mut().views.trailing_collapsed_rail = true;
    select_sheet(&mut driver, "ds-mv")?;
    push_and_commit_intent(&mut driver, UiIntent::OpenManageVariables { sheet_id: SheetId::from("ds-mv"), column: Some(1) })?;
    for (w, h) in [(640.0, 420.0), (1440.0, 600.0)] {
        driver.set_viewport(ViewportMetrics::new(w, h, 1.0));
        for locale in BETA_LOCALE_CODES {
            driver.state_mut().app.locale = String::from(locale);
            driver.set_tokens(Tokens::from_theme_spec(&driver.state().app.theme, locale));
            assert_clean_parity(&driver, &format!("ManageVariables ({w}x{h}) `{locale}`"))?;
        }
    }
    Ok(())
}

#[test]
fn one_million_cell_xy_and_mv_virtualization_regression_guard() -> TestRes {
    let mut doc = ProjectDocument::new("1M Cell Guard").map_err(err_s)?;
    let mv_1m = MultipleVariablesTable::new(1_000, 1_000).map_err(err_s)?;
    doc.add_data_sheet(DataSheet::new("mv-1m", "MV 1M", TableArchetype::MultipleVariables(mv_1m)).map_err(err_s)?).map_err(err_s)?;
    let xy_1m =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::Single, 999, 1_000).map_err(err_s)?;
    doc.add_data_sheet(DataSheet::new("xy-1m", "XY 1M", TableArchetype::Xy(xy_1m)).map_err(err_s)?).map_err(err_s)?;
    doc.select_in_navigator(&SheetId::from("mv-1m")).map_err(err_s)?;
    let mut driver = make_doc_driver(doc, 1280.0, 800.0);
    for sheet_id in ["mv-1m", "xy-1m"] {
        select_sheet(&mut driver, sheet_id)?;
        let vis_cells = driver.state().views.column_grid.last_visible_rows.len() * driver.state().views.column_grid.last_visible_subcols.len();
        let meta_cells =
            driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("grid.cell.") || e.widget_id.starts_with("grid.xcell.")).count();
        assert!(vis_cells > 0 && vis_cells < 1_500 && meta_cells > 0 && meta_cells < 1_500);
        #[cfg(not(debug_assertions))]
        {
            driver.state_mut().views.column_grid.record_inspect_meta = false;
            let mut samples = Vec::with_capacity(12);
            for _ in 0..12 {
                let t0 = Instant::now();
                driver.run_settled();
                samples.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            driver.state_mut().views.column_grid.record_inspect_meta = true;
            samples.sort_by(|a, b| a.total_cmp(b));
            assert!(samples[samples.len() / 2] <= 16.67, "1M-cell `{sheet_id}` p50 exceeded 16.67 ms");
        }
    }
    Ok(())
}

#[test]
fn aud_07_08_10_import_paste_wizard_hardening_and_transform_modals() -> TestRes {
    let mut doc = ProjectDocument::new("Ext").map_err(err_s)?;
    let mut big = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 240).map_err(err_s)?;
    for r in 0..240 {
        big.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
    }
    doc.data_sheets.push(DataSheet::new("big-col", "Big", TableArchetype::Column(big)).map_err(err_s)?);
    let mut surv = SurvivalTable::new(2, 3).map_err(err_s)?;
    for r in 0..3 {
        (surv.times[r], surv.cohorts[0].cells[r][0]) = (Cell::number(((r + 1) * 10) as f64), Cell::number(1.0));
    }
    doc.data_sheets.push(DataSheet::new("surv-1", "Surv", TableArchetype::Survival(surv)).map_err(err_s)?);
    let mut nst = NestedTable::new(2, 2, 2).map_err(err_s)?;
    nst.groups[0].cells[0][0] = Cell::number(11.0);
    doc.data_sheets.push(DataSheet::new("nest-1", "Nest", TableArchetype::Nested(nst)).map_err(err_s)?);
    let rspec = AnalysisSpec::new("res-1", "big-col", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).map_err(err_s)?;
    let mut rs = ResultSheet::new(rspec).map_err(err_s)?;
    rs.status = ResultStatus::UpToDate;
    let c0 = ResultCell::Number { value: 1.0, prefix: None, units: None };
    let c1 = ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.00012345), upper: CiBound::Finite(0.00098765) };
    rs.tabs = vec![
        make_result_tab("t0", "T0", ResultTabKind::MainSummary, &["A"], &["R"], vec![vec![c0]]),
        make_result_tab("t1", "T1", ResultTabKind::MainSummary, &["CI"], &["P"], vec![vec![c1]]),
    ]
    .into();
    doc.result_sheets.push(rs);
    doc.active_sheet_id = Some(SheetId::new("big-col"));
    let mut app = app_from(doc);
    (app.grid.import.origin_kind, app.grid.import.target_existing_sheet) = (ImportOriginKind::InternalDataSheet, false);
    let cases = [
        ("big-col", TableKind::Column, false),
        ("surv-1", TableKind::Survival, false),
        ("nest-1", TableKind::Column, false),
        ("res-1", TableKind::Column, true),
    ];
    for (src, kind, check_tab) in cases {
        if check_tab {
            (app.canvas_dialogs.result_view.result_sheet_id, app.canvas_dialogs.result_view.active_tab_index) = (Some(SheetId::new("res-1")), 1);
        }
        (app.grid.import.source_sheet_id, app.grid.import_reshape.target_kind) = (Some(SheetId::new(src)), kind);
        let sid = commit_import_paste_dialog(&mut app)?["sheet_id"].as_str().ok_or("missing sheet_id")?.to_owned();
        let sheet = ds(&app, &sid)?;
        match src {
            "big-col" => assert_eq!(sheet.archetype.row_count(), 240),
            "surv-1" => {
                assert!(matches!(&sheet.archetype, TableArchetype::Survival(s) if s.times[0].active_number() == Some(10.0) && s.cohorts.len() == 2))
            }
            "nest-1" => assert_eq!(sheet.archetype.column_count(), 4),
            _ => assert!(
                matches!(sheet.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(CellValue::Text(t)) if t.contains("0.00012345") && t.contains("0.00098765"))
            ),
        }
    }
    let mut gdoc = ProjectDocument::new("Grp").map_err(err_s)?;
    let grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3).map_err(err_s)?;
    gdoc.data_sheets.push(DataSheet::new("grp-1", "G", TableArchetype::Grouped(grp)).map_err(err_s)?);
    gdoc.active_sheet_id = Some(SheetId::new("grp-1"));
    let mut gapp = app_from(gdoc);
    let u0 = gapp.session().undo_depth();
    let imp = &mut gapp.grid.import;
    (imp.origin_kind, imp.raw_text, imp.header_rows) = (ImportOriginKind::Clipboard, "A1\tA2\tB1\tB2\n1\t*litA2\t3\t*litB2".into(), 1);
    (imp.filter.parse_asterisk_exclusions, imp.target_existing_sheet, imp.target_sheet_id) = (false, true, Some(SheetId::new("grp-1")));
    gapp.grid.import_reshape.tidy_delimiter = '\t';
    commit_import_paste_dialog(&mut gapp)?;
    let gds = ds(&gapp, "grp-1")?;
    assert_eq!(gapp.session().undo_depth(), u0 + 1);
    for col in [0, 1] {
        let c = gds.cell(CellCoord::new(0, col, 1)).ok_or("missing subcol cell")?;
        assert!(!c.excluded && matches!(&c.value, CellValue::Text(s) if s.starts_with("*lit")));
    }
    for kind in [TableKind::PartsOfWhole, TableKind::Nested] {
        let imp = &mut gapp.grid.import;
        (imp.target_existing_sheet, imp.filter.parse_asterisk_exclusions, imp.raw_text) = (false, true, "G1\tG2\n10\t20\n30\t40".into());
        gapp.grid.import_reshape.target_kind = kind;
        let sid = commit_import_paste_dialog(&mut gapp)?["sheet_id"].as_str().ok_or("sheet_id")?.to_owned();
        assert_eq!(ds(&gapp, &sid)?.kind(), kind);
    }
    let (mut bapp, bsid) = seed_column_app(&[("A", &[1.0, 2.0]), ("B", &[3.0, 4.0])], ColumnDesignHint::UnpairedReplicates);
    bapp.grid.import_reshape.tidy_delimiter = '\t';
    {
        let imp = &mut bapp.grid.import;
        (imp.origin_kind, imp.target_existing_sheet, imp.raw_text, imp.row_wrap_width) =
            (ImportOriginKind::Clipboard, false, "A\tB\n1\t2".into(), curvebook_doc::MAX_DATA_SETS + 1);
    }
    assert!(commit_import_paste_dialog(&mut bapp).is_err());
    let huge: String =
        std::iter::once("Group\tVal\n".into()).chain((0..=(curvebook_doc::MAX_DATA_SETS + 2)).map(|i| format!("G{i}\t{i}\n"))).collect();
    (bapp.grid.import.row_wrap_width, bapp.grid.import.raw_text, bapp.grid.import.filter.unstack_group_column) = (0, huge, Some(0));
    assert!(commit_import_paste_dialog(&mut bapp).is_err());
    {
        let imp = &mut bapp.grid.import;
        imp.filter.unstack_group_column = None;
        (imp.raw_text, imp.placement.skip_contiguous_blanks, imp.target_existing_sheet, imp.target_sheet_id) =
            ("Val\n10\n\n\n20\n\n30".into(), true, true, Some(bsid.clone()));
    }
    commit_import_paste_dialog(&mut bapp)?;
    let dsb = bapp.document().data_sheet(&bsid).ok_or("bsid")?;
    assert_eq!(
        (cell_number(dsb, 0, 0), cell_empty(dsb, 1, 0), cell_number(dsb, 2, 0), cell_number(dsb, 4, 0)),
        (Some(10.0), true, Some(20.0), Some(30.0))
    );
    {
        let imp = &mut bapp.grid.import;
        (imp.placement.skip_contiguous_blanks, imp.target_existing_sheet, imp.raw_text, imp.exclude_predicate) =
            (false, false, "Dose\tResp\n1\t100\n10\t200".into(), "Dose < 5".into());
    }
    let psid = commit_import_paste_dialog(&mut bapp)?["sheet_id"].as_str().ok_or("psid")?.to_owned();
    let dsp = ds(&bapp, &psid)?;
    assert!(cell_excl(dsp, 0, 0) && !cell_excl(dsp, 1, 0));
    for bad in ["NonExistent > 0", "not a predicate"] {
        bapp.grid.import.exclude_predicate = bad.into();
        assert!(commit_import_paste_dialog(&mut bapp).is_err());
    }
    let n_before = bapp.document().data_sheets.len();
    (bapp.grid.import.origin_kind, bapp.grid.import.target_sheet_id, bapp.grid.import.raw_text) = (ImportOriginKind::Clipboard, None, String::new());
    commit_single(&mut bapp, UiIntent::DialogButtonAction { action: String::from("__import_wizard_commit") });
    assert_eq!(bapp.document().data_sheets.len(), n_before);
    Ok(())
}

#[test]
fn aud_10_import_wizard_policy_atomicity_unstack_and_transform_modals() -> TestRes {
    let mut app_rej = UiApp::from_session(Session::new().with_path_policy(ExternalPathPolicy::RejectExternal));
    let imp = &mut app_rej.grid.import;
    (imp.open, imp.origin_kind, imp.file_path) = (true, ImportOriginKind::XlsxWorkbook, "/etc/passwd".into());
    let dr_rej = make_commit_driver(app_rej);
    for wid in ["import_paste.input.path", "import_wizard.xlsx.load_path", "import_wizard.xlsx.select_all", "import_wizard.xlsx.select_none"] {
        assert!(!wid_enabled(&dr_rej, wid)?);
    }
    let wdir = temp_dir("cb-aud10-20")?;
    let wd_pol = ExternalPathPolicy::workdir(wdir.path()).map_err(err_s)?;
    let mut app_wd = UiApp::from_session(Session::new().with_path_policy(wd_pol.clone()));
    let imp = &mut app_wd.grid.import;
    (imp.open, imp.origin_kind, imp.file_path) = (true, ImportOriginKind::XlsxWorkbook, "../out.xlsx".into());
    let mut dr_wd = make_commit_driver(app_wd);
    dr_wd.click_widget_id("import_wizard.xlsx.load_path")?;
    assert!(dr_wd.state().app.grid.import.load_error.as_deref().is_some_and(|e| e.contains("workdir policy")));
    let mut app_prev_rej = UiApp::from_session(Session::new().with_path_policy(ExternalPathPolicy::RejectExternal));
    app_prev_rej.grid.import.open_empty(&ExternalPathPolicy::RejectExternal, false);
    app_prev_rej.canvas_dialogs.open_import_data_preview();
    let dr_prev_rej = make_commit_driver(app_prev_rej);
    for wid in ["import_preview.input.path", "import_preview.btn.load_path"] {
        assert!(!wid_enabled(&dr_prev_rej, wid)?);
    }
    let mut app_prev_wd = UiApp::from_session(Session::new().with_path_policy(wd_pol.clone()));
    app_prev_wd.grid.import.open_empty(&wd_pol, false);
    app_prev_wd.grid.import.file_path = "../out.xlsx".into();
    app_prev_wd.canvas_dialogs.open_import_data_preview();
    let mut dr_prev_wd = make_commit_driver(app_prev_wd);
    dr_prev_wd.click_widget_id("import_preview.btn.load_path")?;
    assert!(dr_prev_wd.state().app.grid.import.load_error.as_deref().is_some_and(|e| e.contains("workdir policy")));
    let mut app_emp = UiApp::new();
    let imp = &mut app_emp.grid.import;
    (imp.open, imp.origin_kind, imp.delimiter, imp.raw_text) =
        (true, ImportOriginKind::Clipboard, ',', "Instrument: PlateReader\nA,B\n1,2\n3,4".into());
    let mut dr_emp = make_commit_driver(app_emp);
    let note_steps = "import_paste.tab.notes import_paste.opt.extract_info_metadata import_paste.opt.add_floating_note modal.ok";
    click_ws(&mut dr_emp, note_steps)?;
    assert!(!dr_emp.state().app.grid.import.open && dr_emp.state().app.session().undo_depth() == 1);
    let info = dr_emp.state().app.document().info_sheets.first().ok_or("missing info sheet")?;
    assert!(info.constants.iter().any(|c| c.name == "Instrument") && info.notes_markdown.contains("[Import Summary]"));
    let mut fdoc = ProjectDocument::new("Frozen").map_err(err_s)?;
    let mut finfo = InfoSheet::new_preseeded("info-f", "I").map_err(err_s)?;
    finfo.constants.clear();
    finfo.notes_markdown.clear();
    fdoc.info_sheets.push(finfo);
    let mut fds = col_sheet("col-f", "F", 1, 2)?;
    fds.info_sheet_id = Some(SheetId::new("info-f"));
    fdoc.data_sheets.push(fds);
    fdoc.active_sheet_id = Some(SheetId::new("col-f"));
    let mut app_f = app_from(fdoc);
    exec(&mut app_f, "sheet.freeze", json!({ "sheet_id": "col-f" }))?;
    let imp = &mut app_f.grid.import;
    (imp.open, imp.target_sheet_id, imp.raw_text) = (true, Some(SheetId::new("col-f")), "Batch: B99\n10\t20".into());
    let mut dr_f = make_commit_driver(app_f);
    click_ws(&mut dr_f, note_steps)?;
    assert!(
        dr_f.state().app.grid.import.open && dr_f.state().app.document().info_sheet(&SheetId::new("info-f")).ok_or("info-f")?.constants.is_empty()
    );
    let big_u: String =
        std::iter::once("Grp,Val\n".into()).chain((0..250).map(|i| format!("G{i},{i}\n"))).chain((0..250).map(|j| format!("G0,{j}\n"))).collect();
    for (raw, expect_err) in [(big_u, true), (String::from("Grp,Val"), false)] {
        let mut au = UiApp::new();
        let imp = &mut au.grid.import;
        (imp.open, imp.delimiter, imp.header_rows, imp.filter.unstack_group_column, imp.raw_text) = (true, ',', 1, Some(0), raw);
        let mut dru = make_commit_driver(au);
        dru.click_widget_id("import_paste.tab.filter")?;
        if expect_err {
            assert!(dru.state().views.import_wizard.wizard.unstack_error.is_some() && !wid_enabled(&dru, "modal.ok")?);
        } else {
            dru.click_widget_id("modal.ok")?;
            let first = dru.state().app.document().data_sheets.first().ok_or("dsu1")?;
            assert!(first.archetype.data_cell(CellCoord::new(0, 0, 0)).is_none_or(Cell::is_empty));
        }
    }
    let mut xy2 = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 2).map_err(err_s)?;
    (xy2.x_cells[0][0], xy2.data_sets[0].cells[0][0], xy2.data_sets[0].cells[0][1]) = (Cell::number(1.0), Cell::number(10.0), Cell::number(11.0));
    let mut doc_xy = ProjectDocument::new("XYR").map_err(err_s)?;
    doc_xy.data_sheets.push(DataSheet::new("xy-s", "S", TableArchetype::Xy(xy2)).map_err(err_s)?);
    doc_xy.data_sheets.push(col_sheet("col-d", "D", 3, 2)?);
    let mut app_xy = app_from(doc_xy);
    let imp = &mut app_xy.grid.import;
    (imp.open, imp.origin_kind, imp.source_sheet_id, imp.target_sheet_id) =
        (true, ImportOriginKind::InternalDataSheet, Some(SheetId::new("xy-s")), Some(SheetId::new("col-d")));
    let mut dr_xy = make_commit_driver(app_xy);
    dr_xy.click_widget_id("modal.ok")?;
    let dxy = ds(&dr_xy.state().app, "col-d")?;
    assert_eq!((0..3).map(|c| cell_number(dxy, 0, c)).collect::<Vec<_>>(), vec![Some(1.0), Some(10.0), Some(11.0)]);
    let (mut app_lin, sid_lin) = seed_xy_app(&[1.0, 2.0, 3.0], &[10.0, 20.0, 30.0]);
    let lin_k = math_spec(Some(MathTransformPreset::LinearScale { slope: 2.5, intercept: 10.0 }), ErrorPropagationMode::ReplicateEndpoints);
    let rsid = run_analysis(&mut app_lin, &sid_lin, &lin_k)?;
    let __doc_snap = app_lin.document().clone();
    app_lin.canvas_dialogs.open_edit_parameters(&__doc_snap, &rsid);
    let mut dr_lin = make_commit_driver(app_lin);
    dr_lin.click_widget_id("modal.ok")?;
    assert!(matches!(
        &dr_lin.state().app.document().result_sheet(&rsid).ok_or("rsid")?.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Math { y_transform: Some(MathTransformPreset::LinearScale { slope, intercept }), .. })
        if (*slope - 2.5).abs() < 1e-12 && (*intercept - 10.0).abs() < 1e-12
    ));
    let (mut app_de, sid_de) = seed_xy_app(&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0]);
    app_de.set_locale("de");
    let sim_k = AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
        seed: 42,
        row_count: 10,
        replicates: 2,
        x_min: -9.0,
        x_max: -3.0,
        equation_id: "log_agonist_vs_response_4pl".into(),
        parameters: vec![("Top".into(), 100.5), ("HillSlope".into(), 1.5)],
        noise: SimulationNoise::None,
        simulation_mode: None,
    });
    let sim_id = run_analysis(&mut app_de, &sid_de, &sim_k)?;
    let __doc_snap = app_de.document().clone();
    app_de.canvas_dialogs.open_edit_parameters(&__doc_snap, &sim_id);
    let dr_de = make_commit_driver(app_de);
    let tm = &dr_de.state().views.transform_modals;
    assert!(tm.simulate.params_draft.contains(';') && tm.validation_error.is_none() && wid_enabled(&dr_de, "modal.ok")?);
    let (mut app_rb, sid_rb) = seed_column_app(&[("Ctrl", &[1.0, 2.0]), ("Tx", &[3.0, 4.0])], ColumnDesignHint::UnpairedReplicates);
    (app_rb.egui_views.transform_modals.open_kind, app_rb.egui_views.transform_modals.target_sheet_id) =
        (Some(TransformModalKind::RemoveBaseline), Some(sid_rb));
    let mut dr_rb = make_commit_driver(app_rb);
    let op0 = dr_rb.state().views.transform_modals.baseline.op;
    assert_eq!(op0, curvebook_doc::BaselineOperation::Difference);
    dr_rb.click_widget_id("edit.transform.baseline_operation")?;
    assert_eq!(dr_rb.state().views.transform_modals.baseline.op, curvebook_doc::BaselineOperation::Ratio);
    let (mut app_ex, sid_ex) = seed_column_app(&[("Ctrl", &[1.0, 2.0])], ColumnDesignHint::UnpairedReplicates);
    let ex = &mut app_ex.canvas_dialogs.exclude_with_reason;
    (ex.sheet_id, ex.coords) = (Some(sid_ex.clone()), vec![CellCoord::new(0, 0, 0).into()]);
    ex.reason_tag.clear();
    app_ex.canvas_dialogs.active_dialog = ActiveDialog::ExcludeWithReason { sheet_id: sid_ex };
    let mut dr_ex = make_commit_driver(app_ex);
    assert!(!wid_enabled(&dr_ex, "modal.ok")?);
    dr_ex.click_widget_id("exclude.preset.0")?;
    assert!(!dr_ex.state().views.transform_modals.exclude.reason_draft.is_empty() && wid_enabled(&dr_ex, "modal.ok")?);
    Ok(())
}

#[test]
fn r10_32_paste_transpose_via_edit_menu_and_grid_context_menu_with_undo() -> TestRes {
    let mut doc = ProjectDocument::new("R10.32 Paste Transpose").map_err(err_s)?;
    doc.add_data_sheet(col_sheet("ds-pt", "Paste Transpose Target", 4, 5)?).map_err(err_s)?;
    doc.select_in_navigator(&SheetId::from("ds-pt")).map_err(err_s)?;
    let clip = Arc::new(StubPlatformClipboardAdapter::new());
    let mut app = new_shell_app(doc);
    app.host_draws_menu_bar = false;
    app.set_clipboard_adapter(clip.clone());
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    clip.seed_text("1\t2\t3\n4\t5\t6");
    click_all(&mut driver, &["grid.cell.1.1.0", "menu.edit", "menu.edit.paste_special"])?;
    assert!(wid_enabled(&driver, "menu.table.pasteTranspose")?);
    driver.click_widget_id("menu.table.pasteTranspose")?;
    let expected_menu_vals = [(1, 1, 1.0), (1, 2, 4.0), (2, 1, 2.0), (2, 2, 5.0), (3, 1, 3.0), (3, 2, 6.0)];
    let sheet = ds(&driver.state().app, "ds-pt")?;
    for (r, c, val) in expected_menu_vals {
        assert_eq!(cell_number(sheet, r, c), Some(val));
    }
    assert!(cell_empty(sheet, 0, 0) && cell_empty(sheet, 1, 3));
    driver.press_egui_key(Key::Z, cmd_mod());
    for (r, c, _) in expected_menu_vals {
        assert!(cell_empty(ds(&driver.state().app, "ds-pt")?, r, c));
    }
    clip.seed_text("10\t20\t30\n40\t50\t60");
    right_click(&mut driver, "grid.cell.0.1.0")?;
    let pt_ctx = driver.frame_meta().find_by_widget_id("grid.ctx.paste_transpose").ok_or("grid.ctx.paste_transpose")?;
    assert!(has_wid(&driver, "popup.grid.ctx") && pt_ctx.enabled && pt_ctx.command_id.as_deref() == Some("table.pasteTranspose"));
    driver.click_widget_id("grid.ctx.paste_transpose")?;
    let expected_ctx_vals = [(0, 1, 10.0), (0, 2, 40.0), (1, 1, 20.0), (1, 2, 50.0), (2, 1, 30.0), (2, 2, 60.0)];
    for (r, c, val) in expected_ctx_vals {
        assert_eq!(cell_number(ds(&driver.state().app, "ds-pt")?, r, c), Some(val));
    }
    driver.press_egui_key(Key::Z, cmd_mod());
    for (r, c, _) in expected_ctx_vals {
        assert!(cell_empty(ds(&driver.state().app, "ds-pt")?, r, c));
    }
    exec(&mut driver.state_mut().app, "sheet.freeze", json!({ "sheet_id": "ds-pt" }))?;
    driver.run_settled();
    right_click(&mut driver, "grid.cell.0.1.0")?;
    let pt_ctx_frozen = driver.frame_meta().find_by_widget_id("grid.ctx.paste_transpose").ok_or("frozen paste_transpose")?;
    assert!(!pt_ctx_frozen.enabled && pt_ctx_frozen.disabled_reason.is_some());
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    click_all(&mut driver, &["menu.edit", "menu.edit.paste_special"])?;
    assert!(!wid_enabled(&driver, "menu.table.pasteTranspose")?);
    Ok(())
}

// ===========================================================================
// Section 3: Wave B Data Grid & Manage Variables (r15_6_wave_b_grid_vars)
// ===========================================================================

fn build_wave_b_xy_doc(x_subcols: SubcolumnMode) -> Result<ProjectDocument, String> {
    let mut doc = ProjectDocument::new("R15.6 XY Grid").map_err(err_s)?;
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: x_subcols }, SubcolumnMode::Single, 2, 4).map_err(err_s)?;
    xy.x_title = "Conc".into();
    xy.data_sets[0].title = "Group A".into();
    xy.data_sets[1].title = "Group B".into();
    let x_w = xy.x_cells[0].len();
    for r in 0..4 {
        for xs in 0..x_w {
            xy.x_cells[r][xs] = Cell::number((r as f64 + 1.0) * 10.0 + xs as f64);
        }
        xy.data_sets[0].cells[r][0] = Cell::number(100.0 + r as f64);
        xy.data_sets[1].cells[r][0] = Cell::number(200.0 + r as f64);
    }
    doc.add_data_sheet(DataSheet::new("ds-xy", "XY Sheet", TableArchetype::Xy(xy)).map_err(err_s)?).map_err(err_s)?;
    Ok(doc)
}

#[test]
fn r15_gui_11_multiline_x_inline_entry_populates_x_and_leaves_y_untouched() -> TestRes {
    let mut driver = make_doc_driver(build_wave_b_xy_doc(SubcolumnMode::Single)?, 1280.0, 800.0);
    double_click_and_commit(&mut driver, "grid.xcell.0.0", "1\n2\n3")?;
    assert!(driver.state().last_intent_error.is_none());
    let xy = xy_tbl(&driver.state().app, "ds-xy")?;
    assert_eq!((0..4).map(|r| xy.x_cells[r][0].active_number()).collect::<Vec<_>>(), vec![Some(1.0), Some(2.0), Some(3.0), Some(40.0)]);
    assert_eq!(
        (0..4).map(|r| xy.data_sets[0].cells[r][0].active_number()).collect::<Vec<_>>(),
        vec![Some(100.0), Some(101.0), Some(102.0), Some(103.0)]
    );
    let mut driver2 = make_doc_driver(build_wave_b_xy_doc(SubcolumnMode::RawReplicates(2))?, 1280.0, 800.0);
    assert_eq!(driver2.state_mut().app.set_locale("de-DE"), "de");
    driver2.run_settled();
    let x11_pos = widget_center(&driver2, "grid.xcell.1.1")?;
    driver2.click_at(x11_pos)?;
    driver2.click_at(x11_pos)?;
    driver2.press_egui_key(Key::A, Modifiers::COMMAND);
    driver2.type_text("1,5\n2,5")?;
    assert!(driver2.state().last_intent_error.is_none());
    let xy2 = xy_tbl(&driver2.state().app, "ds-xy")?;
    assert_eq!(
        (xy2.x_cells[0][1].active_number(), xy2.x_cells[1][1].active_number(), xy2.x_cells[2][1].active_number()),
        (Some(11.0), Some(1.5), Some(2.5))
    );
    assert_eq!((xy2.x_cells[1][0].active_number(), xy2.data_sets[0].cells[1][0].active_number()), (Some(20.0), Some(101.0)));
    Ok(())
}

#[test]
fn r15_gui_12_x_selection_clears_y_and_routes_clipboard_x_first() -> TestRes {
    let mut driver = make_doc_driver(build_wave_b_xy_doc(SubcolumnMode::Single)?, 1280.0, 800.0);
    driver.click_widget_id("grid.cell.0.0.0")?;
    assert_eq!((widget_selected(&driver, "grid.cell.0.0.0"), widget_selected(&driver, "grid.xcell.1.0")), (Some(true), Some(false)));
    driver.click_widget_id("grid.xcell.1.0")?;
    assert_eq!((widget_selected(&driver, "grid.xcell.1.0"), widget_selected(&driver, "grid.cell.0.0.0")), (Some(true), Some(false)));
    driver.press_egui_key(Key::C, Modifiers::COMMAND);
    driver.click_widget_id("grid.xcell.3.0")?;
    assert_eq!((widget_selected(&driver, "grid.xcell.3.0"), widget_selected(&driver, "grid.cell.0.0.0")), (Some(true), Some(false)));
    driver.press_egui_key(Key::V, Modifiers::COMMAND);
    let xy = xy_tbl(&driver.state().app, "ds-xy")?;
    assert_eq!(
        (xy.x_cells[3][0].active_number(), xy.data_sets[0].cells[0][0].active_number(), xy.data_sets[0].cells[3][0].active_number()),
        (Some(20.0), Some(100.0), Some(103.0))
    );
    driver.click_widget_id("grid.xcell.2.0")?;
    driver.press_egui_key(Key::X, Modifiers::COMMAND);
    let xy = xy_tbl(&driver.state().app, "ds-xy")?;
    assert!(
        xy.x_cells[2][0].is_empty()
            && xy.data_sets[0].cells[0][0].active_number() == Some(100.0)
            && xy.data_sets[0].cells[2][0].active_number() == Some(102.0)
    );
    driver.click_widget_id("grid.xcell.0.0")?;
    driver.press_egui_key(Key::V, Modifiers::COMMAND);
    let xy = xy_tbl(&driver.state().app, "ds-xy")?;
    assert_eq!((xy.x_cells[0][0].active_number(), xy.data_sets[0].cells[0][0].active_number()), (Some(30.0), Some(100.0)));
    driver.click_widget_id("grid.cell.0.0.0")?;
    assert_eq!((widget_selected(&driver, "grid.cell.0.0.0"), widget_selected(&driver, "grid.xcell.0.0")), (Some(true), Some(false)));
    assert!(driver.state().last_intent_error.is_none());
    Ok(())
}

#[test]
fn r15_gui_06_quick_stats_empty_column_vec_at_r0_zero_no_panic() -> TestRes {
    let mut doc = ProjectDocument::new("R15.6 Empty Col").map_err(err_s)?;
    let mut sheet =
        DataSheet::new("ds-empty", "Empty", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).map_err(err_s)?))
            .map_err(err_s)?;
    if let TableArchetype::Column(ref mut c) = sheet.archetype {
        c.data_sets[0].cells.clear();
    }
    doc.data_sheets.push(sheet);
    doc.active_sheet_id = Some(SheetId::from("ds-empty"));
    let mut app = app_from(doc);
    app.grid.select_single_for_sheet(&SheetId::from("ds-empty"), GridCellCoord::new(0, 0, 0));
    let mut cache = QuickStatsCache::default();
    let summary = compute_cached_quick_stats(&app, &mut cache);
    assert_eq!((summary.n, summary.mean), (0, None));
    Ok(())
}

#[test]
fn r15_gui_21_manage_vars_unit_edit_rewrites_formula_reevaluates_and_undoes() -> TestRes {
    let mut doc = ProjectDocument::new("R15.6 MV Rename").map_err(err_s)?;
    let mut mv = MultipleVariablesTable::new(3, 3).map_err(err_s)?;
    for (c, title) in ["Dose", "Weight", "Ratio"].into_iter().enumerate() {
        mv.variables[c].title = title.to_owned();
    }
    for (r, (d, w)) in [(10.0, 2.0), (20.0, 5.0), (45.0, 9.0)].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(d);
        mv.variables[1].cells[r] = Cell::number(w);
    }
    doc.add_data_sheet(DataSheet::new("ds-mv", "PK Table", TableArchetype::MultipleVariables(mv)).map_err(err_s)?).map_err(err_s)?;
    let mut driver = make_doc_driver(doc, 1280.0, 800.0);
    exec(&mut driver.state_mut().app, "table.setCalculatedVariable", json!({ "sheet_id": "ds-mv", "col": 2, "formula": "[Dose] / [Weight]" }))?;
    driver.run_settled();
    let ratio_vals = |app: &UiApp| -> Result<Vec<Option<f64>>, String> {
        Ok((0..3).map(|r| mv_tbl(app, "ds-mv").ok().and_then(|m| m.variables[2].cells[r].active_number())).collect())
    };
    assert_eq!(ratio_vals(&driver.state().app)?, vec![Some(5.0), Some(4.0), Some(5.0)]);
    push_and_commit_intent(&mut driver, UiIntent::OpenManageVariables { sheet_id: SheetId::from("ds-mv"), column: Some(0) })?;
    set_textbox(&mut driver, "mv_formula.vars.unit_input", "mg/kg")?;
    let undo_before = driver.state().app.session().undo_depth();
    driver.click_widget_id("mv_formula.vars.meta.apply")?;
    assert!(driver.state().last_intent_error.is_none() && driver.state().app.session().undo_depth() == undo_before + 1);
    let mv_after = mv_tbl(&driver.state().app, "ds-mv")?;
    assert_eq!(mv_after.variables[0].title, "Dose (mg/kg)");
    assert_eq!(mv_after.variables[2].source, VariableSource::Calculated { formula: String::from("[Dose (mg/kg)] / [Weight]") });
    assert_eq!(ratio_vals(&driver.state().app)?, vec![Some(5.0), Some(4.0), Some(5.0)]);
    exec(&mut driver.state_mut().app, "table.setCell", json!({ "sheet_id": "ds-mv", "row": 0, "col": 0, "value": 16.0 }))?;
    assert_eq!(ratio_vals(&driver.state().app)?[0], Some(8.0));
    for _ in 0..2 {
        exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    }
    driver.run_settled();
    let mv_undo = mv_tbl(&driver.state().app, "ds-mv")?;
    assert_eq!(mv_undo.variables[0].title, "Dose");
    assert_eq!(mv_undo.variables[2].source, VariableSource::Calculated { formula: String::from("[Dose] / [Weight]") });
    assert_eq!(ratio_vals(&driver.state().app)?, vec![Some(5.0), Some(4.0), Some(5.0)]);
    Ok(())
}

// ===========================================================================
// Section 4: XLSX, Messy Paste & Unified Import Preview (r17_1_xlsx_and_paste)
// ===========================================================================

#[test]
fn human_path_import_wizard_handles_messy_paste_quoted_newlines_thousands_and_multirow_headers() -> TestRes {
    let mut doc = ProjectDocument::default();
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2).map_err(err_s)?;
    doc.add_data_sheet(DataSheet::new("col-1", "Messy Target", TableArchetype::Column(col)).map_err(err_s)?).map_err(err_s)?;
    doc.active_sheet_id = Some(SheetId::new("col-1"));
    let mut driver = make_shell_driver_with_state(ShellTestState::from_doc_human(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), Tokens::default());
    open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, Some("col-1"))?;
    let messy = concat!("\u{FEFF}Group A\tGroup A\tGroup B\n", "Rep 1\tRep 2\tCtrl\n", "\"1.234,56\"\t\"Line 1\nLine 2\"\t2,5*\n", "3,75\n");
    driver.click_widget_id("import_paste.input.csv")?;
    driver.press_egui_key(Key::A, Modifiers::COMMAND);
    driver.dispatch_events(vec![Event::Paste(messy.to_owned())]);
    driver.run_settled();
    click_all(&mut driver, &["import_paste.delim.tab", "import_paste.decimal.comma", "import_paste.header_rows.2", "import_paste.tab.view"])?;
    let summary = driver
        .frame_meta()
        .find_by_widget_id("import_paste.preview.summary")
        .and_then(|e| e.value.as_ref().and_then(|v| v.as_str()).map(str::to_owned))
        .ok_or("missing preview summary")?;
    assert!(summary.contains("3 rows × 3 cols") && summary.contains("1 excluded"), "unexpected preview summary: {summary}");
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().last_intent_error.is_none() && !driver.state().app.grid.import.open);
    let sheet = ds(&driver.state().app, "col-1")?;
    let col_t = col_tbl(&driver.state().app, "col-1")?;
    assert_eq!(col_t.data_sets.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), vec!["Group A - Rep 1", "Group A - Rep 2", "Group B - Ctrl"]);
    for (r, c, expected) in [
        (0, 0, Cell::number(1234.56)),
        (0, 1, Cell::text("Line 1\nLine 2")),
        (0, 2, Cell { value: CellValue::Number(2.5), excluded: true }),
        (1, 0, Cell::number(3.75)),
        (1, 1, Cell::empty()),
    ] {
        assert_eq!(sheet.cell(CellCoord::new(r, c, 0)), Some(&expected), "mismatch at ({r},{c})");
    }
    Ok(())
}

#[test]
fn human_path_import_wizard_loads_and_selects_multiple_xlsx_worksheets() -> TestRes {
    let dir = temp_dir("cb-r17-1-ui-xlsx")?;
    let xlsx_path = dir.path().join("multi.xlsx");
    let wb = xlsx_wb_xml(&["Alpha", "Beta", "Gamma"]);
    let rels = xlsx_rels_xml(&[
        ("rId1", "worksheet", "worksheets/sheet1.xml"),
        ("rId2", "worksheet", "worksheets/sheet2.xml"),
        ("rId3", "worksheet", "worksheets/sheet3.xml"),
    ]);
    let mk = |v: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Signal</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>{v}</v></c></row></sheetData></worksheet>"#
        )
    };
    let (s1, s2, s3) = (mk("10"), mk("20"), mk("30"));
    fs::write(
        &xlsx_path,
        build_xlsx_zip(&[
            ("xl/workbook.xml", &wb),
            ("xl/_rels/workbook.xml.rels", &rels),
            ("xl/worksheets/sheet1.xml", &s1),
            ("xl/worksheets/sheet2.xml", &s2),
            ("xl/worksheets/sheet3.xml", &s3),
        ])?,
    )
    .map_err(err_s)?;
    let mut driver = make_shell_driver_with_state(
        ShellTestState::from_doc_human(ProjectDocument::default()),
        ViewportMetrics::new(1280.0, 800.0, 1.0),
        Tokens::default(),
    );
    push_and_commit_intent(
        &mut driver,
        UiIntent::RequestSpreadsheetImport(SpreadsheetImportRequest::choose_file(SpreadsheetImportTrigger::MenuOrCommand)),
    )?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    set_textbox(&mut driver, "import_preview.input.path", &xlsx_path.to_string_lossy())?;
    driver.click_widget_id("import_preview.btn.load_path")?;
    assert_eq!(driver.state().app.grid.import.xlsx_sheets.len(), 3);
    click_all(&mut driver, &["import_preview.sheets.multi_toggle", "import_preview.sheet.1", "modal.ok"])?;
    assert!(driver.state().last_intent_error.is_none() && driver.state().app.canvas_dialogs.active_dialog == ActiveDialog::None);
    assert_eq!(driver.state().app.document().data_sheets.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["Alpha", "Gamma"]);
    Ok(())
}

fn verify_r10_38_delimited_cancel_and_unsaved_guard(
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    tsv_path: &Path,
    csv_path: &Path,
) -> TestRes {
    request_import(driver, tsv_path, SpreadsheetImportTrigger::MenuOrCommand)?;
    set_textbox(driver, "import_preview.input.skip_rows", "1")?;
    driver.click_widget_id("import_preview.more_options.toggle")?;
    assert!(has_wid(driver, "import_preview.opt.link_source"));
    assert_clean_parity(driver, "import preview expanded more options 1440x820")?;
    driver.click_widget_id("import_preview.opt.link_source")?;
    assert_eq!([wid_label(driver, "import_preview.header.0")?, wid_label(driver, "import_preview.header.1")?], ["Time", "Signal"]);
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    assert!(
        !driver.state().app.document().data_sheets.iter().find(|s| s.title == "plate_read").ok_or("missing plate_read")?.linked_regions.is_empty()
    );
    let (count_before, undo_before) = (driver.state().app.document().data_sheets.len(), driver.state().app.session().undo_depth());
    request_import(driver, csv_path, SpreadsheetImportTrigger::FileDrop)?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview);
    driver.click_widget_id("modal.cancel")?;
    assert!(
        driver.state().app.canvas_dialogs.active_dialog == ActiveDialog::None
            && driver.state().app.document().data_sheets.len() == count_before
            && driver.state().app.session().undo_depth() == undo_before
    );
    request_import(driver, csv_path, SpreadsheetImportTrigger::MenuOrCommand)?;
    driver.click_widget_id("import_preview.dest.new")?;
    assert!(has_wid(driver, "import_preview.unsaved_notice"));
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().views.app_modals.unsaved_changes_open && has_wid(driver, "dialog.unsaved_changes"));
    driver.click_widget_id("dialog.button.cancel")?;
    assert!(
        !driver.state().views.app_modals.unsaved_changes_open
            && driver.state().app.canvas_dialogs.active_dialog == ActiveDialog::ImportDataPreview
            && driver.state().app.grid.import.destination == SpreadsheetImportDestination::OpenAsNewProject
            && driver.state().app.document().data_sheets.len() == count_before
    );
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().views.app_modals.unsaved_changes_open && has_wid(driver, "dialog.unsaved_changes"));
    driver.click_widget_id("dialog.button.dont_save")?;
    assert!(driver.state().last_intent_error.is_none() && driver.state().app.canvas_dialogs.active_dialog == ActiveDialog::None);
    assert_eq!(driver.state().app.document().data_sheets.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["cancel_me"]);
    Ok(())
}

#[test]
fn r10_38_unified_import_preview_xlsx_csv_tsv_warnings_unsaved_guard_and_cancel() -> TestRes {
    let dir = temp_dir("cb-r10-38-preview")?;
    let xlsx_path = dir.path().join("assay_workbook.xlsx");
    let wb = xlsx_wb_xml(&["Overview", "AssayData", "ChartTab"]);
    let rels = xlsx_rels_xml(&[
        ("rId1", "worksheet", "worksheets/sheet1.xml"),
        ("rId2", "worksheet", "worksheets/sheet2.xml"),
        ("rId3", "chartsheet", "chartsheets/sheet1.xml"),
    ]);
    let s1 = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Note</t></is></c></row><row r="2"><c r="A2"><v>99</v></c></row></sheetData></worksheet>"#;
    let s2 = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Experiment: Dose Titration</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>GroupA</t></is></c><c r="B2" t="inlineStr"><is><t>GroupB</t></is></c></row><row r="3"><c r="A3"><v>10.5</v></c><c r="B3"><v>20.25</v></c></row><row r="4"><c r="A4"><v>30.5</v></c><c r="B4"><v>40.75</v></c></row></sheetData></worksheet>"#;
    fs::write(
        &xlsx_path,
        build_xlsx_zip(&[
            ("xl/workbook.xml", &wb),
            ("xl/_rels/workbook.xml.rels", &rels),
            ("xl/worksheets/sheet1.xml", s1),
            ("xl/worksheets/sheet2.xml", s2),
        ])?,
    )
    .map_err(err_s)?;
    let (tsv_path, csv_path) = (dir.path().join("plate_read.tsv"), dir.path().join("cancel_me.csv"));
    fs::write(&tsv_path, "Run: 2026-11\nTime\tSignal\n0\t12.5\n10\t48.25\n").map_err(err_s)?;
    fs::write(&csv_path, "Ctrl,Drug\n1,2\n3,4\n").map_err(err_s)?;
    let mut doc = ProjectDocument::default();
    let mut existing_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).map_err(err_s)?;
    (existing_col.data_sets[0].title, existing_col.data_sets[0].cells[0][0]) = ("Baseline".into(), Cell::number(7.0));
    doc.add_data_sheet(DataSheet::new("existing-1", "Existing Study", TableArchetype::Column(existing_col)).map_err(err_s)?).map_err(err_s)?;
    doc.active_sheet_id = Some(SheetId::new("existing-1"));
    let mut driver = make_shell_driver_with_state(ShellTestState::from_doc_human(doc), ViewportMetrics::new(1440.0, 820.0, 1.0), Tokens::default());
    exec(&mut driver.state_mut().app, "table.setCell", json!({ "sheet_id": "existing-1", "row": 1, "col": 0, "value": 8.0 }))?;
    driver.state_mut().app.sync_views();
    assert!(driver.state().app.session().is_dirty());
    request_import(&mut driver, &xlsx_path, SpreadsheetImportTrigger::MenuOrCommand)?;
    assert!(
        driver.state().app.canvas_dialogs.active_dialog == ActiveDialog::ImportDataPreview
            && driver.state().app.grid.import.destination == SpreadsheetImportDestination::AddToCurrentProject
    );
    assert_widgets(&driver, &["import_preview.warnings_banner", "import_preview.warning.0"])?;
    assert_clean_parity(&driver, "import preview initial 1440x820")?;
    driver.click_widget_id("import_preview.sheet.1")?;
    set_textbox(&mut driver, "import_preview.input.skip_rows", "1")?;
    assert!(has_wid(&driver, "import_preview.skipped.0"));
    click_all(&mut driver, &["import_preview.kind.column", "import_preview.header_rows.0"])?;
    assert_ne!(driver.frame_meta().find_by_widget_id("import_preview.header.0").map(|e| e.label.as_str()), Some("GroupA"));
    driver.click_widget_id("import_preview.header_rows.1")?;
    assert_eq!([wid_label(&driver, "import_preview.header.0")?, wid_label(&driver, "import_preview.header.1")?], ["GroupA", "GroupB"]);
    assert_eq!(
        [
            [wid_label(&driver, "import_preview.cell.0.0")?, wid_label(&driver, "import_preview.cell.0.1")?],
            [wid_label(&driver, "import_preview.cell.1.0")?, wid_label(&driver, "import_preview.cell.1.1")?]
        ],
        [["10.5", "20.25"], ["30.5", "40.75"]]
    );
    let (png, w, h) = driver
        .state_mut()
        .app
        .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1440, height_px: 820, dpi: 96 }, ScreenshotRegionTarget::FullWindow)
        .map_err(err_s)?;
    assert!((w, h) == (1440, 820) && png.starts_with(b"\x89PNG"));
    if let Some(dest) = std::env::var_os("CB_CAPTURE_R10_38_PNG") {
        fs::write(dest, &png).map_err(err_s)?;
    }
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().last_intent_error.is_none() && driver.state().app.canvas_dialogs.active_dialog == ActiveDialog::None);
    assert_eq!(driver.state().app.document().data_sheets.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["Existing Study", "AssayData"]);
    let imported = driver.state().app.document().data_sheets.iter().find(|s| s.title == "AssayData").ok_or("missing AssayData")?;
    assert_eq!(imported.kind(), TableKind::Column);
    let TableArchetype::Column(col_t) = &imported.archetype else { return Err(String::from("expected ColumnTable")) };
    assert_eq!(col_t.data_sets.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), vec!["GroupA", "GroupB"]);
    for (r, c, v) in [(0, 0, 10.5), (0, 1, 20.25), (1, 0, 30.5), (1, 1, 40.75)] {
        assert_eq!(imported.cell(CellCoord::new(r, c, 0)), Some(&Cell::number(v)));
    }
    verify_r10_38_delimited_cancel_and_unsaved_guard(&mut driver, &tsv_path, &csv_path)
}

#[test]
fn aud_07_01_and_13_02_xlsx_wizard_enforces_external_path_policy() -> TestRes {
    let root = temp_dir("cb-aud07-01-xlsx")?;
    let (workdir, outside) = (root.path().join("workdir"), root.path().join("outside"));
    for d in [&workdir, &outside] {
        fs::create_dir_all(d).map_err(err_s)?;
    }
    let (root_rels, wb, wb_rels) = (
        xlsx_rels_xml(&[("rId1", "officeDocument", "xl/workbook.xml")]),
        xlsx_wb_xml(&["SheetA"]),
        xlsx_rels_xml(&[("rId1", "worksheet", "worksheets/sheet1.xml")]),
    );
    let s1 = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Val</t></is></c></row><row r="2"><c r="A2"><v>1.0</v></c></row></sheetData></worksheet>"#;
    let xlsx_bytes = build_xlsx_zip(&[
        ("_rels/.rels", &root_rels),
        ("xl/workbook.xml", &wb),
        ("xl/_rels/workbook.xml.rels", &wb_rels),
        ("xl/worksheets/sheet1.xml", s1),
    ])?;
    let (outside_xlsx, inside_xlsx) = (outside.join("secret.xlsx"), workdir.join("allowed.xlsx"));
    for p in [&outside_xlsx, &inside_xlsx] {
        fs::write(p, &xlsx_bytes).map_err(err_s)?;
    }
    let mut app_rej = UiApp::from_session(Session::new().with_path_policy(ExternalPathPolicy::RejectExternal));
    app_rej.grid.import.file_path = inside_xlsx.to_string_lossy().into_owned();
    assert!(app_rej.grid.import.load_xlsx_from_path_str().is_err());
    let wd_policy = ExternalPathPolicy::workdir(&workdir).map_err(err_s)?;
    let mut app_wd = UiApp::from_session(Session::new().with_path_policy(wd_policy.clone()));
    app_wd.grid.import.file_path = outside_xlsx.to_string_lossy().into_owned();
    assert!(app_wd.grid.import.load_xlsx_from_path_str().is_err());
    app_wd.grid.import.file_path = inside_xlsx.to_string_lossy().into_owned();
    assert_eq!(app_wd.grid.import.load_xlsx_from_path_str()?, 1);
    let params = app_wd.grid.import.build_xlsx_import_params().ok_or("missing params")?;
    assert!(params.get("path").is_some() && params.get("bytes_base64").is_none());
    let mut wiz = ImportState::default();
    let _ = wiz.load_xlsx_bytes(&xlsx_bytes)?;
    assert!(wiz.build_xlsx_import_params().ok_or("bytes params")?.get("bytes_base64").is_some());
    let mut prev = ImportState::default();
    assert!(prev.load_from_path(&inside_xlsx.to_string_lossy(), &ExternalPathPolicy::RejectExternal, false).is_err());
    assert!(prev.load_from_path(&outside_xlsx.to_string_lossy(), &wd_policy, false).is_err());
    prev.load_from_path(&inside_xlsx.to_string_lossy(), &wd_policy, false)?;
    assert_eq!(prev.xlsx_sheets.len(), 1);
    Ok(())
}

// ===========================================================================
// Section 5: Microplate & Kinetic AUC Five-Stage Workflows (r17_7_plate_auc_gui)
// ===========================================================================

fn build_kinetic_multiblock_xlsx() -> Result<Vec<u8>, String> {
    let wb = xlsx_wb_xml(&["KineticRead"]);
    let wb_rels = xlsx_rels_xml(&[("rId1", "worksheet", "worksheets/sheet1.xml")]);
    let cols = ["B", "C", "D", "E", "F", "G", "H", "I", "J"];
    let row_xml = |r: usize, label: Option<&str>, vals: &[i32; 9]| -> String {
        let mut s = format!(r#"<row r="{r}">"#);
        if let Some(l) = label {
            s.push_str(&format!(r#"<c r="A{r}" t="inlineStr"><is><t>{l}</t></is></c>"#));
        }
        for (col, v) in cols.iter().zip(vals) {
            s.push_str(&format!(r#"<c r="{col}{r}"><v>{v}</v></c>"#));
        }
        s.push_str("</row>");
        s
    };
    let hdr_cells: String = ["Channel", "Time (s)", "A01", "A02", "A03", "A04", "B01", "B02", "B03", "B04"]
        .iter()
        .zip(["A", "B", "C", "D", "E", "F", "G", "H", "I", "J"])
        .map(|(t, c)| format!(r#"<c r="{c}3" t="inlineStr"><is><t>{t}</t></is></c>"#))
        .collect();
    let rows = [
        row_xml(4, Some("Signal"), &[0, 10, 10, 10, 10, 10, 10, 10, 10]),
        row_xml(5, None, &[10, 10, 10, 10, 10, 20, 40, 70, 110]),
        row_xml(6, None, &[20, 10, 10, 10, 10, 10, 10, 10, 10]),
        row_xml(7, Some("Reference"), &[0, 5, 5, 5, 5, 5, 5, 5, 5]),
        row_xml(8, None, &[10, 5, 5, 5, 5, 6, 7, 8, 9]),
        row_xml(9, None, &[20, 5, 5, 5, 5, 5, 5, 5, 5]),
    ]
    .concat();
    let sheet1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Assay: Kinetic Luminometry</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Temperature: 37.0</t></is></c></row><row r="3">{hdr_cells}</row>{rows}</sheetData><mergeCells count="2"><mergeCell ref="A4:A6"/><mergeCell ref="A7:A9"/></mergeCells></worksheet>"#
    );
    build_xlsx_zip(&[("xl/workbook.xml", &wb), ("xl/_rels/workbook.xml.rels", &wb_rels), ("xl/worksheets/sheet1.xml", &sheet1)])
}

fn wf_import_split_preamble(run: &mut WorkflowRun, path: std::path::PathBuf, fill_merged: bool) -> TestRes {
    run.script_file_dialog_for("ui.import.data.open", Some(path));
    run.open_menu_and_click("menu.file", &["menu.file.import"], "menu.ui.import.data.open")?;
    run.replace_textbox("import_preview.input.skip_rows", "2")?;
    run.click("import_preview.more_options.toggle")?;
    if fill_merged {
        run.click("import_preview.opt.fill_merged_cells")?;
    }
    run.click("import_preview.filter.split")?;
    run.replace_textbox("import_preview.input.filter_col", "0")?;
    wf_clicks(run, &["import_preview.opt.extract_preamble", "modal.ok"])
}

fn wf_assert_split_preamble(run: &WorkflowRun, t1: &str, t2: &str, k_txt: (&str, &str), k_num: (&str, f64)) -> Result<(SheetId, SheetId), String> {
    ensure(run.document().data_sheets.len() == 2, format!("expected 2 split DataSheets, got {}", run.document().data_sheets.len()))?;
    let id1 = run.document().data_sheets.iter().find(|d| d.title.contains(t1)).map(|d| d.id.clone()).ok_or_else(|| format!("missing {t1}"))?;
    let id2 = run.document().data_sheets.iter().find(|d| d.title.contains(t2)).map(|d| d.id.clone()).ok_or_else(|| format!("missing {t2}"))?;
    let shared = run
        .document()
        .info_sheets
        .iter()
        .find(|info| {
            info.constants.iter().any(|c| c.name == k_txt.0 && c.value == ConstantValue::Text(k_txt.1.into()))
                && info.constants.iter().any(|c| c.name == k_num.0 && c.value == ConstantValue::Number(k_num.1))
        })
        .ok_or_else(|| format!("missing shared preamble InfoSheet; found {:?}", run.document().info_sheets))?;
    ensure(
        shared.linked_data_sheets.contains(&id1) && shared.linked_data_sheets.contains(&id2),
        format!("expected shared InfoSheet linked to both split sheets, got {:?}", shared.linked_data_sheets),
    )?;
    Ok((id1, id2))
}

#[test]
fn r17_7_workflow_xlsx_split_auc_plate_map_and_well_origin() -> TestRes {
    let _bg_panic_gate = crate::i18n_hidpi_a11y::SELF_TEST_GATE.read_long_job().map_err(err_s)?;
    let dir = temp_dir("r17-7-xlsx-auc-plate")?;
    let xlsx_path = dir.path().join("kinetic_multiblock.xlsx");
    fs::write(&xlsx_path, build_kinetic_multiblock_xlsx()?).map_err(|e| format!("write xlsx: {e}"))?;
    let cbplate_path = dir.path().join(format!("assay_layout.{PLATE_MAP_EXTENSION}"));
    let mut run = WorkflowRun::start("R17.7-XLSX-AUC-PLATE");
    wf_import_split_preamble(&mut run, xlsx_path.clone(), true)?;
    let (signal_id, _) = wf_assert_split_preamble(&run, "Signal", "Reference", ("Assay", "Kinetic Luminometry"), ("Temperature", 37.0))?;
    run.select_sheet(&signal_id)?;
    let auc_res_id = run.run_analyze_entry("Area Under", "analyze.entry.transform.auc")?;
    run.open_cmd_t()?;
    run.click("edit.auc.baseline.first_point")?;
    wf_texts(&mut run, &[("edit.auc.x_min", "0"), ("edit.auc.x_max", "20")])?;
    run.click("edit.auc.independent_time_points")?;
    wf_texts(&mut run, &[("edit.auc.min_peak_height", "0"), ("edit.auc.min_area_fraction", "0")])?;
    run.commit_modal_ok()?;
    {
        let rs = run.document().result_sheet(&auc_res_id).ok_or("missing AUC ResultSheet")?;
        ensure(rs.status == ResultStatus::UpToDate, format!("AUC ResultSheet not UpToDate: {:?}", rs.status))?;
        let AnalysisKind::AreaUnderCurve(spec) = &rs.analysis.kind else {
            return Err(format!("expected AreaUnderCurve spec, got {:?}", rs.analysis.kind));
        };
        ensure(
            spec.baseline == AucBaseline::FirstPoint && spec.x_min == Some(0.0) && spec.x_max == Some(20.0) && spec.independent_time_points,
            "unexpected AUC spec",
        )?;
        assert_close_res(rs.lookup_scalar("NetArea", Some(0)).ok_or("missing NetArea A01")?, 0.0, 1e-9, "FirstPoint A01 NetArea")?;
        assert_close_res(rs.lookup_scalar("NetArea", Some(4)).ok_or("missing NetArea B01")?, 100.0, 1e-9, "FirstPoint B01 NetArea")?;
    }
    run.open_cmd_t()?;
    run.click("edit.auc.baseline.fixed")?;
    run.replace_textbox("edit.auc.baseline.value", "0")?;
    run.click("edit.auc.independent_time_points")?;
    run.commit_modal_ok()?;
    run.open_menu_and_click("menu.file", &["menu.file.import"], "menu.ui.import.reshape.open")?;
    run.click("import_paste.target.xy")?;
    wf_texts(&mut run, &[("import_paste.input.title", "AUC Dose Response"), ("import_paste.input.x_title", "log10[Drug]")])?;
    run.click("import_plate.values_src.sheet")?;
    run.replace_textbox("import_plate.input.source_value_col", "Net Area")?;
    run.click("import_plate.subtab.layout")?;
    for (from, to, role) in [
        ("import_plate.well.A01", "import_plate.well.A04", "import_plate.assign.blank"),
        ("import_plate.well.B01", "import_plate.well.B04", "import_plate.assign.treatment"),
    ] {
        let (p0, p1) = (run.widget_center(from)?, run.widget_center(to)?);
        run.drag(p0, p1)?;
        run.click(role)?;
    }
    wf_texts(
        &mut run,
        &[("import_plate.input.group_name", "Compound A"), ("import_plate.input.dilution_start", "-9"), ("import_plate.input.dilution_step", "1")],
    )?;
    wf_clicks(&mut run, &["import_plate.btn.fill_dilution", "import_plate.subtab.grids_io"])?;
    run.replace_textbox("import_plate.input.cbplate_path", &cbplate_path.to_string_lossy())?;
    run.click("import_plate.btn.save_cbplate")?;
    let saved_plate = load_cbplate_file(&cbplate_path).map_err(|e| format!("load saved .cbplate: {e}"))?;
    ensure(saved_plate.geometry == PlateGeometry::Wells96 && saved_plate.wells.first() == Some(&PlateWellRole::Blank), "unexpected .cbplate")?;
    ensure(
        matches!(saved_plate.wells.get(12), Some(PlateWellRole::Treatment { group_name, dilution_x, .. }) if group_name == "Compound A" && (*dilution_x - (-9.0)).abs() < 1e-9),
        format!("expected B01=Compound A @ -9, got {:?}", saved_plate.wells.get(12)),
    )?;
    run.click("import_plate.btn.load_cbplate")?;
    run.commit_modal_ok()?;
    let plate_sheet_id =
        run.document().data_sheets.iter().find(|d| d.title == "AUC Dose Response").map(|d| d.id.clone()).ok_or("missing mapped sheet")?;
    run.select_sheet(&plate_sheet_id)?;
    run.click("grid.cell.0.0.0")?;
    run.hover("grid.cell.0.0.0")?;
    {
        let mapped_ds = run.document().data_sheet(&plate_sheet_id).ok_or("missing mapped DataSheet")?;
        ensure(mapped_ds.kind() == TableKind::Xy && mapped_ds.plate_well_origin(CellCoord::new(0, 0, 0)) == Some("B01"), "expected Xy origin B01")?;
        assert_close_res(cell_number(mapped_ds, 0, 0).ok_or("missing B01")?, 100.0, 1e-9, "blank-subtracted AUC B01")?;
        assert_close_res(cell_number(mapped_ds, 3, 0).ok_or("missing B04")?, 1000.0, 1e-9, "blank-subtracted AUC B04")?;
        let tooltip = GridViewState::cell_hover_tooltip(mapped_ds, GridCellCoord::new(0, 0, 0)).ok_or("expected cell_hover_tooltip")?;
        ensure(tooltip.contains("Source well: B01"), format!("tooltip missing `Source well: B01`: {tooltip:?}"))?;
    }
    let cell_meta = run.frame_meta().find_by_widget_id("grid.cell.0.0.0").ok_or("missing grid.cell.0.0.0")?;
    ensure(cell_meta.value.as_ref().and_then(|v| v.get("source_well")).and_then(Value::as_str) == Some("B01"), "missing source_well inspect value")?;
    let status_meta = run.frame_meta().find_by_widget_id("status.summary").ok_or("missing status.summary")?;
    ensure(status_meta.label.contains("Source well: B01"), format!("status.summary missing `Source well: B01`: {:?}", status_meta.label))?;
    let xlsx_path_str = xlsx_path.to_string_lossy().into_owned();
    let ref_spec = ReferenceSpec::for_result(auc_res_id.clone(), move |session| {
        session.execute("table.importXlsx", json!({ "path": xlsx_path_str, "skip_rows": 2, "fill_merged_cells": true, "split_by_column": 0, "extract_preamble_info": true, "has_header": true, "header_rows": 1 })).map_err(err_s)?;
        let sig_id = session.document().data_sheets.iter().find(|d| d.title.contains("Signal")).map(|d| d.id.as_str().to_owned()).ok_or("oracle missing Signal")?;
        session.execute("analysis.run", json!({ "source_sheet_id": sig_id, "kind": "transform.auc", "baseline": 0.0, "x_min": 0.0, "x_max": 20.0, "independent_time_points": false, "min_peak_height": 0.0, "min_area_fraction": 0.0 })).map_err(err_s)?;
        Ok(())
    })
    .scalar("NetArea", Some(0), 1e-9, 1e-9)
    .scalar("NetArea", Some(4), 1e-9, 1e-9)
    .scalar("NetArea", Some(7), 1e-9, 1e-9)
    .scalar("TotalArea", Some(4), 1e-9, 1e-9);
    run.verify_reference(ref_spec)?;
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(signal_id, 1, 4, 0, "500.0"),
        LiveEditExpectation::scalar_changed(auc_res_id, "NetArea", Some(4), 100.0),
    )?;
    run.finish()
}

#[test]
fn r17_7_workflow_csv_split_and_preamble_info_wizard() -> TestRes {
    let _bg_panic_gate = crate::i18n_hidpi_a11y::SELF_TEST_GATE.read_long_job().map_err(err_s)?;
    let csv_payload = concat!(
        "Operator: LabOne,,,\nGain: 2.5,,,\nBlock,Ctrl,Drug\n",
        "Plate1,10,20\nPlate1,12,24\nPlate1,14,28\n",
        "Plate2,30,60\nPlate2,32,64\nPlate2,34,68\n",
    );
    let dir = temp_dir("r17-7-csv-split")?;
    let csv_path = dir.path().join("plate_blocks.csv");
    fs::write(&csv_path, csv_payload).map_err(|e| format!("write csv: {e}"))?;
    let mut run = WorkflowRun::start("R17.7-CSV-SPLIT");
    wf_import_split_preamble(&mut run, csv_path, false)?;
    let (plate1_id, _) = wf_assert_split_preamble(&run, "Plate1", "Plate2", ("Operator", "LabOne"), ("Gain", 2.5))?;
    run.select_sheet(&plate1_id)?;
    let desc_id = run.run_analyze_entry("Descriptive", "analyze.entry.stats.descriptive")?;
    let ref_spec = ReferenceSpec::for_result(desc_id.clone(), move |session| {
        session.execute("table.importCsv", json!({ "csv": csv_payload, "title": "Imported Data", "delimiter": ",", "decimal_separator": ".", "has_header": true, "header_rows": 1, "filter": { "row_window": [2, 999] }, "split_by_column": 0, "extract_preamble_info": true })).map_err(err_s)?;
        let p1 = session.document().data_sheets.iter().find(|d| d.title.contains("Plate1")).map(|d| d.id.as_str().to_owned()).ok_or("oracle missing Plate1")?;
        let desc_kind = serde_json::to_value(AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).map_err(err_s)?;
        session.execute("analysis.run", json!({ "source_sheet_id": p1, "kind": desc_kind })).map_err(err_s)?;
        Ok(())
    })
    .scalar("Mean", Some(0), 1e-9, 1e-9)
    .scalar("SD", Some(0), 1e-9, 1e-9);
    run.verify_reference(ref_spec)?;
    run.live_edit(LiveEditTarget::sheet_grid_cell(plate1_id, 0, 0, 0, "40.0"), LiveEditExpectation::scalar_changed(desc_id, "Mean", Some(0), 1.0))?;
    run.finish()
}

// ===========================================================================
// Section 6: P6 UI-Core Audit Regressions (audit_p6_sec13)
// ===========================================================================

fn build_sec13_result_app(status: ResultStatus) -> Result<(UiApp, SheetId, SheetId), String> {
    let (mut app, ds_id, _) = seed_xy_data_and_graph_app("ds-xy", "gs-xy")?;
    let mut spec = AnalysisSpec::new("res-1", ds_id.as_str(), AnalysisKind::OneWayAnova(Default::default())).map_err(err_s)?;
    spec.custom_title = Some(String::from("+CustomTitle"));
    let mut rs = ResultSheet::new(spec).map_err(err_s)?;
    rs.status = status;
    rs.tabs.push(make_result_tab(
        "tab-1",
        "Summary",
        ResultTabKind::AnovaTable,
        &["=Header", "Value"],
        &["Row1"],
        vec![vec![ResultCell::Text(String::from("=1+1")), ResultCell::Number { value: 42.5, prefix: None, units: None }]],
    ));
    let mut doc = app.document().clone();
    doc.add_result_sheet(rs).map_err(err_s)?;
    doc.active_sheet_id = Some(SheetId::from("res-1"));
    app = app_from(doc);
    app.sync_views();
    Ok((app, ds_id, SheetId::from("res-1")))
}

fn build_contingency_app(rows: usize, cols: usize, id: &str) -> Result<UiApp, String> {
    let mut doc = ProjectDocument::new("Contingency").map_err(err_s)?;
    let sheet = DataSheet::new(id, id, TableArchetype::Contingency(ContingencyTable::new(rows, cols).map_err(err_s)?)).map_err(err_s)?;
    doc.add_data_sheet(sheet).map_err(err_s)?;
    let cont = ContingencySpec { compute_odds_and_risk_ratios: true, ..Default::default() };
    let rs_id = format!("res-{id}");
    let spec = AnalysisSpec::new(rs_id.as_str(), id, AnalysisKind::Contingency(cont)).map_err(err_s)?;
    doc.add_result_sheet(ResultSheet::new(spec).map_err(err_s)?).map_err(err_s)?;
    let mut app = app_from(doc);
    let __doc_snap = app.document().clone();
    app.canvas_dialogs.open_edit_parameters(&__doc_snap, &SheetId::from(rs_id.as_str()));
    Ok(app)
}

#[derive(Debug)]
struct FailingWriteClipboardAdapter;

impl PlatformClipboardAdapter for FailingWriteClipboardAdapter {
    fn write_text(&self, _text: &str) -> Result<OsAdapterStatus, curvebook_ui_egui::UiError> {
        Err(curvebook_ui_egui::UiError::Clipboard(String::from("simulated clipboard backend write failure")))
    }
    fn write_bundle(&self, _bundle: &ClipboardBundle) -> Result<OsAdapterStatus, curvebook_ui_egui::UiError> {
        Err(curvebook_ui_egui::UiError::Clipboard(String::from("simulated clipboard backend write failure")))
    }
}

#[test]
fn fa_sec04_04_doc_export_csv_propagates_failed_result_and_neutralizes_formulas() -> TestRes {
    let (mut ok_app, _, rs_id) = build_sec13_result_app(ResultStatus::UpToDate)?;
    for (id, params, needles) in [
        ("tidy-ok", json!({ "format": "csv", "sheet_id": rs_id.as_str(), "tidy": true }), &["'=1+1", "'+CustomTitle"][..]),
        ("tab-ok", json!({ "format": "csv", "sheet_id": rs_id.as_str(), "tab_id": "tab-1" }), &["'=Header", "'=1+1"][..]),
    ] {
        let resp = call_control(&mut ok_app, &json!({ "id": id, "method": "doc.export", "params": params }))?;
        ensure(resp["ok"] == json!(true), format!("{id}: expected ok, got {resp}"))?;
        let csv = String::from_utf8(decode_base64(resp["result"]["data_base64"].as_str().ok_or("missing data_base64")?)?).map_err(err_s)?;
        for needle in needles {
            ensure(csv.contains(needle), format!("{id}: missing `{needle}` in:\n{csv}"))?;
        }
    }
    let (mut fail_app, _, rs_fail) =
        build_sec13_result_app(ResultStatus::Failed { code: ErrorCode::InsufficientData, message: String::from("need >= 2 groups") })?;
    for (id, params) in [
        ("tidy-fail", json!({ "format": "csv", "sheet_id": rs_fail.as_str(), "tidy": true })),
        ("tab-fail", json!({ "format": "csv", "sheet_id": rs_fail.as_str(), "tab_id": "tab-1" })),
    ] {
        let resp = call_control(&mut fail_app, &json!({ "id": id, "method": "doc.export", "params": params }))?;
        let err = resp["error"].as_str().unwrap_or_default();
        ensure(resp["ok"] == json!(false) && err.contains("CSV export failed") && err.contains("need >= 2 groups"), format!("{id}: {resp}"))?;
    }
    Ok(())
}

#[test]
fn fa_sec13_02_atomic_batch_rolls_back_beyond_64_undo_entries() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-seed", "title": "Seed", "kind": "xy", "cols": 1, "rows": 2, "auto_graph": false }))?;
    let (baseline_doc, baseline_undo, baseline_redo) = (app.document().clone(), app.session().undo_depth(), app.session().redo_depth());
    let mut commands: Vec<Value> = (0..70usize)
        .map(|i| json!({ "command": "sheet.createData", "params": { "sheet_id": format!("tmp-{i}"), "title": format!("Tmp {i}"), "kind": "column", "cols": 1, "rows": 2, "auto_graph": false } }))
        .collect();
    commands.push(json!({ "command": "nonexistent.command", "params": {} }));
    let mix_commands = vec![
        json!({ "command": "sheet.createData", "params": { "sheet_id": "tmp-a", "title": "TmpA", "auto_graph": false } }),
        json!({ "command": "edit.undo", "params": {} }),
        json!({ "command": "sheet.createData", "params": { "sheet_id": "tmp-b", "title": "TmpB", "auto_graph": false } }),
        json!({ "command": "nonexistent.command", "params": {} }),
    ];
    for (id, cmds) in [("batch-70", commands), ("batch-undo-mix", mix_commands)] {
        let resp = call_control(&mut app, &json!({ "id": id, "method": "command.batch", "params": { "atomic": true, "commands": cmds } }))?;
        ensure(resp["ok"] == json!(false) && app.document() == &baseline_doc, format!("{id}: rollback failed"))?;
        ensure(app.session().undo_depth() == baseline_undo && app.session().redo_depth() == baseline_redo, format!("{id}: undo/redo drifted"))?;
    }
    Ok(())
}

#[test]
fn fa_sec13_03_unifies_egui_dispatch_under_control_io_auth_panic_and_batch() -> TestRes {
    let mut app = UiApp::new();
    let payload = concat!(
        "{\"id\":\"bad-tok\",\"method\":\"ui.inspect\",\"token\":\"wrong-token\",\"params\":{\"metrics\":{\"width_pt\":800,\"height_pt\":600}}}\n",
        "{\"id\":\"inspect-ok-tok\",\"method\":\"ui.inspect\",\"token\":\"good-tok\",\"params\":{\"metrics\":{\"width_pt\":800,\"height_pt\":600}}}\n",
        "{\"id\":\"after-inspect\",\"method\":\"ping\",\"token\":\"good-tok\"}\n"
    );
    let mut out = Vec::new();
    let _ = serve_control_stream_with_quit_and_token(&mut app, &mut BufReader::new(Cursor::new(payload.as_bytes())), &mut out, "good-tok")
        .map_err(err_s)?;
    let replies: Vec<Value> =
        String::from_utf8(out).map_err(err_s)?.lines().map(|l| serde_json::from_str(l).map_err(err_s)).collect::<Result<_, _>>()?;
    ensure(replies.len() == 3, format!("expected 3 replies, got {}", replies.len()))?;
    ensure(replies[0]["ok"] == json!(false) && replies[0].pointer("/error_detail/code").and_then(Value::as_str) == Some("unauthorized"), "bad_tok")?;
    ensure(
        replies[1]["ok"] == json!(true) && replies[1].pointer("/result/menus").and_then(Value::as_array).is_some_and(|a| !a.is_empty()),
        "inspect",
    )?;
    ensure(replies[2]["ok"] == json!(true), "ping")?;
    let mut clean_app = UiApp::new();
    let bad = call_control(
        &mut clean_app,
        &json!({ "id": "bad-dim", "method": "ui.inspect", "params": { "metrics": { "width_pt": 64, "height_pt": 64 } } }),
    )?;
    ensure(bad["ok"] == json!(false), format!("expected out-of-bounds reject: {bad}"))?;
    let batch = call_control(
        &mut clean_app,
        &json!({ "id": "batch-inspect", "method": "command.batch", "params": { "atomic": true, "commands": [{ "command": "ui.inspect", "params": { "metrics": { "width_pt": 1024, "height_pt": 640 } } }] } }),
    )?;
    ensure(batch["ok"] == json!(true), format!("batch ui.inspect failed: {batch}"))
}

#[test]
fn fa_sec13_04_copy_methods_report_respects_human_path_stub_and_errors() -> TestRes {
    let (mut app, _, rs_id) = build_sec13_result_app(ResultStatus::UpToDate)?;
    let stub = Arc::new(StubPlatformClipboardAdapter::new());
    app.set_clipboard_adapter(stub.clone());
    app.set_human_path_only(true);
    let skip = call_control(
        &mut app,
        &json!({ "id": "m1", "method": "ui.result.copyMethodsReport", "params": { "result_sheet_id": rs_id.as_str(), "skip_os_clipboard": true } }),
    )?;
    ensure(skip["ok"] == json!(true) && stub.captured_texts().is_empty(), format!("skip_os_clipboard wrote stub: {skip}"))?;
    let copy =
        call_control(&mut app, &json!({ "id": "m2", "method": "ui.result.copyMethodsReport", "params": { "result_sheet_id": rs_id.as_str() } }))?;
    ensure(copy["ok"] == json!(true) && stub.captured_texts().len() == 1, format!("human_path copy failed: {copy}"))?;
    app.set_clipboard_adapter(Arc::new(FailingWriteClipboardAdapter));
    let err =
        call_control(&mut app, &json!({ "id": "m3", "method": "ui.result.copyMethodsReport", "params": { "result_sheet_id": rs_id.as_str() } }))?;
    ensure(err["ok"] == json!(false), format!("failing clipboard must error: {err}"))
}

#[test]
fn fa_sec13_05_workspace_nav_click_is_immutable_and_emits_sheet_select() -> TestRes {
    let mut doc = ProjectDocument::new("Nav Test").map_err(err_s)?;
    for (id, title) in [("ds-1", "First"), ("ds-2", "Second")] {
        let xy = XyTable::new(SubcolumnMode::Single, 1, 2).map_err(err_s)?;
        doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Xy(xy)).map_err(err_s)?).map_err(err_s)?;
    }
    doc.active_sheet_id = Some(SheetId::from("ds-1"));
    let mut nav = WorkspaceNavState::default();
    nav.click_navigator_entry(&doc, &SheetId::from("ds-2")).map_err(err_s)?;
    nav.click_family_entry(&doc, &SheetId::from("ds-1"), false).map_err(err_s)?;
    ensure(nav.click_navigator_entry(&doc, &SheetId::from("missing-sheet")).is_err(), "nonexistent sheet must fail")?;
    ensure(doc.active_sheet_id.as_ref().map(SheetId::as_str) == Some("ds-1"), "doc mutated directly")?;
    let intents = std::mem::take(&mut nav.pending_intents);
    ensure(intents.len() == 2 && intents.iter().all(|i| i.command_id == "sheet.select"), format!("bad intents: {intents:?}"))
}

#[test]
fn fa_sec13_06_multiline_modal_enter_inserts_newline_and_cmd_enter_submits() -> TestRes {
    let (mut app, ds_id, _) = seed_xy_data_and_graph_app("ds-xy", "gs-xy")?;
    let __doc_snap = app.document().clone();
    app.canvas_dialogs.open_checkpoints(&__doc_snap);
    app.focus_widget_id = Some("checkpoints.note".into());
    text_input(&mut app, "Line 1")?;
    ensure(
        key_down(&mut app, "Enter", KeyModifiers::default())?.handled && app.canvas_dialogs.active_dialog == ActiveDialog::Checkpoints,
        "checkpoints Enter",
    )?;
    text_input(&mut app, "Line 2")?;
    ensure(app.canvas_dialogs.checkpoints.note_draft == "Line 1\nLine 2", "multiline note_draft")?;
    ensure(
        key_down(&mut app, "Enter", cmd_key())?.handled && app.document().checkpoints.last().map(|cp| cp.note.as_str()) == Some("Line 1\nLine 2"),
        "Cmd+Enter checkpoints",
    )?;
    app.canvas_dialogs.close_dialog();
    app.canvas_dialogs.open_exclude_with_reason(ds_id.clone(), vec![GridCellCoord::new(0, 0, 0)]);
    app.focus_widget_id = Some("exclude.note".into());
    text_input(&mut app, "Reason A")?;
    ensure(
        key_down(&mut app, "Enter", KeyModifiers::default())?.handled
            && matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }),
        "exclude Enter",
    )?;
    text_input(&mut app, "Reason B")?;
    ensure(app.canvas_dialogs.exclude_with_reason.note == "Reason A\nReason B", "exclude multiline")?;
    ensure(key_down(&mut app, "Enter", cmd_key())?.handled && app.canvas_dialogs.active_dialog == ActiveDialog::None, "Cmd+Enter exclude")?;
    ensure(app.document().data_sheet(&ds_id).and_then(|d| d.cell(CellCoord::new(0, 0, 0))).is_some_and(|c| c.excluded), "cell not excluded")?;
    app.canvas_dialogs.open_command_palette();
    app.focus_widget_id = Some("palette.query".into());
    text_input(&mut app, "ui.split.toggle")?;
    ensure(key_down(&mut app, "Enter", KeyModifiers::default())?.handled && app.canvas_dialogs.active_dialog == ActiveDialog::None, "palette Enter")
}

#[test]
fn fa_sec13_07_textbox_copy_cut_update_stub_clipboard_over_stale_text() -> TestRes {
    let mut app = UiApp::new();
    let stub = Arc::new(StubPlatformClipboardAdapter::new());
    stub.seed_text("stale_os_clipboard");
    app.set_clipboard_adapter(stub.clone());
    app.canvas_dialogs.open_command_palette();
    app.focus_widget_id = Some("palette.query".into());
    text_input(&mut app, "fresh_copy")?;
    key_down(&mut app, "a", cmd_key())?;
    ensure(key_down(&mut app, "c", cmd_key())?.handled && stub.last_text().as_deref() == Some("fresh_copy"), "Cmd+C failed")?;
    app.canvas_dialogs.close_dialog();
    let __doc_snap = app.document().clone();
    app.canvas_dialogs.open_checkpoints(&__doc_snap);
    app.focus_widget_id = Some("checkpoints.name".into());
    key_down(&mut app, "a", cmd_key())?;
    ensure(key_down(&mut app, "v", cmd_key())?.handled && app.canvas_dialogs.checkpoints.name_draft == "fresh_copy", "Cmd+V failed")?;
    key_down(&mut app, "a", cmd_key())?;
    ensure(key_down(&mut app, "x", cmd_key())?.handled && app.canvas_dialogs.checkpoints.name_draft.is_empty(), "Cmd+X failed")?;
    app.focus_widget_id = Some("checkpoints.note".into());
    key_down(&mut app, "v", cmd_key())?;
    ensure(app.canvas_dialogs.checkpoints.note_draft == "fresh_copy", "pasted cut text mismatch")
}

#[test]
fn fa_sec13_08_cmd_v_on_active_x_cell_pastes_x_and_spills_y() -> TestRes {
    let (mut app, ds_id, _) = seed_xy_data_and_graph_app("ds-xy", "gs-xy")?;
    let stub = Arc::new(StubPlatformClipboardAdapter::new());
    stub.seed_text("11.5\t110.0\n22.5\t220.0");
    app.set_clipboard_adapter(stub);
    app.focus_widget_id = Some("grid.cell".into());
    app.grid.select_x_cell_for_sheet(&ds_id, 0, 0);
    ensure(key_down(&mut app, "v", cmd_key())?.handled, "Cmd+V unhandled")?;
    let sheet = app.document().data_sheet(&ds_id).ok_or("missing ds")?;
    for (row, exp_x, exp_y) in [(0, 11.5, 110.0), (1, 22.5, 220.0)] {
        ensure(sheet.x_or_time_cell(row, 0).map(|c| &c.value) == Some(&CellValue::Number(exp_x)), format!("x[{row}] mismatch"))?;
        ensure(cell_number(sheet, row, 0) == Some(exp_y), format!("y[{row}] mismatch"))?;
    }
    Ok(())
}

fn open_sec13_09_dialog(app: &mut UiApp, name: &str, ds_id: &SheetId, gs_id: &SheetId) -> TestRes {
    let d = app.document().clone();
    match name {
        "FormatSelectedPoints" => _ = app.canvas_dialogs.open_format_selected_points(&d, gs_id, vec![(0, 0)]),
        "AnalyzeSheet:fit" | "AnalyzeSheet:transform" => {
            app.canvas_dialogs.open_analyze_dialog(&d, ds_id);
            app.canvas_dialogs.analyze.selected_entry_id = Some(if name.ends_with("fit") { "nonlinear_regression" } else { "transform_data" }.into());
        }
        "EditAnalysisParameters:fit" => _ = app.canvas_dialogs.open_edit_parameters(&d, &SheetId::from("res-fit")),
        "EditAnalysisParameters:transform" => _ = app.canvas_dialogs.open_edit_parameters(&d, &SheetId::from("res-tr")),
        "EditAnalysisParameters:glm" => _ = app.canvas_dialogs.open_edit_parameters(&d, &SheetId::from("res-glm")),
        "ImportReshape" => app.canvas_dialogs.open_import_reshape(),
        "CreateGraph" => _ = app.canvas_dialogs.open_create_graph(&d, Some(ds_id)),
        "RandomizeGroups" => app.canvas_dialogs.open_randomize_groups(&d),
        "RandomSampleRows" => _ = app.canvas_dialogs.open_random_sample_rows(&d, Some(ds_id)),
        "SimulateDistributions" => app.canvas_dialogs.open_simulate_distributions(),
        "ChangeDataAnalyzed" => _ = app.canvas_dialogs.open_change_data_analyzed(&d, &SheetId::from("res-fit")),
        "ConstantHookPicker" => app.canvas_dialogs.open_hook_picker(&d, ds_id, None),
        "ExcludeWithReason" => app.canvas_dialogs.open_exclude_with_reason(ds_id.clone(), vec![GridCellCoord::new(0, 0, 0)]),
        "CommandPalette" => app.canvas_dialogs.open_command_palette(),
        "Checkpoints" => app.canvas_dialogs.open_checkpoints(&d),
        "PowerWizard" => app.canvas_dialogs.open_power_wizard(),
        _ => return Err(format!("unknown dialog {name}")),
    }
    Ok(())
}

#[test]
fn fa_sec13_09_all_textbox_nodes_accept_typing_and_sync_including_info_notes() -> TestRes {
    let (mut app, ds_id, gs_id) = seed_xy_data_and_graph_app("ds-xy", "gs-xy")?;
    let mut doc = app.document().clone();
    let mut info = InfoSheet::new_preseeded("info-1", "Study Info").map_err(err_s)?;
    info.notes_markdown = "Initial".into();
    doc.add_info_sheet(info).map_err(err_s)?;
    let mi = MultivariateSpec::MultipleImputation { response_column: Some(0), predictor_columns: vec![1], imputations_m: 5, max_iters: 10, seed: 42 };
    for (id, kind) in [
        ("res-fit", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("hyperbolic")))),
        ("res-tr", math_spec(None, ErrorPropagationMode::default())),
        ("res-glm", glm_spec(0, vec![1], false)),
        ("res-mi", AnalysisKind::Multivariate(mi)),
    ] {
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(id, ds_id.as_str(), kind).map_err(err_s)?).map_err(err_s)?).map_err(err_s)?;
    }
    app = app_from(doc);
    app.sync_views();
    let dialogs = concat!(
        "FormatSelectedPoints AnalyzeSheet:fit AnalyzeSheet:transform EditAnalysisParameters:fit EditAnalysisParameters:transform ",
        "EditAnalysisParameters:glm ImportReshape CreateGraph RandomizeGroups RandomSampleRows SimulateDistributions ",
        "ChangeDataAnalyzed ConstantHookPicker ExcludeWithReason CommandPalette Checkpoints",
    );
    for name in dialogs.split_whitespace() {
        open_sec13_09_dialog(&mut app, name, &ds_id, &gs_id)?;
        let tree = inspect_ui_tree(&app, Some("dialog"), false);
        let text_ids: Vec<String> = tree.dialog.as_ref().map_or_default(|d| {
            d.controls.iter().filter(|n| n.role == "textbox" && !n.widget_id.ends_with(".val")).map(|n| n.widget_id.clone()).collect()
        });
        if text_ids.is_empty() {
            let empty_ok =
                matches!(name, "FormatSelectedPoints" | "RandomizeGroups" | "RandomSampleRows" | "SimulateDistributions" | "ChangeDataAnalyzed");
            ensure(empty_ok, format!("expected >= 1 textbox in {name}"))?;
        }
        for wid in &text_ids {
            app.focus_widget_id = Some(wid.clone());
            let out = text_input(&mut app, "1")?;
            ensure(out.handled && out.action != "text_input_ignored", format!("textbox `{wid}` in {name} ignored input: {out:?}"))?;
        }
        app.canvas_dialogs.close_dialog();
        clear_modal_text_buffers(&mut app);
    }
    type SyncCase = (&'static str, &'static str, bool, &'static str, fn(&UiApp) -> bool);
    let sync_cases: [SyncCase; 4] = [
        ("PowerWizard", "power.alpha", true, "0.01", |a| (a.canvas_dialogs.power_wizard.alpha - 0.01).abs() < 1e-9),
        ("EditAnalysisParameters:fit", "edit.custom_title", false, "RevisedTitle", |a| {
            a.canvas_dialogs.edit_params.draft.as_ref().and_then(|d| d.custom_title.as_deref()) == Some("RevisedTitle")
        }),
        ("AnalyzeSheet:fit", "analyze.fit.equation_id", true, "michaelis_menten", |a| a.canvas_dialogs.analyze.equation_id == "michaelis_menten"),
        ("FormatSelectedPoints", "format_points.color", true, "#224466", |a| a.canvas_dialogs.format_points.color.as_deref() == Some("#224466")),
    ];
    for (dlg, wid, select_all, val, ok) in sync_cases {
        open_sec13_09_dialog(&mut app, dlg, &ds_id, &gs_id)?;
        app.focus_widget_id = Some(wid.to_owned());
        if select_all {
            key_down(&mut app, "a", cmd_key())?;
        }
        text_input(&mut app, val)?;
        ensure(ok(&app), format!("{wid} did not sync `{val}`"))?;
        app.canvas_dialogs.close_dialog();
        clear_modal_text_buffers(&mut app);
    }
    select_s(&mut app, "info-1")?;
    app.focus_widget_id = Some("info.notes".into());
    text_input(&mut app, " note")?;
    // CB-1004: typing is buffered; the engine command is committed on blur / before the next command.
    ensure(
        app.document().info_sheet(&SheetId::from("info-1")).ok_or("missing info-1")?.notes_markdown == "Initial",
        "info.notes must not dispatch an engine command per keystroke",
    )?;
    app.focus_widget_id = None;
    select_s(&mut app, "info-1")?;
    ensure(app.document().info_sheet(&SheetId::from("info-1")).ok_or("missing info-1")?.notes_markdown == "Initial note", "info.notes sync failed")
}

#[test]
fn fa_sec13_10_tab_not_swallowed_when_formula_bar_active_but_unfocused() -> TestRes {
    let (mut app, _, _) = seed_xy_data_and_graph_app("ds-xy", "gs-xy")?;
    let doc = app.document().clone();
    app.grid.formula_bar.active = true;
    app.grid.formula_bar.set_input("=ME", None, &doc);
    app.focus_widget_id = Some("inspector.title".into());
    let unfocused = key_down(&mut app, "Tab", KeyModifiers::default())?;
    ensure(unfocused.action != "formula_bar.tab_complete" && app.grid.formula_bar.input == "=ME", format!("unfocused Tab: {unfocused:?}"))?;
    app.focus_widget_id = Some("formula_bar.input".into());
    let focused = key_down(&mut app, "Tab", KeyModifiers::default())?;
    ensure(focused.action == "formula_bar.tab_complete" && app.grid.formula_bar.input != "=ME", format!("focused Tab: {focused:?}"))
}

#[test]
fn fa_sec13_11_newcombe_wilson_enabled_for_reopened_2x2_contingency_with_odds_ratio() -> TestRes {
    let mut app = build_contingency_app(2, 2, "cont-1")?;
    ensure(app.canvas_dialogs.edit_params.contingency_odds_ratio_checked, "odds_ratio must init true on reopen")?;
    ensure(evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "edit.contingency.ci.newcombe_wilson").enabled, "NW enabled on reopen")?;
    for (enable_ratios, expect_enabled) in [(false, false), (true, true)] {
        app.canvas_dialogs.edit_params.contingency_odds_ratio_checked = enable_ratios;
        app.canvas_dialogs.edit_params.contingency_relative_risk_checked = enable_ratios;
        if let Some(spec) = &mut app.canvas_dialogs.edit_params.draft
            && let AnalysisKind::Contingency(cg) = &mut spec.kind
        {
            cg.compute_odds_and_risk_ratios = enable_ratios;
        }
        let pred = evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "edit.contingency.ci.newcombe_wilson");
        ensure(pred.enabled == expect_enabled, format!("after enable_ratios={enable_ratios}: {pred:?}"))?;
    }
    let app_3x2 = build_contingency_app(3, 2, "cont-3x2")?;
    ensure(!evaluate_dialog_widget(&app_3x2.canvas_dialogs, app_3x2.document(), "edit.contingency.ci.newcombe_wilson").enabled, "3x2 must disable NW")
}

#[test]
fn fa_sec13_12_format_points_brushed_fallback_and_factorial_residual_covariance() -> TestRes {
    let (mut app, ds_id, gs_id) = seed_xy_data_and_graph_app("ds-xy", "gs-xy")?;
    let __doc_snap = app.document().clone();
    app.canvas_dialogs.open_format_selected_points(&__doc_snap, &gs_id, Vec::new());
    app.brushed_points = vec![SourceCellId { sheet_id: ds_id.clone(), row: 0, col: 0, subcol: 0 }];
    app.canvas_dialogs.format_points.color = Some("#112233".into());
    let ok_pred = evaluate_dialog_button_for_app(&app, "ok").ok_or("missing ok predicate")?;
    let ok_node = inspect_ui_tree(&app, Some("dialog"), false).find_widget("dialog.button.ok").ok_or("missing dialog.button.ok")?;
    ensure(ok_pred.enabled && ok_node.enabled, "brushed_points fallback must enable ok")?;
    app.brushed_points.clear();
    app.brushed_cell = None;
    ensure(!evaluate_dialog_button_for_app(&app, "ok").ok_or("missing ok")?.enabled, "ok must disable without points")?;
    app.canvas_dialogs.close_dialog();
    let __doc_snap = app.document().clone();
    app.canvas_dialogs.open_analyze_dialog(&__doc_snap, &ds_id);
    app.canvas_dialogs.analyze.selected_entry_id = Some("two_way_anova".into());
    app.canvas_dialogs.analyze.factorial_three_way = true;
    let res_node = inspect_ui_tree(&app, Some("dialog"), false).find_widget("analyze.factorial.residual_covariance").ok_or("missing res_cov")?;
    let res_pred = evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "analyze.factorial.residual_covariance");
    ensure(!res_node.enabled && !res_pred.enabled, "residual_covariance must disable under three_way=true")
}

#[test]
fn fa_sec13_13_duplicate_choice_reflects_live_view_shard_state() -> TestRes {
    let (mut app, ds_id, _) = seed_xy_data_and_graph_app("ds-xy", "gs-xy")?;
    let spec = AnalysisSpec::new("res-existing", ds_id.as_str(), AnalysisKind::OneWayAnova(Default::default())).map_err(err_s)?;
    let mut doc = app.document().clone();
    doc.add_result_sheet(ResultSheet::new(spec).map_err(err_s)?).map_err(err_s)?;
    app = app_from(doc);
    app.canvas_dialogs.active_dialog = ActiveDialog::DuplicateAnalysisPrompt {
        source_sheet_id: ds_id,
        existing_result_ids: vec![SheetId::from("res-existing")],
        pending_entry_id: "one_way_anova".into(),
    };
    ensure(
        inspect_ui_tree(&app, Some("dialog"), false).find_widget("duplicate.choice").and_then(|n| n.value) == Some(json!("create_new")),
        "initial choice",
    )?;
    app.canvas_dialogs.analyze.duplicate_choice = DuplicateChoice::ModifyExisting;
    ensure(
        inspect_ui_tree(&app, Some("dialog"), false).find_widget("duplicate.choice").and_then(|n| n.value) == Some(json!("modify_existing")),
        "updated choice",
    )
}

#[test]
fn fa_sec13_14_x_plus_y_spill_paste_rolls_back_atomically_on_invalid_x() -> TestRes {
    let (mut app, ds_id, _) = seed_xy_data_and_graph_app("ds-xy", "gs-xy")?;
    let (before_doc, before_undo, before_seq) = (app.document().clone(), app.session().undo_depth(), app.mutation_seq());
    let stub = Arc::new(StubPlatformClipboardAdapter::new());
    stub.seed_text("11.0\t999.0\n22.0");
    app.set_clipboard_adapter(stub);
    app.focus_widget_id = Some("grid.cell".into());
    app.grid.select_x_cell_for_sheet(&ds_id, 3, 0);
    ensure(key_down(&mut app, "v", cmd_key()).is_err(), "out-of-bounds X row paste must fail")?;
    ensure(app.document() == &before_doc, format!("Y partially mutated: {:?}", app.document().data_sheet(&ds_id)))?;
    ensure(app.session().undo_depth() == before_undo && app.mutation_seq() == before_seq, "session state drifted after rollback")
}

// ===========================================================================
// Section 7: P6 SEC-15 Regressions (audit_p6_sec15)
// ===========================================================================

fn set_buffer(app: &mut UiApp, wid: &str, value: &str) {
    app.interaction.text_field_buffers.insert(wid.to_owned(), TextFieldEditState::new(value.to_owned(), false));
}

fn commit_single(app: &mut UiApp, intent: UiIntent) {
    let mut intents = PendingUiIntents::new();
    intents.push(intent);
    let _ = intents.commit_all_if_settled(app, false);
}

#[test]
fn fa_sec15_01_shift_arrow_and_delete_uncapped_past_4096_rows() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "big-col", "kind": "column", "cols": 1, "rows": 5000 }))?;
    exec(
        &mut app,
        "table.setCells",
        json!({ "sheet_id": "big-col", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 4096, "col": 0, "value": 20.0 }, { "row": 4999, "col": 0, "value": 30.0 }] }),
    )?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "big-col" }))?;
    let big_id = SheetId::new("big-col");
    app.grid.select_single_for_sheet(&big_id, GridCellCoord::new(0, 0, 0));
    let shift_jump = KeyModifiers { shift: true, meta: true, ..Default::default() };
    assert!(handle_grid_key_down(&mut app, "ArrowDown", shift_jump)?.handled);
    assert!(handle_grid_key_down(&mut app, "ArrowDown", shift_jump)?.handled);
    assert!(app.grid.selected_coords_for_sheet(&big_id).is_empty());
    assert_eq!(app.grid.tool.selection_bounds(), Some((GridCellCoord::new(0, 0, 0), GridCellCoord::new(4999, 0, 0))));
    let sheet = ds(&app, "big-col")?;
    assert!(app.grid.is_cell_selected(sheet, GridCellCoord::new(4096, 0, 0)) && app.grid.is_cell_selected(sheet, GridCellCoord::new(4999, 0, 0)));
    let del = handle_grid_key_down(&mut app, "Delete", KeyModifiers::default())?;
    assert!(del.handled && del.command_id.as_deref() == Some("table.clearCells"));
    let ds_after = ds(&app, "big-col")?;
    for row in [0usize, 4096, 4999] {
        assert!(ds_after.cell(CellCoord::new(row, 0, 0)).is_some_and(Cell::is_empty), "row {row} not cleared");
    }
    Ok(())
}

#[test]
fn fa_sec15_02_empty_selection_and_discontiguous_clear_copy_cut() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "d2", "kind": "column", "cols": 2, "rows": 3 }))?;
    exec(&mut app, "table.paste", json!({ "sheet_id": "d2", "start_row": 0, "start_col": 0, "text": "1\t2\n3\t4\n5\t6" }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "d2" }))?;
    app.grid.clear_selection();
    assert_eq!(handle_grid_key_down(&mut app, "Delete", KeyModifiers::default())?.action, "grid_core.clear_selection_empty");
    assert_eq!(cell_number(ds(&app, "d2")?, 0, 0), Some(1.0));
    let select_discontig = |a: &mut UiApp| -> TestRes {
        a.grid.select_single_for_sheet(&SheetId::new("d2"), GridCellCoord::new(0, 0, 0));
        let ds_ref = ds(a, "d2")?.clone();
        a.grid.toggle_cmd_selection(&ds_ref, GridCellCoord::new(2, 1, 0));
        Ok(())
    };
    select_discontig(&mut app)?;
    commit_single(&mut app, UiIntent::GridCopySelection);
    let copied = app.interaction.last_clipboard_text.as_deref().ok_or("missing copied text")?;
    assert!(copied.contains('1') && copied.contains('6') && !copied.contains('3') && !copied.contains('4'), "got `{copied}`");
    handle_grid_key_down(&mut app, "Delete", KeyModifiers::default())?;
    let ds_c = ds(&app, "d2")?;
    assert!(ds_c.cell(CellCoord::new(0, 0, 0)).is_some_and(Cell::is_empty) && ds_c.cell(CellCoord::new(2, 1, 0)).is_some_and(Cell::is_empty));
    for (r, c, v) in [(0, 1, 2.0), (1, 0, 3.0), (1, 1, 4.0), (2, 0, 5.0)] {
        assert_eq!(cell_number(ds_c, r, c), Some(v));
    }
    exec(
        &mut app,
        "table.setCells",
        json!({ "sheet_id": "d2", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 2, "col": 1, "value": 6.0 }] }),
    )?;
    select_discontig(&mut app)?;
    commit_single(&mut app, UiIntent::GridCutSelection);
    let ds_cut = ds(&app, "d2")?;
    assert!(ds_cut.cell(CellCoord::new(0, 0, 0)).is_some_and(Cell::is_empty) && ds_cut.cell(CellCoord::new(2, 1, 0)).is_some_and(Cell::is_empty));
    assert_eq!(cell_number(ds_cut, 1, 0), Some(3.0));
    Ok(())
}

#[test]
fn cutting_and_pasting_an_x_cell_preserves_its_exclusion() -> TestRes {
    let (mut app, sheet_id) = seed_xy_app(&[12.5, 2.0], &[10.0, 20.0]);
    app.set_locale("de");
    app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::new()));
    exec(&mut app, "table.excludeCells", json!({ "sheet_id": sheet_id, "target": "x", "row": 0, "subcol": 0, "excluded": true }))?;
    app.grid.select_x_cell_for_sheet(&sheet_id, 0, 0);

    commit_single(&mut app, UiIntent::GridCutSelection);
    assert_eq!(app.interaction.last_clipboard_text.as_deref(), Some("12,5*"));
    assert!(app.document().data_sheet(&sheet_id).and_then(|sheet| sheet.x_or_time_cell(0, 0)).is_some_and(Cell::is_empty));
    app.grid.select_x_cell_for_sheet(&sheet_id, 1, 0);
    commit_single(&mut app, UiIntent::GridPasteFromClipboard { start_coord: None });
    let moved = app.document().data_sheet(&sheet_id).and_then(|sheet| sheet.x_or_time_cell(1, 0)).ok_or("pasted X cell")?;
    assert_eq!(moved.value.finite_f64(), Some(12.5));
    assert!(moved.excluded);
    Ok(())
}

#[test]
fn fa_sec15_03_import_paste_row_titles_new_and_existing_sheet() -> TestRes {
    let mut app = UiApp::new();
    app.grid.import_reshape.tidy_delimiter = '\t';
    app.grid.import_reshape.target_kind = TableKind::Column;
    app.grid.import_reshape.title = "Assay With Row Titles".into();
    app.grid.import.origin_kind = ImportOriginKind::Clipboard;
    app.grid.import.header_rows = 1;
    app.grid.import.has_row_titles = true;
    app.grid.import.target_existing_sheet = false;
    set_buffer(&mut app, "import_paste.input.csv", "RowLabel\tDose\tResponse\nR1\t10\t100\nR2\t20\t200");
    let new_sid = commit_import_paste_dialog(&mut app)?["sheet_id"].as_str().ok_or("missing sheet_id")?.to_owned();
    let col_new = col_tbl(&app, &new_sid)?;
    assert_eq!((col_new.data_sets.len(), col_new.data_sets[0].title.as_str(), col_new.data_sets[1].title.as_str()), (2, "Dose", "Response"));
    assert_eq!(col_new.row_titles, vec!["R1", "R2"]);
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "dst-col", "kind": "column", "cols": 2, "rows": 4 }))?;
    app.grid.import.target_existing_sheet = true;
    app.grid.import.target_sheet_id = Some(SheetId::new("dst-col"));
    app.grid.import.placement.anchor.row = 1;
    app.grid.import.placement.mode = PlacementMode::Overwrite;
    commit_import_paste_dialog(&mut app)?;
    let dst_ds = ds(&app, "dst-col")?;
    let col_dst = col_tbl(&app, "dst-col")?;
    assert_eq!((cell_number(dst_ds, 1, 0), cell_number(dst_ds, 2, 1)), (Some(10.0), Some(200.0)));
    assert_eq!((col_dst.row_titles.get(1).map(String::as_str), col_dst.row_titles.get(2).map(String::as_str)), (Some("R1"), Some("R2")));
    Ok(())
}

fn run_tidy_pivot(csv: &str, group_col: &str, value_col: &str, has_header: bool, parse_asterisk: bool) -> Result<(UiApp, String), String> {
    let mut app = UiApp::new();
    app.grid.import_reshape.mode = ImportReshapeMode::TidyLongPivot;
    app.grid.import_reshape.tidy_delimiter = ',';
    app.grid.import_reshape.target_kind = TableKind::Column;
    app.grid.import_reshape.group_col = group_col.to_owned();
    app.grid.import_reshape.value_col = value_col.to_owned();
    app.grid.import_reshape.tidy_csv = csv.to_owned();
    app.grid.import.origin_kind = ImportOriginKind::Reshape;
    app.grid.import.header_rows = usize::from(has_header);
    app.grid.import.filter.parse_asterisk_exclusions = parse_asterisk;
    set_buffer(&mut app, "import_paste.input.csv", csv);
    set_buffer(&mut app, "import_paste.input.group_col", group_col);
    set_buffer(&mut app, "import_paste.input.value_col", value_col);
    let sid = commit_import_paste_dialog(&mut app)?["sheet_id"].as_str().ok_or("missing sheet_id")?.to_owned();
    Ok((app, sid))
}

#[test]
fn fa_sec15_04_external_csv_path_non_live_and_tidy_pivot_flags() -> TestRes {
    let dir = temp_dir("ext-csv")?;
    let csv_file = dir.path().join("sample.csv");
    fs::write(&csv_file, "Ctrl,Tx\n1.5,2.5\n3.5,4.5\n").map_err(err_s)?;
    let mut app = UiApp::new();
    app.session_mut().set_path_policy(ExternalPathPolicy::Workdir(WorkdirGuard::new(dir.path()).map_err(err_s)?));
    app.grid.import_reshape.tidy_delimiter = ',';
    app.grid.import_reshape.target_kind = TableKind::Column;
    app.grid.import.origin_kind = ImportOriginKind::ExternalDelimitedFile;
    app.grid.import.is_live_link = false;
    app.grid.import.target_existing_sheet = false;
    set_buffer(&mut app, "import_paste.input.path", &csv_file.to_string_lossy());
    let ext_sid = commit_import_paste_dialog(&mut app)?["sheet_id"].as_str().ok_or("missing sheet_id")?.to_owned();
    let ext_ds = ds(&app, &ext_sid)?;
    assert!(ext_ds.linked_regions.is_empty());
    assert_eq!((cell_number(ext_ds, 0, 0), cell_number(ext_ds, 1, 1)), (Some(1.5), Some(4.5)));
    let (app2, hdr_sid) = run_tidy_pivot("Ctrl,10\nTx,20", "A", "B", false, true)?;
    let hdr_ds = ds(&app2, &hdr_sid)?;
    assert_eq!((col_tbl(&app2, &hdr_sid)?.data_sets.len(), cell_number(hdr_ds, 0, 0), cell_number(hdr_ds, 0, 1)), (2, Some(10.0), Some(20.0)));
    let (app3, star_sid) = run_tidy_pivot("Group,Value\nCtrl,12.5*\nTx,20", "Group", "Value", true, false)?;
    let star_cell = ds(&app3, &star_sid)?.cell(CellCoord::new(0, 0, 0)).ok_or("missing (0,0)")?;
    assert!(!star_cell.excluded && star_cell.value == CellValue::Text(String::from("12.5*")));
    Ok(())
}

#[test]
fn fa_sec15_06_graph_type_apply_preserves_option_summary_and_error_bars() -> TestRes {
    let mut app = UiApp::new();
    let created = exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "grp-1", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 3, "auto_graph": true }),
    )?;
    let g_sid = SheetId::try_new(
        created.payload["auto_graph_sheet_id"]
            .as_str()
            .or_else(|| app.document().graph_sheets.first().map(|g| g.id.as_str()))
            .ok_or("missing graph")?,
    )
    .map_err(err_s)?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": g_sid.as_str() }))?;
    let doc = app.document().clone();
    app.canvas_dialogs.change_graph_type.open_for_graph(doc.graph_sheet(&g_sid).ok_or("missing graph")?, &doc);
    app.canvas_dialogs.change_graph_type.selected_option_id = "grouped.interleaved".into();
    app.canvas_dialogs.change_graph_type.summary_measure = SummaryMeasure::Median;
    app.canvas_dialogs.change_graph_type.error_bar_metric = ErrorBarMetric::ConfidenceInterval95;
    for intent in app.canvas_dialogs.change_graph_type.commit_intents(&doc) {
        exec(&mut app, &intent.command_id, intent.params)?;
    }
    let gs = app.document().graph_sheet(&g_sid).ok_or("missing graph")?;
    let first = gs.spec.series.first().ok_or("missing series[0]")?;
    assert!(
        gs.spec.grouped_arrangement == GroupedArrangement::Interleaved
            && matches!(&first.gdo, GraphicalDataObject::BarWithReplicates { summary: SummaryMeasure::Median, .. })
            && first.y_error_bars.as_ref().map(|eb| eb.metric) == Some(ErrorBarMetric::ConfidenceInterval95)
    );
    app.canvas_dialogs.change_graph_type.selected_option_id = "grouped.stacked".into();
    let doc2 = app.document().clone();
    for intent in app.canvas_dialogs.change_graph_type.commit_intents(&doc2) {
        exec(&mut app, &intent.command_id, intent.params)?;
    }
    let gs2 = app.document().graph_sheet(&g_sid).ok_or("missing graph")?;
    assert!(gs2.spec.grouped_arrangement == GroupedArrangement::Stacked && gs2.spec.series.first().is_some_and(|s| s.y_error_bars.is_none()));
    Ok(())
}

#[test]
fn fa_sec15_07_command_palette_run_dispatches_ui_commands() -> TestRes {
    let mut app = UiApp::new();
    let initial = app.nav.gallery.open;
    app.canvas_dialogs.open_command_palette();
    gui(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "palette.query" }))?;
    gui(&mut app, "ui.type_text", json!({ "text": "> ui.gallery.toggle" }))?;
    gui(&mut app, "ui.press_key", json!({ "key": "Enter" }))?;
    assert_eq!(app.nav.gallery.open, !initial);
    Ok(())
}

#[test]
fn fa_sec15_10_unlink_region_detaches_only_target_region() -> TestRes {
    let mut app = UiApp::new();
    for (sid, v0, v1) in [("src-a", 1.0, 2.0), ("src-b", 3.0, 4.0)] {
        exec(&mut app, "sheet.createData", json!({ "sheet_id": sid, "kind": "column", "cols": 1, "rows": 2 }))?;
        exec(
            &mut app,
            "table.setCells",
            json!({ "sheet_id": sid, "edits": [{ "row": 0, "col": 0, "value": v0 }, { "row": 1, "col": 0, "value": v1 }] }),
        )?;
    }
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "dst", "kind": "column", "cols": 2, "rows": 2 }))?;
    for (col, src) in [(0, "src-a"), (1, "src-b")] {
        exec(&mut app, "table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": src, "anchor": { "row": 0, "col": col } }))?;
    }
    exec(&mut app, "sheet.select", json!({ "sheet_id": "dst" }))?;
    let region_ids: Vec<String> = ds(&app, "dst")?.linked_regions.iter().map(|r| r.id.clone()).collect();
    assert_eq!(region_ids.len(), 2);
    let err = app
        .execute_command("table.clearCells", json!({ "sheet_id": "dst", "row": 0, "col": 0, "unlink": true, "region_id": "no-such-link" }))
        .err()
        .ok_or("unknown region_id must fail")?;
    assert_eq!(err.code, ErrorCode::NotFound);
    let dst_before = ds(&app, "dst")?;
    assert_eq!((dst_before.linked_regions.len(), cell_number(dst_before, 0, 0)), (2, Some(1.0)));
    exec(&mut app, "table.clearCells", json!({ "sheet_id": "dst", "row": 0, "col": 0, "unlink": true, "region_id": region_ids[0] }))?;
    let dst_mid = ds(&app, "dst")?;
    assert_eq!((dst_mid.linked_regions.len(), dst_mid.linked_regions[0].id.as_str()), (1, region_ids[1].as_str()));
    Ok(())
}

#[test]
fn fa_sec15_13_results_copy_bound_tab() -> TestRes {
    let mut doc = ProjectDocument::default();
    let sheet = DataSheet::new("d1", "Groups", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).map_err(err_s)?))
        .map_err(err_s)?;
    doc.add_data_sheet(sheet).map_err(err_s)?;
    let mut rspec = AnalysisSpec::new("ANOVA", SheetId::from("d1"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).map_err(err_s)?;
    rspec.id = SheetId::from("res-tabs");
    let mut rs = ResultSheet::new(rspec).map_err(err_s)?;
    rs.tabs = vec![
        make_result_tab("tab-0", "Summary", ResultTabKind::MainSummary, &["Mean"], &["G1"], vec![vec![ResultCell::Text("WRONG_TAB_0".into())]]),
        make_result_tab(
            "tab-1",
            "Details",
            ResultTabKind::AnovaTable,
            &["Stat", "Val"],
            &["R0", "R1"],
            vec![
                vec![ResultCell::Text("alpha".into()), ResultCell::Text("11".into())],
                vec![ResultCell::Text("beta".into()), ResultCell::Text("42".into())],
            ],
        ),
    ]
    .into();
    doc.add_result_sheet(rs).map_err(err_s)?;
    let mut app = app_from(doc);
    app.canvas_dialogs.result_view.active_tab_index = 0;
    let mut intents = PendingUiIntents::new();
    intents.push(UiIntent::SyncResultSelection { sheet_id: SheetId::from("res-tabs"), tab_index: 1, anchor: (1, 1), focus: (1, 1) });
    intents.push(UiIntent::CopyResultTable { sheet_id: SheetId::from("res-tabs"), force_full: false });
    assert!(intents.commit_all_if_settled(&mut app, false).results.iter().all(Result::is_ok));
    assert_eq!(app.interaction.last_clipboard_text.as_deref(), Some("42"));
    Ok(())
}

#[test]
fn fa_sec15_14_i18n_localization_quality_and_no_qol7_tag() {
    for &loc in &LOCALES[1..] {
        assert!(!tr(loc, "menu.file.import_reshape").contains("Tidy Long"), "{loc} retained Tidy Long");
        assert!(!tr(loc, "cmd.ui.result.applyRemediation").contains("QOL-7"), "{loc} leaked QOL-7");
    }
    for &loc in &["de", "es", "fr", "pt-BR", "it", "nl", "pl", "tr", "da"] {
        assert!(!tr(loc, "pw.section.sensitivity").contains("Alpha x Power"), "{loc} sensitivity");
        assert!(tr(loc, "pw.param.alpha").contains('α') && tr(loc, "pw.param.target_power").contains("1 - β"), "{loc} symbols");
        let title = tr(loc, "pw.plot.title");
        if loc == "da" {
            assert!(!title.contains("Power") && !title.contains("Sample Size"), "{loc} plot.title: `{title}`");
        } else {
            assert!(!title.contains("vs.") && !title.contains(" vs "), "{loc} plot.title: `{title}`");
        }
    }
    for &loc in &["de", "es", "fr", "pt-BR", "it", "pl", "da"] {
        let note = tr(loc, "import_paste.notes.record_info");
        assert!(!note.contains("Info-Blatt") && !note.split_whitespace().any(|w| w == "Info"), "{loc} record_info: `{note}`");
    }
}

#[test]
fn fa_sec15_15_i18n_dead_scaffolding_removed() {
    assert!(catalog_len() == all_keys().count() && catalog_len() > 0 && missing_translations().is_empty());
    assert!(all_keys().all(|k| !k.starts_with("w6.cjk_rtl.")));
    for key in [
        "w6.view.btn.create",
        "w6.view.status.ready",
        "w6.view.shell.filter_template",
        "w6.view.modal.result_viewer",
        "w6.view.results.status_pending",
    ] {
        assert!(!tr("de", key).is_empty(), "live key `{key}` missing");
    }
}

// ===========================================================================
// Section 8: Beta Desktop Gaps (r10_23_beta_desktop_gaps)
// ===========================================================================

fn build_inline_edit_workspace() -> Result<UiApp, String> {
    let mut doc = ProjectDocument::new("R10.23 Inline Edit & Paste").map_err(err_s)?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 6).map_err(err_s)?;
    xy.data_sets[0].title = "Vehicle".into();
    xy.data_sets[1].title = "Drug".into();
    xy.row_titles[0] = "Baseline".into();
    xy.set_x_cell(0, Cell::number(1.0)).map_err(err_s)?;
    xy.set_x_cell(1, Cell::number(2.0)).map_err(err_s)?;
    xy.data_sets[0].cells[0][0] = Cell::number(10.0);
    xy.data_sets[1].cells[0][0] = Cell::number(20.0);
    doc.add_data_sheet(DataSheet::new("xy-1", "Dose Response", TableArchetype::Xy(xy)).map_err(err_s)?).map_err(err_s)?;
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).map_err(err_s)?;
    doc.add_data_sheet(DataSheet::new("col-2", "Secondary Cohort", TableArchetype::Column(col)).map_err(err_s)?).map_err(err_s)?;
    doc.select_in_navigator(&SheetId::from("xy-1")).map_err(err_s)?;
    Ok(new_shell_app(doc))
}

#[test]
fn r10_23_inline_edit_grid_x_row_header_sheet_title_escape_and_cmd_v_paste() -> TestRes {
    let mut app = build_inline_edit_workspace()?;
    let clip_stub = Arc::new(StubPlatformClipboardAdapter::new());
    app.set_clipboard_adapter(clip_stub.clone());
    let mut h = EguiWfHarness::from_app(app, default_viewport());
    let initial_png = h.screenshot_png(ScreenshotRegionTarget::FullWindow)?;
    h.dbl_click_widget("grid.xcell.0.0")?;
    replace_focused_text(&mut h.driver, "7.5")?;
    let x_live = h.driver.frame_meta().entries.iter().rfind(|e| e.widget_id == "grid.xcell.0.0").ok_or("missing live grid.xcell.0.0")?;
    assert_eq!((x_live.role.as_str(), x_live.value.as_ref().and_then(|v| v.as_str())), ("textbox", Some("7.5")));
    h.driver.press_key("Enter", KeyModifiers::default())?;
    assert_eq!(ds(h.app(), "xy-1")?.x_or_time_cell(0, 0).and_then(Cell::active_number), Some(7.5));
    assert_ne!(h.screenshot_png(ScreenshotRegionTarget::FullWindow)?, initial_png);
    h.dbl_click_widget("grid.row_title.0")?;
    h.driver.type_text("TempCancel")?;
    h.driver.press_key("Escape", KeyModifiers::default())?;
    assert_eq!(xy_tbl(h.app(), "xy-1")?.row_titles.first().map(String::as_str), Some("Baseline"));
    h.type_replace_cell("grid.row_title.0", "Stimulated")?;
    assert_eq!(xy_tbl(h.app(), "xy-1")?.row_titles.first().map(String::as_str), Some("Stimulated"));
    h.click("nav.sheet.xy-1")?;
    h.driver.press_egui_key(Key::F2, Modifiers::NONE);
    assert_widgets(&h.driver, &["nav.rename_input"])?;
    h.driver.type_text(" Draft")?;
    h.driver.press_key("Escape", KeyModifiers::default())?;
    assert_eq!(ds(h.app(), "xy-1")?.title, "Dose Response");
    h.click("nav.sheet.xy-1")?;
    h.driver.press_egui_key(Key::F2, Modifiers::NONE);
    replace_focused_text(&mut h.driver, "Assay B")?;
    h.driver.press_key("Enter", KeyModifiers::default())?;
    assert_eq!(ds(h.app(), "xy-1")?.title, "Assay B");
    clip_stub.seed_text("101.5\t202.5\n303.5\t404.5");
    h.click("grid.cell.1.0.0")?;
    h.driver.press_egui_key(Key::V, Modifiers::COMMAND);
    let sheet = ds(h.app(), "xy-1")?;
    for (r, c, exp) in [(1, 0, 101.5), (1, 1, 202.5), (2, 0, 303.5), (2, 1, 404.5)] {
        assert_eq!(cell_number(sheet, r, c), Some(exp));
    }
    clip_stub.seed_text("555.25");
    h.click("grid.cell.4.0.0")?;
    let before_ctrl_v = cell_number(ds(h.app(), "xy-1")?, 4, 0);
    h.driver.press_key("v", KeyModifiers { ctrl: true, ..Default::default() })?;
    if cfg!(target_os = "macos") {
        // On macOS Cmd is the only primary modifier; Ctrl+V must not paste.
        assert_eq!(cell_number(ds(h.app(), "xy-1")?, 4, 0), before_ctrl_v);
        h.driver.press_egui_key(Key::V, Modifiers::COMMAND);
    }
    assert_eq!(cell_number(ds(h.app(), "xy-1")?, 4, 0), Some(555.25));
    clip_stub.seed_text("88");
    h.dbl_click_widget("grid.cell.5.0.0")?;
    h.driver.dispatch_events(vec![Event::Paste("88".into())]);
    h.driver.press_key("Enter", KeyModifiers::default())?;
    assert_eq!(cell_number(ds(h.app(), "xy-1")?, 5, 0), Some(88.0));
    assert_zero_shortcut_compliance(&mut h)?;
    assert_input_to_paint_budget(&h, 50.0)
}

fn build_mv_cohort_app() -> Result<UiApp, String> {
    let mut doc = ProjectDocument::new("R10.23 MultipleVariables Data-Tab Picker").map_err(err_s)?;
    let cols = [
        ("PatientID", VariableRole::Label),
        ("Cohort", VariableRole::Categorical),
        ("Age", VariableRole::Continuous),
        ("Biomarker", VariableRole::Continuous),
        ("LogScore", VariableRole::Calculated),
    ];
    let sheet = build_mv_sheet("mv-1", "Patient Variables", &cols, 6, |mv| {
        mv.variables[4].source = VariableSource::Calculated { formula: "ln([Biomarker] + 1)".into() };
        for r in 0..6 {
            mv.variables[0].cells[r] = Cell::text(format!("P-0{r}"));
            mv.variables[1].cells[r] = Cell::text(if r < 3 { "Control" } else { "Treated" });
            mv.variables[2].cells[r] = Cell::number(32.0 + (r as f64) * 4.5);
            mv.variables[3].cells[r] = Cell::number(10.0 + (r as f64) * 3.0);
            mv.variables[4].cells[r] = Cell::number((11.0 + (r as f64) * 3.0).ln());
        }
    })?;
    doc.add_data_sheet(sheet).map_err(err_s)?;
    let spec = AnalysisSpec::new("res-glm", "mv-1", glm_spec(3, vec![1, 2], true)).map_err(err_s)?;
    doc.add_result_sheet(ResultSheet::new(spec).map_err(err_s)?).map_err(err_s)?;
    doc.select_in_navigator(&SheetId::from("mv-1")).map_err(err_s)?;
    Ok(new_shell_app(doc))
}

#[test]
fn r10_23_mv_data_tab_variable_picker_filter_badges_and_matrix_parity() -> TestRes {
    let mut h = EguiWfHarness::from_app(build_mv_cohort_app()?, default_viewport());
    assert_ws(&h.driver, "mv_formula.role_badge.0 mv_formula.role_badge.1 mv_formula.role_badge.2 mv_formula.role_badge.3 mv_formula.role_badge.4")?;
    h.click("toolbar.analyze")?;
    ensure(matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }), "AnalyzeSheet should open")?;
    assert_ws(
        &h.driver,
        "analyze.mv.filter.all analyze.mv.filter.continuous analyze.mv.filter.categorical analyze.mv.filter.label analyze.mv.filter.calculated",
    )?;
    assert_ws(&h.driver, "analyze.mv.var.0 analyze.mv.var.1 analyze.mv.var.2 analyze.mv.var.4")?;
    h.click("analyze.mv.filter.calculated")?;
    assert_eq!(h.app().canvas_dialogs.analyze.role_filter, VariableRoleFilter::CalculatedOnly);
    assert_widgets(&h.driver, &["analyze.mv.var.4"])?;
    ensure(!has_wid(&h.driver, "analyze.mv.var.1"), "Categorical col 1 must be filtered out")?;
    h_clicks(&mut h, &["analyze.mv.filter.all", "analyze.mv.var.2"])?;
    assert!(!h.app().canvas_dialogs.analyze.selected_data_sets.contains(&2));
    h.click("modal.cancel")?;
    h.select_nav_kind_filter("nav.chip.results")?;
    h.click("nav.sheet.res-glm")?;
    h.open_cmd_t()?;
    h.click("edit.tab.data")?;
    assert_widgets(&h.driver, &["edit.glm.resp.3", "edit.glm.pred.1", "edit.glm.pred.2"])?;
    h.click("edit.tab.experimental_design")?;
    assert_widgets(&h.driver, &["edit.glm.compute_vif"])?;
    for theme in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        h.app_mut().set_theme_mode(theme);
        for locale in ["en", "ar"] {
            assert_eq!(h.app_mut().set_locale(locale), locale);
            for scale in [1.0, 2.0, 3.0] {
                h.driver.set_viewport(ViewportMetrics::new(1280.0, 800.0, scale));
                h.assert_parity_and_layout(&format!("MV picker theme={theme:?} locale={locale} scale={scale}"))?;
            }
        }
    }
    assert_input_to_paint_budget(&h, 50.0)
}

fn build_multi_sheet_gallery_app() -> Result<UiApp, String> {
    let mut doc = ProjectDocument::new("R10.23 Portfolio Gallery & F6 Cycling").map_err(err_s)?;
    for i in 0..4 {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).map_err(err_s)?;
        for r in 0..4 {
            let v = f64::from((r + 1) as u32) * 10.0;
            (col.data_sets[0].cells[r][0], col.data_sets[1].cells[r][0]) = (Cell::number(v), Cell::number(v + 5.0));
        }
        doc.add_data_sheet(DataSheet::new(format!("ds-{i}"), format!("Dataset {i}"), TableArchetype::Column(col)).map_err(err_s)?).map_err(err_s)?;
    }
    for i in 0..2 {
        doc.add_info_sheet(InfoSheet::new_preseeded(format!("info-{i}"), format!("Protocol {i}")).map_err(err_s)?).map_err(err_s)?;
        let spec = AnalysisSpec::new(format!("res-{i}"), "ds-0", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).map_err(err_s)?;
        doc.add_result_sheet(ResultSheet::new(spec).map_err(err_s)?).map_err(err_s)?;
        let gid = add_init_graph(&mut doc, &SheetId::from("ds-0"), &format!("graph-{i}"), GraphKind::Column)?;
        if let Some(gs) = doc.graph_sheet_mut(&gid) {
            gs.title = format!("Graph {i}");
        }
        doc.add_layout_sheet(LayoutSheet::new(format!("layout-{i}"), format!("Figure Layout {i}"), LayoutSpec::default()).map_err(err_s)?)
            .map_err(err_s)?;
    }
    doc.select_in_navigator(&SheetId::from("ds-0")).map_err(err_s)?;
    let mut app = new_shell_app(doc);
    app.egui_views.trailing_collapsed_rail = false;
    Ok(app)
}

#[test]
fn r10_23_portfolio_gallery_f6_visible_pane_cycling_and_quick_stats_footer() -> TestRes {
    let mut h = EguiWfHarness::from_app(build_multi_sheet_gallery_app()?, ViewportMetrics::new(1280.0, 720.0, 1.0));
    ensure(!has_wid(&h.driver, "status.section.gallery"), "footer Gallery chip must be removed")?;
    h_clicks(&mut h, &["menu.view", "menu.ui.gallery.toggle"])?;
    assert!(h.app().nav.gallery.open);
    assert_ws(&h.driver, "gallery.close gallery.filter")?;
    h_clicks(&mut h, &["gallery.filter", "gallery.filter.graphs"])?;
    assert_eq!(h.app().nav.gallery.filter_folder, Some(SheetFolderKind::Graphs));
    assert_widgets(&h.driver, &["gallery.card.graph-0"])?;
    ensure(!has_wid(&h.driver, "gallery.card.layout-1"), "layout-1 must be filtered out")?;
    h_clicks(&mut h, &["gallery.filter", "gallery.filter.all"])?;
    let ds0_center = h.widget_center("gallery.card.ds-0")?;
    for _ in 0..4 {
        if has_wid(&h.driver, "gallery.card.layout-1") {
            break;
        }
        h.driver.wheel_at(ds0_center, egui::vec2(0.0, -180.0))?;
    }
    h.click("gallery.card.layout-1")?;
    assert!(!h.app().nav.gallery.open && h.app().document().active_sheet_id.as_ref().map(SheetId::as_str) == Some("layout-1"));
    h.select_sheet(&SheetId::from("ds-0"))?;
    h.app_mut().nav.active_pane = ActiveWorkspacePane::MainCanvasOrGrid;
    h.driver.run_settled();
    assert!(!h.app().family_open);
    for _ in 0..5 {
        h.driver.press_egui_key(Key::F6, Modifiers::NONE);
        ensure(h.app().nav.active_pane != ActiveWorkspacePane::FamilyStrip, "F6 must skip default-collapsed FamilyStrip")?;
    }
    h.driver.press_egui_key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(h.app().family_open);
    let visited: Vec<_> = (0..5)
        .map(|_| {
            h.driver.press_egui_key(Key::F6, Modifiers::NONE);
            h.app().nav.active_pane
        })
        .collect();
    for pane in [ActiveWorkspacePane::Inspector, ActiveWorkspacePane::Navigator, ActiveWorkspacePane::FamilyStrip] {
        ensure(visited.contains(&pane), format!("F6 must visit {pane:?}"))?;
    }
    h.driver.press_egui_key(Key::I, Modifiers::COMMAND | Modifiers::SHIFT);
    h.driver.press_egui_key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(!h.app().family_open);
    for _ in 0..5 {
        h.driver.press_egui_key(Key::F6, Modifiers::NONE);
        ensure(h.app().nav.active_pane != ActiveWorkspacePane::FamilyStrip, "F6 must skip hidden FamilyStrip")?;
    }
    let (c0, c3) = (h.widget_center("grid.cell.0.0.0")?, h.widget_center("grid.cell.3.0.0")?);
    h.driver.drag(c0, c3)?;
    let status_lbl = wid_label(&h.driver, "status.summary")?;
    for expected in ["N=4", "Mean=25", "Median=25", "SD=12.9", "SEM=6.45"] {
        ensure(status_lbl.contains(expected), format!("status.summary missing `{expected}` in `{status_lbl}`"))?;
    }
    h.assert_parity_and_layout("gallery/F6/footer")?;
    assert_input_to_paint_budget(&h, 50.0)
}

// ===========================================================================
// Section 9: Wave 7 Multiple Variables UI & Frozen Guard (r10_w7_mv_ui)
// ===========================================================================

const DEFAULT_MV_COLS: [(&str, VariableRole); 4] =
    [("SampleID", VariableRole::Label), ("Arm", VariableRole::Categorical), ("Score", VariableRole::Continuous), ("Size", VariableRole::Continuous)];

fn build_mv_cat_and_graph_app(col_order: [(&str, VariableRole); 4]) -> Result<UiApp, String> {
    let sheet = build_mv_sheet("mv-1", "Cohort MV", &col_order, 6, |mv| {
        for (c, (title, _)) in col_order.iter().enumerate() {
            mv.variables[c].cells = match *title {
                "SampleID" => ["S1", "S2", "S3", "S4", "S5", "S6"].iter().map(|s| Cell::text(*s)).collect(),
                "Arm" => ["Ctrl", "DrugA", "DrugB", "Ctrl", "DrugA", "DrugB"].iter().map(|s| Cell::text(*s)).collect(),
                "Score" => [10.0, 22.0, 34.0, 12.0, 24.0, 36.0].iter().map(|v| Cell::number(*v)).collect(),
                _ => [2.0, 4.0, 8.0, 3.0, 5.0, 9.0].iter().map(|v| Cell::number(*v)).collect(),
            };
        }
    })?;
    let mut doc = ProjectDocument::new("Wave 7 MV UI Study").map_err(err_s)?;
    doc.add_data_sheet(sheet).map_err(err_s)?;
    let mut app = new_shell_app(doc);
    exec(&mut app, "graph.create", json!({ "sheet_id": "gr-1", "data_sheet_id": "mv-1", "kind": "multiple_variables", "initialized": true }))?;
    select_s(&mut app, "mv-1")?;
    (app.nav.navigator_open, app.nav.inspector_open) = (true, true);
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    Ok(app)
}

#[test]
fn r10_8_b3_frozen_table_delete_and_backspace_blocked_human_path() -> TestRes {
    let (mut doc, id) = seed_xy_doc(
        "Frozen Guard Study",
        "ds-frozen",
        "Frozen XY",
        "X",
        &[1.0, 2.0, 3.0, 4.0],
        &[("Y1", &[10.0, 20.0, 30.0, 40.0]), ("Y2", &[20.0, 40.0, 60.0, 80.0])],
    )?;
    doc.data_sheet_mut(&id).ok_or("missing ds-frozen")?.frozen = true;
    let mut h = EguiWfHarness::from_app(new_shell_app(doc), default_viewport());
    h.driver.click_at(h.widget_center("grid.cell.0.0.0")?)?;
    h.driver.press_key("ArrowDown", KeyModifiers { shift: true, ..Default::default() })?;
    for key in ["Delete", "Backspace"] {
        h.driver.press_key(key, KeyModifiers::default())?;
    }
    h.driver.type_text("999")?;
    ensure(!h.app().inline_editor.active, "typing on frozen grid must not activate inline editor")?;
    for wid in ["grid.cell.0.0.0", "grid.xcell.0.0"] {
        h.dbl_click_widget(wid)?;
        ensure(!h.app().inline_editor.active, format!("double-click on frozen `{wid}` must not open editor"))?;
    }
    let sheet = h.app().document().data_sheet(&id).ok_or("missing ds-frozen")?;
    assert_eq!(
        (cell_number(sheet, 0, 0), cell_number(sheet, 1, 0), sheet.x_or_time_cell(0, 0).and_then(Cell::active_number)),
        (Some(10.0), Some(20.0), Some(1.0))
    );
    assert_zero_shortcut_compliance(&mut h)?;
    assert_input_to_paint_budget(&h, 50.0)?;
    h.assert_parity_and_layout("b3_frozen_table_guard")
}

#[test]
fn r10_8_b4_keyboard_stepwise_explicit_level_reorder_and_format_graph_mirror() -> TestRes {
    let mut h = EguiWfHarness::from_app(build_mv_cat_and_graph_app(DEFAULT_MV_COLS)?, ViewportMetrics::new(1440.0, 900.0, 1.0));
    h_clicks(&mut h, &["mv_formula.role_badge.1", "mv_formula.role_manage.1", "mv_formula.vars.col.1"])?;
    h.assert_parity_and_layout("b4_manage_vars_open")?;
    for (select_wid, action_wid, expected) in [
        (Some("mv_formula.vars.level.2"), "mv_formula.vars.move_up", ["Ctrl", "DrugB", "DrugA"]),
        (None, "mv_formula.vars.move_top", ["DrugB", "Ctrl", "DrugA"]),
        (None, "mv_formula.vars.move_end", ["Ctrl", "DrugA", "DrugB"]),
        (Some("mv_formula.vars.level.0"), "mv_formula.vars.move_down", ["DrugA", "Ctrl", "DrugB"]),
    ] {
        if let Some(sel) = select_wid {
            h.click(sel)?;
        }
        h.click(action_wid)?;
        assert_eq!(
            mv_tbl(h.app(), "mv-1")?.variables[1].level_order.order,
            LevelOrderKind::Explicit(expected.into_iter().map(String::from).collect())
        );
    }
    h.click("mv_formula.vars.close")?;
    h.select_sheet(&SheetId::from("gr-1"))?;
    h_clicks(&mut h, &["inspector.graph.data.advanced_toggle"])?;
    h.assert_parity_and_layout("b4_graph_inspector_mv_advanced")?;
    h_clicks(&mut h, &["inspector.graph.mv.level_cycle", "inspector.graph.mv.level_top"])?;
    let enc = h.app().document().graph_sheet(&SheetId::from("gr-1")).and_then(|g| g.spec.multivariate.as_ref()).ok_or("gr-1 enc")?;
    assert_eq!(
        enc.x_level_order_override.as_ref().map(|s| &s.order),
        Some(&LevelOrderKind::Explicit(vec!["Ctrl".into(), "DrugA".into(), "DrugB".into()]))
    );
    h.driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    let enc2 = h.app().document().graph_sheet(&SheetId::from("gr-1")).and_then(|g| g.spec.multivariate.as_ref()).ok_or("gr-1")?;
    assert!(enc2.x_level_order_override.is_none());
    assert_zero_shortcut_compliance(&mut h)?;
    assert_input_to_paint_budget(&h, 50.0)
}

#[test]
fn r10_8_b5_calculated_variable_confirmation_only_validation() -> TestRes {
    let mut h = EguiWfHarness::from_app(build_mv_cat_and_graph_app(DEFAULT_MV_COLS)?, default_viewport());
    h.click("inspector.mv.col.2")?;
    let cols_before = mv_tbl(h.app(), "mv-1")?.variables.len();
    h.replace_textbox("inspector.mv.formula_input", "= [Score] +")?;
    let apply_bad = h.driver.frame_meta().find_by_widget_id("inspector.mv.apply_formula").ok_or("missing apply_formula")?.clone();
    ensure(!apply_bad.enabled, "invalid syntax must disable inspector.mv.apply_formula")?;
    let _ = h.driver.click_at(apply_bad.clipped_rect.center());
    assert_eq!(mv_tbl(h.app(), "mv-1")?.variables.len(), cols_before);
    exec(h.app_mut(), "table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "title": "DerivedScore", "formula": "= [Score] * 2" }))?;
    exec(h.app_mut(), "table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "title": "DoubleDerived", "formula": "= [DerivedScore] + 1" }))?;
    h.driver.run_settled();
    h.click("inspector.mv.col.4")?;
    h.replace_textbox("inspector.mv.formula_input", "= [DoubleDerived] + 5")?;
    let apply_cyc = h.driver.frame_meta().find_by_widget_id("inspector.mv.apply_formula").ok_or("missing apply on cycle")?.clone();
    ensure(!apply_cyc.enabled, "2-hop circular reference must disable inspector.mv.apply_formula")?;
    let _ = h.driver.click_at(apply_cyc.clipped_rect.center());
    h.replace_textbox("inspector.mv.formula_input", "= [Score] * 3")?;
    h.click("inspector.mv.apply_formula")?;
    assert_eq!(mv_tbl(h.app(), "mv-1")?.variables[4].cells[0].active_number(), Some(30.0));
    assert_zero_shortcut_compliance(&mut h)?;
    assert_input_to_paint_budget(&h, 50.0)?;
    h.assert_parity_and_layout("b5_calculated_variable_guard")
}

#[test]
fn r10_18_b1_inspector_mv_channels_variable_defs_grouping_and_defaults() -> TestRes {
    let app = build_mv_cat_and_graph_app([
        ("Score", VariableRole::Continuous),
        ("Size", VariableRole::Continuous),
        ("SampleID", VariableRole::Label),
        ("Arm", VariableRole::Categorical),
    ])?;
    let def_spec = GraphSpec::default_for_data_sheet(ds(&app, "mv-1")?);
    let def_enc = def_spec.multivariate.as_ref().ok_or("default mv enc")?;
    let live_enc = app.document().graph_sheet(&SheetId::from("gr-1")).and_then(|g| g.spec.multivariate.as_ref()).ok_or("live enc")?;
    assert_eq!((def_enc.x_column, def_enc.y_column, live_enc.x_column, live_enc.y_column), (3, 0, 3, 0));
    let mut h = EguiWfHarness::from_app(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
    h.select_sheet(&SheetId::from("gr-1"))?;
    h_clicks_ws(&mut h, "inspector.graph.more_bubble bubble.x_next bubble.y_next bubble.show_convex_hulls bubble.show_confidence_ellipses modal.ok")?;
    h_clicks_ws(&mut h, "inspector.graph.data.advanced_toggle inspector.graph.mv.color_categorical inspector.graph.mv.size_variable")?;
    let gs = h.app().document().graph_sheet(&SheetId::from("gr-1")).ok_or("gr-1")?;
    let enc = gs.spec.multivariate.as_ref().ok_or("mv enc after")?;
    assert_eq!(
        (gs.spec.kind, enc.plot_mode.clone(), enc.x_column, enc.y_column),
        (GraphKind::MultipleVariables, MultivariatePlotMode::BubbleScatter, 0, 1)
    );
    assert!(matches!(enc.color, ColorChannelMapping::Categorical { .. }) && matches!(enc.size, SizeChannelMapping::Variable { .. }));
    h.select_sheet(&SheetId::from("mv-1"))?;
    h.set_mv_role(2, "categorical")?;
    assert_eq!(mv_tbl(h.app(), "mv-1")?.variables[2].role, VariableRole::Categorical);
    h.driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    assert_eq!(mv_tbl(h.app(), "mv-1")?.variables[2].role, VariableRole::Label);
    assert_zero_shortcut_compliance(&mut h)?;
    assert_input_to_paint_budget(&h, 50.0)
}

#[test]
fn r10_8_w7_staged_i18n_all_locales_and_rtl_parity() -> TestRes {
    let mv_entries: Vec<_> = CATALOG.iter().filter(|e| e.key.starts_with("w7.mv.")).collect();
    assert!(!mv_entries.is_empty());
    for entry in mv_entries {
        assert!(!entry.key.trim().is_empty() && entry.translations.iter().all(|tr| !tr.trim().is_empty()));
    }
    for loc in LOCALES {
        let mut app = build_mv_cat_and_graph_app(DEFAULT_MV_COLS)?;
        assert_eq!(app.set_locale(loc), *loc);
        let mut h = EguiWfHarness::from_app(app, default_viewport());
        h_clicks(&mut h, &["mv_formula.role_badge.1", "mv_formula.role_manage.1"])?;
        h.assert_parity_and_layout(&format!("mv_manage_vars_{loc}"))?;
        h.click("mv_formula.vars.close")?;
        h.select_sheet(&SheetId::from("gr-1"))?;
        h_clicks(&mut h, &["inspector.graph.data.advanced_toggle"])?;
        h.assert_parity_and_layout(&format!("mv_graph_inspector_{loc}"))?;
    }
    Ok(())
}

#[test]
fn cb125_cb126_period_no_tab_paste_delimiter_and_typed_vs_pasted_locale_parity() -> TestRes {
    // CB-126: In period-decimal locale ("en"), pasting no-tab formatted/thousands-grouped numbers
    // keeps all values in one column (`delimiter: "\t"`) across both shortcut & GridPasteFromClipboard paths.
    let (mut app, col_sid) = seed_column_app(&[("A", &[0.0; 9]), ("B", &[0.0; 9]), ("C", &[0.0; 9])], ColumnDesignHint::UnpairedReplicates);
    app.execute_command("table.clearCells", json!({ "sheet_id": col_sid.as_str(), "all": true })).map_err(err_s)?;
    app.set_locale("en");
    let stub = Arc::new(StubPlatformClipboardAdapter::new());
    app.set_clipboard_adapter(stub.clone());

    stub.seed_text("1,234.5\n2,345.6");
    app.grid.select_single_for_sheet(&col_sid, GridCellCoord::new(0, 0, 0));
    assert_eq!(key_down(&mut app, "v", cmd_key())?.action, "shortcut:table.paste");
    let ds_en = ds(&app, col_sid.as_str())?;
    assert_eq!(cell_number(ds_en, 0, 0), Some(1234.5));
    assert_eq!(cell_number(ds_en, 1, 0), Some(2345.6));
    assert!(cell_empty(ds_en, 0, 1) && cell_empty(ds_en, 1, 1), "must NOT split thousands-grouped values into col 1");

    // Also verify `GridPasteFromClipboard` intent honors locale decimal and keeps `1,234\n2,345` in col 0.
    stub.seed_text("1,234\n2,345");
    let mut intents = PendingUiIntents::new();
    intents.push(UiIntent::GridPasteFromClipboard { start_coord: Some(GridCellCoord::new(2, 0, 0)) });
    intents.commit_if_settled(&mut app, false).map_err(err_s)?;
    let ds_en2 = ds(&app, col_sid.as_str())?;
    assert!(cell_empty(ds_en2, 2, 1) && cell_empty(ds_en2, 3, 1), "must NOT split `1,234` across columns");

    // `1,23` in EN must remain Text both when pasted via GridPasteFromClipboard and when typed inline.
    stub.seed_text("1,23\n4,56");
    intents.push(UiIntent::GridPasteFromClipboard { start_coord: Some(GridCellCoord::new(0, 1, 0)) });
    intents.commit_if_settled(&mut app, false).map_err(err_s)?;
    let ds_en3 = ds(&app, col_sid.as_str())?;
    assert_eq!(ds_en3.cell(CellCoord::new(0, 1, 0)).map(|c| &c.value), Some(&CellValue::Text(String::from("1,23"))));

    // CB-125: Typed vs pasted parity across EVERY `LocalePreset::for_locale` preset for
    // `100.000`, `1.234`, `1.234,5`, and `12.345.678` (plus exclusion/minus/non-3-digit dot guards).
    for &loc in LOCALES {
        assert_eq!(app.set_locale(loc), loc);
        app.execute_command("table.clearCells", json!({ "sheet_id": col_sid.as_str(), "all": true })).map_err(err_s)?;
        let preset = app.locale_preset.clone();
        let is_comma = preset.decimal_separator == ',';
        assert_eq!(preset.thousands_separator, is_comma.then_some('.'), "locale {loc} thousands_separator");
        let expected_cells: Vec<(&str, Cell)> = if is_comma {
            vec![
                ("100.000", Cell::number(100_000.0)),
                ("1.234", Cell::number(1_234.0)),
                ("1.234,5", Cell::number(1_234.5)),
                ("12.345.678", Cell::number(12_345_678.0)),
            ]
        } else {
            vec![
                ("100.000", Cell::number(100.0)),
                ("1.234", Cell::number(1.234)),
                ("1.234,5", Cell::text("1.234,5")),
                ("12.345.678", Cell::text("12.345.678")),
                ("1,234,567", Cell::number(1_234_567.0)),
            ]
        };

        let mut tokens: Vec<&str> = expected_cells.iter().map(|(tok, _)| *tok).collect();
        let mut all_expected: Vec<Cell> = expected_cells.iter().map(|(_, cell)| cell.clone()).collect();
        if is_comma {
            tokens.extend(["45,6*", "*12,5", "- 1,5"]);
            all_expected.extend([Cell::excluded_number(45.6), Cell::excluded_number(12.5), Cell::number(-1.5)]);
            assert_eq!(parse_localized_number_input("12.34", &preset), None, "non-3-digit dot must be Text in {loc}");
            app.inline_editor.begin(
                curvebook_ui_egui::InlineEditorTarget::GridCell { sheet_id: col_sid.clone(), coord: GridCellCoord::new(7, 2, 0) },
                String::new(),
            );
            app.inline_editor.buffer = String::from("12.34");
            let mut ed_txt = std::mem::take(&mut app.inline_editor);
            let intent_txt = ed_txt.take_commit_intent(&app).ok_or("take_commit_intent 12.34")?;
            assert_eq!(intent_txt.params.get("value"), Some(&json!("12.34")));
            assert_eq!(intent_txt.params.get("decimal_separator"), Some(&json!(",")));
        }

        for (row, (&tok, exp_cell)) in tokens.iter().zip(all_expected.iter()).enumerate() {
            if !exp_cell.excluded {
                assert_eq!(parse_localized_number_input(tok, &preset), exp_cell.active_number(), "parse_localized_number_input {loc}:{tok}");
            }
            app.inline_editor.begin(
                curvebook_ui_egui::InlineEditorTarget::GridCell { sheet_id: col_sid.clone(), coord: GridCellCoord::new(row, 2, 0) },
                String::new(),
            );
            app.inline_editor.buffer = String::from(tok);
            let mut ed = std::mem::take(&mut app.inline_editor);
            let intent = ed.take_commit_intent(&app).ok_or("take_commit_intent")?;
            assert_eq!(intent.command_id, "table.setCell");
            assert_eq!(intent.params.get("decimal_separator"), Some(&json!(preset.decimal_separator.to_string())));
            app.execute_command(&intent.command_id, intent.params).map_err(err_s)?;
        }

        stub.seed_text(tokens.join("\n"));
        app.grid.select_single_for_sheet(&col_sid, GridCellCoord::new(0, 1, 0));
        assert_eq!(key_down(&mut app, "v", cmd_key())?.action, "shortcut:table.paste");

        let ds_loc = ds(&app, col_sid.as_str())?;
        for (row, (tok, exp_cell)) in tokens.iter().zip(all_expected.iter()).enumerate() {
            let typed = ds_loc.cell(CellCoord::new(row, 2, 0));
            let pasted = ds_loc.cell(CellCoord::new(row, 1, 0));
            assert_eq!(typed, Some(exp_cell), "typed mismatch for {loc} token `{tok}` at row {row}");
            assert_eq!(typed, pasted, "typed vs pasted mismatch for {loc} token `{tok}` at row {row}");
        }
    }
    Ok(())
}

#[test]
fn cb162_cb168_registered_row_col_select_and_rebindable_edit_paste_preserve_paste_special() -> TestRes {
    // CB-162: table.selectRow & table.selectCol are registered in ShortcutRegistry with zero conflicts.
    let (mut app, col_sid) = seed_column_app(&[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])], ColumnDesignHint::UnpairedReplicates);
    assert_eq!(app.shortcuts.active_combo("table.selectRow"), Some("Shift+Space"));
    assert!(app.shortcuts.active_combo("table.selectCol").is_some());
    assert_eq!(app.shortcuts.active_combo("edit.paste"), Some("Cmd+V"));
    assert_eq!(app.shortcuts.active_combo("table.paste"), Some("Cmd+Shift+V"));

    // CB-168: Rebinding `edit.paste` to `Cmd+Alt+V` moves grid paste away from `Cmd+V` while preserving Paste Special (`Cmd+Shift+V`) and textbox paste.
    let stub = Arc::new(StubPlatformClipboardAdapter::new());
    stub.seed_text("99.5");
    app.set_clipboard_adapter(stub);
    app.shortcuts.set_shortcut("edit.paste", "Cmd+Alt+V").map_err(err_s)?;
    app.grid.select_single_for_sheet(&col_sid, GridCellCoord::new(0, 0, 0));

    let unbound_v = key_down(&mut app, "v", cmd_key())?;
    assert_ne!(unbound_v.action, "shortcut:table.paste", "rebound edit.paste must no longer fire on old Cmd+V");
    assert_eq!(cell_number(ds(&app, col_sid.as_str())?, 0, 0), Some(1.0));

    let rebound_mods = KeyModifiers { meta: true, alt: true, ..Default::default() };
    assert_eq!(key_down(&mut app, "v", rebound_mods)?.action, "shortcut:table.paste");
    assert_eq!(cell_number(ds(&app, col_sid.as_str())?, 0, 0), Some(99.5));

    // Paste Special (`Cmd+Shift+V` -> `table.paste`) remains bound and distinct.
    let paste_special = key_down(&mut app, "v", KeyModifiers { meta: true, shift: true, ..Default::default() })?;
    assert_eq!(paste_special.command_id.as_deref(), Some("table.paste"));
    assert!(app.grid.import.open && !app.grid.import.is_live_link);
    Ok(())
}

#[test]
fn cb164_cb165_sparse_linked_region_editability_and_blocked_refresh_conflict_status() -> TestRes {
    use curvebook_doc::{ImportLinkSpec, LinkSource, LinkedDataRegion, SheetCellRange};
    use curvebook_ui_egui::egui_shell::data_grid::{ResolvedGridSelection, first_linked_region_in_selection};
    use curvebook_ui_egui::grid_view::linked_region_for_cell_subcol;

    let mut doc = ProjectDocument::new("Sparse Conflict Link").map_err(err_s)?;
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 4).map_err(err_s)?;
    for r in 0..4 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
    }
    let mut ds_target = DataSheet::new("ds-target", "Target", TableArchetype::Xy(xy)).map_err(err_s)?;
    let reg = LinkedDataRegion {
        id: String::from("lnk-sparse"),
        spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: Default::default(), placement: Default::default() },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(3, 0, 1)),
        provenance_summary: String::from("[Conflict] Linked from src"),
        owned_cells: Some(vec![CellCoord::new(0, 0, 0), CellCoord::new(2, 0, 0)]),
    };
    ds_target.add_linked_region(reg).map_err(err_s)?;
    doc.add_data_sheet(ds_target).map_err(err_s)?;

    let ds_ref = doc.data_sheet(&SheetId::new("ds-target")).ok_or("ds-target")?;
    // CB-164: Only explicitly owned sparse coordinates `(0,0,0)` and `(2,0,0)` are locked; gaps `(1,0,0)` and subcol `(0,0,1)` are editable!
    assert!(linked_region_for_cell_subcol(ds_ref, 0, 0, 0).is_some());
    assert!(linked_region_for_cell_subcol(ds_ref, 2, 0, 0).is_some());
    assert!(linked_region_for_cell_subcol(ds_ref, 1, 0, 0).is_none(), "sparse unowned row gap must stay editable");
    assert!(linked_region_for_cell_subcol(ds_ref, 0, 0, 1).is_none(), "unowned subcolumn must stay editable");
    assert!(
        first_linked_region_in_selection(ds_ref, &ResolvedGridSelection::Discontiguous(vec![GridCellCoord::new(1, 0, 0)])).is_none(),
        "selection on unowned gap must not hit link"
    );
    assert!(
        first_linked_region_in_selection(
            ds_ref,
            &ResolvedGridSelection::Ranges(vec![SheetCellRange::new(CellCoord::new(1, 0, 1), CellCoord::new(3, 0, 1))]),
        )
        .is_none(),
        "range in unowned subcolumn must not hit sparse link"
    );

    // CB-165: Blocked refresh `[Conflict] ` surfaces Conflict status in provenance strip chip & popover.
    let mut app = new_shell_app(doc);
    app.sync_views();
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    driver.run_settled();
    let chip = driver.frame_meta().find_by_widget_id("grid.link_badge.0").cloned().ok_or("grid.link_badge.0")?;
    assert!(chip.label.contains("Conflict"), "link badge must surface Conflict state, got `{}`", chip.label);
    driver.click_widget_id("grid.link_badge.0")?;
    let pop = driver.state().app.document();
    let _ = pop;
    assert!(driver.frame_meta().find_by_widget_id("grid.link_popover.panel").is_some(), "clicking conflict badge opens popover");
    Ok(())
}

#[test]
fn r29_8_two_tier_headers_and_header_only_selection_highlight() -> TestRes {
    // 1. Single-subcolumn Column table has 1 column header tier (Tier 2 omitted); MeanSdN / Nested / MV show Tier 2.
    let single_drv = build_column_driver(3, 5, SubcolumnMode::Single, 1024.0, 640.0)?;
    assert!(has_wid(&single_drv, "grid.col_title.0") && !has_wid(&single_drv, "grid.col_super.0") && !has_wid(&single_drv, "grid.subcol_title.0.0"));
    assert!(!has_wid(&single_drv, "grid.corner.archetype") && !has_wid(&single_drv, "grid.row_titles.toggle"));

    let rep_drv = build_column_driver(2, 4, SubcolumnMode::MeanSdN, 1024.0, 640.0)?;
    assert!(has_wid(&rep_drv, "grid.col_title.0") && has_wid(&rep_drv, "grid.subcol_title.0.0") && !has_wid(&rep_drv, "grid.col_super.0"));

    let mut all_drv = ShellFixture::all_eight_archetypes().into_driver(1280.0, 800.0);
    select_sheet(&mut all_drv, "ds-cont")?;
    assert!(has_wid(&all_drv, "grid.col_title.0") && !has_wid(&all_drv, "grid.subcol_title.0.0") && !has_wid(&all_drv, "grid.col_super.0"));
    for (sid, sub_wid) in [("ds-nest", "grid.subcol_title.0.0"), ("ds-mv", "mv_formula.role_badge.0")] {
        select_sheet(&mut all_drv, sid)?;
        assert!(has_wid(&all_drv, sub_wid), "{sid}: expected Tier 2 `{sub_wid}`");
    }

    // 2. Selecting one cell highlights the cell + matching column/row headers, never unselected column body cells.
    let mut app = app_from(build_column_doc(3, 6, SubcolumnMode::Single)?);
    let active_sid = app.document().active_sheet_id.clone().ok_or("active sheet")?;
    app.grid.select_single_for_sheet(&active_sid, GridCellCoord::new(2, 1, 0));
    app.sync_views();
    let mut st = GridHarnessState::new(app, false);
    let tokens = Tokens::default();
    let mut ctx_drv = make_grid_driver(st.app.clone(), 1024.0, 640.0, tokens, false);
    ctx_drv.click_widget_id("grid.cell.2.1.0")?;
    let col1_hdr = wid_rect(&ctx_drv, "grid.col_title.1")?;
    let row2_num = wid_rect(&ctx_drv, "grid.row_num.2")?;
    let sel_cell = wid_rect(&ctx_drv, "grid.cell.2.1.0")?;
    let same_col_unselected = wid_rect(&ctx_drv, "grid.cell.0.1.0")?;
    st.app.grid.select_single_for_sheet(&active_sid, GridCellCoord::new(2, 1, 0));
    let shapes = capture_grid_shapes(&mut st, 1024.0, 640.0);
    let has_active_fill_in = |target: egui::Rect| -> bool {
        fn visit(shape: &egui::Shape, target: egui::Rect, active: egui::Color32) -> bool {
            match shape {
                egui::Shape::Rect(r) => r.fill == active && target.contains(r.rect.center()),
                egui::Shape::Vec(v) => v.iter().any(|s| visit(s, target, active)),
                _ => false,
            }
        }
        shapes.iter().any(|cs| visit(&cs.shape, target, tokens.active_bg))
    };
    assert!(has_active_fill_in(col1_hdr), "matching column header must be tinted");
    assert!(has_active_fill_in(row2_num), "matching row header must be tinted");
    assert!(has_active_fill_in(sel_cell), "selected cell must be tinted");
    assert!(!has_active_fill_in(same_col_unselected), "unselected cell in same column must NOT be tinted");
    Ok(())
}

#[test]
fn grid_tool_paste_link_intent_executes_through_engine() -> TestRes {
    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "src", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }),
    )?;
    exec(
        &mut app,
        "table.setCells",
        json!({ "sheet_id": "src", "edits": [{ "row": 0, "col": 0, "value": 42.0 }, { "row": 1, "col": 0, "value": 84.0 }] }),
    )?;
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "dst", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }),
    )?;

    let spec = curvebook_doc::ImportLinkSpec {
        source: curvebook_doc::LinkSource::InternalSheet {
            sheet_id: SheetId::new("src"),
            kind: curvebook_doc::InternalLinkKind::DataSheet,
            tab_id: None,
            range: curvebook_doc::SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        },
        placement: curvebook_doc::ImportPlacementSpec::default(),
        filter: curvebook_doc::ImportFilterSpec::default(),
    };
    let intent = app.grid.tool.emit_paste_link_intent(&SheetId::new("dst"), &spec);
    assert_eq!(intent.command_id, "table.pasteLink");
    exec(&mut app, &intent.command_id, intent.params)?;

    let dst = ds(&app, "dst")?;
    assert_eq!(dst.linked_regions.len(), 1);
    assert_eq!(cell_number(dst, 0, 0), Some(42.0));
    assert_eq!(cell_number(dst, 1, 0), Some(84.0));
    Ok(())
}

#[test]
fn edit_clear_does_not_erase_x_cell_selected_on_another_sheet() -> TestRes {
    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "xy-a", "title": "A", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
    )?;
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "xy-b", "title": "B", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
    )?;
    exec(&mut app, "table.setXCells", json!({ "sheet_id": "xy-a", "values": [10.0, 111.0, 30.0] }))?;
    exec(&mut app, "table.setXCells", json!({ "sheet_id": "xy-b", "values": [10.0, 999.0, 30.0] }))?;

    // 1. Select Y cell on A.
    exec(&mut app, "sheet.select", json!({ "sheet_id": "xy-a" }))?;
    app.grid.select_single_for_sheet(&SheetId::new("xy-a"), GridCellCoord::new(0, 0, 0));

    // 2. Switch to B and select B's second X cell via the rendered grid intent path.
    exec(&mut app, "sheet.select", json!({ "sheet_id": "xy-b" }))?;
    app.sync_views();
    let mut drv = make_grid_driver(app, 960.0, 600.0, Tokens::default(), true);
    drv.click_widget_id("grid.xcell.1.0")?;
    assert_eq!(drv.state().app.grid.active_x_cell_for_sheet(&SheetId::new("xy-b")), Some((1, 0)));
    assert_eq!(drv.state().app.grid.active_x_cell_for_sheet(&SheetId::new("xy-a")), None);

    // 3. Return to A without selecting a cell on A and invoke Edit -> Clear.
    exec(&mut drv.state_mut().app, "sheet.select", json!({ "sheet_id": "xy-a" }))?;
    drv.state_mut().app.sync_views();
    let res = curvebook_ui_egui::control_io::dispatch_ui_command(&mut drv.state_mut().app, "ui.table.clear", &json!({}))?
        .ok_or("missing clear response")?;
    assert_eq!(res.get("applied"), Some(&json!(false)), "Clear with no selection on A must be a no-op");

    // 4. Both A's X[1]=111 and B's X[1]=999 must remain intact.
    let x_a = ds(&drv.state().app, "xy-a")?.archetype.x_or_time_cell(1, 0).and_then(|c| c.active_number());
    let x_b = ds(&drv.state().app, "xy-b")?.archetype.x_or_time_cell(1, 0).and_then(|c| c.active_number());
    assert_eq!(x_a, Some(111.0), "A's second X value must not be erased");
    assert_eq!(x_b, Some(999.0), "B's second X value must not be erased");
    Ok(())
}

#[test]
fn grid_clipboard_shortcut_excludes_raw_control_without_command_modifier() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "xy-cut", "kind": "xy", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }))?;
    exec(&mut app, "table.setCells", json!({ "sheet_id": "xy-cut", "edits": [{ "row": 0, "col": 0, "value": 111.0 }] }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "xy-cut" }))?;
    app.sync_views();

    let mut drv = make_grid_driver(app, 960.0, 600.0, Tokens::default(), true);
    drv.click_widget_id("grid.cell.0.0.0")?;
    // Send raw Ctrl+X with `command: false` (the exact event shape of Control+X on macOS).
    drv.dispatch_events(vec![egui::Event::Key {
        key: egui::Key::X,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers { ctrl: true, command: false, mac_cmd: false, alt: false, shift: false },
    }]);
    let val = cell_number(ds(&drv.state().app, "xy-cut")?, 0, 0);
    assert_eq!(val, Some(111.0), "raw Control+X without primary command modifier must not cut selected cell");
    Ok(())
}

#[test]
fn cross_sheet_selection_invariant_for_quick_stats_clear_and_insert_rows() -> TestRes {
    use curvebook_ui_egui::egui_shell::app_modals::ShellActionModal;
    use curvebook_ui_egui::egui_shell::status_footer::{QuickStatsCache, compute_cached_quick_stats_for_sheet};

    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "xs-a", "title": "Sheet A", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
    )?;
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "xs-b", "title": "Sheet B", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
    )?;
    exec(&mut app, "table.setXCells", json!({ "sheet_id": "xs-a", "values": [10.0, 111.0, 30.0] }))?;
    exec(&mut app, "table.setXCells", json!({ "sheet_id": "xs-b", "values": [10.0, 999.0, 30.0] }))?;
    exec(
        &mut app,
        "table.setCells",
        json!({ "sheet_id": "xs-a", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 2, "col": 0, "value": 3.0 }] }),
    )?;
    exec(
        &mut app,
        "table.setCells",
        json!({ "sheet_id": "xs-b", "edits": [{ "row": 0, "col": 0, "value": 900.0 }, { "row": 2, "col": 0, "value": 902.0 }] }),
    )?;

    let id_a = SheetId::new("xs-a");
    let id_b = SheetId::new("xs-b");

    // 0. Unbound selection must NEVER belong to any sheet (`W3`).
    app.grid.clear_selection();
    assert!(!app.grid.selection_belongs_to(&id_a));
    assert!(!app.grid.selection_belongs_to(&id_b));

    // 1. Select row 0 on A -> Quick Stats reads A (Mean=1), B sees empty selection (CB-213).
    exec(&mut app, "sheet.select", json!({ "sheet_id": "xs-a" }))?;
    app.grid.select_single_for_sheet(&id_a, GridCellCoord::new(0, 0, 0));
    let mut cache = QuickStatsCache::default();
    let stats_a = compute_cached_quick_stats_for_sheet(&app, Some(&id_a), &mut cache).clone();
    assert_eq!(stats_a.n, 1);
    assert!((stats_a.mean.unwrap_or(0.0) - 1.0).abs() < 1e-9);
    let stats_b = compute_cached_quick_stats_for_sheet(&app, Some(&id_b), &mut cache).clone();
    assert_eq!((stats_b.n, stats_b.selected_cells), (0, 0));

    // 2. Select row 2 on A, switch to B -> Insert Rows modal must NOT inherit row 2 from A (CB-219).
    app.grid.select_single_for_sheet(&id_a, GridCellCoord::new(2, 0, 0));
    exec(&mut app, "sheet.select", json!({ "sheet_id": "xs-b" }))?;
    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.table.insertColumnOrRows.open", &json!({}))?;
    match app.egui_views.app_modals.shell_action.as_ref() {
        Some(ShellActionModal::InsertColumnOrRows { sheet_id, at_row, at_col, insert_rows_at_selection, .. }) => {
            assert_eq!(sheet_id, &id_b);
            assert_eq!((*at_row, *at_col, *insert_rows_at_selection), (None, None, false));
        }
        other => return Err(format!("expected InsertColumnOrRows modal, got {other:?}")),
    }
    app.egui_views.app_modals.shell_action = None;

    // 3. Select X[1] on B via UiIntent::SelectXCell, switch to A -> Edit -> Clear must NOT erase A's X[1] (CB-214).
    let mut intents = PendingUiIntents::new();
    intents.push(UiIntent::SelectXCell { sheet_id: id_b.clone(), row: 1, subcol: 0 });
    let _ = intents.commit_all_if_settled(&mut app, false);
    assert_eq!(app.grid.selection_sheet_id(), Some(&id_b));
    assert_eq!(app.grid.active_x_cell_for_sheet(&id_b), Some((1, 0)));
    assert_eq!(app.grid.active_x_cell_for_sheet(&id_a), None);

    exec(&mut app, "sheet.select", json!({ "sheet_id": "xs-a" }))?;
    let clear_res = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.table.clear", &json!({}))?.ok_or("missing clear res")?;
    assert_eq!(clear_res.get("applied"), Some(&json!(false)));
    assert_eq!(ds(&app, "xs-a")?.archetype.x_or_time_cell(1, 0).and_then(|c| c.active_number()), Some(111.0));
    assert_eq!(ds(&app, "xs-b")?.archetype.x_or_time_cell(1, 0).and_then(|c| c.active_number()), Some(999.0));
    Ok(())
}

fn run_single_plate_intent(app: &mut UiApp, intent: UiIntent) -> Result<(), curvebook_engine::EngineError> {
    let mut intents = PendingUiIntents::new();
    intents.push(intent);
    let batch = intents.commit_all_if_settled(app, false);
    match batch.results.into_iter().next() {
        Some(Ok(_)) => Ok(()),
        Some(Err(err)) => Err(err),
        None => Err(curvebook_engine::EngineError::new("expected single intent result")),
    }
}

fn seed_sample_plate_map_file() -> Result<(curvebook_format::PlateMapFile, String), String> {
    use curvebook_format::{PlateMapFile, serialize_cbplate_json};
    let mut seed_wells = vec![PlateWellRole::Excluded; PlateGeometry::Wells96.well_count()];
    if let Some(first) = seed_wells.first_mut() {
        *first = PlateWellRole::Blank;
    }
    let valid_plate = PlateMapFile::new("Seed Plate", PlateGeometry::Wells96, "Conc", seed_wells).map_err(err_s)?;
    let valid_json = serialize_cbplate_json(&valid_plate, true).map_err(err_s)?;
    Ok((valid_plate, valid_json))
}

#[test]
fn cbplate_ui_controls_reflect_external_path_policy() -> TestRes {
    let workdir = temp_dir("cbplate-ui-policy")?;

    let mut app_rej_ui = UiApp::from_session(Session::new().with_path_policy(ExternalPathPolicy::RejectExternal));
    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app_rej_ui, "ui.import.reshape.open", &json!({ "mode": "plate_96" }))?;
    let mut dr_rej = make_commit_driver(app_rej_ui);
    dr_rej.click_widget_id("import_plate.subtab.grids_io")?;
    for wid in ["import_plate.input.cbplate_path", "import_plate.btn.save_cbplate", "import_plate.btn.load_cbplate"] {
        let entry = dr_rej.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}` under RejectExternal"))?;
        ensure(!entry.enabled, format!("expected `{wid}` to be disabled under RejectExternal"))?;
        ensure(entry.disabled_reason.is_some(), format!("expected `{wid}` to record disabled_reason under RejectExternal"))?;
    }

    let wd_policy = ExternalPathPolicy::workdir(workdir.path()).map_err(err_s)?;
    let mut app_wd_ui = UiApp::from_session(Session::new().with_path_policy(wd_policy));
    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app_wd_ui, "ui.import.reshape.open", &json!({ "mode": "plate_96" }))?;
    let mut dr_wd = make_commit_driver(app_wd_ui);
    dr_wd.click_widget_id("import_plate.subtab.grids_io")?;
    for wid in ["import_plate.input.cbplate_path", "import_plate.btn.save_cbplate", "import_plate.btn.load_cbplate"] {
        let entry = dr_wd.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}` under Workdir"))?;
        ensure(entry.enabled, format!("expected `{wid}` to be enabled under Workdir"))?;
    }
    Ok(())
}

#[test]
fn cbplate_save_load_enforces_external_path_policy_and_symlinks() -> TestRes {
    let workdir = temp_dir("cbplate-policy-workdir")?;
    let outside = temp_dir("cbplate-policy-outside")?;
    let (_, valid_json) = seed_sample_plate_map_file()?;
    let outside_valid = outside.path().join("outside_valid.cbplate");
    fs::write(&outside_valid, &valid_json).map_err(err_s)?;

    // 1. Direct executor enforcement under `RejectExternal`.
    let mut app_rej = UiApp::from_session(Session::new().with_path_policy(ExternalPathPolicy::RejectExternal));
    let rej_target = outside.path().join("should_not_create").join("blocked");
    let save_rej_err = run_single_plate_intent(&mut app_rej, UiIntent::SavePlateMapFile { path: rej_target.to_string_lossy().into_owned() })
        .expect_err("RejectExternal must refuse SavePlateMapFile");
    assert_eq!(save_rej_err.code, ErrorCode::PathEscape);
    assert!(!outside.path().join("should_not_create").exists());

    let load_rej_err = run_single_plate_intent(&mut app_rej, UiIntent::LoadPlateMapFile { path: outside_valid.to_string_lossy().into_owned() })
        .expect_err("RejectExternal must refuse LoadPlateMapFile");
    assert_eq!(load_rej_err.code, ErrorCode::PathEscape);
    assert!(app_rej.grid.import_reshape.plate_roles.is_empty());

    // 2. `Workdir` containment: contained relative save/load round-trips cleanly while traversal/outside/symlinks fail.
    let wd_policy = ExternalPathPolicy::workdir(workdir.path()).map_err(err_s)?;
    let mut app_wd = UiApp::from_session(Session::new().with_path_policy(wd_policy));
    app_wd.grid.import_reshape.mode = ImportReshapeMode::Plate96;
    app_wd.grid.import_reshape.title = String::from("Contained Screen");
    app_wd.grid.import_reshape.plate_roles = vec![json!("Blank")];
    run_single_plate_intent(&mut app_wd, UiIntent::SavePlateMapFile { path: String::from("nested/contained_layout") }).map_err(err_s)?;
    ensure(workdir.path().join("nested").join("contained_layout.cbplate").is_file(), "expected contained_layout.cbplate inside workdir")?;
    app_wd.grid.import_reshape.plate_roles.clear();
    run_single_plate_intent(&mut app_wd, UiIntent::LoadPlateMapFile { path: String::from("nested/contained_layout.cbplate") }).map_err(err_s)?;
    assert_eq!(app_wd.grid.import_reshape.plate_roles.first(), Some(&json!("Blank")));

    for escape_path in ["../escape_plate", "../escape_plate.cbplate", &outside.path().join("abs_escape.cbplate").to_string_lossy()] {
        let err = run_single_plate_intent(&mut app_wd, UiIntent::SavePlateMapFile { path: escape_path.to_owned() })
            .expect_err("Workdir must refuse escaping SavePlateMapFile");
        assert_eq!(err.code, ErrorCode::PathEscape, "save escape `{escape_path}`");
    }
    assert!(!outside.path().join("abs_escape.cbplate").exists());
    for escape_path in ["../outside_valid.cbplate", &outside_valid.to_string_lossy()] {
        let err = run_single_plate_intent(&mut app_wd, UiIntent::LoadPlateMapFile { path: escape_path.to_owned() })
            .expect_err("Workdir must refuse escaping LoadPlateMapFile");
        assert_eq!(err.code, ErrorCode::PathEscape, "load escape `{escape_path}`");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&outside_valid, workdir.path().join("link_file.cbplate")).map_err(err_s)?;
        symlink(outside.path(), workdir.path().join("link_dir")).map_err(err_s)?;

        assert_eq!(
            run_single_plate_intent(&mut app_wd, UiIntent::LoadPlateMapFile { path: String::from("link_file.cbplate") })
                .expect_err("Workdir must block symlink load")
                .code,
            ErrorCode::PathEscape
        );
        assert_eq!(
            run_single_plate_intent(&mut app_wd, UiIntent::SavePlateMapFile { path: String::from("link_file.cbplate") })
                .expect_err("Workdir must block symlink overwrite")
                .code,
            ErrorCode::PathEscape
        );
        assert_eq!(fs::read_to_string(&outside_valid).map_err(err_s)?, valid_json);
        assert_eq!(
            run_single_plate_intent(&mut app_wd, UiIntent::SavePlateMapFile { path: String::from("link_dir/via_symlink") })
                .expect_err("Workdir must block save through escaping dir symlink")
                .code,
            ErrorCode::PathEscape
        );
        assert!(!outside.path().join("via_symlink.cbplate").exists());
    }
    Ok(())
}

#[test]
fn cbplate_save_load_rejects_invalid_paths_future_schema_and_cross_format_overwrite() -> TestRes {
    let workdir = temp_dir("cbplate-guards-workdir")?;
    let (valid_plate, _) = seed_sample_plate_map_file()?;
    let wd_policy = ExternalPathPolicy::workdir(workdir.path()).map_err(err_s)?;
    let mut app_wd = UiApp::from_session(Session::new().with_path_policy(wd_policy));

    // 1. Reject NUL bytes and trailing `/` or `\` (and `.` / `/.`) BEFORE appending `.cbplate`.
    for bad in ["bad\0name", "bad\0name.cbplate", "trailing_slash/", "trailing_backslash\\", "/", "\\", ".", "sub/."] {
        let save_err = run_single_plate_intent(&mut app_wd, UiIntent::SavePlateMapFile { path: String::from(bad) })
            .expect_err("invalid path must fail SavePlateMapFile");
        assert_eq!(save_err.code, ErrorCode::BadInput, "save invalid `{bad:?}`");
        let load_err = run_single_plate_intent(&mut app_wd, UiIntent::LoadPlateMapFile { path: String::from(bad) })
            .expect_err("invalid path must fail LoadPlateMapFile");
        assert_eq!(load_err.code, ErrorCode::BadInput, "load invalid `{bad:?}`");
    }
    assert!(!workdir.path().join("trailing_slash.cbplate").exists());
    assert!(!workdir.path().join("trailing_backslash.cbplate").exists());
    assert!(!workdir.path().join("plate_layout.cbplate").exists());

    // 2. Newer-schema `.cbplate` refusal (`format_version: 2`) on both save and load (preserving bytes).
    let mut v2_val = serde_json::to_value(&valid_plate).map_err(err_s)?;
    if let Some(obj) = v2_val.as_object_mut() {
        obj.insert(String::from("format_version"), json!(2_u32));
    }
    let v2_raw = serde_json::to_string_pretty(&v2_val).map_err(err_s)?;
    let future_file = workdir.path().join("future_schema.cbplate");
    fs::write(&future_file, &v2_raw).map_err(err_s)?;
    assert_eq!(
        run_single_plate_intent(&mut app_wd, UiIntent::SavePlateMapFile { path: String::from("future_schema.cbplate") })
            .expect_err("SavePlateMapFile must refuse overwriting newer-schema .cbplate")
            .code,
        ErrorCode::UnsupportedVersion
    );
    assert_eq!(fs::read_to_string(&future_file).map_err(err_s)?, v2_raw);
    assert_eq!(
        run_single_plate_intent(&mut app_wd, UiIntent::LoadPlateMapFile { path: String::from("future_schema.cbplate") })
            .expect_err("LoadPlateMapFile must refuse loading newer-schema .cbplate")
            .code,
        ErrorCode::UnsupportedVersion
    );

    // 3. Cross-format `.curvebook` overwrite refusal (both by `.curvebook` path and disguised `.cbplate` archive)
    //    plus dirty-flag preservation.
    exec(&mut app_wd, "sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "rows": 2, "cols": 1 }))?;
    exec(&mut app_wd, "project.save", json!({ "path": "study.curvebook" }))?;
    let project_bytes = fs::read(workdir.path().join("study.curvebook")).map_err(err_s)?;
    fs::write(workdir.path().join("disguised.cbplate"), &project_bytes).map_err(err_s)?;
    exec(&mut app_wd, "table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 42.0 }] }))?;
    assert!(app_wd.session().is_dirty());

    for protected in ["study.curvebook", "disguised.cbplate"] {
        let err = run_single_plate_intent(&mut app_wd, UiIntent::SavePlateMapFile { path: String::from(protected) })
            .expect_err("SavePlateMapFile must refuse overwriting CurveBook archive");
        assert_eq!(err.code, ErrorCode::BadInput, "protected `{protected}`");
        assert_eq!(
            err.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(Value::as_str),
            Some("cross_format_overwrite"),
            "protected `{protected}` must report cross_format_overwrite"
        );
        assert!(app_wd.session().is_dirty(), "refused save must preserve dirty flag");
    }
    assert_eq!(fs::read(workdir.path().join("study.curvebook")).map_err(err_s)?, project_bytes);
    assert_eq!(fs::read(workdir.path().join("disguised.cbplate")).map_err(err_s)?, project_bytes);
    assert!(!workdir.path().join("study.curvebook.cbplate").exists());

    // 4. Invalid UTF-8 on load fails cleanly with `CorruptData`.
    fs::write(workdir.path().join("bad_utf8.cbplate"), [0xff_u8, 0xfe_u8, 0x00_u8]).map_err(err_s)?;
    assert_eq!(
        run_single_plate_intent(&mut app_wd, UiIntent::LoadPlateMapFile { path: String::from("bad_utf8.cbplate") })
            .expect_err("invalid UTF-8 .cbplate must fail")
            .code,
        ErrorCode::CorruptData
    );
    Ok(())
}

#[test]
fn import_delimited_and_plate_matrix_reject_dense_delimiters_and_bound_preview_rows() -> TestRes {
    // 1. ImportState::try_preview_grid rejects single-row dense delimiters (> max_cols) and oversized single rows.
    let dense_commas = ",".repeat(600_000);
    let mut st = ImportState { origin_kind: ImportOriginKind::Clipboard, delimiter: ',', raw_text: dense_commas.clone(), ..ImportState::default() };
    let dense_err = st.try_preview_grid(None).expect_err("dense single-row commas must fail budget check");
    assert!(dense_err.contains("column count exceeds") || dense_err.contains("field count exceeds"), "unexpected error: {dense_err}");
    assert!(st.preview_grid(None).is_empty(), "preview_grid must return empty instead of falling back to split");

    st.raw_text = "x".repeat(MAX_PREVIEW_PARSE_BYTES + 128);
    assert!(st.try_preview_grid(None).is_err(), "oversized single preview row must fail");

    // 2. Large multi-row delimited buffer bounds preview rows without scanning/materializing all 10k rows.
    let mut many_rows = String::from("A,B\n");
    for i in 0..10_000 {
        many_rows.push_str(&format!("{i},{}\n", i * 2));
    }
    st.raw_text = many_rows;
    let bounded = st.try_preview_grid(None)?;
    assert!(
        bounded.len() <= MAX_PREVIEW_PARSE_ROWS + 32 && bounded.len() >= MAX_PREVIEW_PARSE_ROWS,
        "preview must materialize bounded prefix around MAX_PREVIEW_PARSE_ROWS, got {}",
        bounded.len()
    );

    // 3. Wizard Preview surfaces dense-delimiter budget error cleanly and disables modal.ok.
    let mut app_dense = UiApp::new();
    app_dense.grid.import.open = true;
    app_dense.grid.import.origin_kind = ImportOriginKind::Clipboard;
    app_dense.grid.import.delimiter = ',';
    app_dense.grid.import.raw_text = dense_commas;
    let mut dr_dense = make_commit_driver(app_dense);
    dr_dense.click_widget_id("import_paste.tab.view")?;
    assert!(
        dr_dense.state().views.import_wizard.wizard.parse_error.is_some(),
        "wizard preview must surface parse_error on dense delimiter budget failure"
    );
    assert!(dr_dense.frame_meta().find_by_widget_id("import_paste.preview.error").is_some(), "expected preview error widget");
    assert!(!wid_enabled(&dr_dense, "modal.ok")?, "modal.ok must be disabled when parse_error is present");

    // 4. Direct commit from Step 1 on syntax-invalid CSV refuses commit and keeps wizard open.
    let mut app_bad = UiApp::new();
    app_bad.grid.import.open = true;
    app_bad.grid.import.origin_kind = ImportOriginKind::Clipboard;
    app_bad.grid.import.delimiter = ',';
    app_bad.grid.import.raw_text = String::from("A,B\n\"unclosed,2");
    let mut dr_bad = make_commit_driver(app_bad);
    dr_bad.click_widget_id("modal.ok")?;
    assert!(dr_bad.state().app.grid.import.open, "syntax-invalid CSV must not close wizard on commit");
    assert!(dr_bad.state().views.import_wizard.wizard.parse_error.is_some(), "expected parse_error on syntax-invalid commit");
    assert!(dr_bad.state().app.document().data_sheets.is_empty(), "failed commit must create no sheet");

    // 5. Plate text matrix strictly enforces 64x64 / byte caps and rejects malformed quotes with EngineError.
    let mut app_plate = UiApp::new();
    let too_many_rows = "Sample\tCtrl\n".repeat(65);
    let err_rows = run_single_plate_intent(
        &mut app_plate,
        UiIntent::ApplyPlateGridsText {
            label_grid_text: too_many_rows,
            x_grid_text: String::new(),
            blank_labels: Vec::new(),
            positive_control_labels: Vec::new(),
        },
    )
    .expect_err("65-row plate matrix must fail");
    assert_eq!(err_rows.code, ErrorCode::ResourceLimit);
    assert!(app_plate.grid.import_reshape.plate_status_message.is_some());

    let too_many_cols = "A,".repeat(65);
    let err_cols = run_single_plate_intent(
        &mut app_plate,
        UiIntent::ApplyPlateGridsText {
            label_grid_text: too_many_cols,
            x_grid_text: String::new(),
            blank_labels: Vec::new(),
            positive_control_labels: Vec::new(),
        },
    )
    .expect_err("65-col plate matrix must fail");
    assert_eq!(err_cols.code, ErrorCode::ResourceLimit);

    let huge_plate = "A\t".repeat(300_000);
    let err_bytes = run_single_plate_intent(
        &mut app_plate,
        UiIntent::ApplyPlateGridsText {
            label_grid_text: huge_plate,
            x_grid_text: String::new(),
            blank_labels: Vec::new(),
            positive_control_labels: Vec::new(),
        },
    )
    .expect_err("600 KiB plate matrix must fail before splitting");
    assert_eq!(err_bytes.code, ErrorCode::ResourceLimit);

    let bad_quote = String::from("\"unclosed\tB\nC\tD");
    let err_quote = run_single_plate_intent(
        &mut app_plate,
        UiIntent::ApplyPlateGridsText {
            label_grid_text: bad_quote,
            x_grid_text: String::new(),
            blank_labels: Vec::new(),
            positive_control_labels: Vec::new(),
        },
    )
    .expect_err("malformed quote in plate matrix must not fall back to split");
    assert_eq!(err_quote.code, ErrorCode::BadInput);
    Ok(())
}

#[test]
fn import_wizard_preview_cache_hits_on_steady_frames_and_invalidates_on_edits() -> TestRes {
    // 1. Delimited wizard: steady frames & tab switches across Steps 2-4 hit cache; edits invalidate.
    let mut app = UiApp::new();
    app.grid.import.open = true;
    app.grid.import.origin_kind = ImportOriginKind::Clipboard;
    app.grid.import.delimiter = ',';
    app.grid.import.raw_text = String::from("Grp,Val\nA,10\nB,20\nA,30\n");
    let mut driver = make_commit_driver(app);

    driver.click_widget_id("import_paste.tab.view")?;
    let builds_step2 = wizard_preview_cache_builds(driver.ctx());
    assert_eq!(builds_step2, 1, "first entry to Step 2 Preview must build once");

    // Multiple steady frames + switching to Step 3 and Step 4 with unchanged inputs must reuse cache.
    driver.run_settled();
    driver.run_settled();
    driver.click_widget_id("import_paste.tab.filter")?;
    driver.run_settled();
    driver.click_widget_id("import_paste.tab.placement")?;
    driver.run_settled();
    assert_eq!(wizard_preview_cache_builds(driver.ctx()), builds_step2, "steady frames and Step 2->3->4 transitions must hit preview cache");

    // Mutating a wizard filter option must invalidate and rebuild once.
    driver.click_widget_id("import_paste.tab.filter")?;
    driver.click_widget_id("import_paste.opt.unstack")?;
    let builds_after_unstack = wizard_preview_cache_builds(driver.ctx());
    assert_eq!(builds_after_unstack, builds_step2 + 1, "toggling unstack must invalidate preview cache");
    driver.run_settled();
    assert_eq!(wizard_preview_cache_builds(driver.ctx()), builds_after_unstack, "subsequent settled frame must hit cache again");

    // Changing encoding on Step 1 updates canonical ImportState::encoding and invalidates cache on return.
    driver.click_widget_id("import_paste.tab.source")?;
    driver.click_widget_id("import_paste.encoding.latin1")?;
    assert_eq!(driver.state().app.grid.import.encoding, "latin-1");
    assert_eq!(driver.state().views.import_wizard.wizard.encoding_name, "Latin-1");
    driver.click_widget_id("import_paste.tab.view")?;
    assert_eq!(wizard_preview_cache_builds(driver.ctx()), builds_after_unstack + 1, "encoding change must invalidate preview cache");

    // 2. XLSX single-parse returns (grid, titles) and memoizes across frames, invalidating on mutation_seq.
    let xlsx_bytes = build_kinetic_multiblock_xlsx()?;
    let mut xapp = UiApp::new();
    let _ = xapp.grid.import.load_xlsx_bytes(&xlsx_bytes)?;
    xapp.grid.import.open = true;
    xapp.grid.import.split_by_column = Some(0);
    let (single_grid, single_titles) = xapp.grid.import.preview_xlsx_grid_and_titles()?;
    assert!(!single_grid.is_empty() && !single_titles.is_empty(), "single-parse preview_xlsx_grid_and_titles must populate both grid and titles");

    let mut xdr = make_commit_driver(xapp);
    xdr.click_widget_id("import_paste.tab.view")?;
    let xlsx_builds_1 = wizard_preview_cache_builds(xdr.ctx());
    assert_eq!(xlsx_builds_1, 1, "XLSX preview must parse once on entry");
    xdr.run_settled();
    xdr.click_widget_id("import_paste.tab.filter")?;
    xdr.run_settled();
    assert_eq!(wizard_preview_cache_builds(xdr.ctx()), xlsx_builds_1, "XLSX preview must stay cached across frames and steps");

    exec(&mut xdr.state_mut().app, "sheet.createData", json!({ "sheet_id": "d-bump", "kind": "column", "rows": 2, "cols": 1 }))?;
    xdr.run_settled();
    assert_eq!(wizard_preview_cache_builds(xdr.ctx()), xlsx_builds_1 + 1, "app.mutation_seq() bump must invalidate wizard preview cache");
    Ok(())
}

#[test]
fn import_state_unified_encoding_and_unstack_preserve_caller_semantics() -> TestRes {
    // 1. Unified encoding normalizer covers UTF-8 BOM/CRLF, UTF-16*, and Latin-1 consistently.
    assert_eq!(normalize_text_for_encoding("\u{FEFF}a,b\r\n1,2\r3,4", "utf-8"), "a,b\n1,2\n3,4");
    assert_eq!(normalize_text_for_encoding("a\0,\0b\u{FFFD}\n", "utf-16le"), "a,b\n");
    assert_eq!(normalize_text_for_encoding("a\0,\0b\u{FEFF}\n", "UTF-16"), "a,b\n");
    assert_eq!(normalize_text_for_encoding("\u{201C}Hi\u{201D}\u{00A0}\u{2014}\u{00A0}\u{2018}ok\u{2019}", "Latin-1"), "\"Hi\" - 'ok'");

    // 2. Unified unstack_cell_grid preserves both FirstSeen/trim (commit) and Lexicographic/value_col (wizard) semantics.
    let preset = curvebook_ui_egui::i18n::LocalePreset::for_locale("en");
    let grid = vec![
        vec![Cell::text("Grp"), Cell::text("Val1"), Cell::text("Val2")],
        vec![Cell::text("Zeta"), Cell::number(1.0), Cell::number(10.0)],
        vec![Cell::text(" "), Cell::number(2.0), Cell::number(20.0)],
        vec![Cell::text("Alpha"), Cell::number(3.0), Cell::number(30.0)],
        vec![Cell::text("Zeta"), Cell::number(4.0), Cell::number(40.0)],
    ];

    let commit_out = unstack_cell_grid(
        &grid[1..],
        UnstackGridOptions {
            group_col: 0,
            value_col: None,
            skip_header_row: false,
            trim_and_skip_empty_keys: true,
            fill_missing_value_with_empty: true,
            group_order: UnstackGroupOrder::FirstSeen,
            max_groups: Some(curvebook_doc::MAX_DATA_SETS),
            max_cells: curvebook_doc::MAX_SHEET_CELLS,
            include_header_row_in_cell_budget: false,
        },
        &preset,
    )?;
    assert_eq!(commit_out.headers, vec!["Zeta", "Alpha"]);
    assert_eq!(commit_out.body_rows.len(), 2);
    assert_eq!(commit_out.body_rows[0][0].value.finite_f64(), Some(1.0));
    assert_eq!(commit_out.body_rows[0][1].value.finite_f64(), Some(3.0));
    assert_eq!(commit_out.body_rows[1][0].value.finite_f64(), Some(4.0));
    assert!(commit_out.body_rows[1][1].is_empty());

    let wiz_out = unstack_cell_grid(
        &grid,
        UnstackGridOptions {
            group_col: 0,
            value_col: Some(2),
            skip_header_row: true,
            trim_and_skip_empty_keys: false,
            fill_missing_value_with_empty: false,
            group_order: UnstackGroupOrder::Lexicographic,
            max_groups: None,
            max_cells: 50_000,
            include_header_row_in_cell_budget: true,
        },
        &preset,
    )?;
    assert_eq!(wiz_out.headers, vec![" ", "Alpha", "Zeta"]);
    assert_eq!(wiz_out.body_rows[0][0].value.finite_f64(), Some(20.0));
    assert_eq!(wiz_out.body_rows[0][1].value.finite_f64(), Some(30.0));
    assert_eq!(wiz_out.body_rows[0][2].value.finite_f64(), Some(10.0));
    assert_eq!(wiz_out.body_rows[1][2].value.finite_f64(), Some(40.0));
    assert!(wiz_out.omitted_columns_warning.as_deref().is_some_and(|w| w.contains("Value C3")));
    Ok(())
}

/// `CB-1152`: once a generated X cell is excluded its stored slots are frozen copies; after a row
/// insert the grid, copy and find must still show the generator's values (what analyses use).
#[test]
fn generated_x_display_copy_and_find_follow_the_sequence_after_an_exclusion_and_row_insert() -> TestRes {
    let mut tbl = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 0.0, step: 10.0, progression: curvebook_doc::SequenceProgression::Arithmetic },
        SubcolumnMode::Single,
        1,
        4,
    )
    .map_err(err_s)?;
    for (r, y) in [5.0, 6.0, 7.0, 8.0].into_iter().enumerate() {
        tbl.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let sheet_id = SheetId::new("xy-gen");
    let mut doc = ProjectDocument::new("Generated X").map_err(err_s)?;
    doc.data_sheets.push(DataSheet::new(sheet_id.clone(), "Generated", TableArchetype::Xy(tbl)).map_err(err_s)?);
    doc.active_sheet_id = Some(sheet_id.clone());
    let mut app = app_from(doc);
    app.sync_views();
    let stub = Arc::new(StubPlatformClipboardAdapter::new());
    app.set_clipboard_adapter(stub.clone());
    let sid = sheet_id.as_str();
    exec(&mut app, "table.excludeCells", json!({ "sheet_id": sid, "target": "x", "row": 1, "subcol": 0, "excluded": true }))?;
    exec(&mut app, "table.insertRows", json!({ "sheet_id": sid, "at_row": 0, "count": 1 }))?;

    let ds = app.document().data_sheet(&sheet_id).ok_or("sheet")?;
    let TableArchetype::Xy(xy) = &ds.archetype else { return Err(String::from("expected XY")) };
    let analysed: Vec<Option<f64>> = (0..5).map(|r| xy.raw_x_value_at(r)).collect();
    assert_eq!(analysed, vec![Some(0.0), Some(10.0), Some(20.0), Some(30.0), Some(40.0)]);
    let shown: Vec<(Option<f64>, bool)> = (0..5)
        .map(|r| {
            curvebook_ui_egui::grid_view::effective_x_or_time_cell(&ds.archetype, r, 0).map_or((None, false), |c| (c.value.finite_f64(), c.excluded))
        })
        .collect();
    assert_eq!(
        shown,
        vec![(Some(0.0), false), (Some(10.0), false), (Some(20.0), true), (Some(30.0), false), (Some(40.0), false)],
        "grid X must equal the analysed X, with the exclusion following its row"
    );
    let hits = curvebook_ui_egui::egui_shell::sheet_find_bar::find_matches_in_data_sheet(ds, "40", false, true);
    assert!(
        hits.iter().any(|m| matches!(
            m,
            curvebook_ui_egui::egui_shell::sheet_find_bar::DataSheetFindMatch::Cell(c)
                if *c == GridCellCoord::new(4, curvebook_ui_egui::egui_shell::sheet_find_bar::X_OR_TIME_COL_SENTINEL, 0)
        )),
        "Find must locate the generated X value 40, got {hits:?}"
    );

    // Single-cell copy (Edit > Copy intent path).
    app.grid.select_x_cell_for_sheet(&sheet_id, 0, 0);
    commit_single(&mut app, UiIntent::GridCopySelection);
    assert_eq!(stub.last_text().as_deref(), Some("0"), "copying generated X row 0");

    // Rendered cells, then Cmd+C on the excluded generated X cell through the real grid
    // (generated X cells are read-only, so the selection is seeded rather than clicked).
    app.grid.select_x_cell_for_sheet(&sheet_id, 2, 0);
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    for (r, want) in ["0", "10", "20", "30", "40"].iter().enumerate() {
        let text = crate::helpers::widget_value(&driver, &format!("grid.xcell.{r}.0"))?;
        let text = text.as_ref().and_then(|v| v["text"].as_str()).unwrap_or_default().to_owned();
        assert!(text.trim_end_matches('*') == *want, "displayed X row {r}: `{text}` != `{want}`");
    }
    driver.press_egui_key(Key::C, Modifiers::COMMAND);
    assert_eq!(stub.last_text().as_deref(), Some("20*"), "Cmd+C on the excluded generated X cell");
    Ok(())
}
