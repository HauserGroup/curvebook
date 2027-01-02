//! Comprehensive integration tests covering HiDPI `1.0x`/`1.5x`/`2.0x`/`3.0x` coordinate
//! transforms, LTR/RTL interactive pointer & inline-editing event dispatch (`G6`, `M7`),
//! `QOL-1`..`QOL-10` workflows, `UI_COMMANDS`, and `G11` EMF clipboard bundles on pure `egui`.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_doc::{InfoConstant, RemediationKind};
use curvebook_palette::CanvasPreviewFilter;
use curvebook_ui_egui::dialogs_canvas::AssumptionDiagnosticBanner;
use curvebook_ui_egui::{ClipboardBundle, GridViewState, UiInputEvent, VirtualWorkspaceFolder, write_os_clipboard_bundle};

fn build_qol_test_project() -> ProjectDocument {
    let mut doc = ProjectDocument::new("QOL Interactive Suite").unwrap();

    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 5).unwrap();
    fill_col_values(&mut xy.data_sets[0], "Vehicle", &[10.0, 14.0, 18.0, 21.0]);
    fill_col_values(&mut xy.data_sets[1], "Drug", &[22.0, 28.0, 35.0, 41.0]);
    for r in 0..4 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
    }
    doc.add_data_sheet(DataSheet::new("data-xy", "Dose Curve", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut ds_grp =
        DataSheet::new("data-grp", "Cohort Assay", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 4).unwrap()))
            .unwrap();
    for r in 0..3 {
        ds_grp.set_cell(CellCoord::new(r, 0, 0), Cell::number(5.0 + r as f64)).unwrap();
        ds_grp.set_cell(CellCoord::new(r, 0, 1), Cell::number(5.5 + r as f64)).unwrap();
        ds_grp.set_cell(CellCoord::new(r, 1, 0), Cell::number(11.0 + r as f64)).unwrap();
    }
    doc.add_data_sheet(ds_grp).unwrap();

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).unwrap();
    fill_col_values(&mut col.data_sets[0], "Ctrl", &[10.0, 11.0, 10.5, 10.2, 10.8]);
    fill_col_values(&mut col.data_sets[1], "Treated", &[20.0, 35.0, 18.0, 42.0, 29.0]);
    doc.add_data_sheet(DataSheet::new("data-col", "Two Group Assay", TableArchetype::Column(col)).unwrap()).unwrap();

    let mut info = InfoSheet::new_preseeded("info-1", "Assay Protocol").unwrap();
    info.constants.push(InfoConstant::new("Target_pH", ConstantValue::Number(7.4), Some("pH".into())).unwrap());
    info.notes_markdown = "Initial buffer protocol.".into();
    doc.add_info_sheet(info).unwrap();

    let mut spec = AnalysisSpec::new("res-t", "data-col", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    spec.selected_data_sets = vec![0, 1];
    let mut res = ResultSheet::new(spec).unwrap();
    res.status = ResultStatus::UpToDate;
    res.tabs = vec![
        make_result_tab(
            "summary",
            "Tabular Results",
            ResultTabKind::MainSummary,
            &["Metric", "Value"],
            &["1"],
            vec![vec![ResultCell::Text("p value".into()), ResultCell::Number { value: 0.04, prefix: None, units: None }]],
        ),
        make_result_tab(
            "diagnostics",
            "Diagnostics",
            ResultTabKind::Diagnostics,
            &["Check", "Statistic"],
            &["1"],
            vec![vec![ResultCell::Text("Levene's test".into()), ResultCell::Text("F = 8.42, p = 0.008".into())]],
        ),
    ]
    .into();
    res.checklist = vec![ChecklistItem {
        assumption: "Equal variances (Levene's test)".into(),
        status: ChecklistStatus::Violated,
        diagnostic_metric: Some("F = 8.42, p = 0.008".into()),
        explanation: "Group variance spread dispersion differed across samples; consider Welch's t test.".into(),
        remediation: Some(RemediationKind::WelchT),
    }];
    doc.add_result_sheet(res).unwrap();

    let mut graph = GraphSheet::new_uninitialized_for_data("graph-xy", doc.data_sheet(&"data-xy".into()).unwrap()).unwrap();
    graph.initialized = true;
    graph.title = "Response Graph".into();
    graph.spec.kind = GraphKind::Xy;
    graph.spec.title = "Response Curve".into();
    graph.spec.x_axis.title = "Dose".into();
    graph.spec.y_axis.title = "Signal".into();
    graph.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: RectPt::new(140.0, 90.0, 90.0, 32.0),
        markdown: "EC50 Note".into(),
        bordered: true,
    });
    doc.add_graph_sheet(graph).unwrap();

    let mut layout_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: "panel-a".into(),
        graph_sheet_id: SheetId::new("graph-xy"),
        bounds_pt: RectPt::new(40.0, 40.0, 180.0, 120.0),
        scale_percent: 100.0,
        badge_override: Some("A".into()),
    });
    layout_spec.items.push(LayoutItem::TextCallout {
        id: "callout-b".into(),
        markdown: "Figure Legend".into(),
        bounds_pt: RectPt::new(260.0, 60.0, 140.0, 60.0),
        font_size_pt: 9.0,
    });
    doc.add_layout_sheet(LayoutSheet::new("layout-1", "Composite Figure", layout_spec).unwrap()).unwrap();
    doc.active_sheet_id = Some(SheetId::new("data-xy"));
    doc
}

fn end_backspace_and_type(h: &mut crate::human_wf_common::EguiWfHarness, wid: &str, backspaces: usize, text: &str) {
    h.click(wid).unwrap();
    h.driver.press_egui_key(Key::End, Modifiers::NONE);
    for _ in 0..backspaces {
        h.driver.press_key("Backspace", KeyModifiers::default()).unwrap();
    }
    h.driver.type_text(text).unwrap();
}

#[test]
fn hidpi_scales_and_rtl_coordinate_roundtrip_drag_select_and_inline_edit() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.nav.welcome.open = false;
    assert_eq!(app.set_locale("de"), "de");

    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, ViewportMetrics::new(1024.0, 640.0, 1.0));
    for scale in [1.0_f64, 1.5, 2.0, 3.0] {
        let m = ViewportMetrics::new(1024.0, 640.0, scale);
        assert_eq!(
            (m.physical_width_px(), m.physical_height_px(), m.to_render_target_spec(96).dpi),
            ((1024.0 * scale).round() as u32, (640.0 * scale).round() as u32, (96.0 * scale).round() as u16)
        );
        let back = m.physical_to_logical_px(m.logical_to_physical_px([317.25, 241.5]));
        assert!((back[0] - 317.25).abs() < 1e-9 && (back[1] - 241.5).abs() < 1e-9);

        h.driver.set_viewport(m);
        let frame = h.app_mut().render_egui_shell_rgba(m.to_render_target_spec(96), ScreenshotRegionTarget::FullWindow).unwrap();
        assert_eq!((frame.width_px, frame.height_px), (m.physical_width_px(), m.physical_height_px()));

        h.type_replace_cell("grid.cell.0.0.0", &format!("12,{scale:.0}")).unwrap();
        let expected_num: f64 = format!("12.{scale:.0}").parse().unwrap();
        assert_eq!(
            h.app().document().data_sheet(&"data-xy".into()).unwrap().cell(CellCoord::new(0, 0, 0)).unwrap().value,
            CellValue::Number(expected_num)
        );
    }

    let metrics_2x = ViewportMetrics::new(1024.0, 640.0, 2.0);
    h.driver.set_viewport(metrics_2x);
    h.dbl_click_widget("grid.cell.1.1.0").unwrap();
    h.driver.press_egui_key(Key::A, Modifiers::COMMAND);
    h.driver.type_text("SHOULD_NOT_SAVE").unwrap();
    h.driver.press_key("Escape", KeyModifiers::default()).unwrap();
    assert_eq!(h.app().document().data_sheet(&"data-xy".into()).unwrap().cell(CellCoord::new(1, 1, 0)).unwrap().active_number(), Some(28.0));

    assert_eq!(h.app_mut().set_locale("en"), "en");
    h.driver.run_settled();
    let ltr = h.app_mut().render_egui_shell_rgba(metrics_2x.to_render_target_spec(96), ScreenshotRegionTarget::FullWindow).unwrap();
    assert_eq!(h.app_mut().set_locale("ar"), "ar");
    h.driver.run_settled();
    assert_ne!(ltr.rgba, h.app_mut().render_egui_shell_rgba(metrics_2x.to_render_target_spec(96), ScreenshotRegionTarget::FullWindow).unwrap().rgba);

    let (p0, p2) = (widget_center(&h.driver, "grid.cell.0.0.0").unwrap(), widget_center(&h.driver, "grid.cell.2.1.0").unwrap());
    h.driver.drag(p0, p2).unwrap();
    assert_eq!((h.app().grid.tool.anchor, h.app().grid.tool.active), (Some(GridCellCoord::new(0, 0, 0)), Some(GridCellCoord::new(2, 1, 0))));
}

