//! Full-codebase `undo-and-rollback` UI guard (`docs/audit/classes.md`).
//!
//! Guards:
//! - `CB-1460`: deleting a nudged layout panel must not resurrect it.
//! - `CB-1461`: deleting a nudged graph annotation must not shift the next annotation.
//! - `CB-1464`: toolbar/menu Undo right after a nudge cancels the pending nudge rather than
//!   undoing an earlier edit.
//! - `CB-1512`: keyboard Undo (`Ctrl+Z`) right after a nudge cancels the pending nudge even with
//!   an empty undo stack.
//! - `CB-1467`: holding an arrow key past the debounce window must commit as 1 undo step.
//! - `CB-1475`: every UI command classified as read-only (`is_read_only_ui_command`) must never
//!   mutate `ProjectDocument` or push undo steps.
//! - `CB-1826`: undoing a table growth must drop out-of-bounds selection so Delete never clears
//!   the last surviving row.
//! - `CB-1846`: undoing a Z-order change must not leave selection pointing at a different object.
//! - `CB-1839`: cutting X-column cells when clipboard write fails must leave X values untouched.

use crate::prelude::*;

use curvebook_doc::{GraphAnnotation, LayoutItem, RectPt};
use curvebook_ui_egui::UI_COMMANDS;
use curvebook_ui_egui::control_io::host_routing::is_read_only_ui_command;
use curvebook_ui_egui::egui_shell::data_grid::selected_visual_subranges;

type BoxRes = Result<(), Box<dyn std::error::Error>>;

fn seed_layout_app() -> Result<(UiApp, SheetId), Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::new("Undo UI Guard")?;
    doc.add_data_sheet(DataSheet::new("col-u", "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?))?)?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.execute_command(
        "table.setCells",
        json!({
            "sheet_id": "col-u",
            "edits": [
                { "row": 0, "col": 0, "value": 10.0 },
                { "row": 1, "col": 0, "value": 12.0 },
                { "row": 0, "col": 1, "value": 20.0 },
                { "row": 1, "col": 1, "value": 22.0 }
            ]
        }),
    )?;
    app.execute_command("graph.create", json!({ "sheet_id": "gr-u1", "data_sheet_id": "col-u", "kind": "column", "title": "Graph A" }))?;
    app.execute_command("graph.create", json!({ "sheet_id": "gr-u2", "data_sheet_id": "col-u", "kind": "column", "title": "Graph B" }))?;
    app.execute_command("layout.create", json!({ "sheet_id": "lay-u", "title": "Layout U", "preset": "double_column" }))?;
    app.execute_command(
        "layout.addPanel",
        json!({ "sheet_id": "lay-u", "kind": "graph", "graph_sheet_id": "gr-u1", "bounds_pt": [20.0, 20.0, 160.0, 120.0] }),
    )?;
    app.execute_command(
        "layout.addPanel",
        json!({ "sheet_id": "lay-u", "kind": "graph", "graph_sheet_id": "gr-u2", "bounds_pt": [220.0, 20.0, 160.0, 120.0] }),
    )?;
    app.execute_command("sheet.select", json!({ "sheet_id": "lay-u" }))?;
    app.sync_views();
    Ok((app, SheetId::new("lay-u")))
}

fn layout_panel_bounds(app: &UiApp, lay_id: &SheetId, idx: usize) -> Option<RectPt> {
    let ls = app.document().layout_sheet(lay_id)?;
    match ls.spec.items.get(idx)? {
        LayoutItem::LiveGraph { bounds_pt, .. } => Some(*bounds_pt),
        _ => None,
    }
}

/// Guards `CB-1460`: deleting a nudged layout panel within the debounce window must not resurrect it.
#[test]
fn ui_nudge_delete_layout_panel_invariant() -> BoxRes {
    let (app, lay_id) = seed_layout_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    let panel1_orig = layout_panel_bounds(&driver.state().app, &lay_id, 1).ok_or("panel 1 bounds")?;

    driver.state_mut().views.canvas_view.selected_panel_index = Some(0);
    driver.state_mut().app.egui_views.canvas_view.selected_panel_index = Some(0);
    driver.run_settled();

    driver.press_egui_key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    driver.advance_time(0.1);
    driver.press_egui_key(egui::Key::Delete, egui::Modifiers::NONE);
    driver.advance_time(0.5);

    let items = &driver.state().app.document().layout_sheet(&lay_id).ok_or("lay-u")?.spec.items;
    assert_eq!(items.len(), 1, "CB-1460: deleting a nudged layout panel must not resurrect it");
    assert_eq!(layout_panel_bounds(&driver.state().app, &lay_id, 0), Some(panel1_orig), "surviving panel 1 must keep its original bounds");
    Ok(())
}

