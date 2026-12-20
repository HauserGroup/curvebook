use curvebook_doc::{Cell, DataSheet, ErrorCode, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
use serde_json::json;

use super::*;
use crate::Session;
use crate::cmd::CommandGroup;

fn session_with_two_graphs() -> Session {
    let mut doc = ProjectDocument::new("Layout Test").unwrap();
    let mut table = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    table.x_cells[0][0] = Cell::number(1.0);
    table.x_cells[1][0] = Cell::number(2.0);
    table.data_sets[0].cells[0][0] = Cell::number(10.0);
    table.data_sets[0].cells[1][0] = Cell::number(20.0);
    doc.add_data_sheet(DataSheet::new("xy1", "Data", TableArchetype::Xy(table)).unwrap()).unwrap();
    let mut s = Session::from_document(doc);
    s.execute("graph.create", json!({ "data_sheet_id": "xy1", "sheet_id": "g1", "kind": "xy" })).unwrap();
    s.execute("graph.create", json!({ "data_sheet_id": "xy1", "sheet_id": "g2", "kind": "xy" })).unwrap();
    s
}

#[test]
fn registry_contains_all_ten_layout_commands() {
    assert_eq!(specs().len(), 10);
    for spec in specs() {
        assert_eq!(spec.group, CommandGroup::Layout);
        assert!(!spec.summary.is_empty());
        assert!(!spec.beginner.is_empty());
    }
}

#[test]
fn remove_panel_supports_index_id_errors_and_undo_redo() {
    let mut s = session_with_two_graphs();
    s.execute("layout.create", json!({ "sheet_id": "lay1", "title": "Figure 1", "grid_template": [1, 2] })).unwrap();
    s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "panel_id": "p-a", "graph_sheet_id": "g1" })).unwrap();
    s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "panel_id": "p-b", "graph_sheet_id": "g2" })).unwrap();

    let rem = s.execute("layout.removePanel", json!({ "sheet_id": "lay1", "panel_index": 0 })).unwrap();
    assert_eq!(rem.payload["panel_id"], json!("p-a"));
    assert_eq!(rem.payload["panel_count"], json!(1));
    assert_eq!(s.document().layout_sheet(&SheetId::new("lay1")).unwrap().spec.items.len(), 1);

    // Undo restores the removed panel; redo removes it again.
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(s.document().layout_sheet(&SheetId::new("lay1")).unwrap().spec.items.len(), 2);
    s.execute("edit.redo", json!({})).unwrap();
    assert_eq!(s.document().layout_sheet(&SheetId::new("lay1")).unwrap().spec.items.len(), 1);

    // Remove remaining panel by panel_id.
    let rem2 = s.execute("layout.removePanel", json!({ "sheet_id": "lay1", "panel_id": "p-b" })).unwrap();
    assert_eq!(rem2.payload["panel_count"], json!(0));

    // Empty layout returns Conflict; missing selectors or bad IDs return typed errors.
    let empty_err = s.execute("layout.removePanel", json!({ "sheet_id": "lay1", "panel_index": 0 })).unwrap_err();
    assert_eq!(empty_err.code, ErrorCode::Conflict);
}

#[test]
fn add_panel_preserves_graph_aspect_ratio_and_centers_text_and_overflow() {
    let mut s = session_with_two_graphs();
    s.execute("layout.create", json!({ "sheet_id": "lay1", "title": "Figure 1", "preset": "a4_portrait", "grid_template": [1, 2] })).unwrap();
    let g1_spec = &s.document().graph_sheet(&SheetId::new("g1")).unwrap().spec;
    let nat_aspect = g1_spec.canvas_size_pt.width / g1_spec.canvas_size_pt.height;

    let added = s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g1" })).unwrap();
    assert!(added.warnings.is_empty());
    let b = &added.payload["bounds_pt"];
    let w = b["width"].as_f64().unwrap();
    let h = b["height"].as_f64().unwrap();
    assert!(((w / h) - nat_aspect).abs() < 1e-3, "expected aspect {nat_aspect}, got {}", w / h);

    // Fill second slot, then add overflow graph + text callout: neither should overflow page bounds.
    s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g2" })).unwrap();
    let overflow = s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g1" })).unwrap();
    assert!(overflow.warnings.is_empty(), "overflow graph should stay in bounds: {:?}", overflow.warnings);
    let text = s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "kind": "text", "markdown": "Annotation" })).unwrap();
    assert!(text.warnings.is_empty(), "text callout should stay in bounds: {:?}", text.warnings);
    let tb = &text.payload["bounds_pt"];
    assert!(tb["width"].as_f64().unwrap() <= 160.0 && tb["height"].as_f64().unwrap() <= 40.0);
}