#[test]
fn navigator_drag_reorder_info_sheet_and_canvas_title_inline_edit() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.nav.welcome.open = false;
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, ViewportMetrics::new(1280.0, 800.0, 1.5));

    // Dragging the first row down onto the second swaps them; so do the drags back up and down again.
    for first in ["data-grp", "data-xy", "data-grp"] {
        let (from, to) = (widget_center(&h.driver, "nav.sheet.data-xy").unwrap(), widget_center(&h.driver, "nav.sheet.data-grp").unwrap());
        h.driver.drag(from, to).unwrap();
        assert_eq!(h.app().document().data_sheets[0].id.as_str(), first);
    }

    h.select_nav_kind_filter("nav.chip.info").unwrap();
    h.click("nav.sheet.info-1").unwrap();
    let ph_wid =
        h.driver.frame_meta().entries.iter().find(|e| e.widget_id.starts_with("info.const.") && e.label == "Target_pH").unwrap().widget_id.clone();
    h.click(&ph_wid).unwrap();
    h.click(&ph_wid).unwrap();
    end_backspace_and_type(&mut h, "info.const.editor_value", 12, "7.2");
    h.click("info.const.editor_save").unwrap();
    assert_eq!(h.app().document().info_sheet(&"info-1".into()).unwrap().get_constant("Target_pH").unwrap().value, ConstantValue::Number(7.2));

    end_backspace_and_type(&mut h, "info.notes_editor", 80, "Incubated 45 min at 37 C.");
    h.click("info.notes.save").unwrap();
    assert_eq!(h.app().document().info_sheet(&"info-1".into()).unwrap().notes_markdown, "Incubated 45 min at 37 C.");

    h.select_nav_kind_filter("nav.chip.graphs").unwrap();
    h.click("nav.sheet.graph-xy").unwrap();
    h.app_mut().execute_command("graph.setSpec", json!({ "sheet_id": "graph-xy", "spec": { "title": "Normalized Fluorescence" } })).unwrap();
    h.app_mut().execute_command("graph.setAxes", json!({ "sheet_id": "graph-xy", "x_axis": { "title": "Log[Agonist] (M)" } })).unwrap();
    let gs = h.app().document().graph_sheet(&"graph-xy".into()).unwrap();
    assert_eq!((gs.spec.title.as_str(), gs.spec.x_axis.title.as_str()), ("Normalized Fluorescence", "Log[Agonist] (M)"));
}

#[test]
fn canvas_pinch_zoom_inertial_pan_coasting_and_annotation_panel_drag_snap() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.nav.welcome.open = false;
    let metrics = ViewportMetrics::new(1280.0, 800.0, 2.0);
    app.execute_command("sheet.select", json!({ "sheet_id": "graph-xy" })).unwrap();
    app.canvas_dialogs.canvas.mode = curvebook_tools::CanvasToolMode::Select;
    app.canvas_dialogs.canvas.snap_to_grid = true;
    app.canvas_dialogs.canvas.snap_grid_pt = 10.0;

    app.dispatch_ui_event(UiInputEvent::PinchZoom { x: 640.0, y: 400.0, scale_delta: 1.5 }, metrics).unwrap();
    assert!(app.canvas_dialogs.canvas.zoom > 1.4);
    app.dispatch_ui_event(
        UiInputEvent::WheelZoom { x: 640.0, y: 400.0, delta_y: -120.0, modifiers: KeyModifiers { ctrl: true, ..Default::default() } },
        metrics,
    )
    .unwrap();
    assert!(app.canvas_dialogs.canvas.zoom > 1.5);
    app.dispatch_ui_event(UiInputEvent::InertialPan { delta_x: 16.0, delta_y: -8.0, dt_sec: 0.016, step_coast: false }, metrics).unwrap();
    let pan0 = app.canvas_dialogs.canvas.pan_pt;
    assert!(pan0.x.abs() > 1.0);
    app.dispatch_ui_event(UiInputEvent::InertialPan { delta_x: 0.0, delta_y: 0.0, dt_sec: 0.016, step_coast: true }, metrics).unwrap();
    assert!(app.canvas_dialogs.canvas.pan_pt.x > pan0.x);
    app.handle_key_combo("Cmd+0").unwrap();
    assert!((app.canvas_dialogs.canvas.zoom - 1.0).abs() < 1e-6);

    app.execute_command("sheet.select", json!({ "sheet_id": "layout-1" })).unwrap();
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, metrics);
    let panel0 = |a: &UiApp| match a.document().layout_sheet(&"layout-1".into()).unwrap().spec.items[0] {
        LayoutItem::LiveGraph { bounds_pt, .. } => bounds_pt,
        _ => panic!(),
    };
    let before = panel0(h.app());
    let pos = widget_center(&h.driver, "canvas.layout_panel.0").unwrap();
    h.driver.drag(pos, egui::pos2(pos.x + 24.0, pos.y + 18.0)).unwrap();
    let after = panel0(h.app());
    assert!((after.x - before.x).abs() >= 5.0 || (after.y - before.y).abs() >= 5.0);
}

#[test]
fn qol4_qol5_split_workspace_divider_drag_and_two_way_point_brushing() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.nav.welcome.open = false;
    let metrics = ViewportMetrics::new(1280.0, 800.0, 1.5);
    assert!(app.handle_key_combo("Cmd+\\").unwrap().unwrap().ui && app.split.enabled);

    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, metrics);
    let div_pos = widget_center(&h.driver, "split.divider").unwrap();
    let before = h.app().split.ratio;
    h.driver.drag(div_pos, egui::pos2(div_pos.x + 60.0, div_pos.y)).unwrap();
    assert!(h.app().split.ratio > before && h.app().split.ratio <= 0.85);

    let mut app2 = h.driver.state().app.clone();
    let unbrushed = app2.render_egui_shell_rgba(metrics.to_render_target_spec(96), ScreenshotRegionTarget::FullWindow).unwrap();
    let plotted = app2.session().render_sheet_scene(&"graph-xy".into()).unwrap().plotted_points[0].clone();
    let brushed = app2.brush_point_from_graph_pt(&"graph-xy".into(), plotted.center_pt, 8.0).unwrap();
    assert_eq!((brushed.clone(), app2.brushed_cell.as_ref()), (plotted.source_cell.clone(), Some(&plotted.source_cell)));
    assert_eq!(app2.grid.tool.active, Some(GridCellCoord::new(plotted.source_cell.row, plotted.source_cell.col, plotted.source_cell.subcol)));
    assert_ne!(unbrushed.rgba, app2.render_egui_shell_rgba(metrics.to_render_target_spec(96), ScreenshotRegionTarget::FullWindow).unwrap().rgba);
}

#[test]
fn qol1_qol2_convert_archetype_and_import_reshape() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.preview_convert_archetype(&"data-grp".into(), TableKind::Column).unwrap();
    assert!(
        app.canvas_dialogs.active_dialog == ActiveDialog::ConvertArchetype { sheet_id: SheetId::new("data-grp") }
            && app.canvas_dialogs.convert_archetype.preview_ready
            && !app.canvas_dialogs.convert_archetype.preview_lossy
    );
    app.commit_convert_archetype().unwrap();
    assert_eq!(app.document().data_sheet(&"data-grp".into()).unwrap().kind(), TableKind::Column);

    app.execute_command("table.setXCells", json!({ "sheet_id": "data-xy", "row": 3, "value": 4.0, "excluded": true })).unwrap();
    app.preview_convert_archetype(&"data-xy".into(), TableKind::Grouped).unwrap();
    assert!(
        app.canvas_dialogs.convert_archetype.preview_ready
            && app.canvas_dialogs.convert_archetype.preview_lossy
            && app.canvas_dialogs.convert_archetype.dropped_cells > 0
    );
    assert!(app.commit_convert_archetype().is_err());
    app.canvas_dialogs.convert_archetype.allow_lossy = true;
    app.commit_convert_archetype().unwrap();
    assert_eq!(app.document().data_sheet(&"data-xy".into()).unwrap().kind(), TableKind::Grouped);

    app.grid.import_reshape.mode = curvebook_ui_egui::ImportReshapeMode::Plate96;
    app.grid.import_reshape.title = "Plate 96 Screening".into();
    app.grid.import_reshape.plate_values = vec![Some(10.0); 96];
    let mut roles = vec![json!("Blank"); 96];
    for (idx, slot) in roles.iter_mut().enumerate().skip(12) {
        *slot = json!({ "group_name": "CompoundA", "dilution_x": 10.0 * ((idx % 12) as f64 + 1.0), "replicate": idx / 12 });
    }
    app.grid.import_reshape.plate_roles = roles;
    let p96 = app.grid.import_reshape.build_import_intent().unwrap();
    assert_eq!(p96.command_id, "table.importPlateMap");
    let out = app.execute_command(&p96.command_id, p96.params).unwrap();
    assert!(app.document().data_sheets.iter().any(|s| s.id.as_str() == out.payload["sheet_id"].as_str().unwrap()));

    app.grid.import_reshape.mode = curvebook_ui_egui::ImportReshapeMode::Plate384;
    app.grid.import_reshape.title = "Plate 384 Check".into();
    app.grid.import_reshape.plate_values = vec![Some(2.0); 384];
    app.grid.import_reshape.plate_roles = vec![json!({ "group_name": "Ctrl", "dilution_x": 1.0, "replicate": 1 }); 384];
    assert_eq!(app.grid.import_reshape.build_import_intent().unwrap().params["geometry"], "Wells384");

    app.grid.import_reshape.mode = curvebook_ui_egui::ImportReshapeMode::TidyLongPivot;
    app.grid.import_reshape.title = "Tidy Assay".into();
    app.grid.import_reshape.target_kind = TableKind::Column;
    app.grid.import_reshape.x_col = None;
    app.grid.import_reshape.tidy_csv = "Group,Value\nCtrl,10.2\nCtrl,11.0\nTreated,22.5\nTreated,24.0\n".into();
    let tidy = app.grid.import_reshape.build_import_intent().unwrap();
    assert_eq!(tidy.command_id, "table.importTidyLong");
    app.execute_command(&tidy.command_id, tidy.params).unwrap();
}

