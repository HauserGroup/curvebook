//! UI shell tests for retroactive Table Inspector controls (`R34.8` Slice 3):
//! - Column `Design` segmented control (`Unpaired` / `Paired / RM`) + pre-summarized/frozen disabled reasons
//! - XY `X Column` dropdown (`Numbers`, `ErrorBars`, `GeneratedSequence`, `ElapsedTime`, `CalendarDate`)
//!   + inline sequence/unit controls + lossy confirm card + comma-decimal locale safety
//! - Grouped collapsible `Grouped Structure` (`row_numeric_spacing` & `three_way_grouping`)
//! - `ui.view.rowTitles.toggle` persistence + clearing frozen-sheet override on active sheet switch.

use crate::prelude::*;
use curvebook_doc::{ColumnDesignHint, SequenceProgression, TableArchetype, XColumnMode};
use curvebook_ui_egui::egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui;
use curvebook_ui_egui::interaction::ViewportMetrics;

type BoxRes = Result<(), Box<dyn std::error::Error>>;

fn make_table_structure_workspace() -> Result<UiApp, Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "col-raw", "title": "Raw Column", "kind": "column", "cols": 2, "rows": 4, "auto_graph": false }),
    )?;
    app.execute_command("table.setCells", json!({ "sheet_id": "col-raw", "rows": [[10.0, 14.0], [12.0, 16.0], [11.0, 15.0], [13.0, 17.0]] }))?;
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "col-sum", "title": "Summary Column", "kind": "column", "cols": 2, "rows": 3, "subcolumn_mode": "mean_sd_n", "auto_graph": false }),
    )?;
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "xy-1", "title": "XY Kinetics", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false }),
    )?;
    app.execute_command("table.setXCells", json!({ "sheet_id": "xy-1", "values": [1.0, 2.0, 4.0, 8.0] }))?;
    app.execute_command("table.setCells", json!({ "sheet_id": "xy-1", "rows": [[10.0], [20.0], [35.0], [50.0]] }))?;
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "grp-4", "title": "Grouped 2x2", "kind": "grouped", "cols": 4, "rows": 3, "replicates": 2, "auto_graph": false }),
    )?;
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "grp-2", "title": "Grouped 2col", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 2, "auto_graph": false }),
    )?;
    app.execute_command("sheet.select", json!({ "sheet_id": "col-raw" }))?;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    Ok(app)
}

#[test]
fn column_design_segmented_control_and_presummarized_frozen_guards() -> BoxRes {
    let app = make_table_structure_workspace()?;
    let mut drv = ShellFixture::merge_driver_at(app, 1440.0, 900.0);

    // 1. Raw Column table: Unpaired -> Paired / RM via Table Inspector segmented control.
    let paired_node = drv.frame_meta().find_by_widget_id("inspector.table.design.paired").ok_or("missing inspector.table.design.paired")?;
    assert!(paired_node.enabled, "Paired / RM must be enabled on unfrozen raw Column table");
    drv.click_widget_id("inspector.table.design.paired")?;
    let TableArchetype::Column(col) = &drv.state().app.document().data_sheet(&SheetId::new("col-raw")).ok_or("col-raw")?.archetype else {
        return Err("expected ColumnTable".into());
    };
    assert_eq!(col.design_hint, ColumnDesignHint::PairedRepeatedMeasures);
    assert!(col.row_titles_expanded, "switching to Paired / RM must auto-expand row titles");

    // 2. Pre-summarized Column table: Design segmented control disabled with explicit disabled_reason.
    select_sheet_and_settle(&mut drv, "col-sum")?;
    let dis_node = drv.frame_meta().find_by_widget_id("inspector.table.design.paired").ok_or("missing design.paired on col-sum")?;
    assert!(!dis_node.enabled, "Design control must be disabled on pre-summarized Column table");
    assert!(dis_node.disabled_reason.as_deref().is_some_and(|r| !r.trim().is_empty()), "pre-summarized Design control must expose disabled_reason");

    // 3. Frozen Column table: Design segmented control disabled with frozen disabled_reason.
    exec(&mut drv.state_mut().app, "sheet.freeze", json!({ "sheet_id": "col-raw" }))?;
    select_sheet_and_settle(&mut drv, "col-raw")?;
    let frz_node = drv.frame_meta().find_by_widget_id("inspector.table.design.unpaired").ok_or("missing design.unpaired on frozen col-raw")?;
    assert!(!frz_node.enabled);
    assert!(frz_node.disabled_reason.as_deref().is_some_and(|r| !r.trim().is_empty()));
    Ok(())
}

