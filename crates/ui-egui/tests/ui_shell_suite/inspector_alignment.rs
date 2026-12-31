#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Graph Inspector `Data` tab alignment, layout hygiene, and visual/a11y parity tests (`R10.65`).

use crate::prelude::*;
use curvebook_doc::ErrorBarSpec;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_ui_egui::inspect::inspect_ui_tree_for_metrics;

fn build_inspector_audit_app() -> Result<UiApp, String> {
    let mut doc = ProjectDocument::new("Graph Inspector Audit").map_err(|e| e.to_string())?;
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 2, 4).map_err(|e| e.to_string())?;
    xy.x_title = String::from("Log [Conc]");
    xy.data_sets[0].title = String::from("Wild-Type");
    xy.data_sets[1].title = String::from("Variant R1");
    for (r, x) in [1.0_f64, 2.0, 3.0, 4.0].iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(*x);
        for rep in 0..3 {
            xy.data_sets[0].cells[r][rep] = Cell::number(10.0 * (r as f64 + 1.0) + (rep as f64) * 1.5);
            xy.data_sets[1].cells[r][rep] = Cell::number(6.0 * (r as f64 + 1.0) + (rep as f64) * 1.2);
        }
    }
    let xy_ds = DataSheet::new(SheetId::new("ds-xy"), "Dose Response", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?;
    let xy_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy"), &xy_ds).map_err(|e| e.to_string())?;

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).map_err(|e| e.to_string())?;
    for (c, title) in ["Vehicle", "10 nM", "100 nM"].iter().enumerate() {
        col.data_sets[c].title = (*title).to_owned();
        for r in 0..4 {
            col.data_sets[c].cells[r][0] = Cell::number(15.0 * (c as f64 + 1.0) + (r as f64) * 2.0);
        }
    }
    let col_ds = DataSheet::new(SheetId::new("ds-col"), "Efficacy", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
    let col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-col"), &col_ds).map_err(|e| e.to_string())?;

    doc.add_data_sheet(xy_ds).map_err(|e| e.to_string())?;
    doc.add_graph_sheet(xy_gs).map_err(|e| e.to_string())?;
    doc.add_data_sheet(col_ds).map_err(|e| e.to_string())?;
    doc.add_graph_sheet(col_gs).map_err(|e| e.to_string())?;
    doc.active_sheet_id = Some(SheetId::new("g-xy"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    exec(
        &mut app,
        "graph.setSeries",
        json!({ "sheet_id": "g-xy", "all_series": true, "y_error_bars": ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() } }),
    )?;
    exec(
        &mut app,
        "graph.setSeries",
        json!({
            "sheet_id": "g-col",
            "all_series": true,
            "gdo": GraphicalDataObject::BarWithReplicates {
                summary: SummaryMeasure::Mean,
                fill_color: Rgba8::rgba(0, 114, 178, 200),
                border_color: Rgba8::BLACK,
                border_width_pt: 1.0,
                replicate_overlay: None,
            },
            "y_error_bars": ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() }
        }),
    )?;
    app.sync_views();
    Ok(app)
}

fn collect_shape_rects(shape: &Shape, out: &mut Vec<Rect>) {
    match shape {
        Shape::Rect(rs) => out.push(rs.rect),
        Shape::Vec(list) => {
            for s in list {
                collect_shape_rects(s, out);
            }
        }
        _ => {}
    }
}

fn collect_shape_texts(shape: &Shape, out: &mut Vec<(Rect, String)>) {
    match shape {
        Shape::Text(ts) => {
            let r = ts.galley.rect.translate(ts.pos.to_vec2());
            out.push((r, ts.galley.text().to_owned()));
        }
        Shape::Vec(list) => {
            for s in list {
                collect_shape_texts(s, out);
            }
        }
        _ => {}
    }
}

/// Find the painted value-chip box (`Rect`) for a `render_scrub_unit_field` row by matching a
/// painted `Shape::Rect` inside the spinner's row band (`>= 50 pt` wide, narrower than the row).
fn painted_spinner_chip_rect(drv: &EguiHumanPathDriver<'_, ShellTestState>, row_rect: Rect) -> Option<Rect> {
    let mut rects = Vec::new();
    for cs in drv.clipped_shapes() {
        collect_shape_rects(&cs.shape, &mut rects);
    }
    rects
        .into_iter()
        .filter(|r| {
            r.left() > row_rect.left() + 20.0
                && r.right() <= row_rect.right() + 1.5
                && r.width() >= 50.0
                && r.width() < row_rect.width() - 20.0
                && (r.center().y - row_rect.center().y).abs() <= 2.5
                && r.height() >= 20.0
                && r.height() <= row_rect.height() + 1.5
        })
        .min_by(|a, b| a.left().total_cmp(&b.left()))
}