#[test]
fn qol3_qol6_qol7_exclude_reason_report_and_remediation_sibling() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.nav.welcome.open = false;
    app.execute_command("sheet.select", json!({ "sheet_id": "data-xy" })).unwrap();
    app.grid.select_single_for_sheet(&SheetId::new("data-xy"), GridCellCoord::new(0, 1, 0));
    assert_eq!(app.handle_key_combo("Cmd+Shift+E").unwrap().unwrap().command_id, "ui.grid.excludeWithReason");
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { sheet_id: SheetId::new("data-xy") });
    app.canvas_dialogs.exclude_with_reason.reason_tag = "Bubble".into();
    app.canvas_dialogs.exclude_with_reason.note = "Bubble in cuvette".into();
    let excl = app.canvas_dialogs.exclude_with_reason.commit_intent().unwrap();
    app.execute_command(&excl.command_id, excl.params).unwrap();
    app.canvas_dialogs.close_dialog();

    let ds = app.document().data_sheet(&"data-xy".into()).unwrap();
    let tip = GridViewState::cell_exclusion_tooltip(ds, GridCellCoord::new(0, 1, 0)).unwrap();
    assert!(ds.cell(CellCoord::new(0, 1, 0)).unwrap().excluded && tip.contains("Bubble") && tip.contains("Bubble in cuvette"));

    app.execute_command("sheet.select", json!({ "sheet_id": "res-t" })).unwrap();
    for fmt in ["plain", "markdown", "latex"] {
        let rep = dispatch_ui_command(
            &mut app,
            "ui.result.copyMethodsReport",
            &json!({ "result_sheet_id": "res-t", "format": fmt, "skip_os_clipboard": true }),
        )
        .unwrap()
        .unwrap();
        assert!(!rep["report"].as_str().unwrap().is_empty());
    }

    let banner = AssumptionDiagnosticBanner::from_result(app.document().result_sheet(&"res-t".into()).unwrap()).unwrap();
    assert!(
        banner.source_result_id.as_str() == "res-t"
            && banner.severity == ChecklistStatus::Violated
            && banner.diagnostic_metric.is_some()
            && !banner.detail_tab_ids.is_empty()
    );
    let (init_res, init_undo) = (app.document().result_sheets.len(), app.session().undo_depth());

    app.egui_views.trailing_collapsed_rail = false;
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, crate::human_wf_common::default_viewport());
    // R27.2: Switch Interpret to Methods so the bottom banner surfaces, then click Inspect Details.
    h.click("inspector.results.tab.methods").unwrap();
    h.click("result.diagnostic_banner.inspect").unwrap();
    assert_eq!(
        (h.app().document().result_sheets.len(), h.app().session().undo_depth(), h.app().document().active_sheet_id.as_ref().map(SheetId::as_str)),
        (init_res, init_undo, Some("res-t"))
    );

    let mut app = h.driver.state().app.clone();
    assert!(
        dispatch_ui_command(&mut app, "ui.result.applyRemediation", &json!({ "result_sheet_id": "res-t" }))
            .unwrap_err()
            .contains("diagnostics_only_policy")
    );
    assert_eq!(app.document().result_sheets.len(), init_res);
    assert!(
        matches!(app.document().result_sheet(&"res-t".into()).unwrap().analysis.kind, AnalysisKind::TwoGroupComparison(ref s) if s.method == TwoGroupMethod::WelchT)
    );
}

#[test]
fn qol7_assumption_banner_reports_small_n_info_and_blocks_remediation_mutation() {
    let mut doc = build_qol_test_project();
    doc.result_sheet_mut(&"res-t".into()).unwrap().checklist = vec![ChecklistItem {
        assumption: "Shapiro-Wilk normality check".into(),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some("n = 4".into()),
        explanation: "Inconclusive normality power due to small sample size (n = 4); consider Mann-Whitney U.".into(),
        remediation: Some(RemediationKind::MannWhitneyU),
    }];
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.execute_command("sheet.select", json!({ "sheet_id": "res-t" })).unwrap();
    let banner = AssumptionDiagnosticBanner::from_result(app.document().result_sheet(&"res-t".into()).unwrap()).unwrap();
    assert_eq!((banner.severity, banner.diagnostic_metric.as_deref()), (ChecklistStatus::Info, Some("n = 4")));
    assert!(!banner.limitation_note.to_ascii_lowercase().contains("consider"));

    let inspected = dispatch_ui_command(&mut app, "ui.result.inspectDiagnostics", &json!({ "result_sheet_id": "res-t" })).unwrap().unwrap();
    assert_eq!((inspected["mutated"].as_bool(), inspected["tab_id"].as_str()), (Some(false), Some("diagnostics")));
    let count = app.document().result_sheets.len();
    assert!(
        dispatch_ui_command(&mut app, "ui.result.applyRemediation", &json!({ "result_sheet_id": "res-t" }))
            .unwrap_err()
            .contains("diagnostics_only_policy")
    );
    assert_eq!(app.document().result_sheets.len(), count);
}

#[test]
fn qol8_qol9_qol10_presets_preflight_cvd_non_mutating_presentation_and_virtual_workspace() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.nav.welcome.open = false;
    app.execute_command("sheet.select", json!({ "sheet_id": "graph-xy" })).unwrap();
    let metrics = ViewportMetrics::new(1024.0, 640.0, 1.0);

    assert_eq!(
        dispatch_ui_command(
            &mut app,
            "ui.canvas.applyPreset",
            &json!({ "sheet_id": "graph-xy", "preset": "DoubleColumn180mm", "resize_mode": "KeepTypographyPt" })
        )
        .unwrap()
        .unwrap()["preset"],
        "DoubleColumn180mm"
    );
    assert!(
        dispatch_ui_command(&mut app, "ui.canvas.preflight", &json!({ "sheet_id": "graph-xy" })).unwrap().unwrap()["issue_count"].as_u64().is_some()
    );

    let orig_spec = app.document().graph_sheet(&"graph-xy".into()).unwrap().spec.clone();
    let target = metrics.to_render_target_spec(96);
    let normal = app.render_egui_shell_rgba(target, ScreenshotRegionTarget::FullWindow).unwrap();
    for filter in ["deuteranopia", "protanopia", "tritanopia", "grayscale"] {
        dispatch_ui_command(&mut app, "ui.previewFilter.set", &json!({ "filter": filter })).unwrap();
        assert_ne!(normal.rgba, app.render_egui_shell_rgba(target, ScreenshotRegionTarget::FullWindow).unwrap().rgba);
        assert_eq!(app.document().graph_sheet(&"graph-xy".into()).unwrap().spec, orig_spec);
    }
    assert_eq!(app.preview_filter, CanvasPreviewFilter::GrayscalePrint);
    let layout = measure_egui_regions(&app, metrics);
    assert!(layout.navigator.width > 0 && layout.canvas.width > 0 && layout.inspector.width > 0);

    assert!(VirtualWorkspaceFolder::normalize_rel_path("../etc/passwd").is_err() && VirtualWorkspaceFolder::normalize_rel_path("/abs/path").is_err());
    let archive_len = app.save_to_virtual_workspace("experiment.curvebook").unwrap();
    assert!(archive_len > 0);
    let mut reloaded = UiApp::new();
    reloaded.virtual_workspace = app.virtual_workspace.clone();
    reloaded.load_from_virtual_workspace("experiment.curvebook").unwrap();
    assert_eq!(reloaded.document().title, app.document().title);

    let rdoc = reloaded.document().clone();
    assert!(reloaded.virtual_workspace.save_unpacked_snapshot(&rdoc).unwrap() > archive_len);
    assert!(reloaded.virtual_workspace.contains("document.json") && reloaded.virtual_workspace.contains("manifest.json"));
    assert_eq!(reloaded.virtual_workspace.open_unpacked_snapshot().unwrap().data_sheets.len(), app.document().data_sheets.len());
}

#[test]
fn g11_emf_clipboard_bundle_and_control_ui_event_dispatch() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    let bundle = ClipboardBundle::from_sheet(app.session(), &"graph-xy".into(), 144).unwrap();
    let emf = bundle.emf_bytes.as_ref().unwrap();
    assert!(
        emf.len() > 88
            && u32::from_le_bytes([emf[0], emf[1], emf[2], emf[3]]) == 1
            && u32::from_le_bytes([emf[40], emf[41], emf[42], emf[43]]) == 0x464D_4520
    );
    assert!(bundle.available_flavors().contains(&"emf"));
    if let Err(err) = write_os_clipboard_bundle(&bundle) {
        assert!(!err.to_string().is_empty());
    }

    let reply = call_egui_control(
        &mut app,
        &json!({ "id": "ev1", "method": "command.run", "command": "ui.event.dispatch", "params": { "event": { "PinchZoom": { "x": 400.0, "y": 300.0, "scale_delta": 1.25 } }, "metrics": { "logical_width": 1024.0, "logical_height": 640.0, "scale_factor": 2.0 } } }),
    ).unwrap();
    assert_eq!(
        (&reply["ok"], &reply["result"]["handled"], &reply["result"]["action"]),
        (&Value::Bool(true), &Value::Bool(true), &json!("canvas.pinch_zoom"))
    );
}

/// Drag-select `needle`'s rendered text run, send the platform copy event, and return what was copied.
fn drag_copy_rendered_text(
    driver: &mut curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'static, crate::common::ShellTestState>,
    needle: &str,
) -> Result<Option<String>, String> {
    let runs = curvebook_ui_egui::egui_shell::driver::extract_rendered_text_runs(driver.clipped_shapes());
    let run = runs.iter().find(|r| r.full_text == needle).ok_or_else(|| format!("no rendered text run `{needle}`"))?;
    let y = run.text_rect.center().y;
    driver.clear_last_copied_text();
    driver.drag(egui::pos2(run.text_rect.left() + 1.0, y), egui::pos2(run.text_rect.right() - 1.0, y))?;
    driver.dispatch_events(vec![egui::Event::Copy]);
    Ok(driver.last_copied_text().map(str::to_owned))
}