#[test]
fn xy_mode_dropdown_confirm_card_inline_sequence_and_grouped_structure_controls() -> BoxRes {
    let app = make_table_structure_workspace()?;
    let mut drv = ShellFixture::merge_driver_at(app, 1440.0, 900.0);

    // 1. Select XY table with manual X values -> open X Column dropdown -> pick Generated Sequence -> confirm card appears!
    select_sheet_and_settle(&mut drv, "xy-1")?;
    drv.click_widget_id("inspector.table.x_mode.dropdown")?;
    drv.click_widget_id("inspector.table.x_mode.opt.generated_sequence")?;
    assert!(
        drv.frame_meta().find_by_widget_id("inspector.table.x_mode.confirm_apply").is_some(),
        "switching manual X values to GeneratedSequence must show inline confirm card"
    );
    // Cancel leaves X mode untouched.
    drv.click_widget_id("inspector.table.x_mode.confirm_cancel")?;
    assert!(matches!(
        &drv.state().app.document().data_sheet(&SheetId::new("xy-1")).ok_or("xy-1")?.archetype,
        TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::Numbers { .. })
    ));

    // Confirm applies GeneratedSequence and exposes inline start/step/progression controls.
    drv.click_widget_id("inspector.table.x_mode.dropdown")?;
    drv.click_widget_id("inspector.table.x_mode.opt.generated_sequence")?;
    drv.click_widget_id("inspector.table.x_mode.confirm_apply")?;
    assert!(matches!(
        &drv.state().app.document().data_sheet(&SheetId::new("xy-1")).ok_or("xy-1")?.archetype,
        TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { progression: SequenceProgression::Arithmetic, .. })
    ));

    // Switch progression to Geometric via inline segmented control.
    drv.click_widget_id("inspector.table.x_mode.seq.geometric")?;
    let TableArchetype::Xy(xy_geo) = &drv.state().app.document().data_sheet(&SheetId::new("xy-1")).ok_or("xy-1")?.archetype else {
        return Err("expected XyTable".into());
    };
    assert!(matches!(xy_geo.x_mode, XColumnMode::GeneratedSequence { progression: SequenceProgression::Geometric, .. }));

    // Verify AccessKit tree exposes our X Column ComboBox cleanly.
    let ak_tree = drv.accesskit_tree().ok_or("missing AccessKit tree")?;
    let dd_entry = drv.frame_meta().find_by_widget_id("inspector.table.x_mode.dropdown").ok_or("missing x_mode dropdown")?;
    let (_, ak_dd) = ak_tree.nodes.iter().find(|(id, _)| *id == dd_entry.accesskit_id).ok_or("missing AccessKit node for x_mode dropdown")?;
    assert_eq!(ak_dd.role(), egui::accesskit::Role::ComboBox);
    let snap =
        build_ui_tree_snapshot_from_egui(&drv.state().app, drv.frame_meta(), Some(ak_tree), None, true, ViewportMetrics::new(1440.0, 900.0, 1.0));
    assert_eq!(snap.active_sheet_id.as_deref(), Some("xy-1"));
    assert_eq!(snap.active_sheet_kind.as_deref(), Some("data"));
    let ak_label = ak_dd.label().unwrap_or("");
    assert!(ak_label.contains("Generated Sequence"), "expected AccessKit ComboBox label to name active mode, got `{ak_label}`");
    if let Ok(path) = std::env::var("CB_CAPTURE_TABLE_STRUCTURE_PNG") {
        let (png_bytes, _, _) = drv.state_mut().app.render_egui_shell_screenshot_png(
            curvebook_ui_egui::RenderTargetSpec { width_px: 1440, height_px: 900, dpi: 96 },
            curvebook_ui_egui::ScreenshotRegionTarget::FullWindow,
        )?;
        std::fs::write(path, png_bytes)?;
    }

    // 2. Switch to Elapsed Time via dropdown and verify unit control renders.
    drv.click_widget_id("inspector.table.x_mode.dropdown")?;
    drv.click_widget_id("inspector.table.x_mode.opt.elapsed_time")?;
    assert!(drv.frame_meta().find_by_widget_id("inspector.table.x_mode.elapsed_unit").is_some());

    // 3. Switch to Grouped 4-col table, expand Grouped Structure collapsible section, apply spacing & 3-way grouping.
    select_sheet_and_settle(&mut drv, "grp-4")?;
    drv.click_widget_id("inspector.table.grouped_structure.toggle")?;
    drv.click_widget_id("inspector.table.grouped.spacing_enabled")?;
    drv.click_widget_id("inspector.table.grouped.spacing_apply")?;
    let TableArchetype::Grouped(grp_sp) = &drv.state().app.document().data_sheet(&SheetId::new("grp-4")).ok_or("grp-4")?.archetype else {
        return Err("expected GroupedTable".into());
    };
    assert_eq!(grp_sp.row_numeric_spacing, Some(vec![Some(1.0), Some(2.0), Some(3.0)]));

    drv.click_widget_id("inspector.table.grouped.three_way_enabled")?;
    drv.click_widget_id("inspector.table.grouped.three_way_apply")?;
    let TableArchetype::Grouped(grp_tw) = &drv.state().app.document().data_sheet(&SheetId::new("grp-4")).ok_or("grp-4")?.archetype else {
        return Err("expected GroupedTable".into());
    };
    assert!(grp_tw.three_way_grouping.is_some());

    // 4. On 2-column Grouped table, 2×2 Three-Way switch is disabled with clear disabled_reason.
    select_sheet_and_settle(&mut drv, "grp-2")?;
    let tw_dis = drv.frame_meta().find_by_widget_id("inspector.table.grouped.three_way_enabled").ok_or("missing three_way_enabled")?;
    assert!(!tw_dis.enabled);
    assert!(tw_dis.disabled_reason.as_deref().is_some_and(|r| r.contains('4')));
    Ok(())
}