/// Guards `CB-1461`: deleting a nudged graph annotation within the debounce window must not shift
/// the next annotation.
#[test]
fn ui_nudge_delete_graph_annotation_invariant() -> BoxRes {
    let (mut app, _) = seed_layout_app()?;
    let gr_id = SheetId::new("gr-u1");
    app.execute_command("graph.addAnnotation", json!({ "sheet_id": "gr-u1", "kind": "text", "text": "First", "x_pt": 40.0, "y_pt": 40.0 }))?;
    app.execute_command("graph.addAnnotation", json!({ "sheet_id": "gr-u1", "kind": "text", "text": "Second", "x_pt": 180.0, "y_pt": 90.0 }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "gr-u1" }))?;
    app.sync_views();

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    driver.state_mut().views.canvas_view.selected_graph_annotation = Some(0);
    driver.state_mut().app.egui_views.canvas_view.selected_graph_annotation = Some(0);
    driver.run_settled();

    driver.press_egui_key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    driver.advance_time(0.1);
    driver.press_egui_key(egui::Key::Delete, egui::Modifiers::NONE);
    driver.advance_time(0.5);

    let anns = &driver.state().app.document().graph_sheet(&gr_id).ok_or("gr-u1")?.spec.annotations;
    assert_eq!(anns.len(), 1, "annotation 0 must be deleted");
    match &anns[0] {
        GraphAnnotation::TextBox { markdown, bounds_pt, .. } => {
            assert_eq!(markdown, "Second");
            assert!(
                (bounds_pt.x - 180.0).abs() < 1e-6 && (bounds_pt.y - 90.0).abs() < 1e-6,
                "CB-1461: deleting a nudged annotation shifted surviving annotation to ({}, {})",
                bounds_pt.x,
                bounds_pt.y
            );
        }
        other => return Err(format!("expected TextBox annotation, got {other:?}").into()),
    }
    Ok(())
}

/// Guards `CB-1464`: Undo right after a nudge cancels the pending nudge rather than undoing an
/// earlier edit.
#[test]
fn ui_nudge_toolbar_undo_cancels_nudge_invariant() -> BoxRes {
    let (mut app, lay_id) = seed_layout_app()?;
    app.execute_command("sheet.rename", json!({ "sheet_id": "lay-u", "title": "Renamed Before Nudge" }))?;
    app.sync_views();
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    let orig_bounds = layout_panel_bounds(&driver.state().app, &lay_id, 0).ok_or("panel 0")?;

    driver.state_mut().views.canvas_view.selected_panel_index = Some(0);
    driver.state_mut().app.egui_views.canvas_view.selected_panel_index = Some(0);
    driver.run_settled();

    driver.press_egui_key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    driver.advance_time(0.1);
    driver.press_egui_key(egui::Key::Z, egui::Modifiers::COMMAND);
    driver.advance_time(0.5);

    assert_eq!(
        driver.state().app.document().layout_sheet(&lay_id).ok_or("lay-u")?.title,
        "Renamed Before Nudge",
        "CB-1464: Undo right after nudge must cancel the nudge, not undo the prior rename"
    );
    assert_eq!(layout_panel_bounds(&driver.state().app, &lay_id, 0), Some(orig_bounds), "CB-1464: cancelled nudge must not commit later");
    Ok(())
}