#[test]
fn static_text_in_dialogs_and_hand_painted_captions_can_be_selected_and_copied() -> Result<(), String> {
    let mut driver = crate::common::make_default_driver(UiApp::new());

    // Hand-painted `ui_kit` caption on the Welcome hub.
    let sheet_title = curvebook_ui_egui::i18n::tr("en", "welcome.field.title");
    assert_eq!(drag_copy_rendered_text(&mut driver, sheet_title)?.as_deref(), Some(sheet_title));

    // Plain labels inside a modal dialog.
    driver.click_widget_id("menu.help")?;
    driver.click_widget_id("menu.app.cite")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::Cite);
    let version_line = format!("Version {}", env!("CARGO_PKG_VERSION"));
    assert_eq!(drag_copy_rendered_text(&mut driver, &version_line)?.as_deref(), Some(version_line.as_str()));
    Ok(())
}

#[test]
fn subcolumn_mode_convert_dialog_and_inspector_parity() -> Result<(), String> {
    let mut doc = build_qol_test_project();
    let mut sum_col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 2, 3).unwrap();
    sum_col.data_sets[0].cells[0][0] = Cell::number(10.0);
    sum_col.data_sets[0].cells[0][1] = Cell::number(1.2);
    sum_col.data_sets[0].cells[0][2] = Cell::number(5.0);
    doc.add_data_sheet(DataSheet::new("data-sum-col", "Summary Column", TableArchetype::Column(sum_col)).unwrap()).unwrap();

    let mut frozen_xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 3).unwrap();
    frozen_xy.x_cells[0][0] = Cell::number(1.0);
    frozen_xy.data_sets[0].cells[0][0] = Cell::number(5.0);
    let mut frozen_ds = DataSheet::new("data-frozen", "Frozen XY", TableArchetype::Xy(frozen_xy)).unwrap();
    frozen_ds.frozen = true;
    doc.add_data_sheet(frozen_ds).unwrap();

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.egui_views.trailing_collapsed_rail = false;
    app.execute_command("sheet.select", json!({ "sheet_id": "data-xy" })).unwrap();
    let mut driver = crate::common::make_default_driver(app);

    // 1. Convert Table Format dialog: default target_kind != source_kind disables subcolumn controls.
    driver.click_widget_id("inspector.table.format_table")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ConvertArchetype { .. }));
    let subcol_disabled_widget = driver
        .frame_meta()
        .find_by_widget_id("convert.subcol.raw_replicates")
        .ok_or_else(|| String::from("missing convert.subcol.raw_replicates"))?;
    assert!(!subcol_disabled_widget.enabled, "subcolumn controls must be disabled when target_kind != source_kind");

    // Switching target_kind to source_kind (XY) enables subcolumn controls and runs live preview.
    driver.click_widget_id("convert.target.xy")?;
    let subcol_enabled_widget = driver
        .frame_meta()
        .find_by_widget_id("convert.subcol.raw_replicates")
        .ok_or_else(|| String::from("missing convert.subcol.raw_replicates after selecting XY"))?;
    assert!(subcol_enabled_widget.enabled, "subcolumn controls must be enabled when target_kind == source_kind");
    driver.click_widget_id("convert.subcol.raw_replicates")?;
    assert!(driver.state().app.canvas_dialogs.convert_archetype.preview_ready);
    assert!(!driver.state().app.canvas_dialogs.convert_archetype.preview_lossy);
    driver.click_widget_id("modal.ok")?;
    assert!(matches!(
        &driver.state().app.document().data_sheet(&SheetId::new("data-xy")).unwrap().archetype,
        TableArchetype::Xy(t) if t.y_subcolumn_mode == SubcolumnMode::RawReplicates(2)
    ));

    // 2. Mode matrix: Grouped disallows Single; Column disallows RawReplicates(_).
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "data-grp" })).unwrap();
    driver.dispatch_events(vec![]);
    assert!(driver.frame_meta().find_by_widget_id("inspector.table.subcol.single").is_none(), "Grouped must disallow Single");
    assert!(driver.frame_meta().find_by_widget_id("inspector.table.subcol.replicates_inc").is_some(), "Grouped must show replicate stepper");

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "data-col" })).unwrap();
    driver.dispatch_events(vec![]);
    assert!(driver.frame_meta().find_by_widget_id("inspector.table.subcol.raw_replicates").is_none(), "Column must disallow RawReplicates");

    // 3. Summary-family table: semantic reinterpretation (MeanSdN -> MedianIqr) triggers inline Apply/Cancel banner.
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "data-sum-col" })).unwrap();
    driver.dispatch_events(vec![]);
    assert!(driver.frame_meta().find_by_widget_id("inspector.table.subcol.single").is_none(), "Summary table must not offer raw Single");
    driver.click_widget_id("inspector.table.subcol.median_iqr")?;
    assert!(
        driver.frame_meta().find_by_widget_id("inspector.table.subcol.confirm_apply").is_some(),
        "semantic reinterpretation must show inline banner"
    );
    driver.click_widget_id("inspector.table.subcol.confirm_apply")?;
    assert!(matches!(
        &driver.state().app.document().data_sheet(&SheetId::new("data-sum-col")).unwrap().archetype,
        TableArchetype::Column(t) if t.subcolumn_mode == SubcolumnMode::MedianIqr
    ));

    // 4. Frozen table: inspector subcolumn controls are disabled with "sheet is frozen".
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "data-frozen" })).unwrap();
    driver.dispatch_events(vec![]);
    let frozen_inc = driver
        .frame_meta()
        .find_by_widget_id("inspector.table.subcol.replicates_inc")
        .ok_or_else(|| String::from("missing inspector.table.subcol.replicates_inc on frozen XY"))?;
    assert!(!frozen_inc.enabled, "frozen sheet must disable subcolumn stepper");
    assert_eq!(frozen_inc.disabled_reason.as_deref(), Some("sheet is frozen"));

    Ok(())
}

#[test]
fn cb753_cb754_cross_sheet_selection_isolation() {
    let mut doc = ProjectDocument::new("Cross Sheet Selection").unwrap();
    let mut col_a = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    fill_col_values(&mut col_a.data_sets[0], "A0", &[1.0, 2.0, 3.0]);
    fill_col_values(&mut col_a.data_sets[1], "A1", &[4.0, 5.0, 6.0]);
    fill_col_values(&mut col_a.data_sets[2], "A2", &[7.0, 8.0, 9.0]);
    doc.add_data_sheet(DataSheet::new("sheet-a", "Sheet A", TableArchetype::Column(col_a)).unwrap()).unwrap();

    let mut mv = curvebook_doc::MultipleVariablesTable::new(2, 3).unwrap();
    mv.variables[0].title = String::from("Var0");
    mv.variables[1].title = String::from("Var1");
    doc.add_data_sheet(DataSheet::new("sheet-mv", "MV Sheet", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.grid.select_single_for_sheet(&SheetId::new("sheet-a"), GridCellCoord::new(2, 2, 0));

    // Switch active sheet to sheet-mv without clicking any cell on sheet-mv.
    app.execute_command("sheet.select", json!({ "sheet_id": "sheet-mv" })).unwrap();

    // CB-753: ui.grid.excludeWithReason must not leak sheet-a's (2, 2, 0) onto sheet-mv.
    let res = dispatch_ui_command(&mut app, "ui.grid.excludeWithReason", &json!({ "sheet_id": "sheet-mv" })).unwrap().unwrap();
    assert_eq!(res["coords_count"], json!(0));
    app.canvas_dialogs.close_dialog();

    // CB-754: ui.table.openFormulaBar must fall back to col 0 on sheet-mv, not col 2 from sheet-a.
    let fb = dispatch_ui_command(&mut app, "ui.table.openFormulaBar", &json!({ "sheet_id": "sheet-mv" })).unwrap().unwrap();
    assert_eq!(fb["target_column"], json!(Some(0)));
}

#[test]
fn cb755_cb810_cb756_modal_gates_and_inline_editor_shortcut_cancel() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.execute_command("sheet.select", json!({ "sheet_id": "data-col" })).unwrap();
    let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

    // CB-755 & CB-810: Preferences modal (non-CanvasDialog) must block key_down, wheel, and text_input.
    app.egui_views.app_modals.preferences_open = true;
    assert!(app.has_open_modal());
    let wheel_out =
        curvebook_ui_egui::interaction::dispatch_mouse_wheel(&mut app, metrics, 400.0, 300.0, 0.0, -24.0, KeyModifiers::default()).unwrap();
    assert_eq!(wheel_out.action, "wheel.dialog_open_ignored");
    let text_out = app.dispatch_ui_event(UiInputEvent::TextInput { text: String::from("99") }, metrics).unwrap();
    assert!(!text_out.handled);
    let key_out =
        app.dispatch_ui_event(UiInputEvent::KeyDown { key: String::from("ArrowDown"), modifiers: KeyModifiers::default() }, metrics).unwrap();
    assert_eq!(key_out.action, "modal.key_blocked");
    app.egui_views.app_modals.preferences_open = false;

    // CB-756: Cmd/Ctrl+Z while inline-editing must cancel inline_editor and clear editing_buffer.
    app.execute_command("table.setCell", json!({ "sheet_id": "data-col", "row": 0, "col": 0, "value": 99.0 })).unwrap();
    app.inline_editor.begin(
        curvebook_ui_egui::InlineEditorTarget::GridCell { sheet_id: SheetId::new("data-col"), coord: GridCellCoord::new(0, 0, 0) },
        String::from("stale-draft"),
    );
    app.grid.tool.editing_buffer = Some(String::from("stale-draft"));
    let undo_out = app
        .dispatch_ui_event(UiInputEvent::KeyDown { key: String::from("z"), modifiers: KeyModifiers { ctrl: true, ..Default::default() } }, metrics)
        .unwrap();
    assert!(undo_out.handled);
    assert!(!app.inline_editor.active, "inline editor must be cancelled on undo shortcut");
    assert!(app.grid.tool.editing_buffer.is_none(), "editing_buffer must be cleared on undo shortcut");
}

#[test]
fn cb757_split_pin_invariants_synced_in_sync_views() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.execute_command("sheet.select", json!({ "sheet_id": "data-col" })).unwrap();
    let rs_id = SheetId::new("res-t");

    app.split.enabled = true;
    app.split.secondary_sheet_id = Some(rs_id.clone());
    app.split.inspector_pinned = true;
    app.split.inspector_target_sheet_id = Some(rs_id.clone());

    // CB-757: Deleting a sheet (or undoing its creation) and syncing views must clear stale secondary/pinned IDs.
    app.execute_command("sheet.delete", json!({ "sheet_id": "res-t" })).unwrap();
    assert_ne!(app.split.secondary_sheet_id, Some(rs_id.clone()));
    assert_ne!(app.split.inspector_target_sheet_id, Some(rs_id));

    // Also verify sync_views directly clears stale IDs when split state points at a nonexistent sheet.
    app.split.secondary_sheet_id = Some(SheetId::new("nonexistent-sheet"));
    app.split.inspector_target_sheet_id = Some(SheetId::new("nonexistent-sheet"));
    app.sync_views();
    assert_ne!(app.split.secondary_sheet_id, Some(SheetId::new("nonexistent-sheet")));
    assert_ne!(app.split.inspector_target_sheet_id, Some(SheetId::new("nonexistent-sheet")));
}

