//! Nested table two-tier hierarchy header clarity, live biological-unit vs. technical-measurement
//! count pill caching, cross-locale (`en`/`de`) non-overlap geometry, and AccessKit `ui.inspect` tests.
#![forbid(unsafe_code)]

use crate::prelude::*;

use curvebook_ui_egui::egui_shell::data_grid::{ColumnGridEguiState, ColumnGridRenderContext, compute_nested_hierarchy_counts, render_data_grid};
use curvebook_ui_egui::egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui;
use curvebook_ui_egui::egui_shell::rasterizer::EguiScreenshotRegions;
use egui::{RawInput, ViewportId, ViewportInfo};

fn build_realistic_nested_app(locale: &str, mode: UiThemeMode) -> Result<UiApp, String> {
    let mut doc = ProjectDocument::default();
    let mut nt = NestedTable::new(2, 3, 4).map_err(|e| e.to_string())?;
    nt.row_titles = vec![String::from("Tech Rep 1"), String::from("Tech Rep 2"), String::from("Tech Rep 3"), String::from("Tech Rep 4")];
    nt.groups[0].title = String::from("Control");
    nt.groups[0].subcolumn_titles = vec![String::from("Mouse 1"), String::from("Mouse 2"), String::from("Mouse 3")];
    nt.groups[1].title = String::from("Treated");
    nt.groups[1].subcolumn_titles = vec![String::from("Mouse 4"), String::from("Mouse 5"), String::from("Mouse 6")];

    // Control / Mouse 1: 3 active replicates
    nt.groups[0].cells[0][0] = Cell::number(12.4);
    nt.groups[0].cells[1][0] = Cell::number(12.8);
    nt.groups[0].cells[2][0] = Cell::number(12.1);
    // Control / Mouse 2: 2 active + 1 excluded
    nt.groups[0].cells[0][1] = Cell::number(13.2);
    nt.groups[0].cells[1][1] = Cell::number(12.9);
    nt.groups[0].cells[2][1] = Cell { value: CellValue::Number(29.7), excluded: true };
    // Control / Mouse 3: intentionally empty (0 active -> not counted as active unit)

    // Treated / Mouse 4: 4 active replicates
    nt.groups[1].cells[0][0] = Cell::number(18.5);
    nt.groups[1].cells[1][0] = Cell::number(19.1);
    nt.groups[1].cells[2][0] = Cell::number(18.8);
    nt.groups[1].cells[3][0] = Cell::number(19.3);
    // Treated / Mouse 5: all excluded (0 active -> not counted as active unit)
    nt.groups[1].cells[0][1] = Cell { value: CellValue::Number(41.0), excluded: true };
    nt.groups[1].cells[1][1] = Cell { value: CellValue::Number(42.5), excluded: true };
    // Treated / Mouse 6: 3 active replicates
    nt.groups[1].cells[0][2] = Cell::number(17.9);
    nt.groups[1].cells[1][2] = Cell::number(18.4);
    nt.groups[1].cells[2][2] = Cell::number(18.1);

    let ds = DataSheet::new("ds-nest-hier", "Cytokine Expression (Nested)", TableArchetype::Nested(nt)).map_err(|e| e.to_string())?;
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    doc.select_in_navigator(&SheetId::from("ds-nest-hier")).map_err(|e| e.to_string())?;

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.locale = locale.to_owned();
    app.theme = UiThemeSpec::for_mode(mode);
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.sync_views();
    Ok(app)
}

fn rects_overlap_meaningfully(a: Rect, b: Rect) -> bool {
    let inter = a.intersect(b);
    inter.width() > 0.5 && inter.height() > 0.5
}

