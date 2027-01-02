//! UI shell, context-menu parity, Fill Series modal, locale, AccessKit, and visual capture tests (`R34.8`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_doc::SequenceProgression;
use curvebook_ui_egui::egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui;
use curvebook_ui_egui::egui_shell::rasterizer::EguiScreenshotRegions;
use curvebook_ui_egui::interaction::PointerButton;
use egui::{RawInput, ViewportId, ViewportInfo};

fn right_click_wid<S>(drv: &mut EguiHumanPathDriver<'_, S>, wid: &str) -> TestRes {
    let rect = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?.clipped_rect;
    drv.click_at_button(rect.center(), PointerButton::Secondary, KeyModifiers::default())
}

fn replace_textbox_wid<S>(drv: &mut EguiHumanPathDriver<'_, S>, wid: &str, text: &str) -> TestRes {
    drv.click_widget_id(wid)?;
    drv.press_egui_key(Key::A, Modifiers::COMMAND);
    drv.type_text(text)
}

fn make_xy_app(rows: usize, cols: usize) -> UiApp {
    let mut app = UiApp::new();
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "xy-1", "title": "Dose Response", "kind": "xy", "rows": rows, "cols": cols, "subcolumn_mode": "single" }),
    )
    .expect("create xy");
    for r in 0..rows {
        app.execute_command("table.setXCells", json!({ "sheet_id": "xy-1", "row": r, "value": (r + 1) as f64 })).expect("set x");
        for c in 0..cols {
            app.execute_command("table.setCell", json!({ "sheet_id": "xy-1", "row": r, "col": c, "value": ((r + 1) * (c + 1)) as f64 }))
                .expect("set y");
        }
    }
    app.sync_views();
    app
}

#[test]
fn row_and_col_header_context_menus_expose_structural_edits_and_fix_duplicate_column_command_id() -> TestRes {
    let mut drv = make_commit_driver(make_xy_app(4, 2));

    // Right-click a data cell -> check row/cell context menu items and fixed duplicate_column command_id.
    right_click_wid(&mut drv, "grid.cell.1.0.0")?;
    let dup = drv.frame_meta().find_by_widget_id("grid.ctx.duplicate_column").ok_or("missing grid.ctx.duplicate_column")?;
    assert_eq!(
        dup.command_id.as_deref(),
        Some("table.duplicateColumn"),
        "grid.ctx.duplicate_column must bind table.duplicateColumn, not table.paste"
    );
    assert!(dup.enabled);
    for wid in ["grid.ctx.insert_rows", "grid.ctx.delete_rows", "grid.ctx.reverse_rows", "grid.ctx.fill_series", "grid.ctx.delete_column"] {
        let entry = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}` in row context menu"))?;
        assert!(entry.enabled, "`{wid}` should be enabled on unfrozen 4x2 XY table");
    }

    // Clicking Delete Row(s) deletes row 1 -> 3 rows remain.
    drv.click_widget_id("grid.ctx.delete_rows")?;
    assert_eq!(drv.state().app.document().data_sheet(&SheetId::new("xy-1")).unwrap().archetype.row_count(), 3);

    // Right-click column header B -> check Insert/Duplicate/Delete Column, Fill Series, Reverse Row Order.
    right_click_wid(&mut drv, "grid.col_title.1")?;
    for wid in [
        "grid.col_hdr.sort_asc",
        "grid.col_hdr.sort_desc",
        "grid.col_hdr.reverse_rows",
        "grid.col_hdr.insert_column",
        "grid.col_hdr.duplicate_column",
        "grid.col_hdr.delete_column",
        "grid.col_hdr.fill_series",
    ] {
        let entry = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}` in column-header context menu"))?;
        assert!(entry.enabled, "`{wid}` should be enabled on column header B");
    }

    // Duplicate column B -> 3 columns.
    drv.click_widget_id("grid.col_hdr.duplicate_column")?;
    assert_eq!(drv.state().app.document().data_sheet(&SheetId::new("xy-1")).unwrap().archetype.column_count(), 3);

    // Delete column C -> back to 2 columns.
    right_click_wid(&mut drv, "grid.col_title.2")?;
    drv.click_widget_id("grid.col_hdr.delete_column")?;
    assert_eq!(drv.state().app.document().data_sheet(&SheetId::new("xy-1")).unwrap().archetype.column_count(), 2);

    // Reverse rows via column-header context menu.
    right_click_wid(&mut drv, "grid.col_title.0")?;
    drv.click_widget_id("grid.col_hdr.reverse_rows")?;
    let ds = drv.state().app.document().data_sheet(&SheetId::new("xy-1")).unwrap();
    assert_eq!(ds.archetype.x_or_time_cell(0, 0).unwrap().active_number(), Some(4.0));
    Ok(())
}