/// Guards `CB-1512`: keyboard Undo (`Ctrl+Z`) on an empty undo stack cancels a pending nudge.
#[test]
fn ui_nudge_keyboard_undo_empty_stack_invariant() -> BoxRes {
    let (seeded, lay_id) = seed_layout_app()?;
    let fresh_doc = seeded.document().clone();
    let mut clean_app = UiApp::from_session(Session::from_document(fresh_doc));
    clean_app.host_draws_menu_bar = false;
    clean_app.nav.welcome.open = false;
    clean_app.egui_views.launcher_open = false;
    clean_app.sync_views();
    assert_eq!(clean_app.session().undo_depth(), 0, "must start with empty undo stack");

    let tokens = Tokens::from_theme_spec(&clean_app.theme, &clean_app.locale);
    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(clean_app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    let orig = layout_panel_bounds(&driver.state().app, &lay_id, 0).ok_or("panel 0")?;

    driver.state_mut().views.canvas_view.selected_panel_index = Some(0);
    driver.state_mut().app.egui_views.canvas_view.selected_panel_index = Some(0);
    driver.run_settled();

    driver.press_egui_key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    driver.advance_time(0.1);
    driver.press_egui_key(egui::Key::Z, egui::Modifiers::COMMAND);
    driver.advance_time(0.5);

    assert_eq!(driver.state().app.session().undo_depth(), 0, "CB-1512: Ctrl+Z on empty undo stack must cancel pending nudge");
    assert_eq!(layout_panel_bounds(&driver.state().app, &lay_id, 0), Some(orig), "CB-1512: panel must return to pre-nudge bounds");
    Ok(())
}

/// Guards `CB-1467`: holding an arrow key across > 350ms delay commits as 1 undo step.
#[test]
fn ui_nudge_held_key_single_undo_step_invariant() -> BoxRes {
    let (app, lay_id) = seed_layout_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    let orig = layout_panel_bounds(&driver.state().app, &lay_id, 0).ok_or("panel 0")?;

    driver.state_mut().views.canvas_view.selected_panel_index = Some(0);
    driver.state_mut().app.egui_views.canvas_view.selected_panel_index = Some(0);
    driver.run_settled();
    let undo_before = driver.state().app.session().undo_depth();

    driver.dispatch_events(vec![egui::Event::Key {
        key: egui::Key::ArrowRight,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    // Advance 0.45s (> 350ms debounce) while ArrowRight is STILL held down.
    driver.advance_time(0.45);
    driver.dispatch_events(vec![egui::Event::Key {
        key: egui::Key::ArrowRight,
        physical_key: None,
        pressed: true,
        repeat: true,
        modifiers: egui::Modifiers::NONE,
    }]);
    driver.dispatch_events(vec![egui::Event::Key {
        key: egui::Key::ArrowRight,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    driver.advance_time(0.5);

    assert_eq!(
        driver.state().app.session().undo_depth(),
        undo_before + 1,
        "CB-1467: held arrow key across debounce window must commit as 1 undo step, not 2"
    );
    let nudged = layout_panel_bounds(&driver.state().app, &lay_id, 0).ok_or("panel 0 nudged")?;
    assert!((nudged.x - (orig.x + 2.0)).abs() < 1e-6, "expected +2pt total nudge, got {} -> {}", orig.x, nudged.x);
    driver.click_widget_id("toolbar.undo")?;
    assert_eq!(layout_panel_bounds(&driver.state().app, &lay_id, 0), Some(orig), "1 Undo must restore pre-hold position");
    Ok(())
}

/// Guards `CB-1475`: every UI command classified as read-only (`is_read_only_ui_command`) must
/// never mutate `ProjectDocument` or push undo steps.
#[test]
fn ui_read_only_command_classification_never_mutates() -> BoxRes {
    assert!(!is_read_only_ui_command("edit.pasteGraphStyle"), "CB-1475: edit.pasteGraphStyle mutates the document");
    assert!(!is_read_only_ui_command("layout.distribute"), "CB-1475: layout.distribute mutates the document");

    let (mut app, _) = seed_layout_app()?;
    app.execute_command("stats.run", json!({ "sheet_id": "res-u", "source_sheet_id": "col-u", "kind": "one_way_anova" }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "gr-u1" }))?;
    app.sync_views();
    let _ = call_control(&mut app, &json!({ "id": "copy-style", "method": "ui.command", "params": { "command_id": "edit.copyGraphStyle" } }));

    for spec in UI_COMMANDS {
        if !is_read_only_ui_command(spec.id) {
            continue;
        }
        let mut probe = app.clone();
        let target_sheet = if spec.id.starts_with("ui.result.") {
            "res-u"
        } else if spec.id.starts_with("ui.layout.") || spec.id.starts_with("layout.") {
            "lay-u"
        } else if spec.id.starts_with("ui.graph.") || spec.id.starts_with("edit.") {
            "gr-u1"
        } else {
            "col-u"
        };
        let _ = probe.execute_command("sheet.select", json!({ "sheet_id": target_sheet }));
        probe.sync_views();

        let before_doc = probe.document().clone();
        let before_undo = probe.session().undo_depth();
        let _ = call_control(&mut probe, &json!({ "id": "ro-check", "method": "ui.command", "params": { "command_id": spec.id } }));

        assert_eq!(probe.document(), &before_doc, "CB-1475: read-only UI command `{}` mutated ProjectDocument", spec.id);
        assert_eq!(probe.session().undo_depth(), before_undo, "CB-1475: read-only UI command `{}` pushed an undo entry", spec.id);
    }
    Ok(())
}

/// Guards `CB-1826`: undoing a table growth must drop out-of-bounds selection so Delete never
/// clears the last surviving row.
#[test]
fn ui_undo_shrink_drops_stale_grid_selection_invariant() -> BoxRes {
    let mut doc = ProjectDocument::new("CB-1826 Guard")?;
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5)?;
    for r in 0..5 {
        col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64 * 10.0);
    }
    doc.add_data_sheet(DataSheet::new("tbl-shrink", "Shrink", TableArchetype::Column(col))?)?;
    doc.active_sheet_id = Some(SheetId::new("tbl-shrink"));
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.sync_views();

    app.execute_command(
        "table.paste",
        json!({
            "sheet_id": "tbl-shrink",
            "start_row": 0,
            "start_col": 0,
            "rows": [[1.0], [2.0], [3.0], [4.0], [5.0], [6.0], [7.0], [8.0], [9.0], [10.0]]
        }),
    )?;
    app.sync_views();
    let stale_coord = GridCellCoord::new(8, 0, 0);
    app.grid.select_single_for_sheet(&SheetId::new("tbl-shrink"), stale_coord);
    app.execute_command("edit.undo", json!({}))?;
    app.sync_views();

    let ds = app.document().data_sheet(&SheetId::new("tbl-shrink")).ok_or("tbl-shrink")?;
    assert_eq!(ds.archetype.row_count(), 5);
    assert!(
        selected_visual_subranges(ds, stale_coord, stale_coord).is_empty(),
        "CB-1826: out-of-bounds selection after Undo must not clamp onto the last surviving row"
    );
    Ok(())
}

/// Guards `CB-1846`: undoing a Z-order change must not leave selection pointing at another panel.
#[test]
fn ui_zorder_undo_selection_invariant() -> BoxRes {
    let (app, lay_id) = seed_layout_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    let panel_a_id = driver.state().app.document().layout_sheet(&lay_id).ok_or("lay-u")?.spec.items[0].id().to_owned();
    let panel_b_id = driver.state().app.document().layout_sheet(&lay_id).ok_or("lay-u")?.spec.items[1].id().to_owned();

    driver.state_mut().views.canvas_view.selected_panel_index = Some(0);
    driver.state_mut().app.egui_views.canvas_view.selected_panel_index = Some(0);
    driver.state_mut().app.execute_command("layout.reorderPanel", json!({ "sheet_id": "lay-u", "panel_index": 0, "action": "bring_to_front" }))?;
    driver.state_mut().app.sync_views();
    driver.state_mut().views.canvas_view.selected_panel_index = Some(1);
    driver.state_mut().app.egui_views.canvas_view.selected_panel_index = Some(1);
    driver.click_widget_id("toolbar.undo")?;
    driver.press_egui_key(egui::Key::Delete, egui::Modifiers::NONE);

    let surviving_ids: Vec<&str> =
        driver.state().app.document().layout_sheet(&lay_id).ok_or("lay-u")?.spec.items.iter().map(LayoutItem::id).collect();
    assert!(
        surviving_ids.contains(&panel_b_id.as_str()),
        "CB-1846: Z-order Undo + Delete must never delete untouched panel B ({panel_b_id}); surviving={surviving_ids:?}, A={panel_a_id}"
    );
    Ok(())
}

#[derive(Debug)]
struct FailingPlatformClipboard;

impl curvebook_ui_egui::os_integration::PlatformClipboardAdapter for FailingPlatformClipboard {
    fn write_text(&self, _text: &str) -> Result<curvebook_ui_egui::OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        Err(curvebook_ui_egui::UiOsError::Clipboard(String::from("simulated clipboard write failure")))
    }

    fn write_bundle(&self, _bundle: &curvebook_ui_egui::ClipboardBundle) -> Result<curvebook_ui_egui::OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        Err(curvebook_ui_egui::UiOsError::Clipboard(String::from("simulated clipboard write failure")))
    }
}

/// Guards `CB-1839`: cutting X-column cells when clipboard write fails must leave X values
/// untouched and push zero undo entries.
#[test]
fn ui_grid_cut_x_column_failure_preserves_cells() -> BoxRes {
    let mut doc = ProjectDocument::new("CB-1839 Guard")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    for r in 0..3 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64 * 10.0);
        xy.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64 * 100.0);
    }
    doc.add_data_sheet(DataSheet::new("xy-cut", "XY Cut", TableArchetype::Xy(xy))?)?;
    doc.active_sheet_id = Some(SheetId::new("xy-cut"));
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.set_clipboard_adapter(std::sync::Arc::new(FailingPlatformClipboard));
    app.sync_views();

    let before_doc = app.document().clone();
    let before_undo = app.session().undo_depth();
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    driver.state_mut().app.grid.select_x_cell_for_sheet(&SheetId::new("xy-cut"), 0, 0);
    driver.run_settled();

    driver.dispatch_events(vec![egui::Event::Cut]);
    driver.run_settled();

    assert_eq!(driver.state().app.document(), &before_doc, "CB-1839: cutting X cells when clipboard write fails must not clear X values");
    assert_eq!(driver.state().app.session().undo_depth(), before_undo, "CB-1839: failed X cut must not push undo entries");
    Ok(())
}

