//! Suite-local helper utilities for `ui_audit_suite`.
#![forbid(unsafe_code)]
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, GraphKind, GraphSheet, MultipleVariablesTable, ProjectDocument,
    ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SubcolumnMode, TableArchetype, VariableRole, XyTable,
};
use curvebook_engine::{CommandOutcome, Session};
use curvebook_ui_egui::control_io::{dispatch_gui_action, dispatch_ui_command};
use curvebook_ui_egui::egui_shell::driver::{BETA_LOCALE_CODES, EguiHumanPathDriver, TextBleedPolicy, build_driver_font_definitions};
use curvebook_ui_egui::egui_shell::inspect_bridge::{check_accesskit_scrollbar_non_overlap, render_egui_shell_frame};
use curvebook_ui_egui::egui_shell::{EguiShellViewState, FrameInspectMeta, PendingUiIntents, Tokens};
use curvebook_ui_egui::inspect::ParityViolation;
use curvebook_ui_egui::interaction::{KeyModifiers, ViewportMetrics};
use curvebook_ui_egui::{UiApp, UiThemeMode};
use egui::{Pos2, Rect, Vec2};
use serde_json::{Value, json};

use crate::common::{ShellTestState, TestRes, ensure, make_shell_driver_with_state, replace_focused_text, sync_app_to_driver, widget_center};

pub fn exec(app: &mut UiApp, cmd: &str, params: Value) -> Result<CommandOutcome, String> {
    app.execute_command(cmd, params).map_err(|e| format!("{cmd}: {e}"))
}

/// Select `id` on `app` via `sheet.select`.
pub fn select_sheet_app(app: &mut UiApp, id: &str) -> TestRes {
    exec(app, "sheet.select", json!({ "sheet_id": id })).map(|_| ())
}

/// Select `id` on `app`, dismiss welcome/dialogs, notify `canvas_dialogs`, and sync views.
pub fn select_sheet_app_synced(app: &mut UiApp, id: &str) -> TestRes {
    select_sheet_app(app, id)?;
    app.nav.welcome.open = false;
    let doc = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc, &SheetId::from(id));
    app.canvas_dialogs.close_dialog();
    app.sync_views();
    Ok(())
}

/// Select `sheet_id` on `driver.state_mut().app` and settle frames without overwriting `driver.state().views`.
pub fn select_sheet_driver(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, sheet_id: &str) -> TestRes {
    select_sheet_app(&mut driver.state_mut().app, sheet_id)?;
    driver.run_settled();
    Ok(())
}

pub fn gui(app: &mut UiApp, action: &str, params: Value) -> Result<Value, String> {
    dispatch_gui_action(app, action, params).map_err(|e| format!("{action}: {e}"))
}

pub fn ui_cmd(app: &mut UiApp, cmd: &str, params: Value) -> Result<Option<Value>, String> {
    dispatch_ui_command(app, cmd, &params)
}

pub fn call_egui_control(app: &mut UiApp, req: &Value) -> Result<Value, String> {
    let line = serde_json::to_string(req).map_err(|e| format!("serialize egui control request: {e}"))?;
    let raw = app.dispatch_control_line(&line);
    serde_json::from_str(&raw).map_err(|e| format!("parse egui control response `{raw}`: {e}"))
}