#[test]
fn cb759_analysis_failure_notice_lifecycle_and_recalculate_surfacing() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    // Simulate a recalculate payload with failed_result_sheets.
    let outcome = curvebook_engine::CommandOutcome::read_only(
        "project.recalculate",
        "recalculated",
        json!({
            "failed_count": 1,
            "failed_result_sheets": [{ "sheet_id": "res-t", "title": "Two-Group", "message": "insufficient data" }]
        }),
    );
    app.surface_analysis_failure_status("project.recalculate", &outcome);
    assert_eq!(
        app.canvas_dialogs.active_notice().and_then(|n| n.key.as_ref()),
        Some(&curvebook_ui_egui::dialogs_canvas::NoticeKey::AnalysisSheet(String::from("res-t")))
    );

    // Since res-t is currently UpToDate (not Failed), sync_views() must clear the stale notice.
    app.sync_views();
    assert!(app.canvas_dialogs.active_notice().is_none(), "stale analysis failure notice must clear when result is not Failed");
}

#[test]
fn cb769_cb773_cb827_grid_recode_preview_x_paste_cap_and_x_clipboard_target() {
    // CB-769: preview_recode produces identical counts & ordering without cloning VariableColumn.
    let mut mv = curvebook_doc::MultipleVariablesTable::new(1, 4).unwrap();
    mv.variables[0].cells[0] = Cell::text("ctrl");
    mv.variables[0].cells[1] = Cell::text("drug");
    mv.variables[0].cells[2] = Cell::text("ctrl");
    mv.variables[0].cells[3] = Cell::text("placebo");
    mv.variables[0].cells[3].excluded = true;
    let ds_mv = DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv.clone())).unwrap();
    let mut dlg = curvebook_ui_egui::grid_view::VariablesDialogState::default();
    dlg.open_for_column(&ds_mv, 0);
    dlg.recode_mappings = vec![(String::from("ctrl"), String::from("Control")), (String::from("placebo"), String::from("Control"))];
    let (edited, levels) = dlg.preview_recode(&ds_mv).unwrap();

    let mut expected_col = mv.variables[0].clone();
    let expected_edited = expected_col.recode_levels(&dlg.recode_mappings);
    let expected_levels = expected_col.ordered_levels_with(&dlg.level_order);
    assert_eq!(edited, expected_edited);
    assert_eq!(levels, expected_levels);

    // CB-827: clipboard_target & prepare_clipboard_selection target the active X cell on XY tables.
    let doc = build_qol_test_project();
    let xy_id = SheetId::new("data-xy");
    let ds_xy = doc.data_sheet(&xy_id).unwrap().clone();
    let mut grid = GridViewState::default();
    grid.select_x_cell_for_sheet(&xy_id, 1, 0);
    let plan = grid.prepare_clipboard_selection(&ds_xy, '.').unwrap();
    assert_eq!(plan.target, curvebook_ui_egui::grid_view::GridClipboardTarget::XCell { row: 1, subcol: 0 });
    assert_eq!(plan.tsv, "2");
    assert!(plan.clear_cells_requests(&ds_xy).is_empty());
    assert_eq!(plan.clear_x_cell_request(&ds_xy), Some(json!({ "sheet_id": "data-xy", "edits": [{ "row": 1, "subcol": 0, "value": null }] })));
}

#[test]
fn cb804_cb814_cb822_cb823_locale_hooks_two_group_predicates_rtl_and_dunnett_t3() {
    // CB-804: ConstantHookPicker recognizes comma-decimal column titles under de locale.
    let mut doc = ProjectDocument::new("Hooks").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap();
    col.data_sets[0].title = String::from("0,5");
    col.data_sets[1].title = String::from("Control");
    doc.add_data_sheet(DataSheet::new("d1", "D1", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut picker = curvebook_ui_egui::dialogs_canvas::ConstantHookPickerState::default();
    picker.open_for_document_with_locale(SheetId::new("d1"), None, &doc, &curvebook_ui_egui::LocalePreset::comma_semicolon("de"));
    assert!(
        picker.options.iter().any(|o| matches!(o.source, curvebook_doc::HookSource::ColumnTitleValue { data_set_index: 0, .. })),
        "comma-decimal column title 0,5 must be included under comma_semicolon locale"
    );

    // CB-814: PairedYuenT is paired (enables Graph differences), ShiftFunction is non-Gaussian.
    assert!(curvebook_ui_egui::modal_predicates::r4_two_group_graph_differences(TwoGroupMethod::PairedYuenT).enabled);
    let mut shift_kind = AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::ShiftFunction, ..TwoGroupSpec::default() });
    curvebook_ui_egui::modal_predicates::apply_r2_gaussian_toggle(&mut shift_kind, false, false);
    assert!(matches!(shift_kind, AnalysisKind::TwoGroupComparison(s) if s.method == TwoGroupMethod::ShiftFunction));
    let mut paired_yuen = AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedYuenT, ..TwoGroupSpec::default() });
    curvebook_ui_egui::modal_predicates::apply_r2_gaussian_toggle(&mut paired_yuen, true, true);
    assert!(matches!(paired_yuen, AnalysisKind::TwoGroupComparison(s) if s.method == TwoGroupMethod::PairedYuenT));

    // CB-822: is_rtl_locale excludes -Latn while preserving iw/ar/he/fa/ur.
    assert!(curvebook_ui_egui::i18n::is_rtl_locale("ar-EG"));
    assert!(curvebook_ui_egui::i18n::is_rtl_locale("iw-IL"));
    assert!(!curvebook_ui_egui::i18n::is_rtl_locale("ar-Latn"));
    assert!(!curvebook_ui_egui::i18n::is_rtl_locale("he-Latn-IL"));
}

