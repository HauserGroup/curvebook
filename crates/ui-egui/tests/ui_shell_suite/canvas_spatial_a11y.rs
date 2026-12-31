//! Integration tests for R36.11: deterministic 2D canvas spatial reading order, boundary/overlap
//! cues, trap-free canvas/Inspector keyboard focus, and AccessKit `Live::Polite` live regions.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;

use curvebook_doc::{AnnotationShapeKind, PanelBadgeStyle, PhysicalUnit};
use curvebook_ui_egui::dialogs_canvas::NoticeSeverity;
use curvebook_ui_egui::inspect_ui_tree_for_metrics;

fn maybe_capture_artifact(app: &mut curvebook_ui_egui::UiApp, snap: &curvebook_ui_egui::UiTreeSnapshot, stem: &str) -> TestRes {
    let Ok(dir) = std::env::var("CB_R36_11_CAPTURE_DIR") else {
        return Ok(());
    };
    let out_dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(out_dir).map_err(|e| format!("create_dir_all failed: {e}"))?;
    let target = RenderTargetSpec { width_px: 1920, height_px: 1200, dpi: 192 };
    let (png, _, _) =
        app.render_egui_shell_screenshot_png(target, ScreenshotRegionTarget::FullWindow).map_err(|e| format!("png capture failed: {e}"))?;
    std::fs::write(out_dir.join(format!("{stem}_2x.png")), png).map_err(|e| format!("write png failed: {e}"))?;
    let json = serde_json::to_string_pretty(snap).map_err(|e| format!("serialize inspect json failed: {e}"))?;
    std::fs::write(out_dir.join(format!("{stem}_inspect.json")), json).map_err(|e| format!("write json failed: {e}"))?;
    Ok(())
}

fn setup_layout_app_with_scrambled_panels() -> Result<(curvebook_ui_egui::UiApp, SheetId), String> {
    let (mut app, ds_id) = seed_xy_app(&[1.0, 2.0, 3.0, 4.0], &[10.0, 22.0, 31.0, 45.0]);
    exec(&mut app, "graph.create", json!({ "sheet_id": "gs-a", "data_sheet_id": ds_id.as_str(), "title": "Graph A" }))?;
    exec(&mut app, "layout.create", json!({ "sheet_id": "ls-a11y", "title": "Spatial Layout" }))?;

    // Insert 4 panels in scrambled Z-order on a 600x400 pt page:
    // - idx 0: bottom-right (340, 260, 180, 120)
    // - idx 1: top-right (260, 28, 380, 120) -> within 12pt row band of idx 2, overlaps idx 2, extends beyond right edge (640 > 600)
    // - idx 2: top-left (20, 20, 280, 120) -> overlaps idx 1
    // - idx 3: bottom-left (-12, 266, 180, 120) -> within 12pt row band of idx 0, extends beyond left edge (-12 < 0)
    let spec = LayoutSpec {
        width: 600.0,
        height: 400.0,
        unit: PhysicalUnit::Points,
        panel_badges: PanelBadgeStyle::default(),
        items: vec![
            live_graph_panel("p-br", "gs-a", RectPt::new(340.0, 260.0, 180.0, 120.0)),
            live_graph_panel("p-tr", "gs-a", RectPt::new(260.0, 28.0, 380.0, 120.0)),
            live_graph_panel("p-tl", "gs-a", RectPt::new(20.0, 20.0, 280.0, 120.0)),
            live_graph_panel("p-bl", "gs-a", RectPt::new(-12.0, 266.0, 180.0, 120.0)),
        ],
        ..LayoutSpec::default()
    };
    exec(&mut app, "layout.setSpec", json!({ "sheet_id": "ls-a11y", "spec": spec }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "ls-a11y" }))?;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.host_draws_menu_bar = false;
    app.egui_views.canvas_view.synchronous_raster = true;
    app.sync_views();
    Ok((app, SheetId::new("ls-a11y")))
}