pub fn seed_xy_app(xs: &[f64], ys: &[f64]) -> (UiApp, SheetId) {
    let mut tbl = XyTable::new(SubcolumnMode::Single, 1, xs.len()).unwrap();
    tbl.x_title = String::from("Conc");
    tbl.data_sets[0].title = String::from("Response");
    for (r, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
        tbl.x_cells[r][0] = Cell::number(x);
        tbl.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let sid = SheetId::new("xy-1");
    let mut doc = ProjectDocument::new("XY Test").unwrap();
    doc.data_sheets.push(DataSheet::new(sid.clone(), "Dose Response", TableArchetype::Xy(tbl)).unwrap());
    doc.active_sheet_id = Some(sid.clone());
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    (app, sid)
}

pub fn seed_column_app(cols: &[(&str, &[f64])], hint: ColumnDesignHint) -> (UiApp, SheetId) {
    let rows = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(0);
    let mut tbl = ColumnTable::new(hint, cols.len(), rows).unwrap();
    for (ci, (title, vals)) in cols.iter().enumerate() {
        tbl.data_sets[ci].title = (*title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            tbl.data_sets[ci].cells[r][0] = Cell::number(v);
        }
    }
    let sid = SheetId::new("col-1");
    let mut doc = ProjectDocument::new("Column Test").unwrap();
    doc.data_sheets.push(DataSheet::new(sid.clone(), "Groups", TableArchetype::Column(tbl)).unwrap());
    doc.active_sheet_id = Some(sid.clone());
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    (app, sid)
}

pub fn seed_mv_app(col_count: usize, rows: usize) -> (UiApp, SheetId) {
    let mut mv = MultipleVariablesTable::new(col_count, rows).unwrap();
    for (c, vc) in mv.variables.iter_mut().enumerate() {
        vc.title = format!("V{}", c + 1);
        if c == 0 {
            vc.role = VariableRole::Categorical;
            for r in 0..rows {
                vc.cells[r] = Cell::text(if r % 2 == 0 { "Ctrl" } else { "Tx" });
            }
        } else {
            vc.role = VariableRole::Continuous;
            for r in 0..rows {
                vc.cells[r] = Cell::number(((r + 1) * (c + 1)) as f64);
            }
        }
    }
    let sid = SheetId::new("mv-1");
    let mut doc = ProjectDocument::new("MV Test").unwrap();
    doc.data_sheets.push(DataSheet::new(sid.clone(), "MV Sheet", TableArchetype::MultipleVariables(mv)).unwrap());
    doc.active_sheet_id = Some(sid.clone());
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    (app, sid)
}

pub fn make_commit_driver(app: UiApp) -> EguiHumanPathDriver<'static, ShellTestState> {
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::new(1280.0, 800.0, 1.0), tokens)
}

pub fn run_egui_pass_with_ctx<R>(
    ctx: &egui::Context,
    size: Vec2,
    input: egui::RawInput,
    central: bool,
    mut draw: impl FnMut(&egui::Context, &mut egui::Ui) -> R,
) -> Result<R, String> {
    let mut raw = input;
    raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, size));
    let mut out = None;
    let mut full = ctx.run_ui(raw, |ui| {
        if central {
            egui::CentralPanel::default().show(ui, |ui| {
                let c = ui.ctx().clone();
                out = Some(draw(&c, ui));
            });
        } else {
            let c = ui.ctx().clone();
            out = Some(draw(&c, ui));
        }
    });
    full.textures_delta.clear();
    out.ok_or_else(|| String::from("egui pass did not execute"))
}

pub fn click_input(pos: Pos2) -> egui::RawInput {
    egui::RawInput {
        events: vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
        ..egui::RawInput::default()
    }
}

pub fn make_human_driver(doc: ProjectDocument) -> EguiHumanPathDriver<'static, ShellTestState> {
    make_shell_driver_with_state(ShellTestState::from_doc_human(doc), ViewportMetrics::default(), Tokens::default())
}

pub fn make_merge_driver(app: UiApp, w: f64, h: f64) -> EguiHumanPathDriver<'static, ShellTestState> {
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(w, h, 1.0), tokens)
}

pub fn run_panel_driver<S, F>(state: S, w: f64, h: f64, render: F) -> EguiHumanPathDriver<'static, S>
where
    S: 'static,
    F: FnMut(&mut egui::Ui, &mut FrameInspectMeta, &mut S) + 'static,
{
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        state,
        ViewportMetrics::new(w, h, 1.0),
        Tokens::default(),
        build_driver_font_definitions(),
        render,
    );
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.run_settled();
    driver
}

pub fn has_widget<S>(driver: &EguiHumanPathDriver<'_, S>, wid: &str) -> bool {
    driver.frame_meta().find_by_widget_id(wid).is_some()
}

pub fn widget_enabled<S>(driver: &EguiHumanPathDriver<'_, S>, wid: &str) -> Result<bool, String> {
    Ok(driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?.enabled)
}

pub fn widget_label<S>(driver: &EguiHumanPathDriver<'_, S>, wid: &str) -> Result<String, String> {
    Ok(driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?.label.clone())
}

pub fn widget_value<S>(driver: &EguiHumanPathDriver<'_, S>, wid: &str) -> Result<Option<Value>, String> {
    Ok(driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?.value.clone())
}

