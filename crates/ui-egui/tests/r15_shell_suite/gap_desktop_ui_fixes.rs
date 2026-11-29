#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]

//! Regression tests for UI & Inspector gap audit findings:
//! - `GAP-06-02`: `UiApp::execute_command` surfaces non-fatal figure export warnings in `figure_export_warning`,
//!   which the shared shell renders in the status footer (`R0.36`).
//! - `GAP-07-01`: Split-view Trailing Studio reads panel/annotation/media selection from the active canvas view (`primary` vs `secondary_canvas_view`).
//! - `GAP-07-02`: `GridViewState` binds selection (`tool`/`selected_coords`) to its `SheetId`, preventing cross-sheet exclusion or styling in split view.
//! - `GAP-07-04`: `UiApp::open_import_project_mode_dialog` refuses to overwrite an already-open modal dialog.
//! - `GAP-07-06`: Multi-frame drag on Page Layout Panel Width/Height `DragValue` previews live and commits exactly 1 undo entry on release.

use super::common;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, ColumnDesignHint, ColumnTable, CropInsetsPt, CurveSamplePoint, DataSheet, FittedCurveOverlay,
    GraphAnnotation, GraphSheet, LayoutItem, LayoutSheet, LayoutSpec, NonlinearFitSpec, ProjectDocument, RectPt, RegressionOverlaySpec, ResultSheet,
    ResultStatus, SheetId, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_engine::Session;
use curvebook_tools::GridCellCoord;
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::Tokens;
use curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot;
use curvebook_ui_egui::egui_shell::data_grid::resolve_grid_selection;
use curvebook_ui_egui::egui_shell::trailing_studio::GraphStudioTab;
use curvebook_ui_egui::interaction::{KeyModifiers, UiInputEvent, ViewportMetrics, dispatch_ui_event};
use egui::{Event, Modifiers, PointerButton, pos2};
use serde_json::json;

use common::{ShellTestState, make_shell_driver_with_state};

type BoxRes = Result<(), Box<dyn std::error::Error>>;

fn make_col_sheet(id: &str, title: &str, values: &[&[f64]]) -> Result<DataSheet, Box<dyn std::error::Error>> {
    let rows = values.iter().map(|c| c.len()).max().unwrap_or(1);
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, values.len(), rows)?;
    for (c, col_vals) in values.iter().enumerate() {
        for (r, &v) in col_vals.iter().enumerate() {
            table.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    Ok(DataSheet::new(id, title, TableArchetype::Column(table))?)
}

fn make_xy_sheet(id: &str, title: &str, pts: &[(f64, f64)]) -> Result<DataSheet, Box<dyn std::error::Error>> {
    let mut table = XyTable::new(SubcolumnMode::Single, 1, pts.len())?;
    for (r, &(x, y)) in pts.iter().enumerate() {
        table.x_cells[r][0] = Cell::number(x);
        table.data_sets[0].cells[r][0] = Cell::number(y);
    }
    Ok(DataSheet::new(id, title, TableArchetype::Xy(table))?)
}

fn make_live_graph_panel(id: &str, graph_id: &str, x: f64, y: f64, w: f64, h: f64) -> LayoutItem {
    LayoutItem::LiveGraph {
        id: id.to_owned(),
        graph_sheet_id: SheetId::new(graph_id),
        bounds_pt: RectPt::new(x, y, w, h),
        scale_percent: 100.0,
        badge_override: None,
    }
}

fn default_tokens(app: &UiApp) -> Tokens {
    Tokens::from_theme_spec(&app.theme, &app.locale)
}

#[test]
fn gap_06_02_ui_app_figure_export_surfaces_and_clears_warning_banner() -> BoxRes {
    let mut doc = ProjectDocument::new("Export Warning UI")?;
    let ds = make_xy_sheet("xy-1", "Dose", &[(1.0, 2.0), (2.0, 4.1), (3.0, 5.9), (4.0, 8.2)])?;
    doc.add_data_sheet(ds.clone())?;

    let spec = AnalysisSpec::new("rs-fit", "xy-1", AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("linear")))?;
    let mut res = ResultSheet::new(spec)?;
    res.status = ResultStatus::Dirty;
    let pt = |x: f64, y: f64| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![pt(1.0, 2.0), pt(4.0, 8.2)],
    });
    doc.add_result_sheet(res)?;

    let mut graph = GraphSheet::new_uninitialized_for_data("g-1", &ds)?;
    graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("rs-fit"),
        sample_segments: 32,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    doc.add_graph_sheet(graph)?;

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    let out = app.execute_command("export.svg", json!({ "sheet_id": "g-1" }))?;
    assert!(out.warnings.iter().any(|w| w.contains("pending_regression_result")), "expected warning, got {:?}", out.warnings);
    let notice = app.canvas_dialogs.figure_export_warning.clone();
    assert!(
        notice.as_deref().is_some_and(|b| b.contains("pending_regression_result")),
        "figure_export_warning must surface figure export warning, got {notice:?}"
    );
    // `R0.36`: kept apart from `status_banner`, which the Welcome hub reads as an open-file error.
    assert!(app.canvas_dialogs.status_banner.is_none(), "export warning must not land in status_banner");

    // `R0.36`: the shared shell (the only surface the web build has) renders the warning.
    let clean_doc_src = app.document().clone();
    let tokens = default_tokens(&app);
    let st = ShellTestState::new(app).with_commit_all().with_sync_raster();
    let mut driver = make_shell_driver_with_state(st, ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    driver.run_settled();
    let chip = driver.frame_meta().find_by_widget_id("status.figure_export_warning").ok_or("figure export warning is not rendered")?;
    let rendered = chip.full_label.clone().unwrap_or_else(|| chip.label.clone());
    assert!(rendered.contains("pending_regression_result"), "rendered warning text: {rendered:?}");
    assert!(chip.enabled);

    // Clicking the notice dismisses it.
    driver.click_widget_id("status.figure_export_warning")?;
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.figure_export_warning.is_none(), "click must dismiss the notice");
    assert!(driver.frame_meta().find_by_widget_id("status.figure_export_warning").is_none(), "dismissed notice must not render");

    // Mark fit UpToDate; subsequent clean export clears a prior figure export warning.
    let mut clean_doc = clean_doc_src;
    clean_doc.result_sheet_mut(&SheetId::new("rs-fit")).expect("rs-fit").status = ResultStatus::UpToDate;
    let mut clean_app = UiApp::from_session(Session::from_document(clean_doc));
    clean_app.canvas_dialogs.figure_export_warning = notice;
    let clean = clean_app.execute_command("export.svg", json!({ "sheet_id": "g-1" }))?;
    assert!(clean.warnings.is_empty());
    assert!(clean_app.canvas_dialogs.figure_export_warning.is_none(), "clean export should clear prior export warning");
    Ok(())
}