#[test]
fn fill_series_modal_live_preview_locales_validation_and_accesskit_capture() -> TestRes {
    let mut app = make_xy_app(4, 2);
    let _ = dispatch_ui_command(&mut app, "ui.table.fillSeries.open", &json!({ "sheet_id": "xy-1", "target": "x_column", "count": 8 }))
        .map_err(|e| format!("{e:?}"))?;

    // Inspect AccessKit + capture full-window PNG when CURVEBOOK_R348_SHOT_DIR is set.
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_fonts(build_driver_font_definitions());
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    tokens.apply_theme_to_ctx(&ctx);
    ctx.all_styles_mut(|style| {
        style.visuals.text_cursor.blink = false;
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.animation_time = 0.0;
    });
    let mut rasterizer = EguiSoftwareRasterizer::new();
    let mut views = app.egui_views.clone();
    let mut meta = FrameInspectMeta::new();
    let (w_pt, h_pt) = (1280.0_f32, 840.0_f32);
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
            let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
        });
        last_out = Some(out);
    }

    let ak_update = last_out.as_ref().and_then(|o| o.platform_output.accesskit_update.as_ref()).ok_or("missing AccessKit update")?;
    check_accesskit_scrollbar_non_overlap(ak_update)?;
    let snap = build_ui_tree_snapshot_from_egui(
        &app,
        &meta,
        Some(ak_update),
        Some("dialog"),
        true,
        ViewportMetrics::new(f64::from(w_pt), f64::from(h_pt), 1.0),
    );

    // Verify key controls exist with accessible names and live preview shows first 5 + ellipsis + last value ("1, 2, 3, 4, 5, …, 8").
    let preview = snap.find_widget("dialog.table.fill_series.preview").ok_or("missing preview widget")?;
    assert_eq!(preview.value, Some(json!("1, 2, 3, 4, 5, \u{2026}, 8")));
    for wid in [
        "dialog.table.fill_series.target",
        "dialog.table.fill_series.progression.arithmetic",
        "dialog.table.fill_series.progression.geometric",
        "dialog.table.fill_series.start_value",
        "dialog.table.fill_series.step",
        "modal.ok",
        "modal.cancel",
    ] {
        let node = snap.find_widget(wid).ok_or_else(|| format!("missing `{wid}` in ui_inspect snapshot"))?;
        assert!(!node.label.trim().is_empty(), "`{wid}` must have a non-empty accessible label");
        assert!(node.enabled, "`{wid}` should be enabled for valid fill series");
    }

    if let Ok(dir) = std::env::var("CURVEBOOK_R348_SHOT_DIR") {
        let dir_path = PathBuf::from(dir);
        std::fs::create_dir_all(&dir_path).map_err(|e| e.to_string())?;
        std::fs::write(dir_path.join("r348_fill_series_inspect.json"), serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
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
        std::fs::write(dir_path.join("r348_fill_series_modal.png"), png).map_err(|e| e.to_string())?;
        out.textures_delta.clear();
    } else if let Some(mut out) = last_out.take() {
        out.textures_delta.clear();
    }

    // Verify comma_semicolon locale (German) parses "0,5" without 1000x corruption (Pitfall #17) and commits.
    let mut de_app = make_xy_app(3, 1);
    de_app.locale = String::from("de");
    de_app.locale_preset = LocalePreset::comma_semicolon("de");
    let _ = dispatch_ui_command(&mut de_app, "ui.table.fillSeries.open", &json!({ "sheet_id": "xy-1", "target": "x_column", "count": 4 }))
        .map_err(|e| format!("{e:?}"))?;
    let mut drv = make_commit_driver(de_app);
    replace_textbox_wid(&mut drv, "dialog.table.fill_series.step", "0,5")?;
    drv.click_widget_id("modal.ok")?;
    let ds = drv.state().app.document().data_sheet(&SheetId::new("xy-1")).unwrap();
    assert_eq!(ds.archetype.row_count(), 4);
    assert_eq!(ds.archetype.x_or_time_cell(0, 0).unwrap().active_number(), Some(1.0));
    assert_eq!(ds.archetype.x_or_time_cell(1, 0).unwrap().active_number(), Some(1.5));
    assert_eq!(ds.archetype.x_or_time_cell(3, 0).unwrap().active_number(), Some(2.5));

    // Verify GeneratedSequence X disables modal.ok with clear error message.
    let mut gen_app = make_xy_app(3, 1);
    let mut doc = gen_app.document().clone();
    if let Some(ds) = doc.data_sheet_mut(&SheetId::new("xy-1"))
        && let TableArchetype::Xy(xy) = &mut ds.archetype
    {
        xy.x_mode = XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: SequenceProgression::Arithmetic };
    }
    gen_app = UiApp::from_session(Session::from_document(doc));
    gen_app.host_draws_menu_bar = false;
    gen_app.nav.welcome.open = false;
    gen_app.egui_views.launcher_open = false;
    gen_app.sync_views();
    let _ = dispatch_ui_command(&mut gen_app, "ui.table.fillSeries.open", &json!({ "sheet_id": "xy-1", "target": "x_column", "count": 3 }))
        .map_err(|e| format!("{e:?}"))?;
    let drv_gen = make_commit_driver(gen_app);
    let ok_btn = drv_gen.frame_meta().find_by_widget_id("modal.ok").ok_or("missing modal.ok")?;
    assert!(!ok_btn.enabled, "modal.ok must be disabled when targeting read-only GeneratedSequence X");
    Ok(())
}