fn assert_inspector_alignment_and_no_truncation(
    drv: &EguiHumanPathDriver<'_, ShellTestState>,
    sheet_label: &str,
    dropdown_wids: &[&str],
    segmented_first_wids: &[&str],
    spinner_wids: &[&str],
    switch_wids: &[&str],
) -> TestRes {
    let tokens = Tokens::default();
    let seg_inset = tokens.metrics.space_xxs;

    let first_dd = drv
        .frame_meta()
        .find_by_widget_id(dropdown_wids[0])
        .ok_or_else(|| format!("{sheet_label}: missing reference dropdown `{}`", dropdown_wids[0]))?;
    let rail_left = first_dd.unclipped_rect.left();
    let rail_right = first_dd.unclipped_rect.right();

    for &wid in dropdown_wids {
        let e = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("{sheet_label}: missing dropdown `{wid}`"))?;
        assert!(
            (e.unclipped_rect.left() - rail_left).abs() <= 1.0,
            "{sheet_label}: dropdown `{wid}` left {:.2} deviates from rail {:.2}",
            e.unclipped_rect.left(),
            rail_left
        );
        assert!(
            (e.unclipped_rect.right() - rail_right).abs() <= 1.0,
            "{sheet_label}: dropdown `{wid}` right {:.2} deviates from rail {:.2}",
            e.unclipped_rect.right(),
            rail_right
        );
    }

    for &wid in segmented_first_wids {
        let e = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("{sheet_label}: missing segmented `{wid}`"))?;
        let track_left = e.unclipped_rect.left() - seg_inset;
        assert!(
            (track_left - rail_left).abs() <= 1.0,
            "{sheet_label}: segmented `{wid}` track left {track_left:.2} deviates from rail {rail_left:.2}"
        );
    }

    let mut row_left: Option<f32> = None;
    for &wid in spinner_wids {
        let e = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("{sheet_label}: missing spinner `{wid}`"))?;
        row_left.get_or_insert(e.unclipped_rect.left());
        let chip = painted_spinner_chip_rect(drv, e.unclipped_rect)
            .ok_or_else(|| format!("{sheet_label}: could not locate painted value chip for spinner `{wid}` (row={:?})", e.unclipped_rect))?;
        assert!(
            (chip.left() - rail_left).abs() <= 1.0,
            "{sheet_label}: spinner `{wid}` chip left {:.2} deviates from dropdown rail {:.2}",
            chip.left(),
            rail_left
        );
        assert!(
            (e.unclipped_rect.right() - rail_right).abs() <= 1.0,
            "{sheet_label}: spinner `{wid}` trailing edge {:.2} deviates from rail {:.2}",
            e.unclipped_rect.right(),
            rail_right
        );
    }

    for &wid in switch_wids {
        let e = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("{sheet_label}: missing switch `{wid}`"))?;
        if let Some(expected_row_left) = row_left {
            assert!(
                (e.unclipped_rect.left() - expected_row_left).abs() <= 1.0,
                "{sheet_label}: switch `{wid}` left {:.2} deviates from label rail {expected_row_left:.2}",
                e.unclipped_rect.left()
            );
        }
        assert!(
            (e.unclipped_rect.right() - rail_right).abs() <= 1.0,
            "{sheet_label}: switch `{wid}` trailing edge {:.2} deviates from rail {:.2}",
            e.unclipped_rect.right(),
            rail_right
        );
    }

    // Zero truncated labels on any Data-tab control (`V5.7`, `#1.2`).
    for entry in &drv.frame_meta().entries {
        if entry.widget_id.starts_with("inspector.graph.") {
            assert!(
                !entry.ellipsized,
                "{sheet_label}: inspector widget `{}` (`{}`) truncated unexpectedly (rect={:?})",
                entry.widget_id, entry.label, entry.unclipped_rect
            );
        }
    }
    let inspector_left = row_left.unwrap_or(rail_left - 120.0) - 16.0;
    for rec in drv.ellipsis_records() {
        if rec.ellipsized && rec.text_rect.left() >= inspector_left && rec.text_rect.top() >= 160.0 {
            return Err(format!("{sheet_label}: unexpected ellipsized text run `{}` at {:?}", rec.full_text, rec.text_rect));
        }
    }

    assert_clean_parity(drv, sheet_label)?;
    Ok(())
}

#[test]
fn graph_inspector_data_tab_alignment_zero_truncation_and_clean_parity() -> TestRes {
    let app = build_inspector_audit_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut drv = make_shell_driver_with_state(
        ShellTestState::new(app).with_commit_all().with_merge_passes(),
        ViewportMetrics::new(1440.0, 1400.0, 1.0),
        tokens,
    );

    // 1. XY Graph (Advanced expanded): dropdowns, segmented controls, spinners, and switches share one rail.
    open_graph_inspector_driver(&mut drv, &SheetId::new("g-xy"), "data")?;
    drv.state_mut().views.trailing_studio.graph_inspector.data_advanced_open = true;
    drv.run_settled();
    assert_inspector_alignment_and_no_truncation(
        &drv,
        "xy_data_expanded",
        &[
            "inspector.graph.series_color",
            "inspector.graph.symbol_fill",
            "inspector.graph.line_dash",
            "inspector.graph.eb_metric",
            "inspector.graph.palette",
            "inspector.graph.cvd_preview",
        ],
        &["inspector.graph.shape.Circle", "inspector.graph.eb_dir.both", "inspector.graph.series_axis.left_y"],
        &[
            "inspector.graph.symbol_size_pt",
            "inspector.graph.line_width_pt",
            "inspector.graph.error_bar_stroke_pt",
            "inspector.graph.series_offset_x",
        ],
        &["inspector.graph.show_raw_data", "inspector.graph.show_symbols"],
    )?;

    // 2. Column/Bar Graph (Advanced expanded): includes Orientation 2-col row and Bar Border spinner.
    open_graph_inspector_driver(&mut drv, &SheetId::new("g-col"), "data")?;
    drv.state_mut().views.trailing_studio.graph_inspector.data_advanced_open = true;
    drv.run_settled();
    assert_inspector_alignment_and_no_truncation(
        &drv,
        "col_data_expanded",
        &["inspector.graph.series_color", "inspector.graph.eb_metric", "inspector.graph.palette", "inspector.graph.cvd_preview"],
        &["inspector.graph.eb_dir.both", "inspector.graph.orientation.vertical", "inspector.graph.series_axis.left_y"],
        &["inspector.graph.bar_width_pt", "inspector.graph.bar_border_width_pt", "inspector.graph.error_bar_stroke_pt"],
        &["inspector.graph.show_raw_data", "inspector.graph.bar_width_auto"],
    )?;

    Ok(())
}