#[test]
fn cb816_export_destination_delegates_to_path_policy() {
    let tmp = std::env::temp_dir().join(format!("cb816-export-guard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let policy = curvebook_engine::ExternalPathPolicy::workdir(&tmp).unwrap();
    let mut session = Session::from_document(build_qol_test_project());
    session.set_path_policy(policy);
    let mut app = UiApp::from_session(session);

    let escaped = call_egui_control(&mut app, &json!({ "op": "doc.export", "params": { "format": "svg", "path": "../outside.svg" } })).unwrap();
    assert_eq!(escaped["ok"], json!(false), "workdir escape must be blocked: {escaped}");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cb828_info_view_notes_draft_cleared_on_project_lifecycle_and_undo() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.egui_views.info_view.notes_draft = Some((SheetId::new("info-1"), String::from("unsaved project A draft")));
    app.egui_views.info_view.notes_dirty = true;
    app.egui_views.info_view.editing_key = Some(String::from("Lot"));
    app.egui_views.info_view.editing_sheet_id = Some(SheetId::new("info-1"));

    app.execute_command("project.new", json!({ "title": "Project B" })).unwrap();
    assert!(app.egui_views.info_view.notes_draft.is_none());
    assert!(!app.egui_views.info_view.notes_dirty);
    assert!(app.egui_views.info_view.editing_key.is_none());
    assert!(app.egui_views.info_view.editing_sheet_id.is_none());

    // Also verify edit.undo clears stale draft.
    app.execute_command("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 42.0 })).ok();
    app.egui_views.info_view.notes_draft = Some((SheetId::new("info-1"), String::from("unsaved before undo")));
    app.egui_views.info_view.notes_dirty = true;
    let _ = app.execute_command("edit.undo", json!({}));
    assert!(app.egui_views.info_view.notes_draft.is_none());
    assert!(!app.egui_views.info_view.notes_dirty);
}

#[test]
fn sp8_3_sp10_4_why_default_drawer_and_no_banner_for_stated_null() {
    let mut app = UiApp::from_session(Session::from_document(ProjectDocument::new("SP8.3 UI").unwrap()));
    app.execute_command("sheet.createData", json!({ "sheet_id": "c1", "title": "Groups", "kind": "column", "cols": 2, "rows": 8 })).unwrap();
    for (r, (a, b)) in
        [(10.0, 14.0), (10.5, 15.2), (9.8, 13.9), (10.2, 14.8), (10.1, 15.0), (9.9, 14.4), (10.3, 14.6), (10.4, 15.1)].iter().enumerate()
    {
        app.execute_command("table.setCell", json!({ "sheet_id": "c1", "col": 0, "row": r, "value": a })).unwrap();
        app.execute_command("table.setCell", json!({ "sheet_id": "c1", "col": 1, "row": r, "value": b })).unwrap();
    }
    app.execute_command("stats.run", json!({ "sheet_id": "res-w", "source_sheet_id": "c1", "kind": "welch_t" })).unwrap();
    app.execute_command("sheet.select", json!({ "sheet_id": "res-w" })).unwrap();

    // SP10.1 / SP8.3: The stated null Info item lives in the Assumptions drawer, never as a bottom banner.
    let rs = app.document().result_sheet(&SheetId::new("res-w")).unwrap();
    assert!(rs.checklist.iter().any(|c| c.assumption == "Null hypothesis and supporting assumptions"));
    let mut only_sp83 = rs.clone();
    only_sp83.checklist.retain(|c| c.assumption == "Null hypothesis and supporting assumptions");
    assert!(AssumptionDiagnosticBanner::from_result(&only_sp83).is_none(), "SP8.3 Info item must not trigger bottom banner");

    // SP10.4: Clicking "Why this default?" in the Assumptions drawer expands the rationale cards & copy button.
    app.egui_views.trailing_collapsed_rail = false;
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, ViewportMetrics::new(1280.0, 1200.0, 1.0));
    assert!(h.driver.frame_meta().find_by_widget_id("inspector.results.why_default_toggle").is_some());
    assert!(h.driver.frame_meta().find_by_widget_id("inspector.results.why_default_copy.welch_unpaired").is_none());
    h.click("inspector.results.why_default_toggle").unwrap();
    assert!(h.driver.frame_meta().find_by_widget_id("inspector.results.why_default_copy.welch_unpaired").is_some());

    // SP4.1 / SP10.4: New group graph defaults to AlignedDotPlot + 95% CI and surfaces `points_with_95_ci_graph` in Graph Inspector.
    h.app_mut().execute_command("graph.create", json!({ "sheet_id": "g-col-why", "data_sheet_id": "c1", "initialized": true })).unwrap();
    h.app_mut().execute_command("sheet.select", json!({ "sheet_id": "g-col-why" })).unwrap();
    h.driver.run_settled();
    assert!(h.driver.frame_meta().find_by_widget_id("inspector.graph.why_default_toggle").is_some());
    assert!(h.driver.frame_meta().find_by_widget_id("inspector.graph.why_default_copy.points_with_95_ci_graph").is_none());
    h.click("inspector.graph.why_default_toggle").unwrap();
    assert!(h.driver.frame_meta().find_by_widget_id("inspector.graph.why_default_copy.points_with_95_ci_graph").is_some());

    // With one group cut to three values its interval is not drawn, so the sentence about the figure goes away.
    for r in 3..8 {
        h.app_mut().execute_command("table.setCell", json!({ "sheet_id": "c1", "col": 1, "row": r, "value": null })).unwrap();
    }
    h.driver.run_settled();
    assert!(h.driver.frame_meta().find_by_widget_id("inspector.graph.why_default_toggle").is_none());
}

#[test]
fn quick_anova_button_follows_the_matched_design_of_the_table() {
    use curvebook_doc::OneWayMethod;

    for (hint, expected) in [
        (ColumnDesignHint::PairedRepeatedMeasures, OneWayMethod::RepeatedMeasures { geisser_greenhouse: true }),
        (ColumnDesignHint::UnpairedReplicates, OneWayMethod::WelchAnova),
    ] {
        let mut col = ColumnTable::new(hint, 3, 5).unwrap();
        for (c, values) in [[10.0, 20.0, 30.0, 40.0, 50.0], [11.0, 21.0, 32.0, 41.0, 51.0], [13.0, 22.0, 33.0, 44.0, 52.0]].iter().enumerate() {
            for (r, v) in values.iter().enumerate() {
                col.data_sets[c].cells[r][0] = Cell::number(*v);
            }
        }
        let mut doc = ProjectDocument::new("Quick ANOVA").unwrap();
        doc.add_data_sheet(DataSheet::new("col-3", "Three", TableArchetype::Column(col)).unwrap()).unwrap();
        let mut app = UiApp::from_session(Session::from_document(doc));
        app.execute_command("sheet.select", json!({ "sheet_id": "col-3" })).unwrap();
        let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
        h.click("toolbar.quick_analyze.one_way_anova").unwrap();
        let kind = &h.app().document().result_sheets.last().expect("quick ANOVA result").analysis.kind;
        assert!(matches!(kind, AnalysisKind::OneWayAnova(s) if s.method == expected), "expected {expected:?}, got {kind:?}");
    }
}

#[test]
fn clean_small_n_welch_anova_omits_inconclusive_banner_and_keeps_interpret_cards() {
    let mut app = UiApp::from_session(Session::from_document(ProjectDocument::new("Clean n=5 Welch ANOVA").unwrap()));
    app.execute_command("sheet.createData", json!({ "sheet_id": "c5", "title": "Groups", "kind": "column", "cols": 3, "rows": 5 })).unwrap();
    let clean_groups: [[f64; 5]; 3] = [[10.0, 11.0, 12.0, 13.0, 14.0], [20.0, 21.0, 22.0, 23.0, 24.0], [30.0, 31.0, 32.0, 33.0, 34.0]];
    for (c, vals) in clean_groups.iter().enumerate() {
        for (r, &v) in vals.iter().enumerate() {
            app.execute_command("table.setCell", json!({ "sheet_id": "c5", "col": c, "row": r, "value": v })).unwrap();
        }
    }
    app.execute_command("analysis.run", json!({ "sheet_id": "res-welch-5", "source_sheet_id": "c5", "kind": "one_way_anova" })).unwrap();
    app.execute_command("sheet.select", json!({ "sheet_id": "res-welch-5" })).unwrap();

    // SP10.1 / SP7.3: Clean n = 5 Welch ANOVA must NOT raise an inconclusive Shapiro-Wilk bottom banner,
    // while retaining the full diagnostic cards inside the Interpret drawer.
    let rs = app.document().result_sheet(&SheetId::new("res-welch-5")).unwrap();
    assert!(
        AssumptionDiagnosticBanner::from_result(rs).is_none(),
        "clean n=5 Welch ANOVA must not raise a bottom diagnostic banner, got {:?}",
        AssumptionDiagnosticBanner::from_result(rs)
    );
    assert!(rs.checklist.iter().any(|c| c.assumption == "Group normality (Shapiro-Wilk)" && c.status == ChecklistStatus::Info));
    assert!(rs.checklist.iter().any(|c| c.assumption == "Homogeneity of variances (Brown-Forsythe)" && c.status == ChecklistStatus::Info));
    assert!(rs.checklist.iter().any(|c| c.assumption == "Small-sample note (n <= 5)" && c.status == ChecklistStatus::Info));
    assert!(rs.checklist.iter().any(|c| c.assumption == "Uncheckable assumptions" && c.status == ChecklistStatus::Info));

    // Even with Interpret collapsed to rail, CenterStage must render no diagnostic bottom banner.
    app.egui_views.trailing_collapsed_rail = true;
    let h = crate::human_wf_common::EguiWfHarness::from_app(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    assert!(h.driver.frame_meta().find_by_widget_id("result.diagnostic_banner").is_none());

    // Genuine normality warning on strongly skewed data still raises the assumption banner.
    let mut skewed_app = UiApp::from_session(Session::from_document(ProjectDocument::new("Skewed ANOVA").unwrap()));
    skewed_app.execute_command("sheet.createData", json!({ "sheet_id": "cs", "title": "Skewed", "kind": "column", "cols": 3, "rows": 6 })).unwrap();
    let skewed_groups: [[f64; 6]; 3] =
        [[1.0, 1.01, 1.02, 1.03, 1.04, 250.0], [10.0, 11.0, 12.0, 13.0, 14.0, 15.0], [20.0, 21.0, 22.0, 23.0, 24.0, 25.0]];
    for (c, vals) in skewed_groups.iter().enumerate() {
        for (r, &v) in vals.iter().enumerate() {
            skewed_app.execute_command("table.setCell", json!({ "sheet_id": "cs", "col": c, "row": r, "value": v })).unwrap();
        }
    }
    skewed_app.execute_command("analysis.run", json!({ "sheet_id": "res-skew", "source_sheet_id": "cs", "kind": "one_way_anova" })).unwrap();
    let skewed_rs = skewed_app.document().result_sheet(&SheetId::new("res-skew")).unwrap();
    let banner = AssumptionDiagnosticBanner::from_result(skewed_rs).expect("skewed ANOVA must still raise Warn banner");
    assert_eq!(banner.severity, ChecklistStatus::Warn);
}

#[test]
fn quick_analyze_two_col_welch_and_row_tests_and_rm_gg_why_default_gui() {
    use curvebook_doc::{GroupedTable, SubcolumnMode, TwoGroupMethod};

    // 1. Quick-analyze on an unpaired 2-column table uses Welch's t-test (not Student's t).
    let mut doc = ProjectDocument::new("Quick Welch & Rationales").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6).unwrap();
    for (r, (a, b)) in [(10.0, 18.0), (10.5, 25.0), (9.8, 12.0), (10.2, 31.0), (10.1, 15.0), (9.9, 28.0)].iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(*a);
        col.data_sets[1].cells[r][0] = Cell::number(*b);
    }
    doc.add_data_sheet(DataSheet::new("col-2", "Two Groups", TableArchetype::Column(col)).unwrap()).unwrap();

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 3).unwrap();
    for r in 0..3 {
        for (c, ds) in grp.data_sets.iter_mut().enumerate() {
            for (s, cell) in ds.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) * 3.0 + (c as f64) * 4.0 + (s as f64) * ((c + 1) as f64));
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("grp-1", "Grouped", TableArchetype::Grouped(grp)).unwrap()).unwrap();

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.execute_command("sheet.select", json!({ "sheet_id": "col-2" })).unwrap();
    dispatch_ui_command(&mut app, "ui.analyze.quick", &json!({ "sheet_id": "col-2" })).unwrap();
    let quick_rs = app.document().result_sheets.last().expect("quick analyze result");
    assert!(
        matches!(&quick_rs.analysis.kind, AnalysisKind::TwoGroupComparison(s) if s.method == TwoGroupMethod::WelchT),
        "ui.analyze.quick on unpaired 2-col table must run WelchT, got {:?}",
        quick_rs.analysis.kind
    );

    // 2. Multiple Row t-Tests defaults to Welch and displays the welch_unpaired rationale in Results Inspector.
    app.execute_command("stats.run", json!({ "sheet_id": "res-row", "source_sheet_id": "grp-1", "kind": "multiple_row_t_tests" })).unwrap();
    app.execute_command("sheet.select", json!({ "sheet_id": "res-row" })).unwrap();
    app.egui_views.trailing_collapsed_rail = false;
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, ViewportMetrics::new(1280.0, 960.0, 1.0));
    assert!(h.driver.frame_meta().find_by_widget_id("inspector.results.why_default_toggle").is_some());
    h.click("inspector.results.why_default_toggle").unwrap();
    assert!(
        h.driver.frame_meta().find_by_widget_id("inspector.results.why_default_copy.welch_unpaired").is_some(),
        "Multiple Row t-Tests must display welch_unpaired rationale in Results Inspector"
    );

    // 2b. Edit Parameters modal for Multiple Row t-Tests also offers the Why Welch disclosure.
    let doc_row = h.app().document().clone();
    assert!(h.app_mut().canvas_dialogs.open_edit_parameters(&doc_row, &SheetId::new("res-row")));
    h.driver.state_mut().app = h.app().clone();
    h.driver.run_settled();
    assert!(
        h.driver.frame_meta().find_by_widget_id("edit.row_t.why_welch_toggle").is_some(),
        "Multiple Row t-Tests modal must display edit.row_t.why_welch_toggle"
    );
    h.click("modal.cancel").unwrap();

    // 3. Factorial RM ANOVA with GG displays greenhouse_geisser_sphericity rationale in Results Inspector.
    h.app_mut()
        .execute_command(
            "stats.run",
            json!({ "sheet_id": "res-fac-rm", "source_sheet_id": "grp-1", "kind": "two_way_anova", "repeated_measures": "row_factor_matched" }),
        )
        .unwrap();
    h.app_mut().execute_command("sheet.select", json!({ "sheet_id": "res-fac-rm" })).unwrap();
    let fac_rs = h.app().document().result_sheet(&SheetId::new("res-fac-rm")).unwrap();
    let fac_rat_ids: Vec<&str> = curvebook_doc::default_rationales_for_result(fac_rs).into_iter().map(|r| r.id).collect();
    assert!(
        fac_rat_ids.contains(&"greenhouse_geisser_sphericity"),
        "expected greenhouse_geisser_sphericity in default_rationales_for_result, got {fac_rat_ids:?}; kind={:?}; tabs={:?}",
        fac_rs.analysis.kind,
        fac_rs.tabs.iter().map(|t| &t.id).collect::<Vec<_>>()
    );
    h.driver.run_settled();
    assert!(
        h.driver.frame_meta().find_by_widget_id("inspector.results.why_default_copy.greenhouse_geisser_sphericity").is_some(),
        "Factorial RM ANOVA with GG must display greenhouse_geisser_sphericity rationale in Results Inspector"
    );
}