pub fn open_edit_params_driver(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, sheet_id: &SheetId) -> TestRes {
    let doc = driver.state().app.document().clone();
    ensure(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc, sheet_id), format!("open_edit_parameters({sheet_id}) failed"))?;
    sync_app_to_driver(driver);
    Ok(())
}

pub fn open_graph_inspector_driver(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, sheet_id: &SheetId, tab: &str) -> TestRes {
    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(
        &mut driver.state_mut().app,
        "ui.inspector.open",
        &serde_json::json!({ "sheet_id": sheet_id.as_str(), "tab": tab }),
    )
    .map_err(|e| e.to_string())?;
    sync_app_to_driver(driver);
    Ok(())
}

/// Scroll the Trailing Studio Graph Inspector until `wid` is visibly clipped inside the viewport.
pub fn scroll_inspector_to(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str) -> TestRes {
    let is_vis = |drv: &EguiHumanPathDriver<'_, ShellTestState>| {
        drv.frame_meta().find_by_widget_id(wid).is_some_and(|e| e.clipped_rect.is_positive() && e.clipped_rect.height() >= 8.0)
    };
    if is_vis(driver) {
        return Ok(());
    }
    let dock = driver.state().trailing_rect_pt.ok_or_else(|| format!("Graph Inspector closed while scrolling to `{wid}`"))?;
    let anchor = Pos2::new(dock.center().x, dock.top() + (dock.height() * 0.55).max(80.0));
    for _ in 0..24 {
        driver.wheel_at(anchor, Vec2::new(0.0, -140.0))?;
        if is_vis(driver) {
            return Ok(());
        }
    }
    for _ in 0..24 {
        driver.wheel_at(anchor, Vec2::new(0.0, 140.0))?;
        if is_vis(driver) {
            return Ok(());
        }
    }
    Err(format!("widget `{wid}` not found after scrolling Graph Inspector"))
}

/// Scroll the Graph Inspector to `wid` and click it.
pub fn inspector_click(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str) -> TestRes {
    scroll_inspector_to(driver, wid)?;
    driver.click_widget_id(wid)
}

/// Scroll the Graph Inspector to textbox `wid` and replace its text.
pub fn inspector_set_textbox(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, text: &str) -> TestRes {
    scroll_inspector_to(driver, wid)?;
    crate::common::set_textbox(driver, wid, text)
}

/// Scroll the Graph Inspector to textbox `wid`, replace its text, and press `Enter`.
pub fn inspector_set_textbox_commit(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, text: &str) -> TestRes {
    inspector_set_textbox(driver, wid, text)?;
    driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
    Ok(())
}

/// Construct a [`ResultSheet`] with optional `custom_title`, marked [`ResultStatus::UpToDate`].
pub fn make_result_sheet(id: &str, src: &str, title: Option<&str>, kind: AnalysisKind) -> Result<ResultSheet, String> {
    let mut sp = AnalysisSpec::new(id, src, kind).map_err(|e| e.to_string())?;
    sp.custom_title = title.map(str::to_owned);
    let mut rs = ResultSheet::new(sp).map_err(|e| e.to_string())?;
    rs.status = ResultStatus::UpToDate;
    Ok(rs)
}

pub fn make_result_tab(id: &str, title: &str, kind: ResultTabKind, headers: &[&str], row_labels: &[&str], rows: Vec<Vec<ResultCell>>) -> ResultTab {
    ResultTab {
        id: id.to_owned(),
        title: title.to_owned(),
        kind,
        column_headers: headers.iter().map(|s| (*s).to_owned()).collect(),
        row_labels: row_labels.iter().map(|s| (*s).to_owned()).collect(),
        rows,
        footnotes: Vec::new(),
    }
}

/// Build a [`UiApp`] with welcome/launcher closed and views synced (without `human_path_only`).
pub fn new_shell_app(doc: ProjectDocument) -> UiApp {
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.sync_views();
    app
}

/// Build a [`UiApp`] with welcome/launcher closed and `human_path_only` enabled.
pub fn new_human_app(doc: ProjectDocument) -> UiApp {
    let mut app = new_shell_app(doc);
    app.set_human_path_only(true);
    app
}

/// Build a settled [`EguiHumanPathDriver`] with synchronous chart rasterization.
pub fn make_sync_driver_metrics(app: UiApp, metrics: ViewportMetrics) -> EguiHumanPathDriver<'static, ShellTestState> {
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    make_shell_driver_with_state(ShellTestState::new(app).with_sync_raster(), metrics, tokens)
}

