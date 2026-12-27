//! Shared fixture builders and shell driver helpers for `ui_shell_suite`.
#![forbid(unsafe_code)]
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fmt::Display;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, ChecklistItem, ChecklistStatus, ColumnTable, ConstantValue, DataSheet, GraphKind, GraphSheet,
    GraphicalDataObject, LayoutItem, LayoutSpec, MultipleVariablesTable, ProjectDocument, RectPt, ResultSheet, SheetId, SummaryMeasure,
    TableArchetype, XyTable,
};
use curvebook_engine::Session;
use curvebook_palette::Rgba8;
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::egui_shell::driver::{EguiHumanPathDriver, TextBleedPolicy};
use curvebook_ui_egui::egui_shell::inspect_bridge::render_egui_shell_frame;
use curvebook_ui_egui::egui_shell::{PendingUiIntents, Tokens, UiIntent};
use curvebook_ui_egui::interaction::{KeyModifiers, PointerButton, ViewportMetrics};
use egui::{Modifiers, Pos2, Rect};
use serde_json::{Value, json};

use crate::common::{ShellFixture, ShellTestState, TestRes, call_control, ensure, make_shell_driver, widget_center};
use crate::helpers::{exec, has_widget};

/// Convert any `Display` error into `String`.
pub fn err_str(e: impl Display) -> String {
    e.to_string()
}

/// Map a `Result<T, E>` with a `Display` error into `Result<T, String>`.
pub fn map_err_str<T, E: Display>(r: Result<T, E>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}

/// Execute a sequence of engine commands against `app`.
pub fn exec_batch(app: &mut UiApp, cmds: &[(&str, Value)]) -> TestRes {
    for (cmd, params) in cmds {
        exec(app, cmd, params.clone())?;
    }
    Ok(())
}

/// Mutate a cloned copy of `app`'s [`ProjectDocument`] and install it as the active session.
pub fn edit_doc(app: &mut UiApp, f: impl FnOnce(&mut ProjectDocument) -> TestRes) -> TestRes {
    let mut doc = app.document().clone();
    f(&mut doc)?;
    *app.session_mut() = Session::from_document(doc);
    Ok(())
}

/// Replace `app`'s session document and synchronize views.
pub fn set_doc_and_sync(app: &mut UiApp, doc: ProjectDocument) {
    *app.session_mut() = Session::from_document(doc);
    app.sync_views();
}

/// Wrap a [`ProjectDocument`] in a [`UiApp`].
#[must_use]
pub fn app_from_doc(doc: ProjectDocument) -> UiApp {
    UiApp::from_session(Session::from_document(doc))
}

/// Build a [`UiApp`] from `fixture` with welcome/launcher closed and `inspector_open` set.
#[must_use]
pub fn open_app(fixture: ShellFixture, inspector: bool) -> UiApp {
    let mut app = fixture.into_app();
    (app.nav.welcome.open, app.egui_views.launcher_open, app.nav.inspector_open) = (false, false, inspector);
    app
}

/// Click a sequence of widget IDs on `driver`.
pub fn click_seq<S>(driver: &mut EguiHumanPathDriver<'_, S>, wids: &[&str]) -> TestRes {
    for &wid in wids {
        driver.click_widget_id(wid)?;
    }
    Ok(())
}

/// Secondary-click (right-click) at `pos`.
pub fn rclick<S>(driver: &mut EguiHumanPathDriver<'_, S>, pos: Pos2) -> TestRes {
    driver.click_at_button(pos, PointerButton::Secondary, KeyModifiers::default())
}

/// Secondary-click (right-click) at the center of widget `wid`.
pub fn rclick_wid<S>(driver: &mut EguiHumanPathDriver<'_, S>, wid: &str) -> TestRes {
    rclick(driver, widget_center(driver, wid)?)
}

/// Execute `edit.undo` on `driver`'s app and settle frames.
pub fn undo_settled(driver: &mut EguiHumanPathDriver<'_, ShellTestState>) -> TestRes {
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    driver.run_settled();
    Ok(())
}

/// Push a single UI command intent and commit it immediately on `app`.
pub fn push_ui_commit(app: &mut UiApp, cmd: &str, params: Value) -> TestRes {
    let mut intents = PendingUiIntents::new();
    intents.push_ui(cmd, params);
    intents.commit_if_settled(app, false).map_err(err_str)?;
    Ok(())
}