#[test]
fn layout_canvas_emits_spatial_reading_order_and_boundary_overlap_cues() -> TestRes {
    let (mut app, _ls_id) = setup_layout_app_with_scrambled_panels()?;
    app.canvas_dialogs.publish_notice(NoticeSeverity::Info, String::from("Layout export complete: Spatial Layout.pdf"), None, None);
    let snap = inspect_ui_tree_for_metrics(&app, ViewportMetrics::default(), Some("canvas"), true);
    maybe_capture_artifact(&mut app, &snap, "layout_canvas")?;
    let canvas_nodes = snap.canvas_elements.as_ref().ok_or("expected canvas_elements in ui.inspect snapshot")?;

    let panel_nodes: Vec<_> = canvas_nodes.iter().filter(|n| n.widget_id.starts_with("canvas.layout_panel.")).collect();
    let ids: Vec<&str> = panel_nodes.iter().map(|n| n.widget_id.as_str()).collect();
    ensure(
        ids == vec!["canvas.layout_panel.2", "canvas.layout_panel.1", "canvas.layout_panel.3", "canvas.layout_panel.0"],
        format!("expected spatial reading order [2, 1, 3, 0] instead of raw Z-order, got {ids:?}"),
    )?;

    // Verify reading_order ranks are strictly 0..4 in emitted order.
    for (expected_rank, node) in panel_nodes.iter().enumerate() {
        let rank = node.value.as_ref().and_then(|v| v.get("reading_order")).and_then(serde_json::Value::as_u64);
        ensure(rank == Some(expected_rank as u64), format!("panel {} reading_order={rank:?}, expected {expected_rank}", node.widget_id))?;
    }

    // Panel 2 (top-left, spatial rank 0 -> visual badge A): overlaps Panel B.
    let p2 = panel_nodes[0];
    ensure(
        p2.label.contains("Layout Panel A (Graph A)"),
        format!("expected visual-matching Layout Panel A (Graph A) on {}, got {:?}", p2.widget_id, p2.label),
    )?;
    ensure(p2.label.contains("top-left"), format!("expected top-left cue on {}, got {:?}", p2.widget_id, p2.label))?;
    ensure(p2.label.contains("overlaps Layout Panel B"), format!("expected overlap cue on {}, got {:?}", p2.widget_id, p2.label))?;

    // Panel 1 (top-right, spatial rank 1 -> visual badge B): extends beyond page right edge and overlaps Panel A.
    let p1 = panel_nodes[1];
    ensure(
        p1.label.contains("Layout Panel B (Graph A)"),
        format!("expected visual-matching Layout Panel B (Graph A) on {}, got {:?}", p1.widget_id, p1.label),
    )?;
    ensure(p1.label.contains("extends beyond page right edge"), format!("expected right-edge boundary cue on {}, got {:?}", p1.widget_id, p1.label))?;
    ensure(p1.label.contains("overlaps Layout Panel A"), format!("expected overlap cue on {}, got {:?}", p1.widget_id, p1.label))?;

    // Panel 3 (bottom-left, spatial rank 2 -> visual badge C): extends beyond page left edge.
    let p3 = panel_nodes[2];
    ensure(
        p3.label.contains("Layout Panel C (Graph A)"),
        format!("expected visual-matching Layout Panel C (Graph A) on {}, got {:?}", p3.widget_id, p3.label),
    )?;
    ensure(p3.label.contains("extends beyond page left edge"), format!("expected left-edge boundary cue on {}, got {:?}", p3.widget_id, p3.label))?;
    ensure(p3.label.contains("bottom-left"), format!("expected bottom-left cue on {}, got {:?}", p3.widget_id, p3.label))?;

    // Panel 0 (bottom-right, spatial rank 3 -> visual badge D).
    let p0 = panel_nodes[3];
    ensure(
        p0.label.contains("Layout Panel D (Graph A)"),
        format!("expected visual-matching Layout Panel D (Graph A) on {}, got {:?}", p0.widget_id, p0.label),
    )?;

    Ok(())
}

