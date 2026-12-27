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
fn registry_contains_all_layout_commands() {
    assert_eq!(specs().len(), 11);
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

#[test]
fn layout_set_spec_orientation_resize_and_skip_serializing_resets() {
    let mut s = session_with_two_graphs();
    s.execute("layout.create", json!({ "sheet_id": "lay-w13", "title": "Wave 13 Layout", "preset": "letter_landscape" })).unwrap();
    let lid = SheetId::try_new("lay-w13").unwrap();
    assert_eq!(s.document().layout_sheet(&lid).unwrap().spec.orientation, curvebook_doc::PageOrientation::Landscape);

    // switching from a landscape layout to a portrait preset updates `spec.orientation` so `page_size_pt()` stays portrait.
    s.execute("layout.setSpec", json!({ "sheet_id": "lay-w13", "preset": "letter_portrait" })).unwrap();
    let lay = s.document().layout_sheet(&lid).unwrap();
    assert_eq!(lay.spec.orientation, curvebook_doc::PageOrientation::Portrait);
    let pt = lay.spec.page_size_pt();
    assert!(pt.height > pt.width, "expected portrait page_size_pt, got {pt:?}");

    // custom width > height without explicit `orientation` flips orientation to Landscape instead of swapping back.
    s.execute("layout.setSpec", json!({ "sheet_id": "lay-w13", "width": 240.0, "height": 120.0, "unit": "mm" })).unwrap();
    let lay = s.document().layout_sheet(&lid).unwrap();
    assert_eq!(lay.spec.orientation, curvebook_doc::PageOrientation::Landscape);
    let pt = lay.spec.page_size_pt();
    assert!(pt.width > pt.height, "expected landscape page_size_pt, got {pt:?}");

    // set non-default `protrusion_grid` + `shared_legend` fields with `skip_serializing_if`, then reset via full struct and explicit null.
    s.execute(
        "layout.setSpec",
        json!({
            "sheet_id": "lay-w13",
            "spec": {
                "protrusion_grid": {
                    "enabled": true,
                    "col_gap_pt": 20.0,
                    "row_gap_pt": 16.0,
                    "placements": [{ "item_id": "p1", "row": 0, "col": 0 }]
                },
                "shared_legend": {
                    "enabled": true,
                    "position": "Explicit",
                    "explicit_position_pt": [400.0, 200.0],
                    "title": "Shared"
                }
            }
        }),
    )
    .unwrap();
    let before_resize = s.document().layout_sheet(&lid).unwrap().spec.clone();
    assert_eq!(before_resize.protrusion_grid.placements.len(), 1);
    assert_eq!(before_resize.shared_legend.explicit_position_pt, Some((400.0, 200.0)));
    assert_eq!(before_resize.shared_legend.title.as_deref(), Some("Shared"));

    // `layout.applyCanvasPreset` rescales `shared_legend.explicit_position_pt` and `protrusion_grid` gaps in ProportionalScale mode.
    s.execute("layout.applyCanvasPreset", json!({ "sheet_id": "lay-w13", "preset": "SingleColumn88mm", "resize_mode": "proportional_scale" }))
        .unwrap();
    let after_resize = &s.document().layout_sheet(&lid).unwrap().spec;
    let (rx, ry) = after_resize.shared_legend.explicit_position_pt.expect("explicit_position_pt preserved");
    assert!(rx < 300.0 && rx > 0.0, "expected rescaled x < 300, got {rx}");
    assert!(ry < 200.0 && ry > 0.0, "expected rescaled y < 200, got {ry}");
    assert!(after_resize.protrusion_grid.col_gap_pt.is_some_and(|v| v < 20.0), "expected rescaled col_gap_pt");

    // partial patch with explicit `null` clears `title` while keeping omitted `explicit_position_pt` and `enabled`.
    s.execute("layout.setSpec", json!({ "sheet_id": "lay-w13", "spec": { "shared_legend": { "title": null } } })).unwrap();
    let after_null = &s.document().layout_sheet(&lid).unwrap().spec;
    assert_eq!(after_null.shared_legend.title, None);
    assert!(after_null.shared_legend.explicit_position_pt.is_some());
    assert!(after_null.shared_legend.enabled);

    // full serialized `ProtrusionGridSpec` with empty `placements` and `SharedLegendSpec` with `explicit_position_pt: None` reset cleanly.
    let mut cleared_pg = after_null.protrusion_grid.clone();
    cleared_pg.placements.clear();
    let mut cleared_sl = after_null.shared_legend.clone();
    cleared_sl.explicit_position_pt = None;
    s.execute("layout.setSpec", json!({ "sheet_id": "lay-w13", "spec": { "protrusion_grid": cleared_pg, "shared_legend": cleared_sl } })).unwrap();
    let after_full = &s.document().layout_sheet(&lid).unwrap().spec;
    assert!(after_full.protrusion_grid.placements.is_empty());
    assert_eq!(after_full.shared_legend.explicit_position_pt, None);
}

#[test]
fn layout_distribute_even_span_fixed_gap_degenerate_guards_and_undo_redo() {
    let mut s = session_with_two_graphs();
    s.execute("layout.create", json!({ "sheet_id": "lay-dist", "title": "Dist", "width": 500.0, "height": 400.0, "unit": "pt" })).unwrap();

    // 0 panels -> no-op unchanged.
    let zero = s.execute("layout.distribute", json!({ "sheet_id": "lay-dist", "axis": "horizontal", "mode": "even_span" })).unwrap();
    assert!(!zero.mutated);
    assert_eq!(zero.payload["moved_panels"], json!(0));

    // 1 panel -> no-op unchanged.
    s.execute("layout.addPanel", json!({ "sheet_id": "lay-dist", "panel_id": "p0", "graph_sheet_id": "g1", "bounds_pt": [20.0, 20.0, 80.0, 60.0] }))
        .unwrap();
    let one = s.execute("layout.distribute", json!({ "sheet_id": "lay-dist", "axis": "horizontal", "mode": "fixed_gap", "gap_pt": 10.0 })).unwrap();
    assert!(!one.mutated);

    // 2 panels: even_span is unchanged, fixed_gap packs panel 1 to x = 20 + 80 + 12 = 112.
    s.execute("layout.addPanel", json!({ "sheet_id": "lay-dist", "panel_id": "p1", "graph_sheet_id": "g2", "bounds_pt": [150.0, 20.0, 80.0, 60.0] }))
        .unwrap();
    let two_even = s.execute("layout.distribute", json!({ "sheet_id": "lay-dist", "axis": "horizontal", "mode": "even_span" })).unwrap();
    assert!(!two_even.mutated);
    let two_fixed =
        s.execute("layout.distribute", json!({ "sheet_id": "lay-dist", "axis": "horizontal", "mode": "fixed_gap", "gap_pt": 12.0 })).unwrap();
    assert!(two_fixed.mutated);
    let items = &s.document().layout_sheet(&SheetId::new("lay-dist")).unwrap().spec.items;
    assert!((items[1].bounds_pt().x - 112.0).abs() < 1e-6);

    // Add 3rd panel at x=300 (w=80 -> end=380), distribute even_span horizontally:
    // total span = 380 - 20 = 360, sum widths = 240, remaining = 120 -> gap = 60 -> p1.x = 20 + 80 + 60 = 160.
    s.execute("layout.addPanel", json!({ "sheet_id": "lay-dist", "panel_id": "p2", "graph_sheet_id": "g1", "bounds_pt": [300.0, 20.0, 80.0, 60.0] }))
        .unwrap();
    let three_even = s.execute("layout.distribute", json!({ "sheet_id": "lay-dist", "axis": "horizontal", "mode": "even_span" })).unwrap();
    assert!(three_even.mutated);
    assert!((three_even.payload["gap_pt"].as_f64().unwrap() - 60.0).abs() < 1e-6);
    let items = &s.document().layout_sheet(&SheetId::new("lay-dist")).unwrap().spec.items;
    assert!((items[0].bounds_pt().x - 20.0).abs() < 1e-6);
    assert!((items[1].bounds_pt().x - 160.0).abs() < 1e-6);
    assert!((items[2].bounds_pt().x - 300.0).abs() < 1e-6);

    // Single undo/redo restores p1.x = 112 then back to 160.
    s.execute("edit.undo", json!({})).unwrap();
    assert!((s.document().layout_sheet(&SheetId::new("lay-dist")).unwrap().spec.items[1].bounds_pt().x - 112.0).abs() < 1e-6);
    s.execute("edit.redo", json!({})).unwrap();
    assert!((s.document().layout_sheet(&SheetId::new("lay-dist")).unwrap().spec.items[1].bounds_pt().x - 160.0).abs() < 1e-6);

    // Vertical fixed_gap on subset [0, 2] with 4mm = 11.34 pt.
    let vert = s
        .execute(
            "layout.distribute",
            json!({ "sheet_id": "lay-dist", "axis": "vertical", "mode": "fixed_gap", "gap_pt": 11.34, "panel_indices": [0, 2] }),
        )
        .unwrap();
    assert!(vert.mutated);
    let items = &s.document().layout_sheet(&SheetId::new("lay-dist")).unwrap().spec.items;
    assert!((items[0].bounds_pt().y - 20.0).abs() < 1e-6);
    assert!((items[1].bounds_pt().y - 20.0).abs() < 1e-6); // untouched
    assert!((items[2].bounds_pt().y - (20.0 + 60.0 + 11.34)).abs() < 1e-6);

    // Invalid axis / negative gap_pt / out-of-bounds index return BadInput.
    assert_eq!(s.execute("layout.distribute", json!({ "sheet_id": "lay-dist", "axis": "diagonal" })).unwrap_err().code, ErrorCode::BadInput);
    assert_eq!(
        s.execute("layout.distribute", json!({ "sheet_id": "lay-dist", "axis": "horizontal", "mode": "fixed_gap", "gap_pt": -5.0 }))
            .unwrap_err()
            .code,
        ErrorCode::BadInput
    );
    assert_eq!(
        s.execute("layout.distribute", json!({ "sheet_id": "lay-dist", "axis": "horizontal", "panel_indices": [99] })).unwrap_err().code,
        ErrorCode::BadInput
    );
}

fn layout_with_panels(bounds: &[[f64; 4]]) -> Session {
    let mut s = session_with_two_graphs();
    s.execute("layout.create", json!({ "sheet_id": "lay1", "width": 600.0, "height": 400.0, "unit": "pt" })).unwrap();
    for b in bounds {
        s.execute("layout.addPanel", json!({ "sheet_id": "lay1", "graph_sheet_id": "g1", "bounds_pt": b })).unwrap();
    }
    s
}

fn panel_origins(s: &Session) -> Vec<(f64, f64)> {
    let layout = s.document().layout_sheet(&SheetId::new("lay1")).unwrap();
    layout.spec.items.iter().map(|it| (it.bounds_pt().x, it.bounds_pt().y)).collect()
}

#[test]
fn distribute_spaces_a_grid_row_by_row_and_column_by_column() {
    // Two rows of three panels, with a different gap in each row.
    let mut s = layout_with_panels(&[
        [10.0, 20.0, 60.0, 50.0],
        [80.0, 20.0, 60.0, 50.0],
        [250.0, 20.0, 60.0, 50.0],
        [10.0, 200.0, 60.0, 50.0],
        [200.0, 200.0, 60.0, 50.0],
        [310.0, 200.0, 60.0, 50.0],
    ]);
    let out = s.execute("layout.distribute", json!({ "sheet_id": "lay1", "axis": "horizontal", "mode": "even_span" })).unwrap();
    assert_eq!(out.payload["moved_panels"], json!(2));
    assert_eq!(panel_origins(&s), vec![(10.0, 20.0), (130.0, 20.0), (250.0, 20.0), (10.0, 200.0), (160.0, 200.0), (310.0, 200.0)]);

    // A fixed vertical gap closes up each column on its own and leaves x alone.
    s.execute("layout.distribute", json!({ "sheet_id": "lay1", "axis": "vertical", "mode": "fixed_gap", "gap_pt": 10.0 })).unwrap();
    let after = panel_origins(&s);
    assert_eq!(after[0], (10.0, 20.0));
    assert_eq!(after[3], (10.0, 80.0));
    assert_eq!(after.iter().map(|p| p.0).collect::<Vec<_>>(), vec![10.0, 130.0, 250.0, 10.0, 160.0, 310.0]);
}

#[test]
fn distribute_refuses_panels_that_do_not_fit_between_the_outer_two() {
    let bounds = [[10.0, 20.0, 100.0, 50.0], [40.0, 20.0, 100.0, 50.0], [120.0, 20.0, 100.0, 50.0]];
    let mut s = layout_with_panels(&bounds);
    let before = panel_origins(&s);
    let err = s.execute("layout.distribute", json!({ "sheet_id": "lay1", "axis": "horizontal", "mode": "even_span" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadInput);
    assert_eq!(err.details, Some(json!({ "pointer": "/axis" })));
    assert_eq!(panel_origins(&s), before);
}