/// Send a JSON control request and assert `resp["ok"] == true`.
pub fn ctrl_ok(app: &mut UiApp, id: u64, method: &str, params: Option<&Value>) -> Result<Value, String> {
    let req = if let Some(p) = params { json!({ "id": id, "method": method, "params": p }) } else { json!({ "id": id, "method": method }) };
    let resp = call_control(app, &req)?;
    ensure(resp["ok"] == json!(true), format!("control `{method}` failed: {resp}"))?;
    Ok(resp)
}

/// Assert every widget ID in `wids` is present in the current frame.
pub fn assert_present<S>(driver: &EguiHumanPathDriver<'_, S>, wids: &[&str], ctx: &str) {
    for &w in wids {
        assert!(has_widget(driver, w), "{ctx}: missing `{w}`");
    }
}

/// Assert every widget ID in `wids` is absent from the current frame.
pub fn assert_absent<S>(driver: &EguiHumanPathDriver<'_, S>, wids: &[&str], ctx: &str) {
    for &w in wids {
        assert!(!has_widget(driver, w), "{ctx}: unexpected `{w}`");
    }
}

/// Assert `inner` lies inside `outer` within a 1pt tolerance.
pub fn assert_rect_inside(outer: Rect, inner: Rect, label: &str) -> TestRes {
    ensure(
        inner.left() >= outer.left() - 1.0
            && inner.right() <= outer.right() + 1.0
            && inner.top() >= outer.top() - 1.0
            && inner.bottom() <= outer.bottom() + 1.0,
        format!("{label}: inner {inner:?} exceeds outer {outer:?}"),
    )
}

/// Return the active sheet ID as `&str` if set.
#[must_use]
pub fn active_sheet_id_str(app: &UiApp) -> Option<&str> {
    app.document().active_sheet_id.as_ref().map(SheetId::as_str)
}

/// Look up a [`DataSheet`] by ID.
pub fn data_sheet<'a>(app: &'a UiApp, id: &str) -> Result<&'a DataSheet, String> {
    app.document().data_sheet(&SheetId::new(id)).ok_or_else(|| format!("missing data sheet `{id}`"))
}

/// Look up a [`GraphSheet`] by ID.
pub fn graph_sheet<'a>(app: &'a UiApp, id: &str) -> Result<&'a GraphSheet, String> {
    app.document().graph_sheet(&SheetId::new(id)).ok_or_else(|| format!("missing graph sheet `{id}`"))
}

/// Look up a [`ResultSheet`] by [`SheetId`].
pub fn result_sheet<'a>(app: &'a UiApp, id: &SheetId) -> Result<&'a ResultSheet, String> {
    app.document().result_sheet(id).ok_or_else(|| format!("missing result sheet `{}`", id.as_str()))
}

/// Look up a [`LayoutSpec`] by layout sheet ID.
pub fn layout_spec<'a>(app: &'a UiApp, id: &str) -> Result<&'a LayoutSpec, String> {
    app.document().layout_sheet(&SheetId::new(id)).map(|l| &l.spec).ok_or_else(|| format!("missing layout `{id}`"))
}

/// Look up an info-sheet constant value by name.
#[must_use]
pub fn info_const<'a>(app: &'a UiApp, sid: &str, name: &str) -> Option<&'a ConstantValue> {
    app.document().info_sheet(&SheetId::new(sid)).and_then(|s| s.get_constant(name)).map(|c| &c.value)
}

/// Look up a [`ColumnTable`] on data sheet `id`.
pub fn col_table<'a>(app: &'a UiApp, id: &str) -> Result<&'a ColumnTable, String> {
    match &data_sheet(app, id)?.archetype {
        TableArchetype::Column(c) => Ok(c),
        other => Err(format!("expected Column on `{id}`, got {other:?}")),
    }
}

/// Look up an [`XyTable`] on data sheet `id`.
pub fn xy_table<'a>(app: &'a UiApp, id: &str) -> Result<&'a XyTable, String> {
    match &data_sheet(app, id)?.archetype {
        TableArchetype::Xy(xy) => Ok(xy),
        other => Err(format!("expected Xy on `{id}`, got {other:?}")),
    }
}

