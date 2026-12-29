//! Untouched-dialog invariance guards for Page Layout Composer (modal & Trailing Studio inspector).
//!
//! Includes CB-2064 regression coverage (Page Layout preserving `shared_legend`, `protrusion_grid`,
//! gutters, margins, orientation, custom sizes/units, panels, labels, and background).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::{
    DetRng, NUMERIC_TEST_LOCALES, assert_zero_failures, check_json_identical, check_no_intent_error, click_modal_action, make_guard_driver,
    seed_test_image_asset, set_app_locale,
};
use crate::prelude::*;
use curvebook_doc::{
    CropInsetsPt, EmbeddedTableStyle, FigureStyleProfile, GridPanelPlacement, ImageBorderSpec, PageOrientation, PanelBadgeStyle, PhysicalUnit,
    ProtrusionGridSpec, Protrusions, SharedLegendPosition, SharedLegendSpec,
};

fn build_layout_seed_app() -> (UiApp, SheetId, SheetId, String) {
    let mut doc = ProjectDocument::new("Untouched Page Layout Guard").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 5).unwrap();
    xy.x_title = String::from("Time (min)");
    xy.data_sets[0].title = String::from("Vehicle");
    xy.data_sets[1].title = String::from("Drug");
    for r in 0..5 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(10.0 + (r as f64) * 2.5);
        xy.data_sets[1].cells[r][0] = Cell::number(18.0 + (r as f64) * 4.0);
    }
    doc.add_data_sheet(DataSheet::new("ds-xy", "Assay", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut g1 = GraphSheet::new_uninitialized_for_data("g-1", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    g1.initialized = true;
    g1.title = String::from("Panel A Curve");
    let mut g2 = g1.clone();
    g2.id = SheetId::new("g-2");
    g2.title = String::from("Panel B Curve");
    doc.add_graph_sheet(g1).unwrap();
    doc.add_graph_sheet(g2).unwrap();

    let asset_id = seed_test_image_asset(&mut doc);
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    (app, SheetId::new("g-1"), SheetId::new("g-2"), asset_id)
}

/// Generate a rich CB-2064 regression `LayoutSpec` plus deterministic seeded non-default variants.
fn generate_non_default_layout_specs(g1: &SheetId, g2: &SheetId, asset_id: &str) -> Vec<(String, LayoutSpec)> {
    let mut cases = Vec::new();

    // Case 0: Explicit CB-2064 regression fixture with non-default shared_legend, protrusion_grid,
    // grid_template, custom gutters, background, linked grid labels, and mixed items.
    let cb2064 = LayoutSpec {
        width: 210.0,
        height: 148.0,
        unit: PhysicalUnit::Millimeters,
        orientation: PageOrientation::Landscape,
        grid_template: Some((2, 2)),
        row_gutter_pt: 18.5,
        col_gutter_pt: 22.0,
        align_plot_origins: false,
        panel_badges: PanelBadgeStyle::LowerCaseLetters,
        background_fill: Some(Rgba8::rgb(252, 249, 240)),
        items: vec![
            LayoutItem::LiveGraph {
                id: String::from("panel-a"),
                graph_sheet_id: g1.clone(),
                bounds_pt: RectPt::new(24.0, 28.0, 240.0, 165.0),
                scale_percent: 87.5,
                badge_override: Some(String::from("I")),
            },
            LayoutItem::LiveGraph {
                id: String::from("panel-b"),
                graph_sheet_id: g2.clone(),
                bounds_pt: RectPt::new(292.0, 28.0, 240.0, 165.0),
                scale_percent: 92.0,
                badge_override: None,
            },
            LayoutItem::LiveTable {
                id: String::from("tbl-1"),
                source_sheet_id: SheetId::new("ds-xy"),
                tab_id: None,
                bounds_pt: RectPt::new(24.0, 214.0, 220.0, 110.0),
                selected_rows: Some(vec![0, 1, 2]),
                selected_cols: Some(vec![0, 1]),
                style: EmbeddedTableStyle {
                    show_column_titles: true,
                    show_row_titles: false,
                    transpose: true,
                    font_size_pt: 8.5,
                    bold_headers: false,
                    outer_border_width_pt: 1.25,
                    gridline_width_pt: 0.4,
                    fill_color: Some(Rgba8::rgb(248, 250, 252)),
                    border_color: Rgba8::rgb(51, 65, 85),
                },
            },
            LayoutItem::TextCallout {
                id: String::from("note-1"),
                markdown: String::from("**Figure 1.** Saved layout caption."),
                bounds_pt: RectPt::new(292.0, 214.0, 230.0, 44.0),
                font_size_pt: 10.5,
            },
            LayoutItem::EmbeddedImage {
                id: String::from("img-1"),
                asset_id: asset_id.to_owned(),
                bounds_pt: RectPt::new(292.0, 270.0, 96.0, 72.0),
                rotation_deg: 15.0,
                lock_aspect_ratio: false,
                crop: CropInsetsPt { left_pt: 2.0, right_pt: 3.5, top_pt: 1.5, bottom_pt: 4.0 },
                border: Some(ImageBorderSpec { width_pt: 1.25, color: Rgba8::rgb(30, 64, 175), dash: LineDashStyle::Dashed }),
                badge_override: Some(String::from("Img")),
            },
        ],
        style_profile: FigureStyleProfile::UnifiedV1,
        share_linked_grid_labels: true,
        row_labels: vec![String::from("Control"), String::from("Treated")],
        col_labels: vec![String::from("Day 1"), String::from("Day 7")],
        keep_own_axis_label_panel_ids: vec![String::from("panel-b")],
        protrusion_grid: ProtrusionGridSpec {
            enabled: true,
            col_gap_pt: Some(16.5),
            row_gap_pt: Some(14.25),
            page_margins_pt: Protrusions::new(20.0, 18.0, 24.0, 16.0),
            default_tell_width: false,
            default_tell_height: true,
            tight_fit: true,
            placements: vec![
                GridPanelPlacement::new("panel-a", 0, 0).with_span(1, 2).with_tell(true, false),
                GridPanelPlacement::new("panel-b", 1, 0).with_tell(false, true),
            ],
        },
        shared_legend: SharedLegendSpec {
            enabled: true,
            merge: false,
            unique: false,
            position: SharedLegendPosition::Bottom,
            explicit_position_pt: None,
            bordered: true,
            title: Some(String::from("Treatment Arms")),
            max_cols: Some(3),
            tell_size: false,
        },
    };
    cases.push((String::from("cb2064_shared_legend_and_protrusion_grid"), cb2064));

    // Seeded non-default combinations covering freeform vs grid, every unit/orientation,
    // explicit legend position, transparent vs tinted background, LegacyV1 vs UnifiedV1, etc.
    let mut rng = DetRng::new(0xC0DE_2064_0001);
    let units = [PhysicalUnit::Millimeters, PhysicalUnit::Centimeters, PhysicalUnit::Inches, PhysicalUnit::Points];
    let badges = [PanelBadgeStyle::UpperCaseLetters, PanelBadgeStyle::LowerCaseLetters, PanelBadgeStyle::None];
    let leg_positions = [
        SharedLegendPosition::Right,
        SharedLegendPosition::Bottom,
        SharedLegendPosition::Top,
        SharedLegendPosition::Left,
        SharedLegendPosition::Explicit,
    ];
    let grids: [Option<(u8, u8)>; 5] = [None, Some((1, 1)), Some((2, 3)), Some((3, 1)), Some((1, 2))];

    for idx in 0..6 {
        let unit = units[idx % units.len()];
        let orientation = if idx % 2 == 0 { PageOrientation::Portrait } else { PageOrientation::Landscape };
        let (width, height) = match unit {
            PhysicalUnit::Millimeters => (rng.range_f64(95.0, 240.0, 1), rng.range_f64(90.0, 280.0, 1)),
            PhysicalUnit::Centimeters => (rng.range_f64(10.5, 24.5, 2), rng.range_f64(11.0, 27.5, 2)),
            PhysicalUnit::Inches => (rng.range_f64(4.25, 9.75, 2), rng.range_f64(5.5, 11.25, 2)),
            PhysicalUnit::Points => (rng.range_f64(320.0, 680.0, 1), rng.range_f64(280.0, 740.0, 1)),
        };
        let grid_template = grids[idx % grids.len()];
        let leg_pos = leg_positions[idx % leg_positions.len()];
        let explicit_pos = (leg_pos == SharedLegendPosition::Explicit).then(|| (rng.range_f64(120.0, 260.0, 2), rng.range_f64(20.0, 90.0, 2)));
        let prot_enabled = idx % 2 == 1;
        let bg = if idx % 3 == 0 { None } else { Some(Rgba8::rgb(235 + (idx as u8) * 3, 240, 245)) };
        let spec = LayoutSpec {
            width,
            height,
            unit,
            orientation,
            grid_template,
            row_gutter_pt: rng.range_f64(4.0, 28.0, 2),
            col_gutter_pt: rng.range_f64(5.0, 30.0, 2),
            align_plot_origins: rng.next_bool(),
            panel_badges: badges[idx % badges.len()],
            background_fill: bg,
            items: vec![
                LayoutItem::LiveGraph {
                    id: format!("lg-a-{idx}"),
                    graph_sheet_id: g1.clone(),
                    bounds_pt: RectPt::new(18.5, 22.25, 160.0, 120.0),
                    scale_percent: rng.range_f64(65.0, 135.0, 1),
                    badge_override: if idx % 2 == 0 { Some(format!("P{idx}")) } else { None },
                },
                LayoutItem::LiveGraph {
                    id: format!("lg-b-{idx}"),
                    graph_sheet_id: g2.clone(),
                    bounds_pt: RectPt::new(190.0, 22.25, 160.0, 120.0),
                    scale_percent: rng.range_f64(70.0, 125.0, 1),
                    badge_override: None,
                },
            ],
            style_profile: if idx % 2 == 0 { FigureStyleProfile::UnifiedV1 } else { FigureStyleProfile::LegacyV1 },
            share_linked_grid_labels: rng.next_bool(),
            row_labels: if idx % 2 == 0 { vec![format!("Row {idx}")] } else { Vec::new() },
            col_labels: if idx % 2 == 1 { vec![format!("Col {idx}A"), format!("Col {idx}B")] } else { Vec::new() },
            keep_own_axis_label_panel_ids: if idx % 3 == 1 { vec![format!("lg-a-{idx}")] } else { Vec::new() },
            protrusion_grid: ProtrusionGridSpec {
                enabled: prot_enabled,
                col_gap_pt: prot_enabled.then(|| rng.range_f64(6.0, 24.0, 2)),
                row_gap_pt: prot_enabled.then(|| rng.range_f64(6.0, 24.0, 2)),
                page_margins_pt: Protrusions::new(
                    rng.range_f64(8.0, 26.0, 1),
                    rng.range_f64(8.0, 26.0, 1),
                    rng.range_f64(10.0, 28.0, 1),
                    rng.range_f64(10.0, 28.0, 1),
                ),
                default_tell_width: rng.next_bool(),
                default_tell_height: rng.next_bool(),
                tight_fit: idx % 3 == 2,
                placements: if prot_enabled { vec![GridPanelPlacement::new(format!("lg-a-{idx}"), 0, 0).with_tell(true, false)] } else { Vec::new() },
            },
            shared_legend: SharedLegendSpec {
                enabled: idx != 4,
                merge: rng.next_bool(),
                unique: rng.next_bool(),
                position: leg_pos,
                explicit_position_pt: explicit_pos,
                bordered: rng.next_bool(),
                title: (idx % 2 == 0).then(|| format!("Series Key {idx}")),
                max_cols: (idx % 2 == 1).then_some(2),
                tell_size: rng.next_bool(),
            },
        };
        cases.push((format!("seeded_{idx}_{unit:?}_{orientation:?}"), spec));
    }

    cases
}

/// Apply `spec` via public JSON engine commands (`layout.create` + `layout.setSpec`) for old-commit portability.
fn create_layout_via_json_commands(app: &mut UiApp, lid: &str, title: &str, spec: &LayoutSpec) -> Result<(), String> {
    let _ = exec(app, "layout.create", json!({ "sheet_id": lid, "title": title }))?;
    let _ = exec(app, "layout.setSpec", json!({ "sheet_id": lid, "spec": serde_json::to_value(spec).unwrap() }))?;
    select_sheet_app_synced(app, lid)?;
    Ok(())
}

#[test]
fn page_layout_composer_modal_preserves_legend_grid_and_all_non_default_settings() {
    let (base_app, g1, g2, asset_id) = build_layout_seed_app();
    let cases = generate_non_default_layout_specs(&g1, &g2, &asset_id);
    let mut failures = Vec::new();

    for (case_idx, (case_name, spec)) in cases.iter().enumerate() {
        let locales: &[&str] = if case_idx < 2 { &NUMERIC_TEST_LOCALES } else { &["en"] };
        for &locale in locales {
            let lid = format!("lyt-{case_idx}-{locale}");
            let mut app = base_app.clone();
            set_app_locale(&mut app, locale);
            if let Err(e) = create_layout_via_json_commands(&mut app, &lid, "Saved Layout", spec) {
                failures.push(format!("page_layout[{case_name}][{locale}] setup: {e}"));
                continue;
            }
            let sid = SheetId::new(&lid);
            let before = serde_json::to_value(&app.document().layout_sheet(&sid).unwrap().spec).unwrap();

            // 1. Open PageLayoutComposer modal and confirm OK without editing.
            {
                let mut ok_app = app.clone();
                let doc_snap = ok_app.document().clone();
                assert!(ok_app.canvas_dialogs.open_page_layout_composer(&doc_snap, &sid), "open_page_layout_composer failed for {case_name}");
                ok_app.sync_views();
                let mut driver = make_guard_driver(ok_app);
                driver.run_settled();
                let lbl = format!("PageLayoutComposer OK [{case_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.ok", &lbl) {
                    failures.push(e);
                } else {
                    if !matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None) {
                        failures.push(format!("{lbl}: modal remained open after clicking OK"));
                    }
                    let after = serde_json::to_value(&driver.state().app.document().layout_sheet(&sid).unwrap().spec).unwrap();
                    if let Err(e) = check_json_identical(&lbl, &before, &after) {
                        failures.push(e);
                    }
                }
            }

            // 2. Open PageLayoutComposer modal and Cancel without editing.
            {
                let mut cancel_app = app.clone();
                let doc_snap = cancel_app.document().clone();
                assert!(cancel_app.canvas_dialogs.open_page_layout_composer(&doc_snap, &sid));
                cancel_app.sync_views();
                let mut driver = make_guard_driver(cancel_app);
                driver.run_settled();
                let lbl = format!("PageLayoutComposer Cancel [{case_name}][{locale}]");
                if let Err(e) = click_modal_action(&mut driver, "modal.cancel", &lbl) {
                    failures.push(e);
                } else {
                    let after = serde_json::to_value(&driver.state().app.document().layout_sheet(&sid).unwrap().spec).unwrap();
                    if let Err(e) = check_json_identical(&lbl, &before, &after) {
                        failures.push(e);
                    }
                }
            }
        }
    }

    assert_zero_failures("page_layout_composer_modal", &failures);
}

#[test]
fn page_layout_trailing_studio_inspector_visiting_all_sections_preserves_spec() {
    let (base_app, g1, g2, asset_id) = build_layout_seed_app();
    let cases = generate_non_default_layout_specs(&g1, &g2, &asset_id);
    let mut failures = Vec::new();

    // Test the rich CB-2064 case + 2 seeded cases across both locales in the docked Trailing Studio composer.
    for (case_idx, (case_name, spec)) in cases.iter().take(3).enumerate() {
        for &locale in &NUMERIC_TEST_LOCALES {
            let lid = format!("lyt-studio-{case_idx}-{locale}");
            let mut app = base_app.clone();
            set_app_locale(&mut app, locale);
            if let Err(e) = create_layout_via_json_commands(&mut app, &lid, "Studio Layout", spec) {
                failures.push(format!("page_layout_studio[{case_name}][{locale}] setup: {e}"));
                continue;
            }
            let sid = SheetId::new(&lid);
            let before = serde_json::to_value(&app.document().layout_sheet(&sid).unwrap().spec).unwrap();
            let undo_before = app.session().undo_depth();

            if let Err(e) = ui_cmd(&mut app, "ui.layout.composer.open", json!({ "sheet_id": lid })) {
                failures.push(format!("page_layout_studio[{case_name}][{locale}] open: {e}"));
                continue;
            }
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.run_settled();

            // Visit every collapsible section (Page, Arrange, Insert) by toggling open & rendering frames.
            for section_wid in ["inspector.layout.section.page", "inspector.layout.section.arrange", "inspector.layout.section.insert"] {
                if scroll_inspector_to(&mut driver, section_wid).is_ok() {
                    let _ = driver.click_widget_id(section_wid);
                    driver.run_settled();
                    // Toggle back so we visit both collapsed & expanded states cleanly.
                    if scroll_inspector_to(&mut driver, section_wid).is_ok() {
                        let _ = driver.click_widget_id(section_wid);
                        driver.run_settled();
                    }
                }
            }

            let lbl = format!("PageLayoutTrailingStudio [{case_name}][{locale}]");
            if let Err(e) = check_no_intent_error(&driver, &lbl) {
                failures.push(e);
            }
            let after = serde_json::to_value(&driver.state().app.document().layout_sheet(&sid).unwrap().spec).unwrap();
            if let Err(e) = check_json_identical(&lbl, &before, &after) {
                failures.push(e);
            }
            let undo_after = driver.state().app.session().undo_depth();
            if undo_after != undo_before {
                failures.push(format!("{lbl}: undo_depth grew from {undo_before} to {undo_after} without edits"));
            }
        }
    }

    assert_zero_failures("page_layout_trailing_studio", &failures);
}

#[test]
fn page_layout_panel_bounds_focus_blur_preserves_out_of_range_dims() {
    let (base_app, g1, _, _) = build_layout_seed_app();
    let mut failures = Vec::new();

    for (case_name, w_pt, h_pt) in [("sub_24pt", 18.0_f64, 16.0_f64), ("over_2000pt", 2400.0_f64, 2100.0_f64)] {
        let mut app = base_app.clone();
        let lid = format!("lyt-bounds-{case_name}");
        let mut spec = LayoutSpec::default();
        spec.protrusion_grid.enabled = false;
        spec.items.push(LayoutItem::LiveGraph {
            id: String::from("panel-small"),
            graph_sheet_id: g1.clone(),
            bounds_pt: RectPt::new(12.0, 12.0, w_pt, h_pt),
            scale_percent: 100.0,
            badge_override: None,
        });
        create_layout_via_json_commands(&mut app, &lid, "Out-of-range Panel", &spec).unwrap();
        let sid = SheetId::new(&lid);
        ui_cmd(&mut app, "ui.layout.composer.open", json!({ "sheet_id": lid })).unwrap();
        app.egui_views.canvas_view.selected_panel_index = Some(0);
        app.sync_views();

        let before = serde_json::to_value(&app.document().layout_sheet(&sid).unwrap().spec).unwrap();
        let undo_before = app.session().undo_depth();
        let mut driver = make_guard_driver(app);
        driver.run_settled();

        // Focus W without typing -> blur onto H -> blur onto section header
        scroll_inspector_to(&mut driver, "inspector.layout.panel.width_pt").unwrap();
        driver.click_widget_id("inspector.layout.panel.width_pt").unwrap();
        driver.run_settled();
        scroll_inspector_to(&mut driver, "inspector.layout.panel.height_pt").unwrap();
        driver.click_widget_id("inspector.layout.panel.height_pt").unwrap();
        driver.run_settled();
        scroll_inspector_to(&mut driver, "inspector.layout.section.page").unwrap();
        driver.click_widget_id("inspector.layout.section.page").unwrap();
        driver.run_settled();

        let after = serde_json::to_value(&driver.state().app.document().layout_sheet(&sid).unwrap().spec).unwrap();
        if let Err(e) = check_json_identical(case_name, &before, &after) {
            failures.push(e);
        }
        let undo_after = driver.state().app.session().undo_depth();
        if undo_after != undo_before {
            failures.push(format!("{case_name}: undo_depth grew {undo_before} -> {undo_after} on unedited W/H focus+blur"));
        }
    }

    assert_zero_failures("page_layout_panel_bounds_focus_blur", &failures);
}

#[test]
fn page_layout_journal_preset_checks_width_and_height_and_shared_legend_retains_flags() {
    let (base_app, g1, g2, _) = build_layout_seed_app();
    let mut failures = Vec::new();

    // 1. Journal Presets must check BOTH width and height
    for (case_name, w, h, expected_label) in [
        ("custom_85x200", 85.0_f64, 200.0_f64, "Custom"),
        ("custom_114x200", 114.0_f64, 200.0_f64, "Custom"),
        ("custom_174x200", 174.0_f64, 200.0_f64, "Custom"),
        ("exact_85x85", 85.0_f64, 85.0_f64, "85 mm"),
        ("exact_114x90", 114.0_f64, 90.0_f64, "114 mm"),
        ("exact_174x120", 174.0_f64, 120.0_f64, "174 mm"),
    ] {
        let mut app = base_app.clone();
        let lid = format!("lyt-preset-{case_name}");
        let spec = LayoutSpec { unit: PhysicalUnit::Millimeters, width: w, height: h, ..LayoutSpec::default() };
        create_layout_via_json_commands(&mut app, &lid, "Preset Check", &spec).unwrap();
        ui_cmd(&mut app, "ui.layout.composer.open", json!({ "sheet_id": lid })).unwrap();
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        scroll_inspector_to(&mut driver, "inspector.layout.preset").unwrap();
        let val = driver
            .frame_meta()
            .find_by_widget_id("inspector.layout.preset")
            .and_then(|e| e.value.as_ref())
            .and_then(Value::as_str)
            .map(str::to_owned);
        if val.as_deref() != Some(expected_label) {
            failures.push(format!("{case_name}: expected preset label `{expected_label}`, got `{val:?}`"));
        }
    }

    // 2. Shared Legend toggle off -> on retains merge=false & unique=false
    {
        let mut app = base_app;
        let lid = String::from("lyt-sl-tog");
        let mut spec = LayoutSpec::default();
        spec.items.push(LayoutItem::LiveGraph {
            id: String::from("p1"),
            graph_sheet_id: g1,
            bounds_pt: RectPt::new(20.0, 20.0, 140.0, 100.0),
            scale_percent: 100.0,
            badge_override: None,
        });
        spec.items.push(LayoutItem::LiveGraph {
            id: String::from("p2"),
            graph_sheet_id: g2,
            bounds_pt: RectPt::new(180.0, 20.0, 140.0, 100.0),
            scale_percent: 100.0,
            badge_override: None,
        });
        spec.shared_legend = SharedLegendSpec { enabled: true, merge: false, unique: false, ..SharedLegendSpec::default() };
        create_layout_via_json_commands(&mut app, &lid, "Shared Legend Toggle", &spec).unwrap();
        let sid = SheetId::new(&lid);
        ui_cmd(&mut app, "ui.layout.composer.open", json!({ "sheet_id": lid })).unwrap();
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();

        for _ in 0..2 {
            scroll_inspector_to(&mut driver, "inspector.layout.shared_legend.enabled").unwrap();
            driver.click_widget_id("inspector.layout.shared_legend.enabled").unwrap();
            driver.run_settled();
        }
        let sl = &driver.state().app.document().layout_sheet(&sid).unwrap().spec.shared_legend;
        if !(sl.enabled && !sl.merge && !sl.unique) {
            failures.push(format!(
                "shared_legend toggle-back: expected enabled=true, merge=false, unique=false; got enabled={}, merge={}, unique={}",
                sl.enabled, sl.merge, sl.unique
            ));
        }
    }

    assert_zero_failures("page_layout_presets_and_shared_legend", &failures);
}
