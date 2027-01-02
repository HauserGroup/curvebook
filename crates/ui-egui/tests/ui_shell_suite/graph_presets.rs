//! Desktop-picker vs headless `graph.setKind` preset parity, single-undo atomicity, and rejection tests (`R16.20`).
#![forbid(unsafe_code)]

use crate::prelude::*;
use curvebook_doc::{GroupedArrangement, HistogramDisplayStyle};
use curvebook_ui_egui::control_io::host_routing::commit_active_modal_dialog;

fn assert_r16_20_rejection_atomicity(app: &mut UiApp, headless: &mut Session) -> TestRes {
    let xy_id = SheetId::from("g-xy");
    let grp_id = SheetId::from("g-grp");
    let ui_xy_before = app.document().graph_sheet(&xy_id).ok_or("missing g-xy")?.spec.clone();
    let ui_grp_before = app.document().graph_sheet(&grp_id).ok_or("missing g-grp")?.spec.clone();
    let ui_undo_before = app.session().undo_depth();
    let hl_undo_before = headless.undo_depth();

    for bad_params in [
        json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "parts.waffle" }),
        json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "grouped_arrangement": "stacked" }),
        json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.stacked", "error_bar_metric": "sd" }),
        json!({ "sheet_id": "g-xy", "kind": "diagnostic", "option_id": "diag.volcano", "histogram_display_style": "bars" }),
    ] {
        let ui_err = app.execute_command("graph.setKind", bad_params.clone()).err().ok_or("expected desktop rejection")?;
        let hl_err = headless.execute("graph.setKind", bad_params).err().ok_or("expected headless rejection")?;
        assert_eq!(ui_err.code, ErrorCode::BadInput);
        assert_eq!(hl_err.code, ErrorCode::BadInput);
    }

    assert_eq!(app.document().graph_sheet(&xy_id).ok_or("missing g-xy")?.spec, ui_xy_before);
    assert_eq!(app.document().graph_sheet(&grp_id).ok_or("missing g-grp")?.spec, ui_grp_before);
    assert_eq!(headless.document().graph_sheet(&xy_id).ok_or("missing g-xy")?.spec, ui_xy_before);
    assert_eq!(headless.document().graph_sheet(&grp_id).ok_or("missing g-grp")?.spec, ui_grp_before);
    assert_eq!(app.session().undo_depth(), ui_undo_before);
    assert_eq!(headless.undo_depth(), hl_undo_before);
    Ok(())
}