/// Build a settled [`EguiHumanPathDriver`] with synchronous rasterization at `w × h` (`1.0x`).
pub fn make_sync_driver(app: UiApp, w: f64, h: f64) -> EguiHumanPathDriver<'static, ShellTestState> {
    make_sync_driver_metrics(app, ViewportMetrics::new(w, h, 1.0))
}

/// Build a settled `human_path_only` driver with synchronous rasterization from `doc` at `w × h` (`1.0x`).
pub fn make_human_sync_driver(doc: ProjectDocument, w: f64, h: f64) -> EguiHumanPathDriver<'static, ShellTestState> {
    make_sync_driver(new_human_app(doc), w, h)
}

/// Execute an engine command on `app` and return its JSON payload.
pub fn run_cmd(app: &mut UiApp, cmd: &str, params: Value) -> Result<Value, String> {
    app.execute_command(cmd, params).map(|o| o.payload).map_err(|e| format!("{cmd}: {e}"))
}

/// Execute an analysis/transform command on `app` and parse its returned `sheet_id`.
pub fn run_sheet_cmd(app: &mut UiApp, cmd: &str, params: Value) -> Result<SheetId, String> {
    let payload = run_cmd(app, cmd, params)?;
    let raw = payload.get("sheet_id").and_then(Value::as_str).ok_or_else(|| format!("{cmd}: missing sheet_id"))?;
    SheetId::try_new(raw).map_err(|e| e.to_string())
}

/// Open a dialog via `ui.invoke_menu` on `app` and sync views.
pub fn dispatch_open_dialog(app: &mut UiApp, cmd_id: &str, params: Value) -> TestRes {
    let _ = dispatch_gui_action(app, "ui.invoke_menu", json!({ "command_id": cmd_id, "params": params })).map_err(|e| e.to_string())?;
    app.sync_views();
    Ok(())
}

/// Open a dialog via `ui.invoke_menu` on `driver` and settle.
pub fn open_menu_dialog(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, cmd_id: &str, params: Value) -> TestRes {
    dispatch_open_dialog(&mut driver.state_mut().app, cmd_id, params)?;
    sync_app_to_driver(driver);
    Ok(())
}

fn open_dialog_sync(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, ok: bool, msg: String) -> TestRes {
    ensure(ok, msg)?;
    sync_app_to_driver(driver);
    Ok(())
}

/// Open the Graph Inspector for `gid` on `driver` via the real human path (selecting `gid`,
/// clicking `toolbar.format` if collapsed, and selecting `inspector.graph.tab.{tab}`).
pub fn open_graph_inspector(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, gid: &SheetId, tab: &str) -> TestRes {
    if driver.state().app.document().active_sheet_id.as_ref() != Some(gid) {
        let _ = driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": gid.as_str() })).map_err(|e| e.to_string())?;
        sync_app_to_driver(driver);
    }
    let tab_wid = format!("inspector.graph.tab.{tab}");
    if driver.frame_meta().find_by_widget_id(&tab_wid).is_none() {
        driver.click_widget_id("toolbar.format")?;
    }
    driver.click_widget_id(&tab_wid)
}

/// Ensure the `Advanced` disclosure section is expanded on the active Graph Inspector tab (`"data"`, `"axes"`, or `"annotations"`).
pub fn ensure_inspector_advanced(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, tab: &str) -> TestRes {
    let gi = &driver.state().views.trailing_studio.graph_inspector;
    let (open, wid) = match tab {
        "axes" => (gi.axes_advanced_open, "inspector.graph.axes.advanced_toggle"),
        "annotations" => (gi.annotations_advanced_open, "inspector.graph.annotations.advanced_toggle"),
        _ => (gi.data_advanced_open, "inspector.graph.data.advanced_toggle"),
    };
    if !open {
        scroll_inspector_to(driver, wid)?;
        driver.click_widget_id(wid)?;
    }
    Ok(())
}

/// Open `BubblePlotInspector` for `gid` on `driver` and settle.
pub fn open_bubble_plot(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, gid: &SheetId) -> TestRes {
    let doc = driver.state().app.document().clone();
    let ok = driver.state_mut().app.canvas_dialogs.open_bubble_plot(&doc, gid);
    open_dialog_sync(driver, ok, format!("failed to open BubblePlotInspector for `{gid}`"))
}