fn assert_nested_header_widgets_non_overlapping(meta: &FrameInspectMeta, ctx_label: &str) -> Result<(), String> {
    let ids = [
        "grid.nested.unit_count_pill",
        "grid.nested.hierarchy_cue",
        "grid.corner.row_num",
        "grid.row_titles.band",
        "grid.nested.tier2_label",
        "grid.col_title.0",
        "grid.col_title.1",
        "grid.subcol_title.0.0",
        "grid.subcol_title.0.1",
        "grid.subcol_title.0.2",
        "grid.subcol_title.1.0",
        "grid.subcol_title.1.1",
        "grid.subcol_title.1.2",
    ];
    let present: Vec<(&str, Rect)> =
        ids.iter().filter_map(|&wid| meta.find_by_widget_id(wid).filter(|e| e.clipped_rect.is_positive()).map(|e| (wid, e.clipped_rect))).collect();
    for i in 0..present.len() {
        for j in (i + 1)..present.len() {
            let (id_a, rect_a) = present[i];
            let (id_b, rect_b) = present[j];
            if rects_overlap_meaningfully(rect_a, rect_b) {
                return Err(format!("[{ctx_label}] overlap between `{id_a}` ({rect_a:?}) and `{id_b}` ({rect_b:?})"));
            }
        }
    }
    Ok(())
}

#[test]
fn nested_table_live_count_pill_tracks_active_units_exclusions_and_caches_by_revision() -> TestRes {
    let app = build_realistic_nested_app("en", UiThemeMode::Light)?;
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        (app, ColumnGridEguiState::default()),
        ViewportMetrics::new(1024.0, 640.0, 1.0),
        tokens,
        build_driver_font_definitions(),
        |ui, meta, (app, grid_state)| {
            let mut intents = PendingUiIntents::new();
            let t = Tokens::get(ui.ctx());
            let _ = render_data_grid(ui, app, grid_state, ColumnGridRenderContext::new(&t, false), meta, &mut intents);
            let _ = intents.commit_if_settled(app, ui.ctx().will_discard());
        },
    );

    // Steady initial frame: 4 active biological units (Mouse 1, 2, 4, 6), 12 active measurements, 3 excluded.
    let pill = driver.frame_meta().find_by_widget_id("grid.nested.unit_count_pill").ok_or("missing unit_count_pill")?.clone();
    assert_eq!(pill.role, "status");
    assert_eq!(pill.label, "n = 4 biological units across 2 groups \u{00b7} 12 technical measurements");
    assert!(!pill.ellipsized, "count pill must not ellipsize at 1024 pt");
    assert_eq!(pill.value.as_ref().and_then(|v| v.get("biological_units")), Some(&json!(4)));
    assert_eq!(pill.value.as_ref().and_then(|v| v.get("total_biological_units")), Some(&json!(6)));
    assert_eq!(pill.value.as_ref().and_then(|v| v.get("technical_measurements")), Some(&json!(12)));
    assert_eq!(pill.value.as_ref().and_then(|v| v.get("excluded_cells")), Some(&json!(3)));

    let initial_recomputes = driver.state().1.nested_counts_cache.recompute_count;
    assert_eq!(initial_recomputes, 1, "first frame must compute counts exactly once");

    // Repeated frames without mutation must reuse the revision cache with zero extra scans.
    for _ in 0..5 {
        driver.run_settled();
    }
    assert_eq!(driver.state().1.nested_counts_cache.recompute_count, 1, "steady frames must not rescan Nested cells (`pitfalls.md` #20)");

    // Add one finite observation into previously empty Mouse 3 (col=0, subcol=2, row=0) -> 5 units, 13 measurements.
    exec(
        &mut driver.state_mut().0,
        "table.setCell",
        json!({ "sheet_id": "ds-nest-hier", "row": 0, "col": 0, "subcol": 2, "value": 13.5, "excluded": false }),
    )?;
    driver.run_settled();
    let pill_after_add = driver.frame_meta().find_by_widget_id("grid.nested.unit_count_pill").ok_or("missing pill after add")?.clone();
    assert_eq!(pill_after_add.label, "n = 5 biological units across 2 groups \u{00b7} 13 technical measurements");
    assert_eq!(driver.state().1.nested_counts_cache.recompute_count, 2);

    // Exclude that sole observation in Mouse 3 -> drops back to 4 biological units and 12 measurements (4 excluded).
    exec(
        &mut driver.state_mut().0,
        "table.setCell",
        json!({ "sheet_id": "ds-nest-hier", "row": 0, "col": 0, "subcol": 2, "value": 13.5, "excluded": true }),
    )?;
    driver.run_settled();
    let pill_after_excl = driver.frame_meta().find_by_widget_id("grid.nested.unit_count_pill").ok_or("missing pill after excl")?.clone();
    assert_eq!(pill_after_excl.label, "n = 4 biological units across 2 groups \u{00b7} 12 technical measurements");
    assert_eq!(pill_after_excl.value.as_ref().and_then(|v| v.get("excluded_cells")), Some(&json!(4)));
    assert_eq!(driver.state().1.nested_counts_cache.recompute_count, 3);
    Ok(())
}

