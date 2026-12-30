use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, CellValue, ConstantValue, DataSheet, InfoConstant, InfoSheet, MultipleVariablesTable,
    MultivariateSpec, ProjectDocument, ResultCell, ResultSheet, ResultTab, ResultTabKind, SheetId, TableArchetype, VariableColumn, VariableRole,
};
use curvebook_engine::Session;
use serde_json::json;

use super::{
    dispatch_ui_append_cluster_column, dispatch_ui_info_remove_constant, dispatch_ui_layout_distribute, dispatch_ui_layout_order,
    dispatch_ui_paste_graph_style, dispatch_ui_select_excluded_cells, dispatch_ui_table_clear,
};
use crate::UiApp;
use crate::egui_shell::center_stage::SplitPaneSlot;
use crate::menus::tooltips::command_tooltip;

fn mv_with_duplicate_titles_and_user_cluster_col() -> ProjectDocument {
    let mut doc = ProjectDocument::default();
    let mut mv = MultipleVariablesTable::new(3, 4).expect("mv");
    mv.row_titles = vec![String::from("ctrl"), String::from("ctrl"), String::from("ctrl"), String::from("ctrl")];
    let mut v_x = VariableColumn::new("X", 4).expect("X");
    v_x.cells = vec![Cell::number(1.0), Cell::empty(), Cell::number(9.0), Cell::number(10.0)].into();
    let mut v_y = VariableColumn::new("Y", 4).expect("Y");
    v_y.cells = vec![Cell::number(2.0), Cell::number(5.0), Cell::number(18.0), Cell::number(19.0)].into();
    let mut v_user = VariableColumn::new("Cluster", 4).expect("Cluster");
    v_user.role = VariableRole::Categorical;
    v_user.cells = vec![Cell::text("UserA"), Cell::text("UserB"), Cell::text("UserC"), Cell::text("UserD")].into();
    mv.variables = vec![v_x, v_y, v_user];
    doc.add_data_sheet(DataSheet::new("mv1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add ds");

    let mv_spec: MultivariateSpec = serde_json::from_value(json!({ "Clustering": { "k_means_k": 2 } })).expect("clustering spec");
    let spec = AnalysisSpec::new("cl1", "mv1", AnalysisKind::Multivariate(mv_spec)).expect("spec");
    let mut rs = ResultSheet::new(spec).expect("rs");
    rs.tabs.push(ResultTab {
        id: String::from("kmeans-assignments"),
        title: String::from("k-means++ observation cluster assignments"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("Assigned cluster"), String::from("Distance"), String::from("Source row")],
        row_labels: vec![String::from("ctrl"), String::from("ctrl"), String::from("ctrl")],
        rows: vec![
            vec![ResultCell::Integer(1), ResultCell::Number { value: 0.0, prefix: None, units: None }, ResultCell::Integer(1)],
            vec![ResultCell::Integer(2), ResultCell::Number { value: 0.0, prefix: None, units: None }, ResultCell::Integer(3)],
            vec![ResultCell::Integer(2), ResultCell::Number { value: 0.0, prefix: None, units: None }, ResultCell::Integer(4)],
        ],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(rs).expect("add rs");
    doc
}

#[test]
fn append_cluster_uses_source_row_and_preserves_user_cluster_column_cb1878_cb1885() {
    let mut app = UiApp::from_session(Session::from_document(mv_with_duplicate_titles_and_user_cluster_col()));
    let out1 = dispatch_ui_append_cluster_column(&mut app, &json!({ "sheet_id": "cl1" })).map_err(|e| e.message).expect("append 1");
    assert_eq!(out1["updated_existing"], json!(false));
    assert_eq!(out1["title"], json!("Cluster (2)"), "must not overwrite user's existing `Cluster` column");
    let col_idx = out1["column"].as_u64().expect("col") as usize;
    assert_eq!(col_idx, 3);

    let ds = app.document().data_sheet(&SheetId::new("mv1")).expect("mv1");
    // User's original `Cluster` column (col 2) is completely untouched.
    assert_eq!(ds.cell(CellCoord::new(0, 2, 0)).map(|c| &c.value), Some(&CellValue::Text(String::from("UserA"))));
    assert_eq!(ds.cell(CellCoord::new(1, 2, 0)).map(|c| &c.value), Some(&CellValue::Text(String::from("UserB"))));
    // New cluster column (col 3) maps via 1-based Source row (rows 0, 2, 3), leaving missing row 1 empty.
    assert_eq!(ds.cell(CellCoord::new(0, col_idx, 0)).map(|c| &c.value), Some(&CellValue::Text(String::from("Cluster 1"))));
    assert_eq!(ds.cell(CellCoord::new(1, col_idx, 0)).map(|c| &c.value), Some(&CellValue::Empty));
    assert_eq!(ds.cell(CellCoord::new(2, col_idx, 0)).map(|c| &c.value), Some(&CellValue::Text(String::from("Cluster 2"))));

    // Re-running reuses our own `Cluster (2)` column in place.
    let out2 = dispatch_ui_append_cluster_column(&mut app, &json!({ "sheet_id": "cl1" })).map_err(|e| e.message).expect("append 2");
    assert_eq!(out2["updated_existing"], json!(true));
    assert_eq!(out2["column"], json!(3));
    assert_eq!(out2["title"], json!("Cluster (2)"));
}

#[test]
fn round2_f25_hidden_sheet_mutators_refuse_from_other_sheets_and_overlays() {
    let mut doc = mv_with_duplicate_titles_and_user_cluster_col();
    let mut mv2 = MultipleVariablesTable::new(2, 2).expect("mv2");
    mv2.variables[0].cells = vec![Cell::number(1.0), Cell::number(2.0)].into();
    doc.add_data_sheet(DataSheet::new("mv2", "Table B", TableArchetype::MultipleVariables(mv2)).expect("ds2")).expect("add ds2");
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.execute_command("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "mv1", "kind": "column", "initialized": true })).expect("g1");
    app.execute_command("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "mv2", "kind": "column", "initialized": true })).expect("g2");
    app.execute_command("layout.create", json!({ "sheet_id": "l1", "title": "Layout 1" })).expect("l1");
    app.execute_command("layout.addPanel", json!({ "sheet_id": "l1", "graph_sheet_id": "g1" })).expect("p1");
    app.execute_command("layout.addPanel", json!({ "sheet_id": "l1", "graph_sheet_id": "g2" })).expect("p2");
    let _ = crate::dispatch_ui_command(&mut app, "edit.copyGraphStyle", &json!({ "sheet_id": "g2" })).expect("copy style");

    // On Table B (mv2), none of the hidden-sheet mutators may mutate mv1, g1, or l1.
    app.execute_command("sheet.select", json!({ "sheet_id": "mv2" })).expect("select mv2");
    let seq_before = app.mutation_seq();
    let cols_mv1_before = app.document().data_sheet(&SheetId::new("mv1")).expect("mv1").archetype.column_count();

    assert_eq!(command_tooltip(&app, "ui.result.appendClusterColumn").map(|t| t.enabled), Some(false));
    assert_eq!(command_tooltip(&app, "edit.pasteGraphStyle").map(|t| t.enabled), Some(false));
    assert_eq!(command_tooltip(&app, "ui.layout.distribute").map(|t| t.enabled), Some(false));
    assert_eq!(command_tooltip(&app, "ui.graph.updateFigureStyle").map(|t| t.enabled), Some(false));
    assert_eq!(command_tooltip(&app, "ui.graph.compactLetterDisplay").map(|t| t.enabled), Some(false));

    assert_eq!(dispatch_ui_append_cluster_column(&mut app, &json!({})).map_err(|e| e.message).expect("cluster")["applied"], json!(false));
    assert_eq!(dispatch_ui_paste_graph_style(&mut app, &json!({})).expect("paste style")["applied"], json!(false));
    assert_eq!(dispatch_ui_layout_distribute(&mut app, &json!({})).expect("distribute")["applied"], json!(false));
    let fig = crate::dispatch_ui_command(&mut app, "ui.graph.updateFigureStyle", &json!({})).expect("fig").expect("payload");
    assert_eq!(fig["applied"], json!(false));
    let cld = crate::dispatch_ui_command(&mut app, "ui.graph.compactLetterDisplay", &json!({})).expect("cld").expect("payload");
    assert_eq!(cld["applied"], json!(false));
    assert_eq!(app.mutation_seq(), seq_before, "hidden sheets must not be mutated from Table B");
    assert_eq!(app.document().data_sheet(&SheetId::new("mv1")).expect("mv1").archetype.column_count(), cols_mv1_before);

    // On Graph g1, ui.analyze.quick / ui.table.convertArchetype.open / ui.table.randomSampleRows must refuse hidden tables.
    app.execute_command("sheet.select", json!({ "sheet_id": "g1" })).expect("select g1");
    assert_eq!(command_tooltip(&app, "ui.analyze.quick").map(|t| t.enabled), Some(false));
    assert_eq!(command_tooltip(&app, "ui.table.convertArchetype.open").map(|t| t.enabled), Some(false));
    assert_eq!(command_tooltip(&app, "ui.table.randomSampleRows").map(|t| t.enabled), Some(false));
    let quick = crate::dispatch_ui_command(&mut app, "ui.analyze.quick", &json!({})).expect("quick").expect("payload");
    assert_eq!(quick["applied"], json!(false));
    assert!(crate::dispatch_ui_command(&mut app, "ui.table.convertArchetype.open", &json!({})).is_err());
    assert!(crate::dispatch_ui_command(&mut app, "ui.table.randomSampleRows", &json!({})).is_err());
}

#[test]
fn round2_f26_info_remove_constant_requires_focused_pane_and_sheet_scoped_selection() {
    let mut doc = ProjectDocument::new("Info F26").expect("doc");
    let mut info1 = InfoSheet::new_preseeded("info-1", "Info 1").expect("info1");
    info1.constants = vec![
        InfoConstant::new("Alpha", ConstantValue::Number(1.0), None).expect("c1"),
        InfoConstant::new("Beta", ConstantValue::Number(2.0), None).expect("c2"),
    ];
    let mut info2 = InfoSheet::new_preseeded("info-2", "Info 2").expect("info2");
    info2.constants = vec![
        InfoConstant::new("Gamma", ConstantValue::Number(3.0), None).expect("c3"),
        InfoConstant::new("Delta", ConstantValue::Number(4.0), None).expect("c4"),
    ];
    doc.add_info_sheet(info1).expect("add info1");
    doc.add_info_sheet(info2).expect("add info2");
    doc.select_in_navigator(&SheetId::new("info-1")).expect("select info-1");
    let mut app = UiApp::from_session(Session::from_document(doc));

    // 1. Select row 0 ("Alpha") on Info 1, then switch to Info 2:
    //    Info 1's selection MUST NOT leak row 0 ("Gamma") onto Info 2 (F26a), and removing without
    //    a visible selection on Info 2 must disable and return `applied == false`, leaving both
    //    "Gamma" and "Delta" intact (F26b).
    app.egui_views.info_view.select_row_for_sheet(&SheetId::new("info-1"), 0);
    assert_eq!(command_tooltip(&app, "ui.info.removeConstant").map(|t| t.enabled), Some(true));
    app.execute_command("sheet.select", json!({ "sheet_id": "info-2" })).expect("select info-2");
    assert_eq!(app.egui_views.info_view.selected_row_for_sheet(&SheetId::new("info-2")), None);
    assert_eq!(command_tooltip(&app, "ui.info.removeConstant").map(|t| t.enabled), Some(false));
    let unselected_out = dispatch_ui_info_remove_constant(&mut app, &json!({})).expect("remove on unselected info-2");
    assert_eq!(unselected_out["applied"], json!(false));
    let names2_after_cross: Vec<&str> =
        app.document().info_sheet(&SheetId::new("info-2")).expect("i2").constants.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names2_after_cross, vec!["Gamma", "Delta"], "unselected Info 2 must leave both Gamma and Delta intact");

    // 2. Split view Info 1 (Primary, row 1 selected) | Info 2 (Secondary, focused, row 0 selected):
    //    Must remove strictly Info 2's row 0 ("Gamma"), leaving Info 1 untouched!
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(SheetId::new("info-1"));
    app.split.secondary_sheet_id = Some(SheetId::new("info-2"));
    app.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
    app.egui_views.info_view.select_row_for_sheet(&SheetId::new("info-1"), 1);
    app.egui_views.center_stage.secondary_info_view.select_row_for_sheet(&SheetId::new("info-2"), 0);
    assert_eq!(command_tooltip(&app, "ui.info.removeConstant").map(|t| t.enabled), Some(true));

    // Behind Welcome/Gallery overlay -> disabled & refused.
    app.nav.gallery.open = true;
    assert_eq!(command_tooltip(&app, "ui.info.removeConstant").map(|t| t.enabled), Some(false));
    assert_eq!(dispatch_ui_info_remove_constant(&mut app, &json!({})).expect("overlay")["applied"], json!(false));
    app.nav.gallery.open = false;

    let _ = dispatch_ui_info_remove_constant(&mut app, &json!({})).expect("remove secondary");
    let names1: Vec<&str> = app.document().info_sheet(&SheetId::new("info-1")).expect("i1").constants.iter().map(|c| c.name.as_str()).collect();
    let names2: Vec<&str> = app.document().info_sheet(&SheetId::new("info-2")).expect("i2").constants.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names1, vec!["Alpha", "Beta"], "Primary Info 1 must be untouched");
    assert_eq!(names2, vec!["Delta"], "Secondary Info 2 must remove strictly selected row 0 (Gamma)");
    assert_eq!(app.egui_views.info_view.selected_row_for_sheet(&SheetId::new("info-1")), Some(1), "Primary selection must remain");
    assert_eq!(app.egui_views.center_stage.secondary_info_view.selected_row_for_sheet(&SheetId::new("info-2")), None);

    // 3. With Secondary selection cleared, ui.info.removeConstant disables and refuses until Delta is selected;
    //    selecting row 0 removes Delta, leaving Info 2 empty and disabled.
    assert_eq!(command_tooltip(&app, "ui.info.removeConstant").map(|t| t.enabled), Some(false));
    assert_eq!(dispatch_ui_info_remove_constant(&mut app, &json!({})).expect("unselected")["applied"], json!(false));
    app.egui_views.center_stage.secondary_info_view.select_row_for_sheet(&SheetId::new("info-2"), 0);
    assert_eq!(command_tooltip(&app, "ui.info.removeConstant").map(|t| t.enabled), Some(true));
    let _ = dispatch_ui_info_remove_constant(&mut app, &json!({})).expect("remove last");
    assert_eq!(command_tooltip(&app, "ui.info.removeConstant").map(|t| t.enabled), Some(false));
    assert_eq!(dispatch_ui_info_remove_constant(&mut app, &json!({})).expect("empty")["applied"], json!(false));
}

#[test]
fn round2_f27_f28_f29_layout_zorder_xrange_clamp_and_secondary_excluded_scroll() {
    let mut app = UiApp::new();
    for (cmd, params) in [
        ("sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false })),
        ("table.setXCells", json!({ "sheet_id": "xy", "start_row": 0, "values": [1.0, 2.0, 3.0] })),
        ("table.setCell", json!({ "sheet_id": "xy", "row": 2, "col": 0, "value": 99.0 })),
        ("table.excludeCells", json!({ "sheet_id": "xy", "cells": [{ "row": 2, "col": 0, "subcol": 0 }], "excluded": true })),
        ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "xy", "kind": "xy", "initialized": true })),
        ("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "xy", "kind": "xy", "initialized": true })),
        ("layout.create", json!({ "sheet_id": "l1", "title": "Layout 1" })),
        ("layout.addPanel", json!({ "sheet_id": "l1", "graph_sheet_id": "g1" })),
        ("layout.addPanel", json!({ "sheet_id": "l1", "graph_sheet_id": "g2" })),
    ] {
        app.execute_command(cmd, params).expect("setup");
    }

    // F27: Split view Layout 1 (Primary, Panel 0 selected) | Layout 1 (Secondary, focused, NO panel selected):
    //      Z-order commands must be disabled and refuse (NEVER fall back to Primary's Panel 0!).
    let l1 = SheetId::new("l1");
    app.execute_command("sheet.select", json!({ "sheet_id": "l1" })).expect("select l1");
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(l1.clone());
    app.split.secondary_sheet_id = Some(l1.clone());
    app.egui_views.canvas_view.active_viewport_sheet = Some(l1.clone());
    app.egui_views.canvas_view.selected_panel_index = Some(0);
    app.egui_views.center_stage.secondary_canvas_view.active_viewport_sheet = Some(l1.clone());
    app.egui_views.center_stage.secondary_canvas_view.selected_panel_index = None;
    app.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;

    let before_items = app.document().layout_sheet(&l1).expect("l1").spec.items.clone();
    for cmd in ["ui.layout.bringToFront", "ui.layout.bringForward", "ui.layout.sendBackward", "ui.layout.sendToBack"] {
        assert_eq!(command_tooltip(&app, cmd).map(|t| t.enabled), Some(false), "empty Secondary selection: {cmd}");
    }
    let out = dispatch_ui_layout_order(&mut app, &json!({}), "bring_to_front").expect("layout order");
    assert_eq!(out["applied"], json!(false));
    assert_eq!(app.document().layout_sheet(&l1).expect("l1").spec.items, before_items, "Primary panel 0 must not be reordered");

    // Overlay blocks Z-order even when Secondary HAS a panel selected.
    app.egui_views.center_stage.secondary_canvas_view.selected_panel_index = Some(0);
    assert_eq!(command_tooltip(&app, "ui.layout.bringToFront").map(|t| t.enabled), Some(true));
    app.nav.welcome.open = true;
    assert_eq!(command_tooltip(&app, "ui.layout.bringToFront").map(|t| t.enabled), Some(false));
    assert_eq!(dispatch_ui_layout_order(&mut app, &json!({}), "bring_to_front").expect("overlay")["applied"], json!(false));
    app.nav.welcome.open = false;

    // F29: dispatch_ui_select_excluded_cells scrolls secondary_column_grid when Secondary pane is focused.
    let xy = SheetId::new("xy");
    app.execute_command("sheet.select", json!({ "sheet_id": "xy" })).expect("select xy");
    app.split.primary_sheet_id = Some(xy.clone());
    app.split.secondary_sheet_id = Some(xy.clone());
    app.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
    app.egui_views.column_grid.pending_scroll_target = None;
    app.egui_views.center_stage.secondary_column_grid.pending_scroll_target = None;
    let _ = dispatch_ui_select_excluded_cells(&mut app, &json!({})).map_err(|e| e.message).expect("select excluded");
    assert!(app.egui_views.column_grid.pending_scroll_target.is_none(), "must not scroll unfocused Primary grid");
    assert!(app.egui_views.center_stage.secondary_column_grid.pending_scroll_target.is_some(), "must scroll focused Secondary grid");

    // F28: dispatch_ui_table_clear clamps stale out-of-bounds X-range (0..=9 on 3-row table).
    app.grid.select_x_range_for_sheet(&xy, (0, 0), (9, 0), vec![0, 1, 2, 7, 9]);
    let _ = dispatch_ui_table_clear(&mut app, &json!({})).expect("clamped X-range clear must succeed");
    let ds = app.document().data_sheet(&xy).expect("xy");
    assert_eq!(
        (0..3).map(|r| ds.x_or_time_cell(r, 0).map(|c| c.value.clone())).collect::<Vec<_>>(),
        vec![Some(CellValue::Empty), Some(CellValue::Empty), Some(CellValue::Empty)]
    );
}