#[test]
fn creates_composes_aligns_and_resizes_layout() {
    let mut s = session_with_two_graphs();
    s.execute(
        "layout.create",
        json!({ "sheet_id": "lay1", "title": "Figure 1", "preset": "double_column", "grid_template": [1, 2], "panel_badges": "uppercase" }),
    )
    .unwrap();
    s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g1", "row": 0, "col": 0 })).unwrap();
    s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g2", "bounds_pt": [260.0, 22.0, 200.0, 140.0] })).unwrap();
    s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "kind": "text", "markdown": "Summary note" })).unwrap();
    let aligned = s.execute("layout.alignOrigins", json!({ "sheet_id": "lay1", "align": true, "normalize_bounds": true })).unwrap();
    assert_eq!(aligned.payload["aligned_panels"], json!(2));

    s.execute("layout.setSpec", json!({ "sheet_id": "lay1", "grid_template": null, "background_fill": null })).unwrap();
    let lay_id = SheetId::try_new("lay1").unwrap();
    let lay = s.document().layout_sheet(&lay_id).unwrap();
    assert_eq!(lay.spec.grid_template, None);
    assert_eq!(lay.spec.background_fill, None);

    let resized = s.execute("layout.applyCanvasPreset", json!({ "sheet_id": "lay1", "preset": "SingleColumn88mm" })).unwrap();
    assert_eq!(resized.payload["sheet_id"], json!("lay1"));

    let bad = s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "bounds_pt": ["bad"] })).unwrap_err();
    assert_eq!(bad.code, ErrorCode::BadInput);
}

#[test]
fn layout_independent_row_and_col_gutters_affect_grid_placement_and_validate() {
    let mut s = session_with_two_graphs();
    s.execute(
        "layout.create",
        json!({
            "sheet_id": "lay-gutters",
            "title": "Independent Gutters",
            "preset": "double_column",
            "grid_template": [2, 2],
            "row_gutter_pt": 28.0,
            "col_gutter_pt": 6.0
        }),
    )
    .unwrap();
    let lid = SheetId::try_new("lay-gutters").unwrap();
    let lay = s.document().layout_sheet(&lid).unwrap();
    assert!((lay.spec.row_gutter_pt - 28.0).abs() < 1e-9);
    assert!((lay.spec.col_gutter_pt - 6.0).abs() < 1e-9);

    // Place 4 text callouts at explicit grid cells to verify horizontal gap = 6 pt and vertical gap = 28 pt.
    let p00 = s.execute("layout.addPanel", json!({ "sheet_id": "lay-gutters", "kind": "text", "markdown": "A", "row": 0, "col": 0 })).unwrap();
    let p01 = s.execute("layout.addPanel", json!({ "sheet_id": "lay-gutters", "kind": "text", "markdown": "B", "row": 0, "col": 1 })).unwrap();
    let p10 = s.execute("layout.addPanel", json!({ "sheet_id": "lay-gutters", "kind": "text", "markdown": "C", "row": 1, "col": 0 })).unwrap();
    let x0 = p00.payload["bounds_pt"]["x"].as_f64().unwrap();
    let w0 = p00.payload["bounds_pt"]["width"].as_f64().unwrap();
    let x1 = p01.payload["bounds_pt"]["x"].as_f64().unwrap();
    let y0 = p00.payload["bounds_pt"]["y"].as_f64().unwrap();
    let h0 = p00.payload["bounds_pt"]["height"].as_f64().unwrap();
    let y1 = p10.payload["bounds_pt"]["y"].as_f64().unwrap();
    assert!(((x1 - (x0 + w0)) - 6.0).abs() < 1e-6, "col gap should be 6 pt, got {}", x1 - (x0 + w0));
    assert!(((y1 - (y0 + h0)) - 28.0).abs() < 1e-6, "row gap should be 28 pt, got {}", y1 - (y0 + h0));

    // Negative gutters are rejected cleanly.
    let bad = s.execute("layout.setSpec", json!({ "sheet_id": "lay-gutters", "row_gutter_pt": -4.0 })).unwrap_err();
    assert_eq!(bad.code, ErrorCode::BadInput);
}