#[test]
fn nested_table_two_tier_headers_and_pill_clean_in_en_de_and_narrow_viewports() -> TestRes {
    for locale in ["en", "de"] {
        for (w, h, collapsed) in [(1280.0_f64, 800.0_f64, false), (720.0, 560.0, false), (640.0, 520.0, true)] {
            let mut app = build_realistic_nested_app(locale, UiThemeMode::Light)?;
            if collapsed {
                app.grid.row_titles_collapsed_override = Some(true);
            }
            let mut driver = make_shell_driver(app, ViewportMetrics::new(w, h, 1.0));
            driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
            driver.run_settled();

            let tag = format!("locale={locale} {w}x{h} collapsed={collapsed}");
            assert_nested_header_widgets_non_overlapping(driver.frame_meta(), &tag)?;

            let pill = driver.frame_meta().find_by_widget_id("grid.nested.unit_count_pill").ok_or_else(|| format!("[{tag}] missing pill"))?;
            let tier2 = driver.frame_meta().find_by_widget_id("grid.nested.tier2_label").ok_or_else(|| format!("[{tag}] missing tier2_label"))?;
            let row_axis = driver.frame_meta().find_by_widget_id("grid.row_titles.band").ok_or_else(|| format!("[{tag}] missing row_titles.band"))?;

            let expected_pill = if locale == "de" {
                "n = 4 biologische Einheiten in 2 Gruppen \u{00b7} 12 technische Messungen"
            } else {
                "n = 4 biological units across 2 groups \u{00b7} 12 technical measurements"
            };
            let expected_bio = if locale == "de" { "Biologische Einheit" } else { "Biological Unit" };
            let expected_tech = if locale == "de" { "Technische Replikate" } else { "Technical Replicates" };

            assert_eq!(pill.label, expected_pill, "[{tag}] unexpected pill label");
            assert!(!pill.ellipsized, "[{tag}] pill must not truncate awkwardly");
            assert_eq!(tier2.label, expected_bio, "[{tag}] unexpected tier2 corner label");
            assert!(!tier2.ellipsized, "[{tag}] tier2 corner label must not elide (should step down to compact when collapsed)");
            assert_eq!(row_axis.label, expected_tech, "[{tag}] unexpected row axis label");

            // At standard desktop width (1280x800), full parity and hierarchy cue must be spotless.
            if w >= 1200.0 && !collapsed {
                let cue =
                    driver.frame_meta().find_by_widget_id("grid.nested.hierarchy_cue").ok_or_else(|| format!("[{tag}] missing hierarchy_cue"))?;
                assert!(!cue.ellipsized, "[{tag}] hierarchy_cue must not ellipsize");
                let parity = driver.verify_pixel_to_hit_box_parity();
                assert!(parity.is_clean(), "[{tag}] parity violations: {:?}", parity.violations);
            }
        }
    }

    // German compact (1024x640): even when the trailing subcolumn clips horizontally at the scroll edge,
    // both `Control` and `Treated` must retain their `[Gruppe]` badge pill because ample visible width remains.
    {
        let app = build_realistic_nested_app("de", UiThemeMode::Light)?;
        let mut driver = make_shell_driver(app, ViewportMetrics::new(1024.0, 640.0, 1.0));
        driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
        driver.run_settled();
        assert_nested_header_widgets_non_overlapping(driver.frame_meta(), "de-1024x640-compact")?;
        fn collect_texts(shapes: &[Shape], out: &mut Vec<String>) {
            for shape in shapes {
                match shape {
                    Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    Shape::Vec(v) => collect_texts(v, out),
                    _ => {}
                }
            }
        }
        let mut painted = Vec::new();
        for cs in driver.clipped_shapes() {
            collect_texts(std::slice::from_ref(&cs.shape), &mut painted);
        }
        let gruppe_pills = painted.iter().filter(|s| s.as_str() == "Gruppe").count();
        assert_eq!(gruppe_pills, 2, "both Control and partially-clipped Treated must display the [Gruppe] pill; painted={painted:?}");
    }

    // Ultra-narrow standalone grid (260 pt wide): pill cleanly steps down to compact form without overlapping or crashing.
    for locale in ["en", "de"] {
        let app = build_realistic_nested_app(locale, UiThemeMode::Light)?;
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let driver = EguiHumanPathDriver::with_tokens_and_fonts(
            (app, ColumnGridEguiState::default()),
            ViewportMetrics::new(260.0, 420.0, 1.0),
            tokens,
            build_driver_font_definitions(),
            |ui, meta, (app, grid_state)| {
                let mut intents = PendingUiIntents::new();
                let t = Tokens::get(ui.ctx());
                let _ = render_data_grid(ui, app, grid_state, ColumnGridRenderContext::new(&t, false), meta, &mut intents);
                let _ = intents.commit_if_settled(app, ui.ctx().will_discard());
            },
        );
        assert_nested_header_widgets_non_overlapping(driver.frame_meta(), &format!("ultra-narrow-{locale}"))?;
        let pill = driver.frame_meta().find_by_widget_id("grid.nested.unit_count_pill").ok_or("missing narrow pill")?;
        assert!(!pill.ellipsized, "compact pill should fit cleanly at 260 pt for {locale}");
        assert!(driver.frame_meta().find_by_widget_id("grid.nested.hierarchy_cue").is_none(), "hierarchy_cue must hide when narrow");
    }

    Ok(())
}