#[test]
fn frozen_sheet_row_titles_override_clears_on_sheet_switch_without_shadowing_persisted_state() -> BoxRes {
    let mut app = make_table_structure_workspace()?;
    // Expand row titles on xy-1 (persisted), freeze col-raw, then collapse row titles on frozen col-raw (transient override).
    app.execute_command("table.setRowTitlesExpanded", json!({ "sheet_id": "xy-1", "expanded": true }))?;
    app.execute_command("sheet.freeze", json!({ "sheet_id": "col-raw" }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "col-raw" }))?;

    let line1 = curvebook_ui_egui::handle_control_line(
        &mut app,
        &json!({ "id": 1, "op": "ui.view.rowTitles.toggle", "params": { "collapsed": true } }).to_string(),
    );
    let resp1: Value = serde_json::from_str(&line1)?;
    assert_eq!(resp1["ok"], json!(true), "frozen toggle failed: {resp1}");
    assert_eq!(resp1["result"]["row_titles_collapsed"], json!(true));
    assert_eq!(app.grid.row_titles_collapsed_override, Some(true), "frozen sheet must use transient override");

    // Switching active sheet to xy-1 must clear the transient override so xy-1's persisted row_titles_expanded=true is never shadowed!
    app.execute_command("sheet.select", json!({ "sheet_id": "xy-1" }))?;
    assert_eq!(app.grid.row_titles_collapsed_override, None);
    assert!(!app.egui_views.column_grid.row_titles_collapsed);
    let xy_sheet = app.document().data_sheet(&SheetId::new("xy-1")).ok_or("xy-1")?;
    let frame = app.grid.visible_frame_for_sheet(xy_sheet);
    assert!(frame.row_titles_expanded, "persisted row_titles_expanded=true on xy-1 must not be shadowed by frozen col-raw override");

    // Toggling on unfrozen xy-1 persists via table.setRowTitlesExpanded and keeps override cleared.
    let line2 = curvebook_ui_egui::handle_control_line(
        &mut app,
        &json!({ "id": 2, "op": "ui.view.rowTitles.toggle", "params": { "collapsed": true } }).to_string(),
    );
    let resp2: Value = serde_json::from_str(&line2)?;
    assert_eq!(resp2["ok"], json!(true), "unfrozen toggle failed: {resp2}");
    assert_eq!(resp2["result"]["row_titles_collapsed"], json!(true));
    assert_eq!(app.grid.row_titles_collapsed_override, None);
    assert!(matches!(
        &app.document().data_sheet(&SheetId::new("xy-1")).ok_or("xy-1")?.archetype,
        TableArchetype::Xy(xy) if !xy.row_titles_expanded
    ));
    assert!(app.egui_views.column_grid.row_titles_collapsed);

    // Undoing table.setRowTitlesExpanded immediately syncs column_grid.row_titles_collapsed back to expanded.
    app.execute_command("edit.undo", json!({}))?;
    assert!(!app.egui_views.column_grid.row_titles_collapsed);
    app.execute_command("edit.redo", json!({}))?;
    assert!(app.egui_views.column_grid.row_titles_collapsed);
    Ok(())
}