#[test]
fn r16_20_desktop_picker_and_headless_set_kind_parity_undo_and_rejection() -> TestRes {
    fn seed_pair() -> Result<(UiApp, Session), String> {
        let mut sess = Session::new();
        for (cmd, params) in [
            ("sheet.createData", json!({ "sheet_id": "ds-xy", "title": "XY", "kind": "xy", "cols": 2, "rows": 4, "replicates": 2 })),
            ("sheet.createData", json!({ "sheet_id": "ds-grp", "title": "Grouped", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 3 })),
            ("sheet.createData", json!({ "sheet_id": "ds-col", "title": "Column", "kind": "column", "cols": 2, "rows": 5 })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "ds-xy", "kind": "xy" })),
            ("graph.create", json!({ "sheet_id": "g-grp", "data_sheet_id": "ds-grp", "kind": "grouped" })),
            ("graph.create", json!({ "sheet_id": "g-hist", "data_sheet_id": "ds-col", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g-diag", "data_sheet_id": "ds-grp", "kind": "grouped" })),
        ] {
            sess.execute(cmd, params).map_err(|e| e.to_string())?;
        }
        let app = UiApp::from_session(Session::from_document(sess.document().clone()));
        let headless = Session::from_document(sess.document().clone());
        Ok((app, headless))
    }

    let (mut app, mut headless) = seed_pair()?;

    // Verify exact desktop-picker vs headless `graph.setKind` parity + single undo step across
    // XY, Grouped, Histogram, and Diagnostic graphs.
    let cases = [
        (
            "g-xy",
            "xy.scatter_line",
            SummaryMeasure::Mean,
            ErrorBarMetric::Sem,
            json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter_line", "error_bar_metric": "sem" }),
            GraphKind::Xy,
        ),
        (
            "g-xy",
            "xy.scatter",
            SummaryMeasure::Mean,
            ErrorBarMetric::ConfidenceInterval95,
            json!({ "sheet_id": "g-xy", "kind": "xy", "option_id": "xy.scatter", "error_bar_metric": "ci95" }),
            GraphKind::Xy,
        ),
        (
            "g-grp",
            "grouped.interleaved",
            SummaryMeasure::Median,
            ErrorBarMetric::ConfidenceInterval95,
            json!({
                "sheet_id": "g-grp",
                "kind": "grouped",
                "option_id": "grouped.interleaved",
                "summary_measure": "median",
                "error_bar_metric": "ci95"
            }),
            GraphKind::Grouped,
        ),
        (
            "g-grp",
            "grouped.stacked",
            SummaryMeasure::GeometricMean,
            ErrorBarMetric::ConfidenceInterval95,
            json!({
                "sheet_id": "g-grp",
                "kind": "grouped",
                "option_id": "grouped.stacked",
                "summary_measure": "geometric_mean"
            }),
            GraphKind::Grouped,
        ),
        (
            "g-grp",
            "grouped.superimposed",
            SummaryMeasure::Mean,
            ErrorBarMetric::Range,
            json!({
                "sheet_id": "g-grp",
                "kind": "grouped",
                "option_id": "grouped.superimposed",
                "summary_measure": "mean",
                "error_bar_metric": "range"
            }),
            GraphKind::Grouped,
        ),
        (
            "g-hist",
            "hist.bars",
            SummaryMeasure::Mean,
            ErrorBarMetric::Sd,
            json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.bars" }),
            GraphKind::Histogram,
        ),
        (
            "g-hist",
            "hist.cumulative",
            SummaryMeasure::Mean,
            ErrorBarMetric::Sd,
            json!({ "sheet_id": "g-hist", "kind": "histogram", "option_id": "hist.cumulative" }),
            GraphKind::Histogram,
        ),
        (
            "g-diag",
            "diag.forest",
            SummaryMeasure::Mean,
            ErrorBarMetric::Sd,
            json!({ "sheet_id": "g-diag", "kind": "diagnostic", "option_id": "diag.forest" }),
            GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot),
        ),
        (
            "g-xy",
            "diag.volcano",
            SummaryMeasure::Mean,
            ErrorBarMetric::Sd,
            json!({ "sheet_id": "g-xy", "kind": "diagnostic", "option_id": "diag.volcano" }),
            GraphKind::Diagnostic(DiagnosticPlotKind::Volcano),
        ),
    ];

    for (gid_str, option_id, summary, eb, headless_params, expected_kind) in cases {
        let gid = SheetId::try_new(gid_str).map_err(|e| e.to_string())?;
        let spec_before = app.document().graph_sheet(&gid).ok_or("missing desktop graph")?.spec.clone();
        assert_eq!(headless.document().graph_sheet(&gid).ok_or("missing headless graph")?.spec, spec_before);
        let ui_undo_before = app.session().undo_depth();
        let hl_undo_before = headless.undo_depth();

        // Open desktop Change Graph Type modal, configure preset, verify single intent, and commit via host route.
        let _ = gui(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.changeGraphType.open", "params": { "sheet_id": gid_str } }))?;
        app.canvas_dialogs.change_graph_type.selected_option_id = option_id.to_owned();
        app.canvas_dialogs.change_graph_type.summary_measure = summary;
        app.canvas_dialogs.change_graph_type.choose_error_bar(Some(eb));

        let intents = app.canvas_dialogs.change_graph_type.commit_intents(app.document());
        assert_eq!(intents.len(), 1, "desktop picker for `{option_id}` must emit one atomic intent");
        // Keeping the type changes only what was picked; the result must still equal the headless preset.
        let same_type = app.canvas_dialogs.change_graph_type.initial_option_id.as_deref() == Some(option_id);
        let command_id = if same_type { "graph.setSeries" } else { "graph.setKind" };
        assert_eq!(intents[0].command_id, command_id, "{option_id}");

        let mut preview_spec = spec_before.clone();
        assert!(app.canvas_dialogs.change_graph_type.apply_to_spec(&mut preview_spec));

        let commit_out = commit_active_modal_dialog(&mut app)?;
        assert_eq!(commit_out.command_id.as_deref(), Some(command_id));

        // Execute headless `graph.setKind` with equivalent preset parameters.
        headless.execute("graph.setKind", headless_params).map_err(|e| e.to_string())?;

        let ui_graph = app.document().graph_sheet(&gid).ok_or("missing desktop graph after commit")?.clone();
        let hl_graph = headless.document().graph_sheet(&gid).ok_or("missing headless graph after commit")?.clone();
        assert_eq!(ui_graph.spec.kind, expected_kind, "unexpected kind for `{option_id}`");
        assert_eq!(ui_graph.spec, hl_graph.spec, "desktop vs headless GraphSpec mismatch for `{option_id}`");
        assert_eq!(ui_graph.spec, preview_spec, "desktop preview vs committed GraphSpec mismatch for `{option_id}`");
        assert!(ui_graph.initialized && hl_graph.initialized);

        if option_id == "hist.cumulative" {
            assert_eq!(ui_graph.spec.histogram.display_style, HistogramDisplayStyle::XyCurve);
            assert!(ui_graph.spec.histogram.cumulative);
        } else if option_id == "grouped.stacked" {
            assert_eq!(ui_graph.spec.grouped_arrangement, GroupedArrangement::Stacked);
            assert!(ui_graph.spec.series.iter().all(|s| s.y_error_bars.is_none()));
        }

        // One undo step on success restores exact prior GraphSpec on both desktop and headless.
        assert_eq!(app.session().undo_depth(), ui_undo_before + 1, "expected 1 desktop undo step for `{option_id}`");
        assert_eq!(headless.undo_depth(), hl_undo_before + 1, "expected 1 headless undo step for `{option_id}`");
        exec(&mut app, "edit.undo", json!({}))?;
        headless.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
        assert_eq!(app.document().graph_sheet(&gid).ok_or("missing desktop graph after undo")?.spec, spec_before);
        assert_eq!(headless.document().graph_sheet(&gid).ok_or("missing headless graph after undo")?.spec, spec_before);

        // Redo to keep states aligned for subsequent transitions.
        exec(&mut app, "edit.redo", json!({}))?;
        headless.execute("edit.redo", json!({})).map_err(|e| e.to_string())?;
        assert_eq!(app.document().graph_sheet(&gid).ok_or("missing desktop graph after redo")?.spec, ui_graph.spec);
        assert_eq!(headless.document().graph_sheet(&gid).ok_or("missing headless graph after redo")?.spec, hl_graph.spec);
    }

    // Verify rejection atomicity: invalid option_id or incompatible options leave graph & undo stack untouched.
    assert_r16_20_rejection_atomicity(&mut app, &mut headless)
}

#[test]
fn stacked_arrangement_is_offered_for_bars_only() {
    use curvebook_ui_egui::ViewportMetrics;
    let mut app = UiApp::from_session(curvebook_engine::Session::new());
    for (command, params) in [
        ("sheet.createData", json!({ "sheet_id": "t", "title": "Grouped", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 3 })),
        ("graph.create", json!({ "sheet_id": "g", "data_sheet_id": "t", "initialized": true })),
        ("sheet.select", json!({ "sheet_id": "g" })),
    ] {
        app.execute_command(command, params).unwrap();
    }
    app.egui_views.trailing_collapsed_rail = false;
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, ViewportMetrics::new(1440.0, 1200.0, 1.0));
    let stacked = |h: &crate::human_wf_common::EguiWfHarness| {
        let meta = h.driver.frame_meta().find_by_widget_id("inspector.graph.arr.Stacked").expect("arrangement button").clone();
        (meta.enabled, meta.disabled_reason)
    };
    assert_eq!(stacked(&h), (false, Some(String::from("Stacking adds values up, so it needs bars. Change the graph type to bars first."))));

    h.app_mut().execute_command("graph.setKind", json!({ "sheet_id": "g", "kind": "grouped", "option_id": "grouped.interleaved" })).unwrap();
    h.driver.run_settled();
    assert_eq!(stacked(&h), (true, None));
}