/// Click a sequence of widget IDs in order, scrolling the Graph Inspector automatically for `inspector.*` targets.
pub fn click_all(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wids: &[&str]) -> TestRes {
    for &wid in wids {
        if wid.starts_with("inspector.graph.") && !wid.starts_with("inspector.graph.tab.") {
            scroll_inspector_to(driver, wid)?;
        }
        driver.click_widget_id(wid)?;
    }
    Ok(())
}

/// Assert every widget ID in `wids` is present in `driver.frame_meta()`.
pub fn assert_widgets<S>(driver: &EguiHumanPathDriver<'_, S>, wids: &[&str]) -> TestRes {
    for &wid in wids {
        ensure(driver.frame_meta().find_by_widget_id(wid).is_some(), format!("missing widget `{wid}`"))?;
    }
    Ok(())
}

/// Assert `wid` is rendered in `driver.frame_meta()` with `entry.enabled == expected`.
pub fn assert_widget_enabled<S>(driver: &EguiHumanPathDriver<'_, S>, wid: &str, expected: bool) -> TestRes {
    let entry = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing widget `{wid}`"))?;
    ensure(entry.enabled == expected, format!("widget `{wid}`: expected enabled={expected}, got {}", entry.enabled))
}

/// Double-click at an explicit screen coordinate `pos`.
pub fn dclick_at<S>(driver: &mut EguiHumanPathDriver<'_, S>, pos: Pos2) -> TestRes {
    driver.click_at(pos)?;
    driver.click_at(pos)
}

/// Double-click `wid` at its rendered center.
pub fn dbl_click_widget<S>(driver: &mut EguiHumanPathDriver<'_, S>, wid: &str) -> TestRes {
    dclick_at(driver, widget_center(driver, wid)?)
}

/// Double-click an inline-editable widget, replace its text, and press `commit_key` (`"Enter"` or `"Escape"`).
pub fn inline_edit_widget<S>(driver: &mut EguiHumanPathDriver<'_, S>, wid: &str, text: &str, commit_key: &str) -> TestRes {
    dbl_click_widget(driver, wid)?;
    replace_focused_text(driver, text)?;
    driver.press_key(commit_key, KeyModifiers::default())
}

/// Attach an initialized [`GraphSheet`] of `kind` backed by `ds_id` to `doc`.
pub fn add_init_graph(doc: &mut ProjectDocument, ds_id: &SheetId, gid: &str, kind: GraphKind) -> Result<SheetId, String> {
    let ds = doc.data_sheet(ds_id).ok_or_else(|| format!("missing data sheet `{ds_id}`"))?.clone();
    let id = SheetId::try_new(gid).map_err(|e| e.to_string())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(id.clone(), &ds).map_err(|e| e.to_string())?;
    gs.initialized = true;
    gs.spec.kind = kind;
    doc.add_graph_sheet(gs).map_err(|e| e.to_string())?;
    Ok(id)
}

/// Build a seeded [`MultipleVariablesTable`] [`DataSheet`].
pub fn build_mv_sheet(
    id: &str,
    title: &str,
    cols: &[(&str, VariableRole)],
    rows: usize,
    fill: impl FnOnce(&mut MultipleVariablesTable),
) -> Result<DataSheet, String> {
    let mut mv = MultipleVariablesTable::new(cols.len(), rows).map_err(|e| e.to_string())?;
    for (c, &(col_title, role)) in cols.iter().enumerate() {
        mv.variables[c].title = col_title.to_owned();
        mv.variables[c].role = role;
        mv.variables[c].role_inferred = false;
    }
    fill(&mut mv);
    DataSheet::new(SheetId::try_new(id).map_err(|e| e.to_string())?, title, TableArchetype::MultipleVariables(mv)).map_err(|e| e.to_string())
}

/// Filter modal parity violations excluding canvas backdrop/overlay widgets covered by R13 modals.
pub fn r13_modal_parity_violations(report: &curvebook_ui_egui::inspect::ParityReport) -> Vec<&ParityViolation> {
    report
        .violations
        .iter()
        .filter(|v| {
            v.widget_id != "canvas.viewport"
                && v.widget_id != "canvas.split.viewport"
                && !v.widget_id.starts_with("canvas.layout_panel.")
                && !v.widget_id.starts_with("canvas.graph_ann.")
                && !v.widget_id.starts_with("canvas.image.handle.")
                && !v.widget_id.starts_with("canvas.line.handle.")
        })
        .collect()
}