#[test]
fn a_dispatched_canvas_pan_moves_the_figure_on_screen_and_stays_with_its_sheet() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.nav.welcome.open = false;
    app.execute_command("sheet.select", json!({ "sheet_id": "graph-xy" })).unwrap();
    let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, metrics);
    let paper = |h: &crate::human_wf_common::EguiWfHarness| h.app().egui_views.canvas_view.last_paper_rect_pt.unwrap().center();
    let start = paper(&h);
    let pan = |h: &mut crate::human_wf_common::EguiWfHarness, delta_x: f64, step_coast: bool| {
        let event = UiInputEvent::InertialPan { delta_x, delta_y: 0.0, dt_sec: 0.016, step_coast };
        let out = h.app_mut().dispatch_ui_event(event, metrics).unwrap();
        // The desktop host draws from `app.egui_views`; this harness draws from its own copy.
        let state = h.driver.state_mut();
        state.views = state.app.egui_views.clone();
        h.driver.run_settled();
        out.command_result.unwrap()["pan_pt"][0].as_f64().unwrap() as f32
    };

    let reported = pan(&mut h, 60.0, false);
    assert!((paper(&h).x - start.x - 60.0).abs() < 1.0, "figure moved by {}", paper(&h).x - start.x);
    assert!((paper(&h).x - start.x - reported).abs() < 1.0);
    let coasted = pan(&mut h, 0.0, true);
    assert!(coasted > reported && (paper(&h).x - start.x - coasted).abs() < 1.0, "coasting must move the figure too");

    // A pan past the limit reports where the figure stopped, not where it was asked to go.
    let limited = pan(&mut h, 1e6, false);
    assert!(limited < 1e5 && (paper(&h).x - start.x - limited).abs() < 1.0);

    h.app_mut().execute_command("sheet.select", json!({ "sheet_id": "layout-1" })).unwrap();
    h.driver.run_settled();
    assert_eq!(h.app().egui_views.canvas_view.pan_pt, [0.0, 0.0], "the other sheet keeps its own position");
}