#[test]
fn bar_and_grouped_graph_type_gallery_captions_are_distinct_non_ellipsized_and_unique_thumbnails() -> TestRes {
    use curvebook_ui_egui::dialogs_canvas::{GRAPH_TYPE_OPTIONS, ThumbnailGlyphKind};
    use curvebook_ui_egui::egui_shell::icons::{IconPalette, rasterize_thumbnail};

    fn painted_texts_in(driver: &EguiHumanPathDriver<'_, ShellTestState>, rect: Rect) -> Vec<String> {
        fn walk(shape: &Shape, rect: Rect, out: &mut Vec<String>) {
            match shape {
                Shape::Text(t) => {
                    let b = t.visual_bounding_rect();
                    if rect.expand(1.5).contains(b.center()) {
                        let s = t.galley.text().trim();
                        if !s.is_empty() {
                            out.push(s.to_owned());
                        }
                    }
                }
                Shape::Vec(children) => {
                    for c in children {
                        walk(c, rect, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in driver.clipped_shapes() {
            walk(&cs.shape, rect, &mut out);
        }
        out
    }

    // 1. Verify all 5 bar/grouped SVG thumbnails rasterize to pairwise distinct pixel images.
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let pal = IconPalette::graph_thumbnail(&tokens);
    let bar_kinds = [
        ThumbnailGlyphKind::BarReplicates,
        ThumbnailGlyphKind::GroupedInterleaved,
        ThumbnailGlyphKind::StackedBar,
        ThumbnailGlyphKind::GroupedSuperimposed,
        ThumbnailGlyphKind::GroupedAlignedDot,
    ];
    let rasters: Vec<_> =
        bar_kinds.iter().map(|&k| rasterize_thumbnail(k, pal, 32, 32).map_err(|e| format!("{k:?}: {e}"))).collect::<Result<_, _>>()?;
    for i in 0..bar_kinds.len() {
        for j in (i + 1)..bar_kinds.len() {
            assert_ne!(
                rasters[i].pixels(),
                rasters[j].pixels(),
                "bar/grouped thumbnails {:?} and {:?} rendered identical pixels",
                bar_kinds[i],
                bar_kinds[j]
            );
        }
    }

    // 2. Open the Graph Type gallery popover on both Column and Grouped bar graphs and verify
    //    distinct, non-ellipsized captions, unique ThumbnailGlyphKinds, parity, and AccessKit.
    let mut sess = Session::new();
    for (cmd, params) in [
        ("sheet.createData", json!({ "sheet_id": "ds-col", "title": "Column", "kind": "column", "cols": 3, "rows": 5 })),
        ("sheet.createData", json!({ "sheet_id": "ds-grp", "title": "Grouped", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 3 })),
        ("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "ds-col", "kind": "column", "initialized": true })),
        ("graph.create", json!({ "sheet_id": "g-grp", "data_sheet_id": "ds-grp", "kind": "grouped", "initialized": true })),
        ("graph.setKind", json!({ "sheet_id": "g-col", "kind": "column", "option_id": "col.bar_replicates" })),
        ("graph.setKind", json!({ "sheet_id": "g-grp", "kind": "grouped", "option_id": "grouped.interleaved" })),
    ] {
        sess.execute(cmd, params).map_err(|e| e.to_string())?;
    }

    for (locale, sheet_id, required_cards) in [
        (
            "en",
            "g-col",
            &[
                ("col.bar_replicates", "Bar + Points"),
                ("col.before_after", "Before\u{2013}After"),
                ("col.box_whisker", "Box & Whiskers"),
                ("col.violin", "Violin Plot"),
                ("col.raincloud", "Raincloud"),
                ("col.aligned_dot", "Dot + Crossbar"),
            ][..],
        ),
        (
            "en",
            "g-grp",
            &[
                ("grouped.aligned_dot", "Dot + Crossbar"),
                ("grouped.interleaved", "Interleaved"),
                ("grouped.stacked", "Stacked"),
                ("grouped.superimposed", "Superimposed"),
            ][..],
        ),
        (
            "de",
            "g-col",
            &[("col.bar_replicates", "Balken mit Replikaten"), ("col.before_after", "Vorher\u{2013}Nachher"), ("col.box_whisker", "Box & Whiskers")]
                [..],
        ),
        (
            "de",
            "g-grp",
            &[("grouped.interleaved", "Nebeneinander"), ("grouped.stacked", "Gestapelt"), ("grouped.superimposed", "\u{00dc}berlagert")][..],
        ),
    ] {
        let tag = format!("{sheet_id}/{locale}");
        let mut app = UiApp::from_session(Session::from_document(sess.document().clone()));
        app.nav.welcome.open = false;
        app.egui_views.launcher_open = false;
        app.execute_command("sheet.select", json!({ "sheet_id": sheet_id })).map_err(|e| e.to_string())?;
        app.sync_views();

        let mut driver = ShellFixture::driver_for_locale(app, locale, 1.0, 1440.0, 900.0);
        driver.click_widget_id("toolbar.graph_type")?;
        assert!(driver.frame_meta().find_by_widget_id("popup.toolbar.graph_type").is_some(), "[{tag}] gallery popup did not open");

        let parity = driver.verify_pixel_to_hit_box_parity();
        assert!(
            parity.violations.is_empty(),
            "[{tag}] gallery popup parity violations: {:?}",
            parity.violations.iter().map(|v| (&v.check, &v.widget_id, &v.detail)).collect::<Vec<_>>()
        );

        let ak_tree = driver.accesskit_tree().ok_or("missing AccessKit tree")?;
        let ak_by_id: std::collections::BTreeMap<_, _> = ak_tree.nodes.iter().map(|(id, node)| (*id, node)).collect();

        let cards: Vec<_> = driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("toolbar.graph_type.card.")).cloned().collect();
        assert!(!cards.is_empty(), "[{tag}] expected gallery cards");

        let mut seen_captions = BTreeSet::new();
        let mut seen_thumbs = BTreeSet::new();
        for card in &cards {
            let opt_id = card.widget_id.trim_start_matches("toolbar.graph_type.card.");
            let opt = GRAPH_TYPE_OPTIONS.iter().find(|o| o.id == opt_id).ok_or_else(|| format!("unknown option `{opt_id}`"))?;
            assert!(!card.ellipsized, "[{tag}] card `{}` truncated its caption", card.widget_id);
            let caption = card
                .value
                .as_ref()
                .and_then(|v| v.get("caption"))
                .and_then(Value::as_str)
                .ok_or_else(|| format!("[{tag}] missing caption value on `{}`", card.widget_id))?;
            assert!(
                !caption.is_empty() && !caption.contains('\u{2026}') && !caption.ends_with("..."),
                "[{tag}] card `{}` caption `{caption}` is empty or ellipsized",
                card.widget_id
            );
            assert!(seen_captions.insert(caption.to_owned()), "[{tag}] duplicate gallery caption `{caption}` on `{}`", card.widget_id);
            assert!(seen_thumbs.insert(opt.thumbnail), "[{tag}] duplicate ThumbnailGlyphKind {:?} on `{}`", opt.thumbnail, card.widget_id);

            let painted = painted_texts_in(&driver, card.clipped_rect);
            assert!(painted.iter().any(|t| t == caption), "[{tag}] card `{}` expected painted caption `{caption}`, got {painted:?}", card.widget_id);
            let ak_node = ak_by_id.get(&card.accesskit_id).ok_or_else(|| format!("missing AccessKit node for {}", card.widget_id))?;
            assert_eq!(ak_node.role(), egui::accesskit::Role::Button);
            assert_eq!(ak_node.label(), Some(opt.label), "[{tag}] AccessKit label must keep full name on `{}`", card.widget_id);
        }

        for &(req_id, expected_cap) in required_cards {
            let wid = format!("toolbar.graph_type.card.{req_id}");
            let card = cards.iter().find(|c| c.widget_id == wid).ok_or_else(|| format!("[{tag}] missing required card `{wid}`"))?;
            let actual_cap = card.value.as_ref().and_then(|v| v.get("caption")).and_then(Value::as_str);
            assert_eq!(actual_cap, Some(expected_cap), "[{tag}] unexpected caption for `{wid}`");
        }
    }
    Ok(())
}

#[test]
fn graph_inspector_select_datasets_subset_and_override_resets_workflow() -> TestRes {
    use curvebook_palette::CanvasPreviewFilter;

    let (mut app, _) = seed_xy_app(&[1.0, 2.0, 3.0], &[10.0, 20.0, 30.0]);
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "d3", "title": "Three", "kind": "xy", "rows": 3, "cols": 3 }))?;
    exec(&mut app, "table.setTitles", json!({ "sheet_id": "d3", "x_title": "X", "titles": ["A", "B", "C"] }))?;
    exec(&mut app, "table.setXCells", json!({ "sheet_id": "d3", "values": [1.0, 2.0, 3.0] }))?;
    exec(
        &mut app,
        "table.setCells",
        json!({
            "sheet_id": "d3",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 },
                { "row": 1, "col": 0, "value": 2.0 },
                { "row": 2, "col": 0, "value": 3.0 },
                { "row": 0, "col": 1, "value": 4.0 },
                { "row": 1, "col": 1, "value": 5.0 },
                { "row": 2, "col": 1, "value": 6.0 },
                { "row": 0, "col": 2, "value": 7.0 },
                { "row": 1, "col": 2, "value": 8.0 },
                { "row": 2, "col": 2, "value": 9.0 }
            ]
        }),
    )?;
    exec(&mut app, "graph.create", json!({ "sheet_id": "g3", "data_sheet_id": "d3", "title": "Three Series" }))?;
    exec(
        &mut app,
        "graph.formatSelectedPoints",
        json!({
            "sheet_id": "g3",
            "overrides": [
                { "series_index": 0, "point_index": 0, "size_pt": 10.0 },
                { "series_index": 1, "point_index": 0, "size_pt": 11.0 }
            ]
        }),
    )?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "g3" }))?;
    app.nav.welcome.open = false;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.egui_views.launcher_open = false;
    app.host_draws_menu_bar = false;
    app.sync_views();
    let orig_data = app.document().data_sheet(&SheetId::new("d3")).cloned().ok_or("missing d3")?;

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    driver.run_settled();

    // Expand Advanced -> Select Datasets… and toggle subset {0, 2}.
    driver.click_widget_id("inspector.graph.data.advanced_toggle")?;
    driver.run_settled();
    driver.click_widget_id("inspector.graph.select_datasets")?;
    driver.run_settled();
    ensure(
        driver.state().views.trailing_studio.graph_inspector.subset_picker_open,
        "expected subset_picker_open=true after clicking Select Datasets…",
    )?;
    // Disabled subset buttons explain why instead of modal fallback.
    crate::helpers::scroll_inspector_to(&mut driver, "inspector.graph.subset.opacity_half")?;
    let disabled_op = driver.frame_meta().find_by_widget_id("inspector.graph.subset.opacity_half").ok_or("missing opacity_half")?;
    assert!(!disabled_op.enabled, "opacity_half must be disabled with no subset selected");
    assert_eq!(disabled_op.disabled_reason.as_deref(), Some("Select at least one dataset."));

    // Clicking a selected subset chip unpicks it cleanly.
    driver.click_widget_id("inspector.graph.subset.0")?;
    driver.run_settled();
    assert_eq!(driver.state().views.trailing_studio.graph_inspector.selected_series_subset, vec![0]);
    driver.click_widget_id("inspector.graph.subset.0")?;
    driver.run_settled();
    assert!(driver.state().views.trailing_studio.graph_inspector.selected_series_subset.is_empty(), "re-clicking selected chip must unpick it");

    driver.click_widget_id("inspector.graph.subset.0")?;
    driver.run_settled();
    driver.click_widget_id("inspector.graph.subset.2")?;
    driver.run_settled();
    assert_eq!(driver.state().views.trailing_studio.graph_inspector.selected_series_subset, vec![0, 2]);

    // Series color picker applies to selected subset {0, 2} and leaves series 1 untouched.
    let orig_c1 = driver.state().app.document().graph_sheet(&SheetId::new("g3")).ok_or("missing g3")?.spec.series[1].palette_slot;
    crate::helpers::scroll_inspector_to(&mut driver, "inspector.graph.series_color")?;
    driver.click_widget_id("inspector.graph.series_color")?;
    driver.run_settled();
    driver.click_widget_id("inspector.graph.color.black")?;
    driver.run_settled();
    {
        let g = driver.state().app.document().graph_sheet(&SheetId::new("g3")).ok_or("missing g3")?;
        let rgb_of = |s: &curvebook_doc::SeriesSpec| match &s.gdo {
            curvebook_doc::GraphicalDataObject::ScatterAndLine { marker, .. } => {
                marker.as_ref().map(|m| (m.fill_color.r, m.fill_color.g, m.fill_color.b))
            }
            _ => None,
        };
        assert_eq!(rgb_of(&g.spec.series[0]), Some((0, 0, 0)));
        assert_eq!(rgb_of(&g.spec.series[2]), Some((0, 0, 0)));
        assert_eq!(g.spec.series[1].palette_slot, orig_c1, "unselected series 1 must keep its color");
    }

    // Apply bulk subset alpha in one transaction (leaves series 1 untouched).
    crate::helpers::scroll_inspector_to(&mut driver, "inspector.graph.subset.opacity_half")?;
    driver.click_widget_id("inspector.graph.subset.opacity_half")?;
    driver.run_settled();
    let g = driver.state().app.document().graph_sheet(&SheetId::new("g3")).ok_or("missing g3")?;
    let alpha_of = |s: &curvebook_doc::SeriesSpec| match &s.gdo {
        curvebook_doc::GraphicalDataObject::ScatterAndLine { marker, .. } => marker.as_ref().map_or(255, |m| m.fill_color.a),
        _ => 255,
    };
    assert_eq!(alpha_of(&g.spec.series[0]), 128);
    assert_eq!(alpha_of(&g.spec.series[1]), 255);
    assert_eq!(alpha_of(&g.spec.series[2]), 128);

    // Scoped reset clears series 0 override while keeping series 1 override.
    crate::helpers::scroll_inspector_to(&mut driver, "inspector.graph.reset_series_overrides")?;
    driver.click_widget_id("inspector.graph.reset_series_overrides")?;
    driver.run_settled();
    let ovs = &driver.state().app.document().graph_sheet(&SheetId::new("g3")).ok_or("missing g3")?.spec.point_overrides;
    assert_eq!(ovs.len(), 1);
    assert_eq!(ovs[0].series_index, 1);

    // Preview filter toggle never mutates source data.
    driver.state_mut().app.preview_filter = CanvasPreviewFilter::GrayscalePrint;
    driver.run_settled();
    assert_eq!(driver.state().app.document().data_sheet(&SheetId::new("d3")), Some(&orig_data));
    Ok(())
}