/// Look up a [`MultipleVariablesTable`] on data sheet `id`.
pub fn mv_table<'a>(app: &'a UiApp, id: &str) -> Result<&'a MultipleVariablesTable, String> {
    match &data_sheet(app, id)?.archetype {
        TableArchetype::MultipleVariables(mv) => Ok(mv),
        other => Err(format!("expected MV on `{id}`, got {other:?}")),
    }
}

/// Read the full (untruncated) label of `wid` if present, falling back to its visible label.
pub fn full_widget_label<S>(driver: &EguiHumanPathDriver<'_, S>, wid: &str) -> Result<String, String> {
    let e = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?;
    Ok(e.full_label.clone().unwrap_or_else(|| e.label.clone()))
}

/// Return `true` when `intents` contains an `EngineCommand` with `cmd` matching `pred`.
pub fn has_engine_cmd(intents: &PendingUiIntents, cmd: &str, pred: impl Fn(&Value) -> bool) -> bool {
    intents.intents().iter().any(|i| matches!(i, UiIntent::EngineCommand { command_id, params } if command_id == cmd && pred(params)))
}

/// Return `true` when `intents` contains a `UiCommand` with `cmd` matching `pred`.
pub fn has_ui_cmd(intents: &PendingUiIntents, cmd: &str, pred: impl Fn(&Value) -> bool) -> bool {
    intents.intents().iter().any(|i| matches!(i, UiIntent::UiCommand { command_id, params } if command_id == cmd && pred(params)))
}

/// Standard `egui::Modifiers` for Command/Ctrl shortcuts.
#[must_use]
pub fn cmd_modifiers() -> Modifiers {
    Modifiers { command: true, mac_cmd: true, ..Modifiers::NONE }
}

/// Standard `KeyModifiers` with `meta: true`.
#[must_use]
pub fn cmd_key_modifiers() -> KeyModifiers {
    KeyModifiers { meta: true, ..Default::default() }
}

/// Return `true` when cell `(r, c, 0)` on `sheet` is excluded.
#[must_use]
pub fn cell_excluded(sheet: &DataSheet, r: usize, c: usize) -> bool {
    sheet.cell(CellCoord::new(r, c, 0)).is_some_and(|cell| cell.excluded)
}

/// Return `true` when cell `(r, c, 0)` on `sheet` is empty.
#[must_use]
pub fn cell_is_empty(sheet: &DataSheet, r: usize, c: usize) -> bool {
    sheet.cell(CellCoord::new(r, c, 0)).is_some_and(Cell::is_empty)
}

/// Standard [`GraphicalDataObject::BarWithReplicates`] used in studio/graph fixtures.
#[must_use]
pub fn bar_gdo() -> GraphicalDataObject {
    GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Mean,
        fill_color: Rgba8::rgb(40, 120, 220),
        border_color: Rgba8::BLACK,
        border_width_pt: 1.0,
        replicate_overlay: None,
    }
}

/// Construct a [`ChecklistItem`] with `remediation: None`.
#[must_use]
pub fn checklist_item(assumption: &str, status: ChecklistStatus, metric: &str, explanation: &str) -> ChecklistItem {
    ChecklistItem {
        assumption: assumption.to_owned(),
        status,
        diagnostic_metric: Some(metric.to_owned()),
        explanation: explanation.to_owned(),
        remediation: None,
    }
}

/// Build a two-item composite [`LayoutSpec`] (panel `A` + text callout) for layout tests.
#[must_use]
pub fn composite_layout_spec() -> LayoutSpec {
    LayoutSpec {
        items: vec![
            LayoutItem::LiveGraph {
                id: "panel-a".into(),
                graph_sheet_id: SheetId::from("graph-1"),
                bounds_pt: RectPt::new(24.0, 32.0, 320.0, 220.0),
                scale_percent: 100.0,
                badge_override: Some("A".into()),
            },
            LayoutItem::TextCallout {
                id: "callout-1".into(),
                bounds_pt: RectPt::new(360.0, 48.0, 160.0, 64.0),
                markdown: "Composite publication figure panel".into(),
                font_size_pt: 11.0,
            },
        ],
        ..LayoutSpec::default()
    }
}