fn assert_mixed_opacity_and_zero_stop(drv: &mut EguiHumanPathDriver<'_, ShellTestState>) -> TestRes {
    scroll_inspector_to(drv, "inspector.graph.alpha.50")?;
    drv.click_widget_id("inspector.graph.alpha.50")?;
    scroll_inspector_to(drv, "inspector.graph.apply_all")?;
    drv.click_widget_id("inspector.graph.apply_all")?;
    drv.run_settled();

    let slider_rect = drv.frame_meta().find_by_widget_id("inspector.graph.alpha_slider").unwrap().unclipped_rect;
    let mut texts = Vec::new();
    for cs in drv.clipped_shapes() {
        collect_shape_texts(&cs.shape, &mut texts);
    }
    let has_mixed_readout = texts.iter().any(|(r, t)| {
        t.trim() == "Mixed" && r.bottom() <= slider_rect.top() + 4.0 && r.top() >= slider_rect.top() - 26.0 && r.right() <= slider_rect.right() + 4.0
    });
    assert!(has_mixed_readout, "expected `Mixed` readout on Opacity header row when All series opacities differ");

    scroll_inspector_to(drv, "inspector.graph.alpha.0")?;
    drv.click_widget_id("inspector.graph.alpha.0")?;
    let gs_after_zero = drv.state().app.document().graph_sheet(&SheetId::new("g-xy")).ok_or("missing g-xy")?;
    for (idx, s) in gs_after_zero.spec.series.iter().enumerate() {
        let alpha = match &s.gdo {
            GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } => m.fill_color.a,
            _ => 255,
        };
        assert_eq!(alpha, 0, "clicking 0% opacity stop must set series {idx} alpha to 0");
    }
    Ok(())
}