#[test]
fn graph_inspector_exposes_box_and_full_violin_show_all_points_toggles() -> TestRes {
    use crate::studio_and_footer::click_studio_inspector;

    let (mut app, _) = seed_xy_app(&[1.0, 2.0, 3.0], &[10.0, 20.0, 30.0]);
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "c-a2", "title": "Dist", "kind": "column", "rows": 5, "cols": 2 }))?;
    exec(
        &mut app,
        "table.setCells",
        json!({
            "sheet_id": "c-a2",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 },
                { "row": 1, "col": 0, "value": 2.0 },
                { "row": 2, "col": 0, "value": 3.0 },
                { "row": 3, "col": 0, "value": 4.0 },
                { "row": 4, "col": 0, "value": 5.0 },
                { "row": 0, "col": 1, "value": 6.0 },
                { "row": 1, "col": 1, "value": 7.0 },
                { "row": 2, "col": 1, "value": 8.0 },
                { "row": 3, "col": 1, "value": 9.0 },
                { "row": 4, "col": 1, "value": 10.0 }
            ]
        }),
    )?;
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-vio-ui", "data_sheet_id": "c-a2", "option_id": "col.violin", "title": "Violin" }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "g-vio-ui" }))?;
    app.nav.welcome.open = false;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.egui_views.launcher_open = false;
    app.host_draws_menu_bar = false;
    app.sync_views();

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    driver.run_settled();
    click_studio_inspector(&mut driver, "inspector.graph.data.advanced_toggle")?;
    click_studio_inspector(&mut driver, "inspector.graph.violin_show_all_points")?;
    driver.run_settled();
    assert!(driver.state().app.document().graph_sheet(&SheetId::new("g-vio-ui")).ok_or("g-vio-ui")?.spec.series[0].violin_show_all_points);

    // Switch to box-and-whisker: new preset enables show_all_points, toggle turns it off cleanly.
    driver
        .state_mut()
        .app
        .execute_command("graph.create", json!({ "sheet_id": "g-box-ui", "data_sheet_id": "c-a2", "option_id": "col.box_whisker", "title": "Box" }))
        .map_err(|e| e.to_string())?;
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "g-box-ui" })).map_err(|e| e.to_string())?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    click_studio_inspector(&mut driver, "inspector.graph.box_show_all_points")?;
    driver.run_settled();
    assert!(matches!(
        driver.state().app.document().graph_sheet(&SheetId::new("g-box-ui")).ok_or("g-box-ui")?.spec.series[0].gdo,
        curvebook_doc::GraphicalDataObject::BoxAndWhisker { show_all_points: false, .. }
    ));
    Ok(())
}