/// Measure whether `render_egui_shell_frame` reports `grid_overlay_shown` for `app`.
pub fn render_grid_overlay_shown(app: &UiApp) -> bool {
    let ctx = egui::Context::default();
    let mut views = app.egui_views.clone();
    views.canvas_view.synchronous_raster = true;
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::new();
    let mut shown = false;
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() },
        |ui| {
            shown = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents).grid_overlay_shown;
        },
    );
    out.textures_delta.clear();
    shown
}

/// Verify all Beta locales × `{640x420, 1440x600}` modal capture, 3 themes × `{1.0x, 2.0x}` DPI, and AccessKit non-overlap.
pub fn verify_r13_matrix_and_accesskit(
    base_app: UiApp,
    locale_cases: &[(&str, Value)],
    theme_cases: &[(&str, Value)],
    open_ak_dialog: impl FnOnce(&mut UiApp) -> bool,
) -> TestRes {
    ensure(BETA_LOCALE_CODES.len() == 15, format!("expected 15 beta locales, got {}", BETA_LOCALE_CODES.len()))?;
    for locale in BETA_LOCALE_CODES {
        for [w_pt, h_pt] in [[640.0_f64, 420.0], [1440.0, 600.0]] {
            for (cmd_id, params) in locale_cases {
                let mut app = base_app.clone();
                ensure(app.set_locale(locale) == locale, format!("set_locale({locale}) fell back"))?;
                dispatch_open_dialog(&mut app, cmd_id, params.clone())?;
                let mut drv = make_sync_driver(app, w_pt, h_pt);
                let parity = drv.verify_pixel_to_hit_box_parity();
                let modal_v = r13_modal_parity_violations(&parity);
                ensure(modal_v.is_empty(), format!("{cmd_id} `{locale}` @ {w_pt}x{h_pt} parity: {modal_v:?}"))?;
                let sb = drv.check_scrollbar_non_overlap();
                ensure(sb.is_empty(), format!("{cmd_id} `{locale}` @ {w_pt}x{h_pt} scrollbar overlap: {sb:?}"))?;

                let outside = egui::pos2(4.0, (h_pt as f32) * 0.5);
                drv.wheel_at(outside, egui::vec2(0.0, -60.0))?;
                drv.click_at(outside)?;
                // Either the scrim captured the click while keeping the modal open, or #33 cleanly
                // dismissed an unchanged modal on outside click.
                let dismissed_cleanly = drv.state().app.canvas_dialogs.active_dialog == curvebook_ui_egui::dialogs_canvas::ActiveDialog::None;
                ensure(drv.state().outside_click_captured || dismissed_cleanly, format!("{cmd_id} `{locale}` click capture"))?;
                ensure(drv.state().outside_wheel_captured, format!("{cmd_id} `{locale}` wheel capture"))?;
            }
        }
    }

    for theme in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        for dpi in [1.0_f64, 2.0] {
            for (cmd_id, params) in theme_cases {
                let mut app = base_app.clone();
                app.set_theme_mode(theme);
                dispatch_open_dialog(&mut app, cmd_id, params.clone())?;
                let drv = make_sync_driver_metrics(app, ViewportMetrics::new(1440.0, 600.0, dpi));
                let parity = drv.verify_pixel_to_hit_box_parity();
                let modal_v = r13_modal_parity_violations(&parity);
                ensure(modal_v.is_empty(), format!("{cmd_id} {theme:?} @ {dpi}x parity: {modal_v:?}"))?;
                ensure(drv.check_scrollbar_non_overlap().is_empty(), format!("{cmd_id} {theme:?} @ {dpi}x scrollbar"))?;
            }
        }
    }

    let mut app_ak = base_app;
    ensure(open_ak_dialog(&mut app_ak), "failed to open AccessKit test dialog")?;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut views = EguiShellViewState::default();
    views.canvas_view.synchronous_raster = true;
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::new();
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 420.0))), ..Default::default() },
        |ui| {
            let _ = render_egui_shell_frame(ui, &app_ak, &mut views, &mut meta, &mut intents);
        },
    );
    out.textures_delta.clear();
    let ak_update = out.platform_output.accesskit_update.as_ref().ok_or("expected AccessKit TreeUpdate")?;
    check_accesskit_scrollbar_non_overlap(ak_update)
}