fn assert_cvd_sync_and_accesskit(drv: &mut EguiHumanPathDriver<'_, ShellTestState>) -> TestRes {
    // CVD Preview syncs bi-directionally with live canvas `app.preview_filter`.
    assert_eq!(drv.state().app.preview_filter, CanvasPreviewFilter::Normal);
    assert_eq!(widget_value(drv, "inspector.graph.cvd_preview")?, Some(json!("Normal")));
    click_all(drv, &["inspector.graph.cvd_preview", "inspector.graph.cvd.deutan"])?;
    assert_eq!(drv.state().app.preview_filter, CanvasPreviewFilter::Deuteranopia);
    assert_eq!(widget_value(drv, "inspector.graph.cvd_preview")?, Some(json!("Deutan")));
    assert!(has_widget(drv, "status.preview_filter"), "footer preview filter indicator should activate when CVD preview is set");

    drv.state_mut().app.preview_filter = CanvasPreviewFilter::Tritanopia;
    drv.run_settled();
    assert_eq!(widget_value(drv, "inspector.graph.cvd_preview")?, Some(json!("Tritan")));

    click_all(drv, &["inspector.graph.cvd_preview", "inspector.graph.cvd.none"])?;
    assert_eq!(drv.state().app.preview_filter, CanvasPreviewFilter::Normal);
    assert_eq!(widget_value(drv, "inspector.graph.cvd_preview")?, Some(json!("Normal")));

    // AccessKit + `ui_inspect` verification (`interface-design.md §9.1`): non-empty labels,
    // accurate roles, and `is_expanded` state on disclosure & dropdown controls (`I9.2`, `I9.3`).
    let ak_tree = drv.accesskit_tree().ok_or("missing AccessKit tree on settled frame")?;
    let mut checked_ak = 0usize;
    for entry in &drv.frame_meta().entries {
        if !entry.widget_id.starts_with("inspector.graph.") {
            continue;
        }
        let (_, ak_node) = ak_tree
            .nodes
            .iter()
            .find(|(id, _)| *id == entry.accesskit_id)
            .ok_or_else(|| format!("missing AccessKit node for `{}`", entry.widget_id))?;
        assert!(!ak_node.is_hidden(), "AccessKit node for `{}` must not be hidden", entry.widget_id);
        let ak_label = ak_node.label().unwrap_or("").trim();
        assert!(!ak_label.is_empty(), "unlabelled AccessKit node for `{}` (role={:?})", entry.widget_id, ak_node.role());
        checked_ak += 1;
    }
    assert!(checked_ak >= 10, "expected >= 10 inspector AccessKit nodes, got {checked_ak}");

    let adv_entry = drv.frame_meta().find_by_widget_id("inspector.graph.data.advanced_toggle").ok_or("missing advanced_toggle")?;
    let (_, adv_ak) = ak_tree.nodes.iter().find(|(id, _)| *id == adv_entry.accesskit_id).ok_or("missing advanced_toggle AccessKit node")?;
    assert_eq!(adv_ak.is_expanded(), Some(true), "expanded Advanced disclosure must expose AccessKit is_expanded=Some(true)");

    let cvd_entry = drv.frame_meta().find_by_widget_id("inspector.graph.cvd_preview").ok_or("missing cvd_preview")?;
    let (_, cvd_ak) = ak_tree.nodes.iter().find(|(id, _)| *id == cvd_entry.accesskit_id).ok_or("missing cvd_preview AccessKit node")?;
    assert_eq!(cvd_ak.role(), egui::accesskit::Role::ComboBox);
    assert_eq!(cvd_ak.is_expanded(), Some(false), "closed CVD Preview combobox must expose AccessKit is_expanded=Some(false)");

    let mut inspect_app = build_inspector_audit_app()?;
    exec(&mut inspect_app, "sheet.select", json!({ "sheet_id": "g-col" }))?;
    inspect_app.nav.inspector_open = true;
    inspect_app.egui_views.trailing_collapsed_rail = false;
    inspect_app.egui_views.trailing_studio.graph_inspector.data_advanced_open = true;
    inspect_app.sync_views();
    let snap = inspect_ui_tree_for_metrics(&inspect_app, ViewportMetrics::new(1440.0, 1400.0, 1.0), None, true);
    for tab_wid in [
        "inspector.graph.tab.data",
        "inspector.graph.tab.axes",
        "inspector.graph.tab.legends",
        "inspector.graph.tab.annotations",
        "inspector.graph.tab.canvas",
    ] {
        let hit = snap.find_widget(tab_wid).ok_or_else(|| format!("ui_inspect missing `{tab_wid}`"))?;
        assert_eq!(hit.role, "tab");
        assert!(!hit.label.trim().is_empty());
        assert!(hit.bounds.is_some());
    }
    assert!(snap.find_widget("inspector.graph.adv_palette").is_none(), "ui_inspect must not expose removed adv_palette");
    Ok(())
}

#[test]
fn graph_inspector_data_tab_promotions_mixed_opacity_cvd_sync_and_stable_width() -> TestRes {
    let app = build_inspector_audit_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut drv = make_shell_driver_with_state(
        ShellTestState::new(app).with_commit_all().with_merge_passes(),
        ViewportMetrics::new(1440.0, 1200.0, 1.0),
        tokens,
    );
    open_graph_inspector_driver(&mut drv, &SheetId::new("g-xy"), "data")?;
    drv.state_mut().views.trailing_studio.graph_inspector.data_advanced_open = false;
    drv.run_settled();

    // 1. Primary graph-shaping controls (Series Display + Opacity with 0% stop) are top-level while Advanced is collapsed.
    for wid in [
        "inspector.graph.series_gdo.scatter_line",
        "inspector.graph.series_gdo.bar_replicates",
        "inspector.graph.alpha_slider",
        "inspector.graph.alpha.0",
        "inspector.graph.alpha.25",
        "inspector.graph.alpha.50",
        "inspector.graph.alpha.75",
        "inspector.graph.alpha.100",
        "inspector.graph.palette",
        "inspector.graph.data.advanced_toggle",
    ] {
        assert!(has_widget(&drv, wid), "expected top-level widget `{wid}` while Advanced is collapsed");
    }
    assert!(!has_widget(&drv, "inspector.graph.adv_palette"), "duplicate adv_palette must not exist");

    // Record top-level control rects before expanding Advanced to prove zero width shift (`V4.12`).
    let color_rect_collapsed = drv.frame_meta().find_by_widget_id("inspector.graph.series_color").unwrap().unclipped_rect;
    let palette_rect_collapsed = drv.frame_meta().find_by_widget_id("inspector.graph.palette").unwrap().unclipped_rect;
    let adv_toggle_rect_collapsed = drv.frame_meta().find_by_widget_id("inspector.graph.data.advanced_toggle").unwrap().unclipped_rect;

    // 2. Mixed opacity readout when `All series` opacities differ, plus `0%` stop click.
    assert_mixed_opacity_and_zero_stop(&mut drv)?;

    // 3. Expand Advanced -> verify zero panel width shift and duplicate `adv_palette` remains absent.
    scroll_inspector_to(&mut drv, "inspector.graph.data.advanced_toggle")?;
    drv.click_widget_id("inspector.graph.data.advanced_toggle")?;
    assert!(drv.state().views.trailing_studio.graph_inspector.data_advanced_open);
    scroll_inspector_to(&mut drv, "inspector.graph.series_color")?;
    let color_rect_expanded = drv.frame_meta().find_by_widget_id("inspector.graph.series_color").unwrap().unclipped_rect;
    scroll_inspector_to(&mut drv, "inspector.graph.palette")?;
    let palette_rect_expanded = drv.frame_meta().find_by_widget_id("inspector.graph.palette").unwrap().unclipped_rect;
    scroll_inspector_to(&mut drv, "inspector.graph.data.advanced_toggle")?;
    let adv_toggle_rect_expanded = drv.frame_meta().find_by_widget_id("inspector.graph.data.advanced_toggle").unwrap().unclipped_rect;

    assert!(
        (color_rect_expanded.left() - color_rect_collapsed.left()).abs() <= 0.5
            && (color_rect_expanded.width() - color_rect_collapsed.width()).abs() <= 0.5
    );
    assert!(
        (palette_rect_expanded.left() - palette_rect_collapsed.left()).abs() <= 0.5
            && (palette_rect_expanded.width() - palette_rect_collapsed.width()).abs() <= 0.5
    );
    assert!((adv_toggle_rect_expanded.width() - adv_toggle_rect_collapsed.width()).abs() <= 0.5);

    scroll_inspector_to(&mut drv, "inspector.graph.cvd_preview")?;
    assert!(!has_widget(&drv, "inspector.graph.adv_palette"), "duplicate adv_palette must remain removed in Advanced");

    // 4-5. CVD bi-directional sync, AccessKit labels/roles/expanded states, and `ui_inspect`.
    assert_cvd_sync_and_accesskit(&mut drv)
}