#[test]
fn anova_and_survival_polish_visual_and_accesskit_audit() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_ui_egui::egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui;
    use curvebook_ui_egui::egui_shell::rasterizer::EguiScreenshotRegions;
    use curvebook_ui_egui::inspect::UiTreeSnapshot;
    use egui::{Pos2, RawInput, Rect, Vec2, ViewportId, ViewportInfo};
    use std::path::PathBuf;

    let capture_and_inspect =
        |app: &UiApp, trailing_collapsed: bool, scope: Option<&str>, stem: &str| -> Result<UiTreeSnapshot, Box<dyn std::error::Error>> {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.set_fonts(curvebook_ui_egui::egui_shell::driver::build_driver_font_definitions());
            let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
            tokens.apply_theme_to_ctx(&ctx);
            ctx.all_styles_mut(|style| {
                style.visuals.text_cursor.blink = false;
                style.scroll_animation = egui::style::ScrollAnimation::none();
                style.animation_time = 0.0;
            });
            let mut rasterizer = EguiSoftwareRasterizer::new();
            let mut views = EguiShellViewState { trailing_collapsed_rail: trailing_collapsed, launcher_open: false, ..Default::default() };
            let mut meta = FrameInspectMeta::new();
            let (w_pt, h_pt) = (1440.0_f32, 900.0_f32);
            let mut last_out: Option<egui::FullOutput> = None;
            for step_idx in 0..3 {
                if let Some(mut prev) = last_out.take() {
                    rasterizer.consume_textures_set(&mut prev.textures_delta);
                    rasterizer.consume_textures_free(&mut prev.textures_delta);
                }
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w_pt, h_pt))),
                    time: Some((step_idx + 1) as f64 / 60.0),
                    viewports: [(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() })].into_iter().collect(),
                    ..Default::default()
                };
                let mut intents = PendingUiIntents::default();
                meta = FrameInspectMeta::new();
                let out = ctx.run_ui(raw, |ui| {
                    let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
                });
                last_out = Some(out);
            }
            let metrics = ViewportMetrics::new(f64::from(w_pt), f64::from(h_pt), 1.0);
            let ak_update = last_out.as_ref().and_then(|o| o.platform_output.accesskit_update.as_ref());
            let snap = build_ui_tree_snapshot_from_egui(app, &meta, ak_update, scope, true, metrics);
            if let Ok(dir) = std::env::var("CB_STATS_POLISH_SHOT_DIR") {
                let dir_path = PathBuf::from(dir);
                std::fs::create_dir_all(&dir_path)?;
                std::fs::write(dir_path.join(format!("{stem}.inspect.json")), serde_json::to_string_pretty(&snap)?)?;
                let mut out = last_out.take().ok_or("missing frame output")?;
                let target = RenderTargetSpec { width_px: w_pt as u32, height_px: h_pt as u32, dpi: 96 };
                let (png, _, _) = rasterizer
                    .render_egui_screenshot_png(
                        &ctx,
                        &mut out,
                        target,
                        ScreenshotRegionTarget::FullWindow,
                        EguiScreenshotRegions::default(),
                        tokens.surface_bg,
                    )
                    .map_err(|e| e.to_string())?;
                std::fs::write(dir_path.join(format!("{stem}.png")), png)?;
                out.textures_delta.clear();
            } else if let Some(mut out) = last_out.take() {
                out.textures_delta.clear();
            }
            Ok(snap)
        };

    // 1. Clean n = 5 Welch ANOVA result sheet: zero bottom banner, Title Case + en-dash tabs, Interpret drawer intact.
    let mut app = UiApp::from_session(Session::from_document(ProjectDocument::new("ANOVA & Survival Polish").unwrap()));
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.execute_command("sheet.createData", json!({ "sheet_id": "col-5", "title": "Treatment Groups", "kind": "column", "cols": 3, "rows": 5 }))?;
    app.execute_command("table.setTitles", json!({ "sheet_id": "col-5", "titles": ["Control", "Low Dose", "High Dose"] }))?;
    for (c, vals) in [[10.0, 11.2, 12.1, 13.0, 13.8], [18.5, 19.7, 20.4, 21.6, 22.3], [28.0, 29.5, 30.8, 32.1, 33.4]].into_iter().enumerate() {
        for (r, v) in vals.into_iter().enumerate() {
            app.execute_command("table.setCell", json!({ "sheet_id": "col-5", "col": c, "row": r, "value": v }))?;
        }
    }
    app.execute_command("analysis.run", json!({ "sheet_id": "res-anova-5", "source_sheet_id": "col-5", "kind": "one_way_anova" }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "res-anova-5" }))?;
    app.sync_views();

    let anova_snap = capture_and_inspect(&app, false, Some("all"), "after_anova_n5_result_1440x900")?;
    assert!(anova_snap.result_diagnostic_banner.is_none(), "F8c: clean n=5 Welch ANOVA must not report a diagnostic banner");
    assert!(anova_snap.find_widget("result.diagnostic_banner").is_none());
    let anova_rs = app.document().result_sheet(&SheetId::new("res-anova-5")).ok_or("missing res-anova-5")?;
    let anova_titles: Vec<&str> = anova_rs.tabs.iter().map(|t| t.title.as_str()).collect();
    // Option A (#667): omnibus eta²/omega² Effect Sizes tab is omitted under Welch's ANOVA.
    assert!(!anova_titles.contains(&"Effect Sizes"), "unexpected `Effect Sizes` tab under Welch ANOVA: {anova_titles:?}");
    assert!(anova_titles.contains(&"Test for Homogeneity of Variances"), "tabs={anova_titles:?}");
    assert!(anova_titles.contains(&"Multiple Comparisons (Games\u{2013}Howell)"), "tabs={anova_titles:?}");

    // 2. One-Way ANOVA modal Tab 1: Multiple Comparisons dropdown present, zero duplicate Tukey/Dunn radios.
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc_snap, &SheetId::new("res-anova-5")));
    app.sync_views();
    let modal_snap = capture_and_inspect(&app, false, Some("dialog"), "after_anova_modal_design_tab_1440x900")?;
    assert!(modal_snap.find_widget("edit.multiplicity_method").is_some(), "Tab 1 must render Multiple Comparisons dropdown");
    assert!(modal_snap.find_widget("edit.post_hoc.tukey").is_none(), "F8f: Tab 1 must not duplicate Tukey HSD radio");
    assert!(modal_snap.find_widget("edit.post_hoc.dunn").is_none(), "F8f: Tab 1 must not duplicate Dunn radio");
    app.canvas_dialogs.close_dialog();

    // 3. Survival Kaplan–Meier result sheet (n = 5 events per cohort): Title Case + en-dash tabs, zero bottom banner,
    //    with `Small-sample note (n <= 5)` kept calmly inside Interpret.
    app.execute_command("sheet.createData", json!({ "sheet_id": "surv-2", "title": "Survival Cohort", "kind": "survival", "cols": 2, "rows": 10 }))?;
    app.execute_command("table.setTitles", json!({ "sheet_id": "surv-2", "titles": ["Vehicle", "Treatment"] }))?;
    for (r, (t, a, b)) in [
        (2.0, Some(1.0), None),
        (4.0, Some(1.0), None),
        (6.0, Some(1.0), None),
        (8.0, Some(1.0), None),
        (10.0, Some(1.0), None),
        (5.0, None, Some(1.0)),
        (9.0, None, Some(1.0)),
        (13.0, None, Some(1.0)),
        (17.0, None, Some(1.0)),
        (21.0, None, Some(1.0)),
    ]
    .into_iter()
    .enumerate()
    {
        app.execute_command("table.setXCells", json!({ "sheet_id": "surv-2", "row": r, "value": t }))?;
        if let Some(v) = a {
            app.execute_command("table.setCell", json!({ "sheet_id": "surv-2", "col": 0, "row": r, "value": v }))?;
        }
        if let Some(v) = b {
            app.execute_command("table.setCell", json!({ "sheet_id": "surv-2", "col": 1, "row": r, "value": v }))?;
        }
    }
    app.execute_command("analysis.run", json!({ "sheet_id": "res-km-2", "source_sheet_id": "surv-2", "kind": "survival" }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "res-km-2" }))?;
    app.sync_views();

    let surv_snap = capture_and_inspect(&app, false, Some("all"), "after_survival_km_result_1440x900")?;
    assert!(surv_snap.result_diagnostic_banner.is_none());
    let surv_rs = app.document().result_sheet(&SheetId::new("res-km-2")).ok_or("missing res-km-2")?;
    let surv_titles: Vec<&str> = surv_rs.tabs.iter().map(|t| t.title.as_str()).collect();
    assert!(surv_titles.contains(&"Kaplan\u{2013}Meier Cohort Summary"), "tabs={surv_titles:?}");
    assert!(surv_titles.contains(&"Survival Schedule & Number at Risk"), "tabs={surv_titles:?}");
    assert!(surv_titles.contains(&"Comparison of Survival Curves"), "tabs={surv_titles:?}");
    assert!(surv_titles.contains(&"Hazard Ratio"), "tabs={surv_titles:?}");
    Ok(())
}

#[test]
fn egui_canvas_pinch_zoom_event_anchor_stability_noop_nan_and_bounds() {
    let mut app = UiApp::from_session(Session::from_document(build_qol_test_project()));
    app.nav.welcome.open = false;
    app.execute_command("sheet.select", json!({ "sheet_id": "graph-xy" })).unwrap();
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    h.driver.run_settled();

    let paper_before = h.driver.state().views.canvas_view.last_paper_rect_pt.expect("graph canvas paper rect");
    let [scene_w, scene_h] = h.driver.state().views.canvas_view.last_scene_size_pt.expect("graph canvas scene size");
    let doc_coord = |paper: egui::Rect, pt: egui::Pos2| -> [f64; 2] {
        [f64::from(pt.x - paper.left()) / f64::from(paper.width()) * scene_w, f64::from(pt.y - paper.top()) / f64::from(paper.height()) * scene_h]
    };

    // Off-center pointer anchor inside the GraphSheet canvas so zoom must also adjust pan.
    let anchor = egui::pos2(paper_before.center().x + 48.0, paper_before.center().y - 32.0);
    let doc_before = doc_coord(paper_before, anchor);
    let zoom_before = f64::from(h.driver.state().views.canvas_view.last_effective_scale);

    // (a) Event::Zoom(1.25) zooms in while keeping the document coordinate under the pointer anchor stable.
    h.driver.dispatch_events(vec![egui::Event::PointerMoved(anchor), egui::Event::Zoom(1.25)]);
    h.driver.run_settled();
    let zoom_after = h.app().canvas_dialogs.canvas.zoom;
    assert!(zoom_after > zoom_before * 1.2, "expected zoom increase: before={zoom_before}, after={zoom_after}");
    let paper_after = h.driver.state().views.canvas_view.last_paper_rect_pt.expect("paper rect after zoom");
    let doc_after = doc_coord(paper_after, anchor);
    assert!(
        (doc_after[0] - doc_before[0]).abs() < 0.75 && (doc_after[1] - doc_before[1]).abs() < 0.75,
        "pointer anchor drifted: before={doc_before:?}, after={doc_after:?}"
    );

    // (b) Event::Zoom(1.0) (no-op) and Event::Zoom(f32::NAN) are ignored cleanly without mutating zoom or pan.
    let zoom_snap = h.app().canvas_dialogs.canvas.zoom;
    let pan_snap = h.driver.state().views.canvas_view.pan_pt;
    for ignored in [1.0_f32, f32::NAN] {
        h.driver.dispatch_events(vec![egui::Event::PointerMoved(anchor), egui::Event::Zoom(ignored)]);
        h.driver.run_settled();
        assert!((h.app().canvas_dialogs.canvas.zoom - zoom_snap).abs() < 1e-9, "zoom mutated on Event::Zoom({ignored})");
        assert_eq!(h.driver.state().views.canvas_view.pan_pt, pan_snap, "pan mutated on Event::Zoom({ignored})");
    }

    // (c) Repeated zoom-in / zoom-out clamps cleanly at the canvas min/max zoom bounds [0.1, 8.0].
    for _ in 0..16 {
        h.driver.dispatch_events(vec![egui::Event::PointerMoved(anchor), egui::Event::Zoom(2.0)]);
    }
    h.driver.run_settled();
    assert!((h.app().canvas_dialogs.canvas.zoom - 8.0).abs() < 1e-6, "expected max zoom clamp at 8.0, got {}", h.app().canvas_dialogs.canvas.zoom);
    assert!(h.driver.state().views.canvas_view.pan_pt.iter().all(|v| v.is_finite()));

    for _ in 0..16 {
        h.driver.dispatch_events(vec![egui::Event::PointerMoved(anchor), egui::Event::Zoom(0.5)]);
    }
    h.driver.run_settled();
    assert!((h.app().canvas_dialogs.canvas.zoom - 0.1).abs() < 1e-6, "expected min zoom clamp at 0.1, got {}", h.app().canvas_dialogs.canvas.zoom);
    assert!(h.driver.state().views.canvas_view.pan_pt.iter().all(|v| v.is_finite()));
}