#[test]
fn decimal_format_modal_preserves_existing_custom_pvalue_format() -> TestRes {
    let mut app = UiApp::new();
    exec_batch(
        &mut app,
        &[
            ("project.new", json!({ "title": "Custom P-Value Format" })),
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false, "auto_info": false }),
            ),
            (
                "table.setCells",
                json!({ "sheet_id": "ds-1", "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 0, "col": 1, "value": 10.0 },
                { "row": 1, "col": 0, "value": 2.0 }, { "row": 1, "col": 1, "value": 11.0 },
                { "row": 2, "col": 0, "value": 3.0 }, { "row": 2, "col": 1, "value": 12.0 }
            ] }),
            ),
            (
                "stats.run",
                json!({ "sheet_id": "rs-1", "source_sheet_id": "ds-1", "kind": "descriptive_stats", "p_value_format": { "Custom": { "decimals": 6, "scientific_below": null } } }),
            ),
            ("sheet.select", json!({ "sheet_id": "rs-1" })),
        ],
    )?;
    app.sync_views();

    let rs_id = SheetId::new("rs-1");
    let expected = curvebook_doc::PValueFormat::Custom { decimals: 6, scientific_below: None };
    assert_eq!(result_sheet(&app, &rs_id)?.analysis.p_value_format, expected);

    let mut driver = make_commit_driver(app);
    let popover = curvebook_ui_egui::egui_shell::app_modals::build_decimal_format_popover(driver.state().app.document(), &rs_id, None, None)
        .ok_or("expected DecimalFormat popover for rs-1")?;
    driver.state_mut().views.app_modals.decimal_format_popover = Some(popover);
    driver.run_settled();
    assert_eq!(driver.state().app.active_modal_kind(), None, "DecimalFormat popover must be non-blocking (no modal backdrop scrim)");
    assert!(has_widget(&driver, "dialog.table.decimal_format.p_custom"), "DecimalFormat popover must expose Custom P-value format option");

    let undo_before = driver.state().app.session().undo_depth();
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.run_settled();
    assert!(driver.state().views.app_modals.decimal_format_popover.is_none(), "DecimalFormat popover should close on Escape");
    assert_eq!(driver.state().app.session().undo_depth(), undo_before, "dismissing untouched popover must emit zero commands");
    assert_eq!(result_sheet(&driver.state().app, &rs_id)?.analysis.p_value_format, expected);
    Ok(())
}