#[test]
fn gap_07_01_split_secondary_canvas_selection_targets_layout_and_graph_inspector() -> BoxRes {
    // 1. Two LayoutSheets in Split Comparison: primary `lay-1` selects panel 0; secondary `lay-2` selects panel 2.
    let mut doc = ProjectDocument::new("Split Layout Inspector")?;
    let ds = make_col_sheet("ds-1", "Data", &[&[1.0, 2.0], &[3.0, 4.0]])?;
    let g1 = GraphSheet::new_uninitialized_for_data("g-1", &ds)?;
    let mut g2 = GraphSheet::new_uninitialized_for_data("g-2", &ds)?;
    g2.spec.annotations.push(GraphAnnotation::EmbeddedImage {
        asset_id: String::from("img-0"),
        bounds_pt: RectPt::new(10.0, 10.0, 60.0, 40.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        lock_aspect_ratio: true,
        border: None,
    });
    g2.spec.annotations.push(GraphAnnotation::EmbeddedImage {
        asset_id: String::from("img-1"),
        bounds_pt: RectPt::new(90.0, 10.0, 80.0, 50.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        lock_aspect_ratio: true,
        border: None,
    });
    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(g1)?;
    doc.add_graph_sheet(g2)?;

    let mut lay1 = LayoutSheet::new("lay-1", "Layout Primary", LayoutSpec::default())?;
    lay1.spec.items = vec![make_live_graph_panel("p1", "g-1", 10.0, 10.0, 100.0, 80.0), make_live_graph_panel("p2", "g-2", 120.0, 10.0, 110.0, 90.0)];
    let mut lay2 = LayoutSheet::new("lay-2", "Layout Secondary", LayoutSpec::default())?;
    lay2.spec.items = vec![
        make_live_graph_panel("s1", "g-1", 10.0, 10.0, 120.0, 80.0),
        make_live_graph_panel("s2", "g-2", 140.0, 10.0, 150.0, 90.0),
        make_live_graph_panel("s3", "g-1", 10.0, 120.0, 240.0, 130.0),
    ];
    doc.add_layout_sheet(lay1)?;
    doc.add_layout_sheet(lay2)?;
    doc.active_sheet_id = Some(SheetId::new("lay-2"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.inspector_open = true;
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(SheetId::new("lay-1"));
    app.split.secondary_sheet_id = Some(SheetId::new("lay-2"));
    let tokens = default_tokens(&app);

    let mut st = ShellTestState::new(app).with_commit_all().with_sync_raster();
    // Primary canvas view holds stale selection panel 0 for lay-1; secondary holds panel 2 for lay-2.
    st.views.canvas_view.active_viewport_sheet = Some(SheetId::new("lay-1"));
    st.views.canvas_view.selected_panel_index = Some(0);
    st.views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
    st.views.center_stage.secondary_canvas_view.active_viewport_sheet = Some(SheetId::new("lay-2"));
    st.views.center_stage.secondary_canvas_view.selected_panel_index = Some(2);

    let mut driver = make_shell_driver_with_state(st, ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    driver.run_settled();

    // Panel Width spinbutton must reflect lay-2's panel 2 (width 240.0 pt), NOT primary's panel 0 (100.0 pt).
    let w_entry = driver.frame_meta().find_by_widget_id("inspector.layout.panel.width_pt").expect("panel width widget");
    assert_eq!(w_entry.value.as_ref().and_then(|v| v.get("panel_index")).and_then(|v| v.as_u64()), Some(2));
    assert_eq!(w_entry.value.as_ref().and_then(|v| v.get("width_pt")).and_then(|v| v.as_f64()), Some(240.0));

    // Clicking Z-order "Send to Back" must reorder panel 2 of lay-2 (moving width 240.0 to index 0) without touching lay-1.
    driver.click_widget_id("inspector.layout.zorder.back")?;
    let lay2_after = driver.state().app.document().layout_sheet(&SheetId::new("lay-2")).expect("lay-2");
    let first_w = match &lay2_after.spec.items[0] {
        LayoutItem::LiveGraph { bounds_pt, .. } => bounds_pt.width,
        _ => panic!("expected LiveGraph"),
    };
    assert_eq!(first_w, 240.0, "Z-order Back in Inspector must move secondary pane's selected panel 2 to index 0");
    let lay1_after = driver.state().app.document().layout_sheet(&SheetId::new("lay-1")).expect("lay-1");
    let lay1_first_w = match &lay1_after.spec.items[0] {
        LayoutItem::LiveGraph { bounds_pt, .. } => bounds_pt.width,
        _ => panic!("expected LiveGraph"),
    };
    assert_eq!(lay1_first_w, 100.0, "primary layout must remain untouched");

    // 2. Graph annotation selection in secondary split pane: Format Image button targets annotation 1 of g-2.
    {
        let st = driver.state_mut();
        st.app.split.primary_sheet_id = Some(SheetId::new("g-1"));
        st.app.split.secondary_sheet_id = Some(SheetId::new("g-2"));
        let _ = st.app.execute_command("sheet.select", json!({ "sheet_id": "g-2" }))?;
        st.views.canvas_view.active_viewport_sheet = Some(SheetId::new("g-1"));
        st.views.canvas_view.selected_graph_annotation = Some(0);
        st.views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
        st.views.center_stage.secondary_canvas_view.active_viewport_sheet = Some(SheetId::new("g-2"));
        st.views.center_stage.secondary_canvas_view.selected_graph_annotation = Some(1);
        st.views.trailing_studio.graph_tab = GraphStudioTab::Canvas;
    }
    driver.run_settled();
    driver.click_widget_id("inspector.canvas.format_image")?;
    assert!(
        matches!(
            &driver.state().app.canvas_dialogs.active_dialog,
            ActiveDialog::FormatImage { sheet_id, target_index: 1, is_layout: false } if sheet_id == &SheetId::new("g-2")
        ),
        "Format Image must target secondary pane's selected annotation 1 on g-2, got {:?}",
        driver.state().app.canvas_dialogs.active_dialog
    );
    Ok(())
}

#[test]
fn gap_07_02_split_view_grid_selection_is_sheet_bound_and_never_excludes_wrong_sheet() -> BoxRes {
    let mut doc = ProjectDocument::new("Split Sheet Selection")?;
    let ds_a = make_col_sheet("ds-a", "Sheet A", &[&[10.0, 20.0, 30.0], &[40.0, 50.0, 60.0]])?;
    let ds_b = make_col_sheet("ds-b", "Sheet B", &[&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0]])?;
    doc.add_data_sheet(ds_a)?;
    doc.add_data_sheet(ds_b)?;
    doc.active_sheet_id = Some(SheetId::new("ds-b"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.inspector_open = true;
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(SheetId::new("ds-a"));
    app.split.secondary_sheet_id = Some(SheetId::new("ds-b"));
    app.split.inspector_pinned = true;
    app.split.inspector_target_sheet_id = Some(SheetId::new("ds-b"));

    // Select cells (0..=1, col 0) in Sheet A via sheet-bound selection (matching real grid click).
    app.grid.select_single_for_sheet(&SheetId::new("ds-a"), GridCellCoord::new(0, 0, 0));
    let ds_a_ref = app.document().data_sheet(&SheetId::new("ds-a")).expect("ds-a").clone();
    app.grid.extend_shift_range(&ds_a_ref, GridCellCoord::new(1, 0, 0));

    // Selection queries against Sheet B MUST return empty!
    let ds_b_ref = app.document().data_sheet(&SheetId::new("ds-b")).expect("ds-b").clone();
    assert!(resolve_grid_selection(&app, &ds_b_ref).is_none(), "Sheet A's selection must not resolve on Sheet B");
    assert!(app.grid.all_selected_coords(&ds_b_ref).is_empty(), "all_selected_coords(ds-b) must be empty");
    assert!(app.grid.selected_graph_point_targets(&ds_b_ref, 2).is_empty(), "graph point targets for ds-b must be empty");
    assert!(resolve_grid_selection(&app, &ds_a_ref).is_some(), "Sheet A's selection must still resolve on Sheet A");

    // Render settled frame with Trailing Studio pinned to Sheet B: Exclude button must be disabled.
    let tokens = default_tokens(&app);
    let st = ShellTestState::new(app).with_commit_all().with_sync_raster();
    let mut driver = make_shell_driver_with_state(st, ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    driver.run_settled();

    let excl_btn = driver.frame_meta().find_by_widget_id("inspector.table.exclude_subset").expect("exclude button");
    assert!(!excl_btn.enabled, "Exclude Selected Subset pinned to Sheet B must be disabled when only Sheet A has selection");
    assert_eq!(driver.state().views.trailing_studio.selected_subset_rows_summary, "No cells selected in this table");

    // Now select cell (2, 0, 0) in Sheet B -> Exclude button becomes enabled and excludes ONLY Sheet B's (2, 0, 0).
    driver.state_mut().app.grid.select_single_for_sheet(&SheetId::new("ds-b"), GridCellCoord::new(2, 0, 0));
    driver.run_settled();
    let excl_btn_b = driver.frame_meta().find_by_widget_id("inspector.table.exclude_subset").expect("exclude button enabled");
    assert!(excl_btn_b.enabled, "Exclude Selected Subset must enable once Sheet B owns the selection");
    driver.click_widget_id("inspector.table.exclude_subset")?;

    let doc_after = driver.state().app.document();
    let b_after = doc_after.data_sheet(&SheetId::new("ds-b")).expect("ds-b");
    let a_after = doc_after.data_sheet(&SheetId::new("ds-a")).expect("ds-a");
    assert!(b_after.cell(CellCoord::new(2, 0, 0)).is_some_and(|c| c.excluded), "Sheet B (2,0,0) should be excluded");
    assert!(b_after.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| !c.excluded), "Sheet B (0,0,0) must not be excluded");
    assert!(a_after.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| !c.excluded), "Sheet A must remain untouched");
    Ok(())
}

#[test]
fn gap_07_04_open_import_project_mode_dialog_refuses_to_clobber_active_modal() -> BoxRes {
    let mut doc = ProjectDocument::new("Modal Guard")?;
    doc.add_data_sheet(make_col_sheet("ds-1", "Data", &[&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0]])?)?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    let rs = app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-1", "kind": "one_way_anova", "sheet_id": "rs-1", "alpha": 0.05 }))?;
    let rs_id = SheetId::new(rs.payload["sheet_id"].as_str().expect("rs_id"));
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc_snap, &rs_id));
    assert!(app.has_open_modal());

    let opened = app.open_import_project_mode_dialog("table.importPrism", "incoming.prism", false);
    assert!(!opened, "open_import_project_mode_dialog must refuse to overwrite an open modal");
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { ref result_sheet_id } if *result_sheet_id == rs_id));
    assert!(app.canvas_dialogs.edit_params.draft.is_some());
    Ok(())
}