fn assert_nested_accesskit_descriptions(meta: &FrameInspectMeta, ak_update: &egui::accesskit::TreeUpdate) -> Result<(), String> {
    let pill_entry = meta.find_by_widget_id("grid.nested.unit_count_pill").ok_or("missing pill meta")?;
    let (_, ak_pill) =
        ak_update.nodes.iter().find(|(id, _)| *id == pill_entry.accesskit_id).ok_or("missing AccessKit node for grid.nested.unit_count_pill")?;
    assert_eq!(ak_pill.role(), egui::accesskit::Role::Status);
    assert_eq!(ak_pill.live(), Some(egui::accesskit::Live::Polite));
    assert_eq!(ak_pill.label(), Some("n = 4 biological units across 2 groups \u{00b7} 12 technical measurements"));
    assert!(
        ak_pill.description().is_some_and(|d| d.contains("across 2 of 2 groups")),
        "count pill AccessKit description must include group count: {:?}",
        ak_pill.description()
    );

    // Verify all 4 Nested header tooltips are exposed to assistive technology via AccessKit descriptions (`I9.2`, `DP7`).
    for (wid, expected_substr) in [
        ("grid.row_titles.band", "technical replicates"),
        ("grid.nested.tier2_label", "independent biological unit"),
        ("grid.col_title.0", "Treatment group (Control) with 3 biological unit subcolumns"),
        ("grid.subcol_title.0.0", "Biological unit subcolumn (Mouse 1) in group Control"),
    ] {
        let entry = meta.find_by_widget_id(wid).ok_or_else(|| format!("missing meta for `{wid}`"))?;
        let (_, ak_node) =
            ak_update.nodes.iter().find(|(id, _)| *id == entry.accesskit_id).ok_or_else(|| format!("missing AccessKit node for `{wid}`"))?;
        assert!(
            ak_node.description().is_some_and(|d| d.contains(expected_substr)),
            "AccessKit description for `{wid}` missing `{expected_substr}`: {:?}",
            ak_node.description()
        );
    }
    Ok(())
}