#[test]
fn graph_inspector_symbol_shape_uses_selected_series_slot_for_shape_cycle() -> TestRes {
    let app = build_inspector_audit_app()?;
    let mut doc = app.document().clone();
    let gs = doc.graph_sheet_mut(&SheetId::new("g-xy")).ok_or("missing g-xy")?;
    assert!(gs.spec.series.len() >= 2, "fixture must have at least 2 series");
    for s in &mut gs.spec.series {
        s.palette_slot = None;
        s.style_overrides.marker_shape = false;
    }
    gs.spec.figure_style.marker_role.shape_cycle = Some(vec![curvebook_palette::MarkerShape::Circle, curvebook_palette::MarkerShape::TriangleUp]);
    let app = UiApp::from_session(Session::from_document(doc));

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut drv = make_shell_driver_with_state(
        ShellTestState::new(app).with_commit_all().with_merge_passes(),
        ViewportMetrics::new(1440.0, 1200.0, 1.0),
        tokens,
    );
    open_graph_inspector_driver(&mut drv, &SheetId::new("g-xy"), "data")?;
    drv.state_mut().views.trailing_studio.graph_inspector.apply_all_series = false;
    drv.state_mut().views.trailing_studio.graph_series_index = 1;
    drv.run_settled();

    let circle = drv.frame_meta().find_by_widget_id("inspector.graph.shape.Circle").ok_or("missing Circle chip")?;
    let tri = drv.frame_meta().find_by_widget_id("inspector.graph.shape.TriangleUp").ok_or("missing TriangleUp chip")?;
    assert_eq!(tri.value, Some(json!({ "selected": true })), "series 1 must highlight shape_cycle[1] (TriangleUp)");
    assert_eq!(circle.value, Some(json!({ "selected": false })), "series 1 must not highlight slot 0 (Circle)");
    Ok(())
}

#[test]
fn inspector_rail_toggle_open_and_closed_match_24pt_size_and_vertical_center() -> TestRes {
    let app = build_inspector_audit_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut drv = make_shell_driver_with_state(
        ShellTestState::new(app).with_commit_all().with_merge_passes(),
        ViewportMetrics::new(1440.0, 900.0, 1.0),
        tokens,
    );
    drv.run_settled();

    let open_btn = drv.frame_meta().find_by_widget_id("inspector.collapse_rail").ok_or("missing inspector.collapse_rail")?.unclipped_rect;
    assert!(
        (open_btn.width() - 24.0).abs() <= 0.5 && (open_btn.height() - 24.0).abs() <= 0.5,
        "inspector.collapse_rail must be 24x24 pt, got {:?}",
        open_btn.size()
    );
    assert_clean_parity(&drv, "inspector_rail_open")?;

    drv.click_widget_id("inspector.collapse_rail")?;
    assert!(drv.state().views.trailing_collapsed_rail, "clicking collapse_rail must collapse Inspector");
    let closed_btn = drv.frame_meta().find_by_widget_id("inspector.expand_rail").ok_or("missing inspector.expand_rail")?.unclipped_rect;
    assert!(
        (closed_btn.width() - 24.0).abs() <= 0.5 && (closed_btn.height() - 24.0).abs() <= 0.5,
        "inspector.expand_rail must be 24x24 pt, got {:?}",
        closed_btn.size()
    );
    assert!(
        (closed_btn.width() - open_btn.width()).abs() <= 0.5 && (closed_btn.height() - open_btn.height()).abs() <= 0.5,
        "open ({:?}) vs closed ({:?}) Inspector rail toggle sizes must match",
        open_btn.size(),
        closed_btn.size()
    );
    assert!(
        (closed_btn.center().y - open_btn.center().y).abs() <= 0.5,
        "open y_center ({:.2}) vs closed y_center ({:.2}) Inspector rail toggle must align",
        open_btn.center().y,
        closed_btn.center().y
    );
    assert_clean_parity(&drv, "inspector_rail_closed")?;

    drv.click_widget_id("inspector.expand_rail")?;
    assert!(!drv.state().views.trailing_collapsed_rail, "clicking expand_rail must reopen Inspector");
    let reopened_btn = drv.frame_meta().find_by_widget_id("inspector.collapse_rail").ok_or("missing reopened collapse_rail")?.unclipped_rect;
    assert!((reopened_btn.center().y - open_btn.center().y).abs() <= 0.5);
    Ok(())
}