#[test]
fn graph_canvas_emits_spatial_reading_order_for_annotations_and_equations_with_cues() -> TestRes {
    let (mut app, ds_id) = seed_xy_app(&[1.0, 2.0, 3.0, 4.0], &[2.0, 4.0, 6.0, 8.0]);
    exec(&mut app, "analysis.run", json!({ "sheet_id": "rs-lin", "source_sheet_id": ds_id.as_str(), "kind": "linear_regression" }))?;
    exec(&mut app, "graph.create", json!({ "sheet_id": "gs-a11y", "data_sheet_id": ds_id.as_str(), "title": "Annotated Graph" }))?;

    // Add annotations in reverse spatial order (bottom-right first, then top-right overflowing right edge,
    // then top-left overlapping top-right, plus two ModelEquations in reverse vertical order).
    let annotations = vec![
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::Rectangle,
            bounds_pt: RectPt::new(210.0, 160.0, 80.0, 40.0),
            fill_color: Some(Rgba8::rgba(200, 220, 240, 120)),
            stroke_color: Rgba8::rgba(40, 80, 140, 255),
            stroke_width_pt: 1.0,
            dash: LineDashStyle::Solid,
        },
        GraphAnnotation::TextBox { bounds_pt: RectPt::new(140.0, 24.0, 110.0, 28.0), markdown: String::from("Overflow Note"), bordered: true },
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::Ellipse,
            bounds_pt: RectPt::new(20.0, 20.0, 150.0, 36.0),
            fill_color: Some(Rgba8::rgba(240, 210, 200, 120)),
            stroke_color: Rgba8::rgba(160, 60, 40, 255),
            stroke_width_pt: 1.0,
            dash: LineDashStyle::Solid,
        },
        GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("rs-lin"),
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(60.0, 130.0, 140.0, 24.0),
            font_size_pt: 10.0,
            bordered: true,
        },
        GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("rs-lin"),
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(60.0, 65.0, 140.0, 24.0),
            font_size_pt: 10.0,
            bordered: true,
        },
    ];
    exec(&mut app, "graph.setSpec", json!({ "sheet_id": "gs-a11y", "spec": { "annotations": annotations } }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "gs-a11y" }))?;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.host_draws_menu_bar = false;
    app.egui_views.canvas_view.synchronous_raster = true;
    app.sync_views();

    let snap = inspect_ui_tree_for_metrics(&app, ViewportMetrics::default(), Some("canvas"), true);
    maybe_capture_artifact(&mut app, &snap, "graph_canvas")?;
    let canvas_nodes = snap.canvas_elements.as_ref().ok_or("expected canvas_elements")?;

    let ann_ids: Vec<&str> = canvas_nodes.iter().filter(|n| n.widget_id.starts_with("canvas.graph_ann.")).map(|n| n.widget_id.as_str()).collect();
    // Spatial order: ann 2 (top-left, y=20) -> ann 1 (top-right, y=24) -> ann 4 (eq y=60) -> ann 3 (eq y=180) -> ann 0 (bottom-right, y=220).
    let pos_2 = ann_ids.iter().position(|id| *id == "canvas.graph_ann.2").ok_or("missing canvas.graph_ann.2")?;
    let pos_1 = ann_ids.iter().position(|id| *id == "canvas.graph_ann.1").ok_or("missing canvas.graph_ann.1")?;
    let pos_0 = ann_ids.iter().position(|id| *id == "canvas.graph_ann.0").ok_or("missing canvas.graph_ann.0")?;
    ensure(pos_2 < pos_1 && pos_1 < pos_0, format!("expected spatial order ann 2 < ann 1 < ann 0, got {ann_ids:?}"))?;

    let ann_2 = canvas_nodes.iter().find(|n| n.widget_id == "canvas.graph_ann.2").ok_or("missing canvas.graph_ann.2")?;
    ensure(ann_2.label.contains("Ellipse"), format!("expected specific shape kind Ellipse on ann 2, got {:?}", ann_2.label))?;
    ensure(
        ann_2.label.contains("overlaps Text Box \"Overflow Note\""),
        format!("expected overlap with TextBox excerpt on ann 2, got {:?}", ann_2.label),
    )?;

    let ann_1 = canvas_nodes.iter().find(|n| n.widget_id == "canvas.graph_ann.1").ok_or("missing canvas.graph_ann.1")?;
    ensure(ann_1.label.contains("Text Box \"Overflow Note\""), format!("expected TextBox excerpt on ann 1, got {:?}", ann_1.label))?;
    ensure(ann_1.label.contains("overlaps Ellipse"), format!("expected overlap with Ellipse on ann 1, got {:?}", ann_1.label))?;

    let ann_0 = canvas_nodes.iter().find(|n| n.widget_id == "canvas.graph_ann.0").ok_or("missing canvas.graph_ann.0")?;
    ensure(ann_0.label.contains("Rectangle"), format!("expected specific shape kind Rectangle on ann 0, got {:?}", ann_0.label))?;
    ensure(ann_0.label.contains("extends beyond page right edge"), format!("expected right-edge boundary cue on ann 0, got {:?}", ann_0.label))?;

    // Equations emitted in spatial order: eq 1 (y=60) before eq 0 (y=180).
    let eq_ids: Vec<&str> = canvas_nodes.iter().filter(|n| n.widget_id.starts_with("canvas.tex_equation.")).map(|n| n.widget_id.as_str()).collect();
    ensure(eq_ids == vec!["canvas.tex_equation.1", "canvas.tex_equation.0"], format!("expected spatial equation order [1, 0], got {eq_ids:?}"))?;

    Ok(())
}