#[test]
fn decimal_format_live_popover_commits_and_dismisses_cleanly() -> TestRes {
    let mut app = UiApp::new();
    exec_batch(
        &mut app,
        &[
            ("project.new", json!({ "title": "Live Decimal Format Popover" })),
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false, "auto_info": false }),
            ),
            (
                "table.setCells",
                json!({ "sheet_id": "ds-1", "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 0, "col": 1, "value": 10.0 },
                { "row": 1, "col": 0, "value": 2.0 }, { "row": 1, "col": 1, "value": 11.0 },
                { "row": 2, "col": 0, "value": 3.0 }, { "row": 2, "col": 1, "value": 12.0 }
            ] }),
            ),
            ("stats.run", json!({ "sheet_id": "rs-1", "source_sheet_id": "ds-1", "kind": "descriptive_stats" })),
            ("sheet.select", json!({ "sheet_id": "rs-1" })),
        ],
    )?;
    app.sync_views();

    let rs_id = SheetId::new("rs-1");
    let mut driver = make_commit_driver(app);
    driver.run_settled();

    // 1. Click toolbar button to open anchored popover; verify non-blocking (ActiveModalKind::None).
    driver.click_widget_id("toolbar.decimal_format")?;
    driver.run_settled();
    assert!(driver.state().views.app_modals.decimal_format_popover.is_some(), "toolbar click must open DecimalFormat popover");
    assert!(
        driver.state().views.app_modals.decimal_format_popover.as_ref().and_then(|p| p.anchor_rect).is_some(),
        "toolbar click must capture anchor_rect"
    );
    assert_eq!(driver.state().app.active_modal_kind(), None);

    // 2. Dismiss via outside click emits zero commands.
    let undo_before = driver.state().app.session().undo_depth();
    driver.click_at(Pos2::new(20.0, 760.0))?;
    driver.run_settled();
    assert!(driver.state().views.app_modals.decimal_format_popover.is_none(), "outside click must dismiss popover");
    assert_eq!(driver.state().app.session().undo_depth(), undo_before);

    // 3. Reopen, click APA style -> NEJM style -> Custom + stepper; each commits live, and edit.undo reverts cleanly.
    driver.click_widget_id("toolbar.decimal_format")?;
    driver.run_settled();
    driver.click_widget_id("dialog.table.decimal_format.p_apa")?;
    driver.run_settled();
    assert_eq!(result_sheet(&driver.state().app, &rs_id)?.analysis.p_value_format, curvebook_doc::PValueFormat::Apa);

    driver.click_widget_id("dialog.table.decimal_format.p_nejm")?;
    driver.run_settled();
    assert_eq!(result_sheet(&driver.state().app, &rs_id)?.analysis.p_value_format, curvebook_doc::PValueFormat::Nejm);

    driver.click_widget_id("dialog.table.decimal_format.p_custom")?;
    driver.run_settled();
    driver.click_widget_id("dialog.table.decimal_format.p_decimals.inc")?;
    driver.run_settled();
    assert_eq!(
        result_sheet(&driver.state().app, &rs_id)?.analysis.p_value_format,
        curvebook_doc::PValueFormat::Custom { decimals: 5, scientific_below: None }
    );

    // Undo reverts Custom(5) -> Custom(4) -> NEJM -> APA.
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    assert_eq!(
        result_sheet(&driver.state().app, &rs_id)?.analysis.p_value_format,
        curvebook_doc::PValueFormat::Custom { decimals: 4, scientific_below: None }
    );
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    assert_eq!(result_sheet(&driver.state().app, &rs_id)?.analysis.p_value_format, curvebook_doc::PValueFormat::Nejm);

    // 4. Switch to DataTable: toolbar button opens popover, clicking Fixed + stepper updates display_decimals live, clicking toolbar button again toggles closed.
    exec(&mut driver.state_mut().app, "sheet.select", json!({ "sheet_id": "ds-1" }))?;
    driver.run_settled();
    driver.click_widget_id("toolbar.decimal_format")?;
    driver.run_settled();
    driver.click_widget_id("dialog.table.decimal_format.fixed")?;
    driver.run_settled();
    driver.click_widget_id("dialog.table.decimal_format.decimals.inc")?;
    driver.run_settled();
    let col_dec = match &data_sheet(&driver.state().app, "ds-1")?.archetype {
        TableArchetype::Column(c) => c.data_sets[0].display_decimals,
        _ => None,
    };
    assert_eq!(col_dec, Some(4), "DataTable decimal stepper must commit live");

    driver.click_widget_id("toolbar.decimal_format")?;
    driver.run_settled();
    assert!(driver.state().views.app_modals.decimal_format_popover.is_none(), "re-clicking toolbar button must toggle popover closed");
    Ok(())
}