#[test]
fn gap_07_06_layout_panel_size_drag_value_multi_frame_drag_produces_one_undo_entry() -> BoxRes {
    let mut doc = ProjectDocument::new("Drag Undo Coalesce")?;
    let ds = make_col_sheet("ds-1", "Data", &[&[1.0, 2.0], &[3.0, 4.0]])?;
    let g = GraphSheet::new_uninitialized_for_data("g-1", &ds)?;
    let mut lay = LayoutSheet::new("lay-1", "Layout 1", LayoutSpec::default())?;
    lay.spec.items = vec![make_live_graph_panel("p0", "g-1", 20.0, 20.0, 200.0, 150.0)];
    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(g)?;
    doc.add_layout_sheet(lay)?;
    doc.active_sheet_id = Some(SheetId::new("lay-1"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.inspector_open = true;
    let tokens = default_tokens(&app);

    let st = ShellTestState::new(app).with_commit_all().with_sync_raster();
    let mut driver = make_shell_driver_with_state(st, ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    driver.run_settled();

    let w_rect = driver.frame_meta().find_by_widget_id("inspector.layout.panel.width_pt").expect("width DragValue").clipped_rect;
    let start = w_rect.center();
    let undo_before = driver.state().app.session().undo_depth();

    // Press and drag across 6 intermediate frames before releasing.
    driver.dispatch_events(vec![
        Event::PointerMoved(start),
        Event::PointerButton { pos: start, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
    ]);
    for step in 1..=6 {
        let pos = pos2(start.x + (step as f32) * 8.0, start.y);
        driver.dispatch_events(vec![Event::PointerMoved(pos)]);
        assert_eq!(driver.state().app.session().undo_depth(), undo_before, "intermediate drag frame {step} must NOT push an undo entry");
    }

    // Live preview draft must be active with updated width before release.
    let preview_w = driver.state().views.trailing_studio.panel_size_draft.as_ref().map(|d| d.width_pt).expect("active drag preview draft");
    assert!(preview_w > 200.0, "expected live preview width > 200.0 pt during drag, got {preview_w}");

    // Release pointer -> commits final width in a single undo entry.
    let end = pos2(start.x + 48.0, start.y);
    driver.dispatch_events(vec![Event::PointerButton { pos: end, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
    driver.run_settled();

    assert_eq!(driver.state().app.session().undo_depth(), undo_before + 1, "multi-frame width drag must produce exactly 1 undo entry");
    let final_w = match &driver.state().app.document().layout_sheet(&SheetId::new("lay-1")).expect("lay-1").spec.items[0] {
        LayoutItem::LiveGraph { bounds_pt, .. } => bounds_pt.width,
        _ => panic!("expected LiveGraph"),
    };
    assert!((final_w - preview_w).abs() < 1e-6 && final_w > 200.0, "final width {final_w} should match preview {preview_w}");
    assert!(driver.state().views.trailing_studio.panel_size_draft.is_none(), "draft must clear after commit");

    // A single Undo must restore the exact original 200.0 pt width.
    let _ = driver.state_mut().app.execute_command("edit.undo", json!({}))?;
    let restored_w = match &driver.state().app.document().layout_sheet(&SheetId::new("lay-1")).expect("lay-1").spec.items[0] {
        LayoutItem::LiveGraph { bounds_pt, .. } => bounds_pt.width,
        _ => panic!("expected LiveGraph"),
    };
    assert_eq!(restored_w, 200.0, "single undo must restore initial 200.0 pt panel width");
    Ok(())
}

#[test]
fn gap_07_02_cross_sheet_cmd_e_and_row_gutter_exclude_respect_sheet_ownership() -> BoxRes {
    // 1. `Cmd/Ctrl+E` shortcut (`interaction::toggle_exclude_active_grid_cells`) must never fall back to another sheet's `tool.active` / `active_x_cell`.
    let mut doc_xy = ProjectDocument::new("Cross Sheet Shortcut Exclude")?;
    let xy_a = make_xy_sheet("xy-a", "XY A", &[(1.0, 10.0), (2.0, 20.0), (3.0, 30.0)])?;
    let xy_b = make_xy_sheet("xy-b", "XY B", &[(5.0, 50.0), (6.0, 60.0), (7.0, 70.0)])?;
    doc_xy.add_data_sheet(xy_a)?;
    doc_xy.add_data_sheet(xy_b)?;
    doc_xy.active_sheet_id = Some(SheetId::new("xy-b"));

    let mut app_xy = UiApp::from_session(Session::from_document(doc_xy));
    app_xy.nav.welcome.open = false;
    app_xy.egui_views.launcher_open = false;

    // Selection bound to `xy-a` (Y cell) while `xy-b` is active -> Ctrl+E must be a no-op.
    app_xy.grid.select_single_for_sheet(&SheetId::new("xy-a"), GridCellCoord::new(1, 0, 0));
    let out_y = dispatch_ui_event(
        &mut app_xy,
        UiInputEvent::KeyDown { key: String::from("e"), modifiers: KeyModifiers { ctrl: true, ..Default::default() } },
        ViewportMetrics::default(),
    )?;
    assert!(!out_y.handled, "Ctrl+E on xy-b must not exclude xy-a's active Y cell");
    assert!(app_xy.document().data_sheet(&SheetId::new("xy-b")).expect("xy-b").cell(CellCoord::new(1, 0, 0)).is_some_and(|c| !c.excluded));

    // Selection bound to `xy-a` (X cell) while `xy-b` is active -> Ctrl+E must be a no-op.
    app_xy.grid.select_x_cell_for_sheet(&SheetId::new("xy-a"), 1, 0);
    let out_x = dispatch_ui_event(
        &mut app_xy,
        UiInputEvent::KeyDown { key: String::from("e"), modifiers: KeyModifiers { ctrl: true, ..Default::default() } },
        ViewportMetrics::default(),
    )?;
    assert!(!out_x.handled, "Ctrl+E on xy-b must not exclude xy-a's active X cell");
    assert!(app_xy.document().data_sheet(&SheetId::new("xy-b")).expect("xy-b").x_or_time_cell(1, 0).is_some_and(|c| !c.excluded));

    // Selection bound to `xy-b` (X cell) -> Ctrl+E excludes ONLY `xy-b` X cell (1, 0).
    app_xy.grid.select_x_cell_for_sheet(&SheetId::new("xy-b"), 1, 0);
    let out_own = dispatch_ui_event(
        &mut app_xy,
        UiInputEvent::KeyDown { key: String::from("e"), modifiers: KeyModifiers { ctrl: true, ..Default::default() } },
        ViewportMetrics::default(),
    )?;
    assert!(out_own.handled, "Ctrl+E should exclude active X cell when owned by active sheet xy-b");
    assert!(app_xy.document().data_sheet(&SheetId::new("xy-b")).expect("xy-b").x_or_time_cell(1, 0).is_some_and(|c| c.excluded));
    assert!(app_xy.document().data_sheet(&SheetId::new("xy-a")).expect("xy-a").x_or_time_cell(1, 0).is_some_and(|c| !c.excluded));

    // 2. Row-gutter right-click (`handle_grid_ctx_exclude`) in split view must target clicked row `3` of `ds-b`, never stale `ds-a` `(0, 1, 0)`.
    let mut doc = ProjectDocument::new("Row Gutter Split Exclude")?;
    let ds_a = make_col_sheet("ds-a", "Sheet A", &[&[10.0, 20.0, 30.0], &[40.0, 50.0, 60.0]])?;
    let ds_b = make_col_sheet("ds-b", "Sheet B", &[&[1.0, 2.0, 3.0, 4.0], &[5.0, 6.0, 7.0, 8.0]])?;
    doc.add_data_sheet(ds_a)?;
    doc.add_data_sheet(ds_b)?;
    doc.active_sheet_id = Some(SheetId::new("ds-b"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(SheetId::new("ds-a"));
    app.split.secondary_sheet_id = Some(SheetId::new("ds-b"));
    app.grid.select_single_for_sheet(&SheetId::new("ds-a"), GridCellCoord::new(0, 1, 0));

    let tokens = default_tokens(&app);
    let mut st = ShellTestState::new(app).with_commit_all().with_sync_raster();
    st.views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
    let mut driver = make_shell_driver_with_state(st, ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    driver.run_settled();

    let row3_pos = driver.frame_meta().find_by_widget_id("grid.row_num.3").expect("ds-b row 3 gutter").clipped_rect.center();
    driver.dispatch_events(vec![
        Event::PointerMoved(row3_pos),
        Event::PointerButton { pos: row3_pos, button: PointerButton::Secondary, pressed: true, modifiers: Modifiers::NONE },
        Event::PointerButton { pos: row3_pos, button: PointerButton::Secondary, pressed: false, modifiers: Modifiers::NONE },
    ]);
    driver.run_settled();

    driver.click_widget_id("grid.ctx.exclude")?;
    let doc_after = driver.state().app.document();
    let b_after = doc_after.data_sheet(&SheetId::new("ds-b")).expect("ds-b");
    let a_after = doc_after.data_sheet(&SheetId::new("ds-a")).expect("ds-a");
    assert!(b_after.cell(CellCoord::new(3, 0, 0)).is_some_and(|c| c.excluded), "clicked row 3 on ds-b must be excluded");
    assert!(b_after.cell(CellCoord::new(0, 1, 0)).is_some_and(|c| !c.excluded), "ds-b (0, 1, 0) matching ds-a selection must remain unexcluded");
    assert!(a_after.cell(CellCoord::new(0, 1, 0)).is_some_and(|c| !c.excluded), "ds-a (0, 1, 0) must remain unexcluded");
    Ok(())
}

/// `R0.36`: the exclude shortcut handled in the generic shortcut loop (any rebound combo) never
/// toggles exclusion while a text field has focus, and on a sheet without a grid selection it
/// lets the remaining shortcut candidates run instead of swallowing the key.
#[test]
fn r0_36_rebound_exclude_shortcut_respects_text_focus_and_falls_through_on_non_data_sheet() -> BoxRes {
    let mut doc = ProjectDocument::new("Exclude Shortcut Focus")?;
    let ds = make_xy_sheet("xy-1", "Dose", &[(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)])?;
    doc.add_data_sheet(ds.clone())?;
    doc.add_graph_sheet(GraphSheet::new_uninitialized_for_data("g-1", &ds)?)?;
    doc.active_sheet_id = Some(SheetId::new("xy-1"));
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    // Alt+Shift keeps the key away from the dedicated Cmd/Ctrl+E path, so only the shortcut loop sees it.
    app.shortcuts.set_shortcut("table.excludeCells", "Cmd+Alt+Shift+E")?;
    let cmd_shift_e =
        || UiInputEvent::KeyDown { key: String::from("e"), modifiers: KeyModifiers { meta: true, alt: true, shift: true, ..Default::default() } };
    let y_cell_excluded =
        |app: &UiApp| app.document().data_sheet(&SheetId::new("xy-1")).and_then(|s| s.cell(CellCoord::new(1, 0, 0))).map(|c| c.excluded);

    // 1. Text field focused: no exclusion.
    app.grid.select_single_for_sheet(&SheetId::new("xy-1"), GridCellCoord::new(1, 0, 0));
    app.focus_widget_id = Some(String::from("info.notes"));
    let focused = dispatch_ui_event(&mut app, cmd_shift_e(), ViewportMetrics::default())?;
    assert_eq!(y_cell_excluded(&app), Some(false), "exclude shortcut must not act while a text field has focus (outcome {focused:?})");

    // 2. Grid focused: the rebound shortcut excludes the selected cell (the binding is live).
    app.focus_widget_id = None;
    let grid = dispatch_ui_event(&mut app, cmd_shift_e(), ViewportMetrics::default())?;
    assert!(grid.handled, "{grid:?}");
    assert_eq!(y_cell_excluded(&app), Some(true));

    // 3. Non-data sheet: `Ctrl+J` tries `Ctrl+J` (exclude, nothing to act on) then `Cmd+J`, which must still run.
    app.shortcuts.set_shortcut("table.excludeCells", "Ctrl+J")?;
    app.shortcuts.set_shortcut("ui.rulers.toggle", "Cmd+J")?;
    app.execute_command("sheet.select", json!({ "sheet_id": "g-1" }))?;
    let out = dispatch_ui_event(
        &mut app,
        UiInputEvent::KeyDown { key: String::from("j"), modifiers: KeyModifiers { ctrl: true, ..Default::default() } },
        ViewportMetrics::default(),
    )?;
    assert!(out.handled, "later shortcut candidate must run on a non-data sheet: {out:?}");
    assert_eq!(out.command_id.as_deref(), Some("ui.rulers.toggle"));
    Ok(())
}

#[test]
fn r0_36_export_all_batch_error_and_log10_minor_ticks_off() -> BoxRes {
    let mut doc = ProjectDocument::new("R0.36 Followups")?;
    let ds = make_xy_sheet("xy-1", "Dose", &[(1.0, 1.0), (10.0, 10.0), (100.0, 100.0)])?;
    doc.add_data_sheet(ds.clone())?;
    doc.add_graph_sheet(GraphSheet::new_uninitialized_for_data("g-1", &ds)?)?;
    doc.active_sheet_id = Some(SheetId::new("xy-1"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;

    // 1. Log10 minor-tick off vs default 0 encoding through `graph.setAxes`.
    app.execute_command("graph.setAxes", json!({ "sheet_id": "g-1", "y_axis": { "scale": "log10" } }))?;
    let seg_default = &app.document().graph_sheet(&SheetId::new("g-1")).unwrap().spec.y_axis.segments[0];
    assert_eq!(seg_default.minor_ticks_per_interval, 0);
    assert!(seg_default.auto_log_minor_ticks, "default Log10 keeps automatic 2..9 minor ticks");

    app.execute_command("graph.setAxes", json!({ "sheet_id": "g-1", "y_axis": { "scale": "log10", "minor_ticks_per_interval": 0 } }))?;
    let seg_off = &app.document().graph_sheet(&SheetId::new("g-1")).unwrap().spec.y_axis.segments[0];
    assert_eq!(seg_off.minor_ticks_per_interval, 0);
    assert!(!seg_off.auto_log_minor_ticks, "explicit minor_ticks_per_interval=0 on Log10 turns auto minor ticks off");

    // 2. Export All batch error outside Welcome hub renders in the shared shell status footer and dismisses on click.
    let mut intents = curvebook_ui_egui::egui_shell::PendingUiIntents::new();
    intents.push_ui("ui.export.allTablesCsv", json!({ "delimiter": ",", "decimal_separator": "." }));
    let batch = intents.commit_all_if_settled(&mut app, false);
    assert!(batch.first_error().is_some(), "headless ui.export.allTablesCsv should fail cleanly");
    assert!(app.canvas_dialogs.status_banner.as_deref().is_some_and(|s| s.contains("ui.export.allTablesCsv")));

    let tokens = default_tokens(&app);
    let st = ShellTestState::new(app).with_commit_all().with_sync_raster();
    let mut driver = make_shell_driver_with_state(st, ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    driver.run_settled();
    let chip = driver.frame_meta().find_by_widget_id("status.banner_notice").ok_or("status.banner_notice must render outside Welcome hub")?;
    let rendered = chip.full_label.clone().unwrap_or_else(|| chip.label.clone());
    assert!(rendered.contains("ui.export.allTablesCsv"), "rendered banner: {rendered:?}");
    driver.click_widget_id("status.banner_notice")?;
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.status_banner.is_none(), "clicking status.banner_notice must dismiss it");
    assert!(driver.frame_meta().find_by_widget_id("status.banner_notice").is_none());
    Ok(())
}

#[test]
fn failed_nonlinear_fit_closes_parameters_modal_and_supports_highlight_and_copy() -> BoxRes {
    let mut doc = ProjectDocument::new("NonBlocking Failed Fit UI")?;
    let ds = make_xy_sheet("xy-osc", "Oscillating", &[(1.0, 100.0), (2.0, 1.0), (3.0, 99.0), (4.0, 2.0), (5.0, 98.0), (6.0, 3.0)])?;
    doc.add_data_sheet(ds)?;
    doc.active_sheet_id = Some(SheetId::new("xy-osc"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.execute_command("analysis.run", json!({ "sheet_id": "res_1", "source_sheet_id": "xy-osc", "kind": "straight_line" }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "res_1" }))?;

    // Open Parameters: Nonlinear Curve Fitting on `res_1` and switch to a non-converging fit (`max_iters = 1`).
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc_snap, &SheetId::new("res_1")));
    if let Some(draft) = app.canvas_dialogs.edit_params.draft.as_mut()
        && let AnalysisKind::NonlinearRegression(nl) = &mut draft.kind
    {
        nl.equation_id = String::from("log_agonist_vs_response_4pl");
        nl.max_iters = 1;
    }

    let tokens = default_tokens(&app);
    let st = ShellTestState::new(app).with_commit_all().with_sync_raster();
    let mut driver = make_shell_driver_with_state(st, ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    driver.run_settled();
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));

    // Clicking OK must NOT block closing the Parameters window even when the solver fails to converge.
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None, "Parameters modal must close on failed nonlinear fit");
    let res_sheet = driver.state().app.document().result_sheet(&SheetId::new("res_1")).ok_or("missing res_1")?;
    assert!(
        matches!(res_sheet.status, ResultStatus::Failed { code: curvebook_doc::ErrorCode::SolverFailed, .. }),
        "expected ResultStatus::Failed(SolverFailed), got {:?}",
        res_sheet.status
    );
    assert!(
        driver.state().app.canvas_dialogs.status_banner.as_deref().is_some_and(|s| s.contains("analysis `res_1` failed (solver_failed):")),
        "expected non-blocking failure notice in status_banner, got {:?}",
        driver.state().app.canvas_dialogs.status_banner
    );

    // The failed ResultSheet must expose a selectable failure notice and a one-click Copy button.
    let copy_wid = "result.failed.copy";
    assert!(driver.frame_meta().find_by_widget_id(copy_wid).is_some(), "expected Copy button on failed result sheet");
    let notice_meta = driver
        .frame_meta()
        .find_by_widget_id("result.failed_banner")
        .or_else(|| driver.frame_meta().find_by_widget_id("result.failed.message"))
        .ok_or("expected failed analysis notice label on result sheet")?
        .clone();

    // Drag-highlight text inside the failed notice label and press Cmd+C (`Event::Copy`):
    // `inspect_bridge` must NOT steal `Event::Copy` when label text is selected.
    let start = pos2(notice_meta.clipped_rect.left() + 4.0, notice_meta.clipped_rect.center().y);
    let end = pos2((notice_meta.clipped_rect.left() + 140.0).min(notice_meta.clipped_rect.right() - 2.0), notice_meta.clipped_rect.center().y);
    driver.clear_last_copied_text();
    driver.drag(start, end)?;
    assert!(curvebook_ui_egui::egui_shell::has_label_text_selection(driver.ctx()), "dragging over failed notice must select label text");
    driver.dispatch_events(vec![Event::Copy]);
    assert!(
        driver.last_copied_text().is_some_and(|t| !t.is_empty() && t.contains("Analysis")),
        "Event::Copy must copy highlighted error label text rather than being intercepted; got {:?}",
        driver.last_copied_text()
    );

    // Clicking the explicit Copy button copies the full failure message.
    driver.clear_last_copied_text();
    driver.click_widget_id(copy_wid)?;
    assert!(
        driver.last_copied_text().is_some_and(|t| t.contains("Analysis failed (solver_failed):")),
        "Copy button must emit full error message, got {:?}",
        driver.last_copied_text()
    );
    Ok(())
}

#[test]
fn partial_failed_multi_curve_fit_shows_diagnostic_banner_and_graph_notice() -> BoxRes {
    use curvebook_doc::{Cell, SubcolumnMode, TableArchetype, XyTable};

    let xs = [0.0_f64, 1.0, 2.0, 4.0, 8.0, 12.0];
    let mut xy = XyTable::new(SubcolumnMode::Single, 3, xs.len())?;
    xy.data_sets[0].title = String::from("GoodA");
    xy.data_sets[1].title = String::from("TooFew");
    xy.data_sets[2].title = String::from("GoodB");
    for (r, &x) in xs.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x))?;
        xy.data_sets[0].cells[r][0] = Cell::number(10.0 + 90.0 * (-0.35 * x).exp());
        if r < 2 {
            xy.data_sets[1].cells[r][0] = Cell::number(40.0 - 5.0 * x);
        }
        xy.data_sets[2].cells[r][0] = Cell::number(15.0 + 80.0 * (-0.25 * x).exp());
    }
    let ds = DataSheet::new(SheetId::new("xy-3"), "ThreeCurves", TableArchetype::Xy(xy))?;

    let mut doc = ProjectDocument::new("Partial Convergence UI")?;
    doc.add_data_sheet(ds)?;
    doc.active_sheet_id = Some(SheetId::new("xy-3"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.execute_command(
        "analysis.run",
        json!({ "sheet_id": "res_3", "source_sheet_id": "xy-3", "kind": "one_phase_decay", "profile_likelihood_ci": false }),
    )?;
    app.execute_command("graph.create", json!({ "sheet_id": "g_3", "data_sheet_id": "xy-3" }))?;
    app.execute_command("graph.setRegressionOverlay", json!({ "sheet_id": "g_3", "result_sheet_id": "res_3", "all_series": true }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "res_3" }))?;

    let res_sheet = app.document().result_sheet(&SheetId::new("res_3")).ok_or("missing res_3")?;
    assert_eq!(res_sheet.status, ResultStatus::UpToDate, "partial convergence must remain UpToDate");
    let banner = curvebook_ui_egui::AssumptionDiagnosticBanner::from_result_localized(res_sheet, "en")
        .ok_or("expected AssumptionDiagnosticBanner for partial non-convergence")?;
    assert!(banner.summary.contains("Did not converge in 1 of 3 datasets (TooFew)"), "unexpected summary: {}", banner.summary);

    let tokens = default_tokens(&app);
    let st = ShellTestState::new(app).with_commit_all().with_sync_raster();
    let mut driver = make_shell_driver_with_state(st, ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    driver.run_settled();

    // Result sheet shows the dataset-naming diagnostic banner (NOT a whole-sheet failure banner).
    assert!(driver.frame_meta().find_by_widget_id("result.failed_banner").is_none());
    let diag_banner = driver
        .frame_meta()
        .find_by_widget_id("result.diagnostic_banner")
        .ok_or("expected result.diagnostic_banner on partial convergence result sheet")?;
    let diag_text = diag_banner.full_label.as_deref().unwrap_or(diag_banner.label.as_str());
    assert!(diag_text.contains("Did not converge in 1 of 3 datasets (TooFew)"), "rendered diagnostic banner: {diag_text:?}");

    // Graph sheet shows the fit-specific unconverged curve banner notice instead of mislabeling it as clipping.
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "g_3" }))?;
    driver.run_settled();
    let graph_banner = driver
        .frame_meta()
        .find_by_widget_id("canvas.clipping_banner")
        .ok_or("expected graph notice banner when a curve did not converge")?;
    let graph_text = graph_banner.full_label.as_deref().unwrap_or(graph_banner.label.as_str());
    assert!(graph_text.contains("1 fitted curve did not converge"), "rendered graph banner: {graph_text:?}");
    Ok(())
}