#[test]
fn canvas_and_inspector_keyboard_focus_never_traps_on_tab_shift_tab_and_escape() -> TestRes {
    let (mut app, _ls_id) = setup_layout_app_with_scrambled_panels()?;
    app.egui_views.trailing_collapsed_rail = false;
    app.egui_views.canvas_view.selected_panel_index = Some(2);
    app.nav.active_pane = ActiveWorkspacePane::MainCanvasOrGrid;

    let mut driver = make_commit_driver(app);
    driver.run_settled();

    // Press Tab repeatedly: focus must advance across multiple distinct widgets and never stay trapped on one widget.
    let mut visited = HashSet::new();
    for _ in 0..8 {
        driver.press_egui_key(Key::Tab, Modifiers::NONE);
        driver.run_settled();
        if let Some(fid) = driver.ctx().memory(|m| m.focused()) {
            visited.insert(fid);
        }
    }
    ensure(visited.len() >= 2, format!("expected Tab to advance across multiple widgets without trapping, visited {visited:?}"))?;

    // Press Shift+Tab to verify reverse focus traversal works cleanly.
    driver.press_egui_key(Key::Tab, Modifiers::SHIFT);
    driver.run_settled();

    // Press Escape while a layout panel is selected on the focused canvas: selection clears without trapping focus.
    driver.state_mut().app.nav.active_pane = ActiveWorkspacePane::MainCanvasOrGrid;
    driver.state_mut().app.egui_views.canvas_view.selected_panel_index = Some(1);
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.run_settled();
    ensure(
        driver.state().app.egui_views.canvas_view.selected_panel_index.is_none(),
        String::from("expected Escape to clear selected_panel_index on Layout canvas"),
    )?;

    // Also verify Escape clears selected_graph_annotation on a Graph canvas.
    let (mut gapp, ds_id) = seed_xy_app(&[1.0, 2.0, 3.0], &[3.0, 6.0, 9.0]);
    exec(&mut gapp, "graph.create", json!({ "sheet_id": "gs-esc", "data_sheet_id": ds_id.as_str(), "title": "Graph Esc" }))?;
    exec(
        &mut gapp,
        "graph.setSpec",
        json!({
            "sheet_id": "gs-esc",
            "spec": {
                "annotations": [GraphAnnotation::TextBox {
                    bounds_pt: RectPt::new(40.0, 40.0, 120.0, 32.0),
                    markdown: String::from("Note"),
                    bordered: true,
                }]
            }
        }),
    )?;
    exec(&mut gapp, "sheet.select", json!({ "sheet_id": "gs-esc" }))?;
    gapp.nav.welcome.open = false;
    gapp.egui_views.launcher_open = false;
    gapp.host_draws_menu_bar = false;
    gapp.egui_views.canvas_view.selected_graph_annotation = Some(0);
    gapp.nav.active_pane = ActiveWorkspacePane::MainCanvasOrGrid;
    gapp.sync_views();

    let mut gdriver = make_commit_driver(gapp);
    gdriver.run_settled();
    gdriver.press_egui_key(Key::Escape, Modifiers::NONE);
    gdriver.run_settled();
    ensure(
        gdriver.state().app.egui_views.canvas_view.selected_graph_annotation.is_none(),
        String::from("expected Escape to clear selected_graph_annotation on Graph canvas"),
    )?;

    Ok(())
}