fn build_interpret_hougaard_result_app() -> Result<UiApp, String> {
    let mut doc = ProjectDocument::new("Interpret Panel Audit").map_err(|e| e.to_string())?;
    let log_concs = [-11.0_f64, -10.0, -9.0, -8.0, -7.0, -6.0, -5.0, -4.0];
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(4), 4, log_concs.len()).map_err(|e| e.to_string())?;
    xy.x_title = String::from("Log10 [Ligand] (M)");
    for (idx, name) in ["Vehicle", "Reference Agonist", "Partial Compound A", "Partial Compound B"].iter().enumerate() {
        xy.data_sets[idx].title = String::from(*name);
    }
    let rep_offsets = [-1.15_f64, -0.35, 0.45, 1.05];
    for (row, &x) in log_concs.iter().enumerate() {
        xy.x_cells[row][0] = Cell::number(x);
        let y_vals = [
            100.0 / (1.0 + 10.0_f64.powf((-5.2 - x) * 0.9)),
            100.0 / (1.0 + 10.0_f64.powf((-8.6 - x) * 1.05)),
            8.0 + 18.0 / (1.0 + 10.0_f64.powf((-2.4 - x) * 0.65)),
            5.0 + 14.0 / (1.0 + 10.0_f64.powf((-2.1 - x) * 0.60)),
        ];
        for (ds_idx, &base_y) in y_vals.iter().enumerate() {
            let phase = if (row + ds_idx).is_multiple_of(2) { 1.0 } else { -1.0 };
            let spread = 0.8 + 0.025 * base_y.abs();
            for (rep, &jit) in rep_offsets.iter().enumerate() {
                xy.data_sets[ds_idx].cells[row][rep] = Cell::number(((base_y + jit * phase * spread) * 100.0).round() / 100.0);
            }
        }
    }
    let ds = DataSheet::new(SheetId::new("xy-dose"), "Dose Response", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?;
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;

    let mut app = UiApp::from_session(Session::from_document(doc));
    exec(
        &mut app,
        "fit.run",
        json!({
            "sheet_id": "fit-4pl",
            "source_sheet_id": "xy-dose",
            "kind": "log_agonist_vs_response_normalized",
            "title": "Nonlinear regression 4PL"
        }),
    )?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "fit-4pl" }))?;
    let doc_snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc_snap, &SheetId::new("fit-4pl"));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    Ok(app)
}

fn assert_interpret_accesskit_and_ui_inspect(drv: &EguiHumanPathDriver<'_, ShellTestState>) -> TestRes {
    let ak_tree = drv.accesskit_tree().ok_or("missing AccessKit tree on Interpret frame")?;
    let mut checked_ak = 0usize;
    for entry in &drv.frame_meta().entries {
        if !entry.widget_id.starts_with("inspector.results.") && entry.widget_id != "inspector.collapse_rail" {
            continue;
        }
        let (_, ak_node) = ak_tree
            .nodes
            .iter()
            .find(|(id, _)| *id == entry.accesskit_id)
            .ok_or_else(|| format!("missing AccessKit node for `{}`", entry.widget_id))?;
        assert!(!ak_node.is_hidden(), "AccessKit node for `{}` must not be hidden", entry.widget_id);
        let ak_label = ak_node.label().unwrap_or("").trim();
        assert!(!ak_label.is_empty(), "unlabelled AccessKit node for `{}` (role={:?})", entry.widget_id, ak_node.role());
        checked_ak += 1;
    }
    assert!(checked_ak >= 7, "expected >= 7 Interpret AccessKit nodes, got {checked_ak}");
    for (wid, expected_ak_role) in [
        ("inspector.collapse_rail", egui::accesskit::Role::Button),
        ("inspector.results.tab.assumptions", egui::accesskit::Role::Tab),
        ("inspector.results.tab.methods", egui::accesskit::Role::Tab),
        ("inspector.results.filter_all", egui::accesskit::Role::RadioButton),
        ("inspector.results.filter_flagged", egui::accesskit::Role::RadioButton),
        ("inspector.results.inspect_diagnostics", egui::accesskit::Role::Link),
        ("inspector.results.assumption_copy.0", egui::accesskit::Role::Button),
    ] {
        let entry = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?;
        let (_, ak_node) =
            ak_tree.nodes.iter().find(|(id, _)| *id == entry.accesskit_id).ok_or_else(|| format!("missing AccessKit node for `{wid}`"))?;
        assert_eq!(ak_node.role(), expected_ak_role, "AccessKit role mismatch on `{wid}`");
    }

    let inspect_app = build_interpret_hougaard_result_app()?;
    let snap = inspect_ui_tree_for_metrics(&inspect_app, ViewportMetrics::new(1440.0, 900.0, 1.0), None, true);
    assert!(snap.result_diagnostic_banner.is_some(), "ui_inspect must report diagnostic banner on 4PL result");
    for tab_wid in ["inspector.results.tab.assumptions", "inspector.results.tab.methods"] {
        let hit = snap.find_widget(tab_wid).ok_or_else(|| format!("ui_inspect missing `{tab_wid}`"))?;
        assert_eq!(hit.role, "tab", "ui_inspect role mismatch on `{tab_wid}`");
        assert!(!hit.label.trim().is_empty(), "ui_inspect label empty on `{tab_wid}`");
        assert!(hit.bounds.is_some(), "ui_inspect missing bounds on `{tab_wid}`");
    }
    Ok(())
}