/// Guards F4: restoring a checkpoint (or jumping history via control/palette) while a canvas
/// nudge is pending must cancel the pending nudge so it does not overwrite the restored document
/// after the 350ms debounce window expires.
#[test]
fn ui_nudge_cancelled_on_checkpoint_restore_and_history_jump() -> BoxRes {
    let (mut app, lay_id) = seed_layout_app()?;
    app.execute_command("project.createCheckpoint", json!({ "name": "cp-nudge-base" }))?;
    app.sync_views();
    let orig_bounds = layout_panel_bounds(&app, &lay_id, 0).ok_or("panel 0")?;

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    driver.state_mut().views.canvas_view.selected_panel_index = Some(0);
    driver.state_mut().app.egui_views.canvas_view.selected_panel_index = Some(0);
    driver.run_settled();

    // Start a pending nudge (within 350ms debounce), then restore the checkpoint via command.
    driver.press_egui_key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    driver.advance_time(0.1);
    driver.state_mut().app.execute_command("project.restoreCheckpoint", json!({ "name": "cp-nudge-base" }))?;
    driver.state_mut().views = driver.state().app.egui_views.clone();
    // Advance past the 350ms debounce window: stale nudge MUST NOT flush onto the restored checkpoint!
    driver.advance_time(0.5);

    assert_eq!(
        layout_panel_bounds(&driver.state().app, &lay_id, 0),
        Some(orig_bounds),
        "F4: pending canvas nudge survived project.restoreCheckpoint and overwrote restored panel bounds"
    );

    // F9: project.openExample must also cancel any pending canvas nudge.
    driver.state_mut().views.canvas_view.selected_panel_index = Some(0);
    driver.state_mut().app.egui_views.canvas_view.selected_panel_index = Some(0);
    driver.run_settled();
    driver.press_egui_key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    driver.advance_time(0.1);
    driver.state_mut().app.execute_command("project.openExample", json!({ "example_id": "dose-response-4pl", "mode": "starter" }))?;
    assert!(
        driver.state().app.egui_views.canvas_view.active_nudge.is_none(),
        "F9: project.openExample must clear pending canvas nudge via reset_ephemeral_project_state"
    );
    Ok(())
}