/// Build a settled shell driver using caller-supplied `egui::FontDefinitions`.
#[must_use]
pub fn make_driver_with_fonts(app: UiApp, metrics: ViewportMetrics, fonts: egui::FontDefinitions) -> EguiHumanPathDriver<'static, ShellTestState> {
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(ShellTestState::new(app), metrics, tokens, fonts, |ui, meta, st| {
        let rep = render_egui_shell_frame(ui, &st.app, &mut st.views, meta, &mut st.intents);
        (st.leading_rect_pt, st.trailing_rect_pt, st.footer_rect_pt) = (rep.leading_dock_rect_pt, rep.trailing_dock_rect_pt, rep.footer_rect_pt);
    });
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.set_post_frame_hook(|st, settled| {
        if settled {
            st.app.egui_views = st.views.clone();
            let _ = st.intents.commit_if_settled(&mut st.app, false);
            st.views = st.app.egui_views.clone();
        } else {
            st.intents.clear();
        }
    });
    driver.run_settled();
    driver
}

/// Build a [`UiApp`] with a 3-row, 2-series row-titled XY sheet (`ds-xy`) and initialized graph (`gs-1`).
pub fn seed_xy_row_titled_app() -> Result<UiApp, String> {
    let mut app = ShellFixture::new("Dose Response Project")
        .with_xy("ds-xy", "Dose Response", "X", &[1.0, 2.0, 4.0], &[("Y1", &[10.0, 25.0, 50.0]), ("Y2", &[12.0, 28.0, 52.0])])
        .with_graph("gs-1", "Dose Curve", "ds-xy", None, true)
        .with_active_sheet("ds-xy")
        .into_app();
    exec(&mut app, "table.setRowTitles", json!({ "sheet_id": "ds-xy", "titles": ["Control", "Low Dose", "High Dose"] }))?;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    Ok(app)
}

/// Seed a document, run `kind` analysis via engine, and return `(app, driver, res_id)` with the edit-analysis modal open.
pub fn seed_analysis_edit_modal(
    doc: ProjectDocument,
    source_id: &str,
    res_id: &str,
    kind: AnalysisKind,
) -> (UiApp, EguiHumanPathDriver<'static, ShellTestState>, SheetId) {
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    let spec = AnalysisSpec::new(res_id, source_id, kind).expect("valid analysis spec");
    let _ = app.execute_command("analysis.run", json!({ "spec": serde_json::to_value(&spec).expect("serialize spec") })).expect("run analysis");
    let rid = SheetId::new(res_id);
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": rid.as_str() })).expect("select result");
    let doc_snap = app.document().clone();
    let _ = app.canvas_dialogs.open_edit_parameters(&doc_snap, &rid);
    app.sync_views();
    let app_clone = app.clone();
    let driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 840.0, 1.0));
    (app_clone, driver, rid)
}

/// Open the Edit Analysis Parameters modal on `driver` for `res_id` and settle.
pub fn open_edit_modal(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, res_id: &SheetId) {
    let doc_snap = driver.state().app.document().clone();
    let _ = driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_snap, res_id);
    crate::common::sync_app_to_driver(driver);
}

/// Look up the first scalar matching `key` on a [`ResultSheet`] regardless of `data_set_index`.
#[must_use]
pub fn any_result_scalar(rs: &ResultSheet, key: &str) -> f64 {
    rs.scalars.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("missing scalar `{key}` on `{}`", rs.id.as_str())).value
}

/// Build a 2-series XY sheet and initialized XY graph in a [`ProjectDocument`].
pub fn make_xy_and_graph_doc(project_title: &str, data_id: &str, graph_id: &str) -> Result<(ProjectDocument, SheetId, SheetId), String> {
    let (mut doc, ds_id) = crate::common::seed_xy_doc(
        project_title,
        data_id,
        "Assay XY",
        "X",
        &[1.0, 2.0, 3.0, 4.0],
        &[("Y1", &[10.0, 20.0, 30.0, 40.0]), ("Y2", &[15.0, 25.0, 35.0, 45.0])],
    )?;
    let ds = doc.data_sheet(&ds_id).ok_or_else(|| String::from("missing seeded xy sheet"))?.clone();
    let gid = SheetId::try_new(graph_id).map_err(err_str)?;
    let mut gs = GraphSheet::new_uninitialized_for_data(gid.clone(), &ds).map_err(err_str)?;
    gs.initialized = true;
    gs.spec.kind = GraphKind::Xy;
    doc.add_graph_sheet(gs).map_err(err_str)?;
    doc.active_sheet_id = Some(ds_id.clone());
    Ok((doc, ds_id, gid))
}