#[test]
fn interpret_panel_uniform_cards_styled_actions_spelled_out_summary_and_unified_toggles() -> TestRes {
    let app = build_interpret_hougaard_result_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut drv = make_shell_driver_with_state(
        ShellTestState::new(app).with_commit_all().with_merge_passes(),
        ViewportMetrics::new(1440.0, 1200.0, 1.0),
        tokens,
    );
    drv.run_settled();

    // 1. Unified toggle hierarchy (`V7.4`): primary underline tabs (`Assumptions` | `Methods`)
    //    paired with segmented filter control (`All` | `Flagged`).
    let tab_assump = drv.frame_meta().find_by_widget_id("inspector.results.tab.assumptions").ok_or("missing assumptions tab")?;
    let tab_methods = drv.frame_meta().find_by_widget_id("inspector.results.tab.methods").ok_or("missing methods tab")?;
    assert_eq!(tab_assump.role, "tab");
    assert_eq!(tab_methods.role, "tab");
    let filt_all = drv.frame_meta().find_by_widget_id("inspector.results.filter_all").ok_or("missing filter_all")?;
    let filt_flag = drv.frame_meta().find_by_widget_id("inspector.results.filter_flagged").ok_or("missing filter_flagged")?;
    assert_eq!(filt_all.role, "radio", "All filter must be a segmented_control radio segment");
    assert_eq!(filt_flag.role, "radio", "Flagged filter must be a segmented_control radio segment");

    // 2. Styled `Inspect Details` link button (`V2.4`, `V4.6`).
    let insp = drv.frame_meta().find_by_widget_id("inspector.results.inspect_diagnostics").ok_or("missing inspect_diagnostics link")?;
    assert_eq!(insp.role, "link", "Inspect Details must use ui_kit::link_button");
    assert!(insp.unclipped_rect.height() >= 24.0, "Inspect Details target below 24 pt: {:?}", insp.unclipped_rect);

    // 3. Uniform full-width cards (including Hougaard) and aligned 24x24 pt Copy buttons.
    let copy_entries: Vec<_> = drv.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("inspector.results.assumption_copy.")).collect();
    assert!(copy_entries.len() >= 2, "expected multiple checklist cards with Copy buttons, found {}", copy_entries.len());
    let expected_copy_right = copy_entries[0].unclipped_rect.right();
    for entry in &copy_entries {
        assert!(
            entry.unclipped_rect.width() >= 24.0 && entry.unclipped_rect.height() >= 24.0,
            "{} below 24x24 pt WCAG floor: {:?}",
            entry.widget_id,
            entry.unclipped_rect.size()
        );
        assert!(
            (entry.unclipped_rect.right() - expected_copy_right).abs() <= 1.0,
            "card Copy button `{}` right edge {:.2} drifted from first card {:.2} (uneven card widths)",
            entry.widget_id,
            entry.unclipped_rect.right(),
            expected_copy_right
        );
    }

    let hdr_rect = drv.frame_meta().find_by_widget_id("inspector.panel_header").ok_or("missing inspector header")?.unclipped_rect;
    let mut card_rects = Vec::new();
    for cs in drv.clipped_shapes() {
        collect_shape_rects(&cs.shape, &mut card_rects);
    }
    let interpret_cards: Vec<Rect> = card_rects
        .into_iter()
        .filter(|r| {
            r.left() >= hdr_rect.left()
                && r.right() <= hdr_rect.right()
                && r.top() > filt_all.unclipped_rect.bottom()
                && r.width() >= 180.0
                && r.height() >= 50.0
        })
        .collect();
    assert!(interpret_cards.len() >= 2, "expected >= 2 painted checklist card frames, got {}", interpret_cards.len());
    let ref_card = interpret_cards[0];
    for card in &interpret_cards {
        assert!(
            (card.left() - ref_card.left()).abs() <= 1.0 && (card.right() - ref_card.right()).abs() <= 1.0,
            "checklist card rect {card:?} misaligned with reference card {ref_card:?}"
        );
    }

    // 4. Spelled-out checklist summary (no abbreviated `warn` or `viol` tokens).
    let mut painted_texts = Vec::new();
    for cs in drv.clipped_shapes() {
        collect_shape_texts(&cs.shape, &mut painted_texts);
    }
    let summary_text = painted_texts
        .iter()
        .filter(|(r, _)| r.left() >= hdr_rect.left() && r.top() > hdr_rect.bottom())
        .map(|(_, t)| t.as_str())
        .find(|t| t.contains("info") && t.contains('·'))
        .ok_or("missing spelled-out checklist summary line in Interpret panel")?;
    assert!(
        (summary_text.contains("warning") || summary_text.contains("warnings"))
            && (summary_text.contains("violation") || summary_text.contains("violations")),
        "expected spelled-out warnings/violations in summary, got `{summary_text}`"
    );
    assert!(!summary_text.contains(" warn") || summary_text.contains("warning"), "abbreviated `warn` leaked in `{summary_text}`");
    assert!(!summary_text.contains(" viol") || summary_text.contains("violation"), "abbreviated `viol` leaked in `{summary_text}`");

    // 5. AccessKit + `ui_inspect` §9.1 verification on Assumptions tab (`I9.2`, `I9.3`).
    assert_interpret_accesskit_and_ui_inspect(&drv)?;

    // 6. Full parity + AccessKit sanity on Assumptions and Methods tabs.
    assert_clean_parity(&drv, "interpret_assumptions_4pl")?;
    drv.click_widget_id("inspector.results.tab.methods")?;
    let scope_m = drv.frame_meta().find_by_widget_id("inspector.methods.scope.methods").ok_or("missing methods scope")?;
    let fmt_md = drv.frame_meta().find_by_widget_id("inspector.methods.fmt.markdown").ok_or("missing methods fmt md")?;
    assert_eq!(scope_m.role, "radio", "Methods scope toggle must use segmented_control");
    assert_eq!(fmt_md.role, "radio", "Methods format toggle must use segmented_control");
    assert_clean_parity(&drv, "interpret_methods_4pl")?;

    if let Ok(out_dir) = std::env::var("CURVEBOOK_INTERPRET_SHOT_DIR") {
        let dir = std::path::PathBuf::from(out_dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut shot_app = build_interpret_hougaard_result_app()?;
        shot_app.set_theme_mode(UiThemeMode::Light);
        let spec = RenderTargetSpec { width_px: 2880, height_px: 1800, dpi: 192 };
        let (png, _, _) = shot_app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("interpret-panel-4pl-light.png"), png).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[test]
fn interpret_panel_producer_provenance_uncertainty_f211_separation_and_recalc() -> TestRes {
    let mut doc = ProjectDocument::new("Provenance Inspector").map_err(|e| e.to_string())?;
    let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::default(), 2, 4).map_err(|e| e.to_string())?;
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        col.data_sets[1].cells[r][0] = Cell::number((r + 5) as f64);
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("col-p"), "Groups", TableArchetype::Column(col)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    exec(&mut app, "stats.run", json!({ "sheet_id": "t-leg", "source_sheet_id": "col-p", "kind": "unpaired_t", "selected_data_sets": [0, 1] }))?;
    let mut doc2 = app.document().clone();
    // Simulate a legacy result with missing producer_revision.
    if let Some(rs) = doc2.result_sheet_mut(&SheetId::new("t-leg")) {
        rs.producer_revision = None;
    }
    app = UiApp::from_session(Session::from_document(doc2));
    exec(&mut app, "sheet.select", json!({ "sheet_id": "t-leg" }))?;
    let doc_snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc_snap, &SheetId::new("t-leg"));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut drv = make_shell_driver_with_state(
        ShellTestState::new(app).with_commit_all().with_merge_passes(),
        ViewportMetrics::new(1440.0, 2400.0, 1.0),
        tokens,
    );
    drv.run_settled();

    let rev = drv.frame_meta().find_by_widget_id("inspector.results.producer_revision").ok_or("missing producer_revision")?;
    assert!(rev.label.contains("Unknown build"), "expected unknown build label, got `{}`", rev.label);
    let unc = drv.frame_meta().find_by_widget_id("inspector.results.producer_uncertainty").ok_or("missing producer_uncertainty")?;
    assert!(unc.label.contains("cannot confirm"), "expected uncertainty explanation, got `{}`", unc.label);
    let adv = drv.frame_meta().find_by_widget_id("inspector.results.provenance_advisory.0").ok_or("missing provenance advisory")?;
    assert!(
        adv.label.contains("Historical calculation notice") && adv.label.contains("Uncertain") && !adv.label.contains("CALC-LEGACY-"),
        "got `{}`",
        adv.label
    );
    let sep = drv.frame_meta().find_by_widget_id("inspector.results.rendering_separation_note").ok_or("missing live-rendering separation note")?;
    assert!(
        sep.label.contains("live-rendering") && !sep.label.contains("F2.11"),
        "expected plain live-rendering separation note, got `{}`",
        sep.label
    );
    let rev_btn = drv.frame_meta().find_by_widget_id("inspector.results.review_settings").ok_or("missing review settings button")?;
    assert!(rev_btn.enabled, "active notice must offer Review settings primary action");
    let recalc_btn = drv.frame_meta().find_by_widget_id("inspector.results.recalculate").ok_or("missing recalculate button")?;
    assert!(recalc_btn.enabled, "eligible non-frozen result must enable explicit recalculation");
    Ok(())
}