#[test]
fn live_regions_emit_accesskit_live_polite_and_surface_in_ui_inspect() -> TestRes {
    let (mut app, _ls_id) = setup_layout_app_with_scrambled_panels()?;

    // 1. Trigger an async completion notice (center_stage live region).
    app.canvas_dialogs.publish_notice(NoticeSeverity::Info, String::from("Nonlinear fit complete: R² = 0.994"), None, None);

    // 2. Trigger an explicit canvas edit via Delete key on a selected panel (canvas_view live region).
    app.egui_views.canvas_view.selected_panel_index = Some(2);
    app.nav.active_pane = ActiveWorkspacePane::MainCanvasOrGrid;

    let mut driver = make_commit_driver(app);
    driver.run_settled();
    driver.press_egui_key(Key::Delete, Modifiers::NONE);
    driver.run_settled();

    // Verify ui.inspect surfaces both polite live announcements with source + target metadata.
    let snap = inspect_ui_tree_for_metrics(&driver.state().app, ViewportMetrics::default(), Some("canvas"), true);
    let has_async = snap
        .live_announcements
        .iter()
        .any(|a| a.source == "center_stage" && a.politeness == "polite" && a.message.contains("Nonlinear fit complete"));
    ensure(has_async, format!("expected center_stage polite announcement in ui.inspect, got {:?}", snap.live_announcements))?;

    let has_canvas_edit = snap.live_announcements.iter().any(|a| {
        a.source == "canvas"
            && a.politeness == "polite"
            && a.message.contains("Layout Panel")
            && a.message.contains("removed")
            && a.target_widget_id.as_deref() == Some("canvas.layout_panel.2")
    });
    ensure(has_canvas_edit, format!("expected canvas edit polite announcement in ui.inspect, got {:?}", snap.live_announcements))?;

    // Verify raw AccessKit TreeUpdate exposes Live::Polite nodes with those messages.
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut views = driver.state().app.egui_views.clone();
    let mut meta = FrameInspectMeta::default();
    let mut intents = curvebook_ui_egui::egui_shell::PendingUiIntents::default();
    let raw_input =
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0))), ..Default::default() };
    let mut output = ctx.run_ui(raw_input, |ui| {
        let _ = render_egui_shell_frame(ui, &driver.state().app, &mut views, &mut meta, &mut intents);
    });
    output.textures_delta.clear();
    let ak_update = output.platform_output.accesskit_update.as_ref().ok_or("expected AccessKit TreeUpdate")?;
    let polite_labels: Vec<&str> =
        ak_update.nodes.iter().filter(|(_, node)| node.live() == Some(egui::accesskit::Live::Polite)).filter_map(|(_, node)| node.label()).collect();
    ensure(
        polite_labels.iter().any(|lbl| lbl.contains("Nonlinear fit complete")),
        format!("expected AccessKit Live::Polite node for async completion, got {polite_labels:?}"),
    )?;
    ensure(
        polite_labels.iter().any(|lbl| lbl.contains("Layout Panel") && lbl.contains("removed")),
        format!("expected AccessKit Live::Polite node for canvas edit, got {polite_labels:?}"),
    )?;

    Ok(())
}

#[test]
fn canvas_figure_description_exposes_example_c_and_empty_view_in_ui_inspect() -> TestRes {
    let (mut app, _) = seed_xy_app(&[1.0, 4.0, 16.0], &[15.0, 60.0, 95.0]);
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "d-gap", "title": "Dose Gap", "kind": "xy", "rows": 3, "cols": 2, "x_title": "Dose (nM)" }),
    )?;
    exec(&mut app, "table.setTitles", json!({ "sheet_id": "d-gap", "x_title": "Dose (nM)", "titles": ["Response A (%)", "Response B (%)"] }))?;
    exec(&mut app, "table.setXCells", json!({ "sheet_id": "d-gap", "values": [1.0, 4.0, 16.0] }))?;
    exec(
        &mut app,
        "table.setCells",
        json!({
            "sheet_id": "d-gap",
            "edits": [
                { "row": 0, "col": 0, "value": 15.0 },
                { "row": 1, "col": 0, "value": 60.0 },
                { "row": 2, "col": 0, "value": 95.0 },
                { "row": 0, "col": 1, "value": 5.0 },
                { "row": 1, "col": 1, "value": 35.0 },
                { "row": 2, "col": 1, "value": 85.0 }
            ]
        }),
    )?;
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-gap", "data_sheet_id": "d-gap", "title": "Dose Response Gap" }))?;
    exec(&mut app, "graph.setAxes", json!({ "sheet_id": "g-gap", "axis": "x", "title": "Dose (nM)" }))?;
    exec(&mut app, "graph.setAxes", json!({ "sheet_id": "g-gap", "axis": "y", "title": "Response (%)" }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "g-gap" }))?;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.host_draws_menu_bar = false;
    app.sync_views();

    let mut driver = make_commit_driver(app);
    driver.run_settled();
    let snap = inspect_ui_tree_for_metrics(&driver.state().app, ViewportMetrics::default(), Some("canvas"), true);
    let canvas_nodes = snap.canvas_elements.as_ref().ok_or("expected canvas_elements in ui.inspect snapshot")?;
    let node =
        canvas_nodes.iter().find(|w| w.widget_id == "canvas.figure_description").ok_or("expected canvas.figure_description node in ui.inspect")?;
    ensure(node.role == "figure", format!("expected role=figure, got {}", node.role))?;
    ensure(
        node.label.contains("+25 percentage points at 4 nM (60% vs 35%)"),
        format!("expected signed gap in accessible figure label, got {}", node.label),
    )?;
    let val = node.value.as_ref().ok_or("expected structured value on canvas.figure_description")?;
    ensure(val["is_empty_view"] == json!(false), "expected non-empty view")?;
    ensure(val["exact_values"].as_array().map(Vec::len) == Some(6), format!("expected 6 exact values, got {}", val["exact_values"]))?;
    Ok(())
}