#[test]
fn nested_table_accesskit_and_ui_inspect_verify_hierarchy_and_status_pill() -> TestRes {
    for locale in ["en", "de"] {
        let mut app = build_realistic_nested_app(locale, UiThemeMode::Light)?;
        let req = json!({
            "id": 1,
            "method": "ui.inspect",
            "params": { "scope": "grid", "include_bounds": true }
        });
        let resp: Value = serde_json::from_str(&app.dispatch_control_line(&req.to_string())).map_err(|e| format!("parse ui.inspect: {e}"))?;
        assert_eq!(resp.get("ok"), Some(&json!(true)), "[{locale}] ui.inspect failed: {resp}");
        let widgets = resp
            .pointer("/result/grid_cells")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("[{locale}] missing result.grid_cells array in ui.inspect: {resp}"))?;

        let find_node = |wid: &str| -> Result<&Value, String> {
            widgets
                .iter()
                .find(|w| w.get("widget_id").and_then(Value::as_str) == Some(wid))
                .ok_or_else(|| format!("[{locale}] missing `{wid}` in ui.inspect grid nodes"))
        };

        let pill = find_node("grid.nested.unit_count_pill")?;
        assert_eq!(pill.get("role").and_then(Value::as_str), Some("status"), "[{locale}] pill must expose AccessKit status role");
        let expected_pill = if locale == "de" {
            "n = 4 biologische Einheiten in 2 Gruppen \u{00b7} 12 technische Messungen"
        } else {
            "n = 4 biological units across 2 groups \u{00b7} 12 technical measurements"
        };
        assert_eq!(pill.get("label").and_then(Value::as_str), Some(expected_pill));
        assert!(pill.get("bounds").is_some(), "[{locale}] pill missing bounds");

        let tier2 = find_node("grid.nested.tier2_label")?;
        assert_eq!(tier2.get("role").and_then(Value::as_str), Some("columnheader"));
        let expected_bio = if locale == "de" { "Biologische Einheit" } else { "Biological Unit" };
        assert_eq!(tier2.get("label").and_then(Value::as_str), Some(expected_bio));

        let row_axis = find_node("grid.row_titles.band")?;
        assert_eq!(row_axis.get("role").and_then(Value::as_str), Some("columnheader"));
        let expected_tech = if locale == "de" { "Technische Replikate" } else { "Technical Replicates" };
        assert_eq!(row_axis.get("label").and_then(Value::as_str), Some(expected_tech));

        let grp0 = find_node("grid.col_title.0")?;
        assert_eq!(grp0.get("role").and_then(Value::as_str), Some("columnheader"));
        let expected_grp0 = if locale == "de" { "Gruppe: Control" } else { "Group: Control" };
        assert_eq!(grp0.get("label").and_then(Value::as_str), Some(expected_grp0));

        let sub00 = find_node("grid.subcol_title.0.0")?;
        assert_eq!(sub00.get("role").and_then(Value::as_str), Some("button"));
        let expected_sub00 = if locale == "de" { "Biologische Einheit: Mouse 1" } else { "Biological Unit: Mouse 1" };
        assert_eq!(sub00.get("label").and_then(Value::as_str), Some(expected_sub00));

        // §9.1 audit: zero unlabelled grid chrome nodes among our new widgets.
        for wid in ["grid.nested.unit_count_pill", "grid.nested.tier2_label", "grid.row_titles.band", "grid.col_title.0", "grid.subcol_title.0.0"] {
            let node = find_node(wid)?;
            let label = node.get("label").and_then(Value::as_str).unwrap_or("");
            assert!(!label.trim().is_empty(), "[{locale}] §9.1 node `{wid}` has empty accessible label");
        }
    }

    // Verify raw AccessKit TreeUpdate carries Live::Polite + Role::Status on `grid.nested.unit_count_pill`
    // and optionally render a full-window PNG when `CURVEBOOK_NESTED_UI_SCREENSHOT_OUT` is set.
    let app = build_realistic_nested_app("en", UiThemeMode::Light)?;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_fonts(build_driver_font_definitions());
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    tokens.apply_theme_to_ctx(&ctx);
    ctx.all_styles_mut(|s| {
        s.visuals.text_cursor.blink = false;
        s.scroll_animation = egui::style::ScrollAnimation::none();
        s.animation_time = 0.0;
    });
    let mut views = EguiShellViewState::default();
    let mut meta = FrameInspectMeta::new();
    let mut rasterizer = EguiSoftwareRasterizer::new();
    let w_pt = 1280.0_f32;
    let h_pt = 800.0_f32;
    let mut last_out: Option<egui::FullOutput> = None;
    for step in 0..3 {
        if let Some(mut prev) = last_out.take() {
            rasterizer.consume_textures_set(&mut prev.textures_delta);
            rasterizer.consume_textures_free(&mut prev.textures_delta);
        }
        let raw_input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w_pt, h_pt))),
            time: Some(f64::from(step) / 60.0),
            viewports: [(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() })].into_iter().collect(),
            ..Default::default()
        };
        let mut intents = PendingUiIntents::default();
        last_out = Some(ctx.run_ui(raw_input, |ui| {
            let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
        }));
    }
    let mut out = last_out.ok_or("missing settled frame output")?;
    let ak_update = out.platform_output.accesskit_update.as_ref().ok_or("missing AccessKit update")?;
    assert_nested_accesskit_descriptions(&meta, ak_update)?;

    let snap = build_ui_tree_snapshot_from_egui(
        &app,
        &meta,
        out.platform_output.accesskit_update.as_ref(),
        Some("grid"),
        true,
        ViewportMetrics::new(f64::from(w_pt), f64::from(h_pt), 1.0),
    );
    assert!(snap.find_widget("grid.nested.unit_count_pill").is_some());

    if let Ok(out_path) = std::env::var("CURVEBOOK_NESTED_UI_SCREENSHOT_OUT")
        && !out_path.trim().is_empty()
    {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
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
        std::fs::write(&out_path, png).map_err(|e| format!("write screenshot {out_path}: {e}"))?;
    }
    out.textures_delta.clear();
    Ok(())
}

#[test]
fn nested_table_schema_kind_remains_intact_on_round_trip() -> TestRes {
    let app = build_realistic_nested_app("en", UiThemeMode::Light)?;
    let ds = app.document().data_sheet(&SheetId::from("ds-nest-hier")).ok_or("missing sheet")?;
    assert_eq!(ds.archetype.kind(), TableKind::Nested);
    let TableArchetype::Nested(nt) = &ds.archetype else {
        return Err(String::from("expected TableArchetype::Nested"));
    };
    let counts = compute_nested_hierarchy_counts(nt);
    assert_eq!(counts.active_biological_units, 4);
    assert_eq!(counts.active_technical_measurements, 12);

    let json = serde_json::to_string(ds).map_err(|e| e.to_string())?;
    let decoded: DataSheet = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    assert_eq!(decoded.archetype.kind(), TableKind::Nested);
    assert_eq!(decoded, *ds);
    Ok(())
}
