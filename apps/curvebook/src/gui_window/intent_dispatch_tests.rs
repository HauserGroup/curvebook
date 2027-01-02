use super::super::{CurveBookNativeApp, MacMenuFingerprint};
use crate::desktop_host::{DesktopHostConfig, DesktopHostRuntime};
use curvebook_engine::Session;
use curvebook_ui_egui::ViewportMetrics;
use eframe::egui;
use serde_json::json;

fn native_app_with_session(session: Session) -> Result<(CurveBookNativeApp, crate::desktop_host::DesktopWindowId), String> {
    let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: vp,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window_with_session(session, vp, false).map_err(|e| e.to_string())?;
    Ok((CurveBookNativeApp::new(rt, win_id, None), win_id))
}

#[test]
fn device_lost_close_checks_all_windows_before_confirming() -> Result<(), String> {
    let (mut app, win1) = native_app_with_session(Session::new())?;
    let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut dirty_session = Session::new();
    dirty_session
        .execute("sheet.createData", json!({ "sheet_id": "ds-dirty", "title": "Unsaved", "kind": "column", "cols": 1, "rows": 2 }))
        .map_err(|e| e.to_string())?;
    let win2 = app.runtime.open_window_with_session(dirty_session, vp, false).map_err(|e| e.to_string())?;
    let _ = app.runtime.focus_window(win1);
    assert!(app.runtime.window(win2).map_err(|e| e.to_string())?.has_unsaved_changes());

    app.graphics.device_lost_recovered = true;
    let ctx = egui::Context::default();
    let mut raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 640.0))), ..Default::default() };
    raw.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    let mut out = ctx.run_ui(raw, |ui| app.handle_close_request(ui.ctx(), win1));
    out.textures_delta.clear();

    assert!(!app.graphics.device_lost_recovered, "unrecovered second window must clear device_lost_recovered");
    assert!(!app.lifecycle.close_confirmed, "must not confirm close when second window has unrecovered dirty edits");
    Ok(())
}

#[test]
fn preferences_command_blocked_when_blocking_modal_active() -> Result<(), String> {
    let (mut app, win_id) = native_app_with_session(Session::new())?;
    app.lifecycle.close_dialog_open = true;
    let ctx = egui::Context::default();
    assert!(!app.execute_menu_command_with_params(Some(&ctx), win_id, "app.preferences", &json!({})));
    assert!(!app.runtime.window(win_id).map_err(|e| e.to_string())?.app().egui_views.app_modals.preferences_open);

    app.lifecycle.close_dialog_open = false;
    assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "app.preferences", &json!({})));
    assert!(app.runtime.window(win_id).map_err(|e| e.to_string())?.app().egui_views.app_modals.preferences_open);
    Ok(())
}

#[test]
fn queued_mac_menu_commands_re_fetch_active_window_id() -> Result<(), String> {
    let (mut app, win1) = native_app_with_session(Session::new())?;
    let ctx = egui::Context::default();
    assert!(app.dispatch_queued_mac_menu_command(Some(&ctx), "window.new"));
    let win2 = app.active_window_id();
    assert_ne!(win1, win2, "window.new must switch active window");
    // Second queued command must target the newly active window (`win2`), not stale `win1`.
    assert!(app.dispatch_queued_mac_menu_command(Some(&ctx), "app.preferences"));
    assert!(!app.runtime.window(win1).map_err(|e| e.to_string())?.app().egui_views.app_modals.preferences_open);
    assert!(app.runtime.window(win2).map_err(|e| e.to_string())?.app().egui_views.app_modals.preferences_open);
    Ok(())
}

#[test]
fn mac_menu_fingerprint_tracks_layout_panel_reorder_state() -> Result<(), String> {
    let mut session = Session::new();
    session
        .execute("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "cols": 1, "rows": 2 }))
        .map_err(|e| e.to_string())?;
    session.execute("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "ds-1", "title": "Graph" })).map_err(|e| e.to_string())?;
    session.execute("layout.create", json!({ "sheet_id": "lay-1", "title": "Layout" })).map_err(|e| e.to_string())?;
    session.execute("layout.addPanel", json!({ "sheet_id": "lay-1", "graph_sheet_id": "g-1" })).map_err(|e| e.to_string())?;
    session.execute("layout.addPanel", json!({ "sheet_id": "lay-1", "graph_sheet_id": "g-1" })).map_err(|e| e.to_string())?;
    session.execute("sheet.select", json!({ "sheet_id": "lay-1" })).map_err(|e| e.to_string())?;

    let (mut app, win_id) = native_app_with_session(session)?;
    let default_gating = crate::mac_menu::MacMenuGating::default();
    let fp_before = MacMenuFingerprint::capture(app.runtime.window(win_id).map_err(|e| e.to_string())?, default_gating);
    assert!(!fp_before.layout_panel_reorder_enabled);
    let seq_before = app.runtime.window(win_id).map_err(|e| e.to_string())?.app().mutation_seq();

    // Select a layout panel without mutating the document (`mutation_seq` unchanged).
    app.runtime.window_mut(win_id).map_err(|e| e.to_string())?.app_mut().egui_views.canvas_view.selected_panel_index = Some(0);
    let win = app.runtime.window(win_id).map_err(|e| e.to_string())?;
    assert_eq!(win.app().mutation_seq(), seq_before);
    assert!(!fp_before.matches_window(win, default_gating), "MacMenuFingerprint must invalidate when layout panel selection enables reorder");
    Ok(())
}

#[test]
fn mac_menu_fingerprint_matches_by_borrow_and_detects_shortcut_locale_and_gating_changes() -> Result<(), Box<dyn std::error::Error>> {
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let wid = rt.open_window(None, ViewportMetrics::new(1024.0, 720.0, 1.0))?;
    let base_gating = crate::mac_menu::MacMenuGating::default();
    let fp = MacMenuFingerprint::capture(rt.window(wid)?, base_gating);
    assert!(fp.matches_window(rt.window(wid)?, base_gating));

    // Modal / TextEdit focus gating transitions must invalidate the fingerprint.
    let modal_gating = crate::mac_menu::MacMenuGating { text_edit_focused: false, has_blocking_modal: true };
    assert!(!fp.matches_window(rt.window(wid)?, modal_gating));
    let text_in_modal = crate::mac_menu::MacMenuGating { text_edit_focused: true, has_blocking_modal: true };
    let fp_modal = MacMenuFingerprint::capture(rt.window(wid)?, modal_gating);
    assert!(!fp_modal.matches_window(rt.window(wid)?, text_in_modal));

    // Shortcut mutation advances ShortcutRegistry::revision without cloning the registry.
    rt.window_mut(wid)?.app_mut().shortcuts.set_shortcut("ui.gallery.toggle", "Ctrl+Shift+G")?;
    assert!(!fp.matches_window(rt.window(wid)?, base_gating));
    let fp2 = MacMenuFingerprint::capture(rt.window(wid)?, base_gating);
    assert!(fp2.matches_window(rt.window(wid)?, base_gating));

    // Locale mutation invalidates the fingerprint by borrowed comparison.
    let _ = rt.window_mut(wid)?.app_mut().set_locale("de");
    assert!(!fp2.matches_window(rt.window(wid)?, base_gating));
    Ok(())
}

#[test]
fn occluded_viewport_marks_window_hidden_and_pauses_hang_beacon() -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let wid = rt.open_window(None, ViewportMetrics::new(1024.0, 720.0, 1.0))?;
    let hidden_flag = Arc::new(AtomicBool::new(false));
    let app = CurveBookNativeApp::new(rt, wid, None).with_first_frame_trackers(Arc::new(AtomicU64::new(0)), Arc::clone(&hidden_flag));

    let ctx = egui::Context::default();
    let mut raw_occluded = egui::RawInput::default();
    let vp = raw_occluded.viewports.entry(egui::ViewportId::ROOT).or_default();
    vp.minimized = Some(false);
    vp.occluded = Some(true);
    ctx.run_ui(raw_occluded, |ui| {
        assert!(app.sync_window_hidden_state(ui.ctx()));
    })
    .drop_without_applying_deltas();
    assert!(hidden_flag.load(Ordering::Acquire));
    assert!(crate::hang_watch::global_hang_beacon().is_paused());

    let mut raw_visible = egui::RawInput::default();
    let vp2 = raw_visible.viewports.entry(egui::ViewportId::ROOT).or_default();
    vp2.minimized = Some(false);
    vp2.occluded = Some(false);
    ctx.run_ui(raw_visible, |ui| {
        assert!(!app.sync_window_hidden_state(ui.ctx()));
    })
    .drop_without_applying_deltas();
    assert!(!hidden_flag.load(Ordering::Acquire));
    assert!(!crate::hang_watch::global_hang_beacon().is_paused());
    Ok(())
}

#[test]
fn modal_text_edit_routes_native_edit_commands_without_touching_datasheet() -> Result<(), String> {
    use curvebook_ui_egui::egui_shell::app_modals::ShellActionModal;

    let mut session = Session::new();
    session
        .execute("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Assay", "kind": "column", "cols": 1, "rows": 2 }))
        .map_err(|e| e.to_string())?;
    session.execute("table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "subcol": 0, "value": 42.0 })).map_err(|e| e.to_string())?;
    session.execute("sheet.select", json!({ "sheet_id": "ds-1" })).map_err(|e| e.to_string())?;

    let (mut app, win_id) = native_app_with_session(session)?;
    {
        let win = app.runtime.window_mut(win_id).map_err(|e| e.to_string())?;
        let sheet_id = curvebook_doc::SheetId::from("ds-1");
        win.app_mut().grid.select_single_for_sheet(&sheet_id, curvebook_ui_egui::GridCellCoord::new(0, 0, 0));
    }
    assert!(app.execute_menu_command_with_params(None, win_id, "ui.sheet.rename.open", &json!({})));
    let undo_depth_before = app.runtime.window(win_id).map_err(|e| e.to_string())?.app().session().undo_depth();
    let redo_depth_before = app.runtime.window(win_id).map_err(|e| e.to_string())?.app().session().redo_depth();
    assert!(undo_depth_before > 0, "DataSheet must have non-empty undo history before modal edit routing test");

    let ctx = egui::Context::default();
    let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 640.0));
    let mut time_secs = 1.0_f64;
    let step_frame = |app: &mut CurveBookNativeApp, ctx: &egui::Context, t: &mut f64, events: Vec<egui::Event>| -> egui::FullOutput {
        *t += 2.0;
        let mut raw = egui::RawInput { screen_rect: Some(screen_rect), time: Some(*t), events, ..Default::default() };
        app.drain_synthetic_events_into(&mut raw);
        let mut out = ctx.run_ui(raw, |ui| app.step_ui(ui));
        out.textures_delta.clear();
        out
    };
    let rename_draft = |app: &CurveBookNativeApp| -> Result<String, String> {
        match app.runtime.window(win_id).map_err(|e| e.to_string())?.app().egui_views.app_modals.shell_action.as_ref() {
            Some(ShellActionModal::RenameSheet { title, .. }) => Ok(title.clone()),
            other => Err(format!("expected RenameSheet modal, got {other:?}")),
        }
    };

    // Render modal until settled, then click the Rename Sheet TextEdit across frames so it acquires focus.
    let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
    let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
    let input_center = app
        .inspect_meta()
        .entries
        .iter()
        .find(|e| e.widget_id == "dialog.sheet.rename.input")
        .map(|e| e.clipped_rect.center())
        .ok_or("missing dialog.sheet.rename.input in inspect_meta")?;
    let _ = step_frame(&mut app, &ctx, &mut time_secs, vec![egui::Event::PointerMoved(input_center)]);
    let _ = step_frame(
        &mut app,
        &ctx,
        &mut time_secs,
        vec![egui::Event::PointerButton { pos: input_center, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }],
    );
    let _ = step_frame(
        &mut app,
        &ctx,
        &mut time_secs,
        vec![egui::Event::PointerButton {
            pos: input_center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
    assert!(ctx.text_edit_focused(), "Rename Sheet modal TextEdit must hold egui focus");
    let gating = app.mac_menu_gating(&ctx, win_id);
    assert!(gating.has_blocking_modal && gating.text_edit_focused);

    // Type into the modal TextEdit so egui TextEdit undoer records a snapshot.
    let _ = step_frame(&mut app, &ctx, &mut time_secs, vec![egui::Event::Text(String::from("_v2"))]);
    assert_eq!(rename_draft(&app)?, "Assay_v2");

    // Select All + Cut via native menu command dispatch must act on the TextEdit, not the DataSheet.
    assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "edit.select_all", &json!({})));
    let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
    assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "edit.cut", &json!({})));
    let cut_out = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
    let cut_copied = cut_out.platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(txt) if txt == "Assay_v2"));
    assert!(cut_copied, "edit.cut must copy the focused TextEdit selection");
    assert_eq!(rename_draft(&app)?, "");

    // Undo via native menu command must restore the TextEdit draft without touching project undo stack.
    assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "edit.undo", &json!({})));
    let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
    assert_eq!(rename_draft(&app)?, "Assay_v2");

    // Redo via native menu command must re-apply the cut inside the TextEdit.
    assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "edit.redo", &json!({})));
    let _ = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
    assert_eq!(rename_draft(&app)?, "");

    // Paste via native menu command must emit ViewportCommand::RequestPaste and not paste into DataSheet.
    assert!(app.execute_menu_command_with_params(Some(&ctx), win_id, "edit.paste", &json!({})));
    let paste_out = step_frame(&mut app, &ctx, &mut time_secs, Vec::new());
    let requested_paste =
        paste_out.viewport_output.values().any(|vp| vp.commands.iter().any(|cmd| matches!(cmd, egui::ViewportCommand::RequestPaste)));
    assert!(requested_paste, "edit.paste while TextEdit focused must emit ViewportCommand::RequestPaste");

    // Underlying DataSheet cell and project undo/redo stacks must remain untouched.
    let win = app.runtime.window(win_id).map_err(|e| e.to_string())?;
    assert_eq!(win.app().session().undo_depth(), undo_depth_before);
    assert_eq!(win.app().session().redo_depth(), redo_depth_before);
    let ds = win.app().document().data_sheet(&curvebook_doc::SheetId::from("ds-1")).ok_or("missing ds-1")?;
    assert_eq!(ds.cell(curvebook_doc::CellCoord { row: 0, col: 0, subcol: 0 }).map(|c| &c.value), Some(&curvebook_doc::CellValue::Number(42.0)));
    Ok(())
}

#[test]
fn sync_canvas_viewport_preserves_fractional_pixels_per_point() -> Result<(), String> {
    let (mut app, win_id) = native_app_with_session(Session::new())?;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    app.sync_canvas_viewport(win_id, rect, 0.75);
    let vp = app.runtime.window(win_id).map_err(|e| e.to_string())?.viewport();
    assert!((vp.scale_factor - 0.75).abs() < 0.001, "scale_factor must retain 0.75, got {}", vp.scale_factor);
    assert_eq!(vp.physical_width_px(), 600);
    assert_eq!(vp.physical_height_px(), 450);
    Ok(())
}

#[test]
fn grid_paste_intent_preserves_start_coord_and_surfaces_os_clipboard_notice() -> Result<(), String> {
    use curvebook_ui_egui::egui_shell::UiIntent;
    use curvebook_ui_egui::{GridCellCoord, NoticeSeverity, StubPlatformClipboardAdapter};
    use std::sync::Arc;

    let mut session = Session::new();
    session
        .execute("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Assay", "kind": "column", "cols": 3, "rows": 5 }))
        .map_err(|e| e.to_string())?;
    session.execute("sheet.select", json!({ "sheet_id": "ds-1" })).map_err(|e| e.to_string())?;

    let stub = Arc::new(StubPlatformClipboardAdapter::new());
    stub.seed_text("777.5");
    let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: vp,
        clipboard_adapter: Some(stub),
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window_with_session(session, vp, false).map_err(|e| e.to_string())?;
    rt.window_mut(win_id)
        .map_err(|e| e.to_string())?
        .app_mut()
        .grid
        .select_single_for_sheet(&curvebook_doc::SheetId::from("ds-1"), GridCellCoord::new(0, 0, 0));

    let mut app = CurveBookNativeApp::new(rt, win_id, None);
    let ctx = egui::Context::default();
    // Context-menu paste targets clicked cell (3, 2, 0), NOT active cell (0, 0, 0) (`CB-1877`).
    app.live.pending_intents.push(UiIntent::GridPasteFromClipboard { start_coord: Some(GridCellCoord::new(3, 2, 0)) });
    assert!(app.commit_pending_intents(&ctx, win_id, false));
    let ds =
        app.runtime.window(win_id).map_err(|e| e.to_string())?.app().document().data_sheet(&curvebook_doc::SheetId::from("ds-1")).ok_or("missing")?;
    assert_eq!(ds.cell(curvebook_doc::CellCoord::new(3, 2, 0)).and_then(|c| c.active_number()), Some(777.5));
    assert!(ds.cell(curvebook_doc::CellCoord::new(0, 0, 0)).is_some_and(curvebook_doc::Cell::is_empty));

    // When OS clipboard is unavailable and fallback cache is used, paste must surface a warning notice (`CB-1967`).
    let unavail = Arc::new(StubPlatformClipboardAdapter::unavailable());
    app.runtime.set_clipboard_adapter(Box::new((*unavail).clone()));
    // Copy cell (3, 2, 0) into internal mirror while OS clipboard is unavailable.
    app.runtime
        .window_mut(win_id)
        .map_err(|e| e.to_string())?
        .app_mut()
        .grid
        .select_single_for_sheet(&curvebook_doc::SheetId::from("ds-1"), GridCellCoord::new(3, 2, 0));
    let _ = app.runtime.dispatch(crate::desktop_host::DesktopHostEvent::ClipboardCopy { window_id: win_id }).map_err(|e| e.to_string())?;
    app.live.pending_intents.push(UiIntent::GridPasteFromClipboard { start_coord: Some(GridCellCoord::new(1, 1, 0)) });
    assert!(app.commit_pending_intents(&ctx, win_id, false));
    let notice = app.window_notice(win_id).ok_or("expected OS clipboard unavailability notice on fallback paste")?;
    assert_eq!(notice.severity, NoticeSeverity::Warning);
    assert!(notice.message.contains("OS clipboard unavailable"), "unexpected notice: {}", notice.message);
    Ok(())
}

#[test]
fn background_blocked_inline_edit_keeps_editor_open_with_draft_and_explains_not_applied() -> Result<(), String> {
    use curvebook_ui_egui::egui_shell::UiIntent;
    use curvebook_ui_egui::egui_shell::data_grid::{GridInlineEditBuffer, GridInlineEditTarget};
    use curvebook_ui_egui::{GridCellCoord, NoticeSeverity};

    let mut session = Session::new();
    session
        .execute("sheet.createData", json!({ "sheet_id": "ds-bg-edit", "title": "Assay", "kind": "column", "cols": 2, "rows": 4 }))
        .map_err(|e| e.to_string())?;
    session
        .execute("table.setCell", json!({ "sheet_id": "ds-bg-edit", "row": 0, "col": 0, "subcol": 0, "value": 10.0 }))
        .map_err(|e| e.to_string())?;
    session.execute("sheet.select", json!({ "sheet_id": "ds-bg-edit" })).map_err(|e| e.to_string())?;

    let (mut app, win_id) = native_app_with_session(session)?;
    let ctx = egui::Context::default();
    let (task, _keep_tx) = super::super::background_task::test_dummy_active_task(win_id);
    app.background.active = Some(task);

    // Simulate an open inline edit whose commit was emitted during a frame while background task ran (`CB-1881`).
    {
        let win = app.runtime.window_mut(win_id).map_err(|e| e.to_string())?;
        win.app_mut().egui_views.column_grid.inline_edit = Some(GridInlineEditBuffer {
            sheet_id: curvebook_doc::SheetId::new("ds-bg-edit"),
            target: GridInlineEditTarget::Cell(GridCellCoord::new(0, 0, 0)),
            draft: String::from("99.5"),
            focused_once: true,
        });
        app.frame.bg_inline_edit_snapshot = super::super::background_task::capture_inline_edit_snapshot(win.app());
        // Simulate grid closing editor on Enter and pushing setCell + SelectGridCell intents.
        win.app_mut().egui_views.column_grid.inline_edit = None;
    }
    app.live.pending_intents.push_engine("table.setCell", json!({ "sheet_id": "ds-bg-edit", "row": 0, "col": 0, "subcol": 0, "value": 99.5 }));
    app.live
        .pending_intents
        .push(UiIntent::SelectGridCell { sheet_id: Some(curvebook_doc::SheetId::from("ds-bg-edit")), coord: GridCellCoord::new(1, 0, 0) });

    assert!(app.commit_pending_intents(&ctx, win_id, false));

    let win = app.runtime.window(win_id).map_err(|e| e.to_string())?;
    // Cell value is untouched while background task runs, AND the inline editor stayed open with "99.5"!
    let ds = win.app().document().data_sheet(&curvebook_doc::SheetId::from("ds-bg-edit")).ok_or("missing")?;
    assert_eq!(ds.cell(curvebook_doc::CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(10.0));
    let restored = win.app().egui_views.column_grid.inline_edit.as_ref().ok_or("inline editor must stay open when blocked by background task")?;
    assert_eq!(restored.draft, "99.5");
    assert!(!restored.focused_once, "restored inline editor must request focus on next frame");
    let notice = app.window_notice(win_id).ok_or("expected busy notice")?;
    assert_eq!(notice.severity, NoticeSeverity::Warning);
    assert!(notice.message.contains("not yet applied"), "notice must state edit was not applied: {}", notice.message);
    Ok(())
}

#[test]
fn background_blocked_cell_entry_comes_back_exactly_as_typed() -> Result<(), String> {
    use curvebook_ui_egui::GridCellCoord;
    use curvebook_ui_egui::egui_shell::data_grid::{GridInlineEditBuffer, GridInlineEditTarget};

    let mut session = Session::new();
    session
        .execute("sheet.createData", json!({ "sheet_id": "ds-de", "title": "Assay", "kind": "column", "cols": 2, "rows": 4 }))
        .map_err(|e| e.to_string())?;
    let (mut app, win_id) = native_app_with_session(session)?;
    let ctx = egui::Context::default();
    let (task, _keep_tx) = super::super::background_task::test_dummy_active_task(win_id);
    app.background.active = Some(task);
    {
        let win = app.runtime.window_mut(win_id).map_err(|e| e.to_string())?;
        win.app_mut().locale_preset = curvebook_ui_egui::LocalePreset::for_locale("de");
        win.app_mut().egui_views.column_grid.inline_edit = Some(GridInlineEditBuffer {
            sheet_id: curvebook_doc::SheetId::new("ds-de"),
            target: GridInlineEditTarget::Cell(GridCellCoord::new(0, 0, 0)),
            draft: String::from("1,234*"),
            focused_once: true,
        });
        app.frame.bg_inline_edit_snapshot = super::super::background_task::capture_inline_edit_snapshot(win.app());
        win.app_mut().egui_views.column_grid.inline_edit = None;
    }
    app.live.pending_intents.push_engine(
        "table.setCell",
        json!({ "sheet_id": "ds-de", "row": 0, "col": 0, "subcol": 0, "value": 1.234, "excluded": true, "decimal_separator": "," }),
    );
    assert!(app.commit_pending_intents(&ctx, win_id, false));
    let win = app.runtime.window(win_id).map_err(|e| e.to_string())?;
    let restored = win.app().egui_views.column_grid.inline_edit.as_ref().ok_or("inline editor must stay open")?;
    assert_eq!(restored.draft, "1,234*");
    Ok(())
}

#[test]
fn opening_and_saving_preferences_during_a_run_leaves_the_document_and_open_edit_alone() -> Result<(), String> {
    use curvebook_ui_egui::GridCellCoord;
    use curvebook_ui_egui::egui_shell::UiIntent;
    use curvebook_ui_egui::egui_shell::data_grid::{GridInlineEditBuffer, GridInlineEditTarget};

    let mut session = Session::new();
    session
        .execute("sheet.createData", json!({ "sheet_id": "ds-run", "title": "Assay", "kind": "column", "cols": 2, "rows": 4 }))
        .map_err(|e| e.to_string())?;
    let (mut app, win_id) = native_app_with_session(session)?;
    let (task, _keep_tx) = super::super::background_task::test_dummy_active_task(win_id);
    app.background.active = Some(task);
    let win = app.runtime.window_mut(win_id).map_err(|e| e.to_string())?;
    win.app_mut().egui_views.column_grid.inline_edit = Some(GridInlineEditBuffer {
        sheet_id: curvebook_doc::SheetId::new("ds-run"),
        target: GridInlineEditTarget::Cell(GridCellCoord::new(0, 0, 0)),
        draft: String::from("7.5"),
        focused_once: true,
    });
    let seq_before = win.app().mutation_seq();

    assert!(app.execute_menu_command_with_params(None, win_id, "app.preferences", &json!({})));
    let win = app.runtime.window(win_id).map_err(|e| e.to_string())?;
    assert!(win.app().egui_views.app_modals.preferences_open);
    assert_eq!(win.app().mutation_seq(), seq_before, "a document change here would discard the run's result");
    assert_eq!(win.app().egui_views.column_grid.inline_edit.as_ref().map(|e| e.draft.as_str()), Some("7.5"));

    // Changing the language and saving the dialog must not touch the document either.
    app.live.pending_intents.push(UiIntent::SetLocale(String::from("de")));
    app.live.pending_intents.push(UiIntent::ClosePreferences { save: true });
    app.commit_pending_intents(&egui::Context::default(), win_id, false);
    let win = app.runtime.window(win_id).map_err(|e| e.to_string())?;
    assert!(!win.app().egui_views.app_modals.preferences_open);
    assert_eq!(win.app().mutation_seq(), seq_before, "saving Preferences would discard the run's result");
    assert_eq!(win.app().egui_views.column_grid.inline_edit.as_ref().map(|e| e.draft.as_str()), Some("7.5"));
    Ok(())
}

#[test]
fn instantiate_template_save_as_on_dirty_untitled_window_saves_and_resumes_cb1864() -> Result<(), String> {
    use crate::desktop_host::{NativeFileDialogAdapter, NativeFileDialogRequest};
    use curvebook_platform::sync::Mutex;
    use curvebook_ui_egui::egui_shell::app_modals::{UnsavedChangesPromptContext, UnsavedCloseAction};
    use std::path::PathBuf;
    use std::sync::Arc;

    #[derive(Debug)]
    struct QueuePicker(Arc<Mutex<std::collections::VecDeque<Option<PathBuf>>>>);
    impl NativeFileDialogAdapter for QueuePicker {
        fn pick(&self, _req: &NativeFileDialogRequest) -> Result<Option<PathBuf>, String> {
            Ok(self.0.lock().map_err(|e| e.to_string())?.pop_front().flatten())
        }
    }

    let tmp_dir = std::env::temp_dir().join(format!("cb1864-save-as-resume-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let save_path = tmp_dir.join("saved_before_template.curvebook");
    let tpl_path = tmp_dir.join("assay.cbtemplate");

    let mut tpl_session = Session::new();
    tpl_session
        .execute("sheet.createData", json!({ "sheet_id": "ds-tpl", "title": "Template Assay", "kind": "column", "cols": 2, "rows": 3 }))
        .map_err(|e| e.to_string())?;
    tpl_session.execute("project.saveTemplate", json!({ "path": tpl_path.to_string_lossy() })).map_err(|e| e.to_string())?;

    let mut dirty = Session::new();
    dirty
        .execute("sheet.createData", json!({ "sheet_id": "ds-unsaved", "title": "Unsaved Work", "kind": "column", "cols": 1, "rows": 2 }))
        .map_err(|e| e.to_string())?;
    let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
    let picks = Arc::new(Mutex::new(std::collections::VecDeque::from([None, Some(save_path.clone())])));
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: vp,
        ..DesktopHostConfig::default()
    });
    rt.set_file_dialog_adapter(Arc::new(QueuePicker(Arc::clone(&picks))));
    let win_id = rt.open_window_with_session(dirty, vp, false).map_err(|e| e.to_string())?;
    let mut app = CurveBookNativeApp::new(rt, win_id, None);
    let ctx = egui::Context::default();

    // 1. Cancelling Save As leaves dirty project intact and clears queued template params.
    app.runtime.window_mut(win_id).map_err(|e| e.to_string())?.app_mut().egui_views.app_modals.pending_template_params =
        Some(json!({ "path": tpl_path.to_string_lossy() }));
    app.apply_egui_unsaved_close_action(&ctx, win_id, UnsavedCloseAction::Save, Some(UnsavedChangesPromptContext::InstantiateTemplate));
    {
        let win = app.runtime.window(win_id).map_err(|e| e.to_string())?;
        assert!(win.has_unsaved_changes());
        assert!(win.app().document().data_sheet(&curvebook_doc::SheetId::new("ds-unsaved")).is_some());
        assert!(win.app().egui_views.app_modals.pending_template_params.is_none());
    }

    // 2. Completing Save As saves the dirty project AND immediately instantiates the template.
    app.runtime.window_mut(win_id).map_err(|e| e.to_string())?.app_mut().egui_views.app_modals.pending_template_params =
        Some(json!({ "path": tpl_path.to_string_lossy() }));
    app.apply_egui_unsaved_close_action(&ctx, win_id, UnsavedCloseAction::Save, Some(UnsavedChangesPromptContext::InstantiateTemplate));
    {
        let win = app.runtime.window(win_id).map_err(|e| e.to_string())?;
        assert!(save_path.exists(), "dirty untitled project must be saved before template instantiation");
        assert!(win.app().document().data_sheet(&curvebook_doc::SheetId::new("ds-tpl")).is_some(), "template must be instantiated after save");
        assert!(win.app().document().data_sheet(&curvebook_doc::SheetId::new("ds-unsaved")).is_none());
        assert!(win.app().egui_views.app_modals.pending_template_params.is_none());
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(())
}

/// Native app showing XY table `A` of tables `A` and `B`, with an editor open in `A` and a run in progress.
fn app_editing_during_a_run(
    target: curvebook_ui_egui::egui_shell::data_grid::GridInlineEditTarget,
) -> Result<(CurveBookNativeApp, crate::desktop_host::DesktopWindowId, egui::Context, Box<dyn std::any::Any>), String> {
    let mut session = Session::new();
    for id in ["A", "B"] {
        let params = json!({ "sheet_id": id, "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false });
        session.execute("sheet.createData", params).map_err(|e| e.to_string())?;
    }
    session.execute("sheet.select", json!({ "sheet_id": "A" })).map_err(|e| e.to_string())?;
    let (mut app, win_id) = native_app_with_session(session)?;
    let ctx = egui::Context::default();
    let views = &mut app.runtime.window_mut(win_id).map_err(|e| e.to_string())?.app_mut().egui_views;
    views.launcher_open = false;
    views.column_grid.inline_edit = Some(curvebook_ui_egui::egui_shell::data_grid::GridInlineEditBuffer {
        sheet_id: curvebook_doc::SheetId::new("A"),
        target,
        draft: String::from("7.5"),
        focused_once: false,
    });
    app.runtime.window_mut(win_id).map_err(|e| e.to_string())?.app_mut().nav.welcome.open = false;
    frame(&mut app, &ctx, Vec::new());
    frame(&mut app, &ctx, Vec::new());
    let (task, keep) = super::super::background_task::test_dummy_active_task(win_id);
    app.background.active = Some(task);
    Ok((app, win_id, ctx, keep))
}

fn frame(app: &mut CurveBookNativeApp, ctx: &egui::Context, events: Vec<egui::Event>) {
    let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0)));
    ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| app.step_ui(ui)).textures_delta.clear();
}

#[test]
fn edit_blocked_by_a_run_is_kept_for_its_table_when_another_table_is_opened() -> Result<(), String> {
    use curvebook_doc::{CellCoord, SheetId};
    use curvebook_ui_egui::egui_shell::data_grid::GridInlineEditTarget;

    let target = GridInlineEditTarget::Cell(curvebook_ui_egui::GridCellCoord::new(0, 0, 0));
    let (mut app, win_id, ctx, _keep) = app_editing_during_a_run(target)?;
    let select = |app: &mut CurveBookNativeApp, id: &str| {
        app.live.pending_intents.push_engine("sheet.select", json!({ "sheet_id": id }));
        for _ in 0..4 {
            frame(app, &ctx, Vec::new());
        }
    };
    let first_cell = |app: &CurveBookNativeApp, id: &str| -> Result<Option<f64>, String> {
        let doc = app.runtime.window(win_id).map_err(|e| e.to_string())?.app().document();
        Ok(doc.data_sheet(&SheetId::new(id)).ok_or("missing table")?.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()))
    };

    select(&mut app, "B");
    let grid = &app.runtime.window(win_id).map_err(|e| e.to_string())?.app().egui_views.column_grid;
    assert!(grid.inline_edit.is_none(), "no editor may appear over the other table");
    assert_eq!(grid.kept_edits.iter().map(|e| (e.sheet_id.as_str(), e.draft.as_str())).collect::<Vec<_>>(), [("A", "7.5")]);
    assert_eq!((first_cell(&app, "A")?, first_cell(&app, "B")?), (None, None));

    select(&mut app, "A");
    let grid = &app.runtime.window(win_id).map_err(|e| e.to_string())?.app().egui_views.column_grid;
    assert_eq!(grid.inline_edit.as_ref().map(|e| e.draft.as_str()), Some("7.5"), "the editor must reopen with its table");
    assert!(grid.kept_edits.is_empty());

    // Kept again, then written to its own table by the first command after the run.
    select(&mut app, "B");
    app.background.active = None;
    app.flush_open_edits(Some(&ctx), win_id)?;
    assert_eq!((first_cell(&app, "A")?, first_cell(&app, "B")?), (Some(7.5), None));
    Ok(())
}

#[test]
fn enter_or_tab_in_a_blocked_edit_leaves_the_selection_on_the_reopened_cell() -> Result<(), String> {
    use curvebook_ui_egui::egui_shell::data_grid::GridInlineEditTarget;

    let a = curvebook_doc::SheetId::new("A");
    for key in [egui::Key::Enter, egui::Key::Tab] {
        let target = GridInlineEditTarget::XCell { row: 1, subcol: 0 };
        let (mut app, win_id, ctx, _keep) = app_editing_during_a_run(target)?;
        app.runtime.window_mut(win_id).map_err(|e| e.to_string())?.app_mut().grid.select_x_cell_for_sheet(&a, 1, 0);
        frame(&mut app, &ctx, Vec::new());
        let press = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        frame(&mut app, &ctx, vec![press]);
        frame(&mut app, &ctx, Vec::new());
        let ui = app.runtime.window(win_id).map_err(|e| e.to_string())?.app();
        assert_eq!(ui.egui_views.column_grid.inline_edit.as_ref().map(|e| (e.target, e.draft.as_str())), Some((target, "7.5")), "{key:?}");
        assert_eq!(ui.grid.active_x_cell_for_sheet(&a), Some((1, 0)), "{key:?}");
    }
    Ok(())
}

#[test]
fn background_guard_and_mac_menu_fingerprint_and_window_switcher_grid_flush() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{CellCoord, SheetId};
    use curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot;
    use curvebook_ui_egui::egui_shell::data_grid::{GridInlineEditBuffer, GridInlineEditTarget};

    // 1. F29 / reviewer #8a: read-only ui.* commands are allowed during background tasks while ui.table.* mutators are blocked.
    for allowed in ["ui.clipboard.copyForSlides", "ui.applyPipeline.open", "ui.export.allTablesCsv"] {
        assert!(!crate::desktop_host::command_may_mutate_for_background_guard(allowed), "`{allowed}` must not be blocked");
    }
    for blocked in ["ui.table.clear", "ui.table.deleteRows", "ui.table.sortRowsAsc", "table.pasteTranspose"] {
        assert!(crate::desktop_host::command_may_mutate_for_background_guard(blocked), "`{blocked}` must be blocked");
    }

    // 2. F29 / blind-host #8: MacMenuFingerprint detects Welcome Hub, Gallery, Launcher, split focus, and secondary selection.
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "A", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false }))?;
    s.execute("sheet.createData", json!({ "sheet_id": "B", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false }))?;
    s.execute("sheet.select", json!({ "sheet_id": "A" }))?;
    let (mut app, win1) = native_app_with_session(s)?;
    let gating = crate::mac_menu::MacMenuGating::default();
    let base_fp = MacMenuFingerprint::capture(app.runtime.window(win1)?, gating);
    assert!(base_fp.matches_window(app.runtime.window(win1)?, gating));

    app.runtime.window_mut(win1)?.app_mut().nav.welcome.open = true;
    assert!(!base_fp.matches_window(app.runtime.window(win1)?, gating), "welcome.open must invalidate fingerprint");
    app.runtime.window_mut(win1)?.app_mut().nav.welcome.open = false;

    app.runtime.window_mut(win1)?.app_mut().nav.gallery.open = true;
    assert!(!base_fp.matches_window(app.runtime.window(win1)?, gating), "gallery.open must invalidate fingerprint");
    app.runtime.window_mut(win1)?.app_mut().nav.gallery.open = false;

    app.runtime.window_mut(win1)?.app_mut().egui_views.launcher_open = true;
    assert!(!base_fp.matches_window(app.runtime.window(win1)?, gating), "launcher_open must invalidate fingerprint");
    app.runtime.window_mut(win1)?.app_mut().egui_views.launcher_open = false;

    {
        let ui = app.runtime.window_mut(win1)?.app_mut();
        ui.split.enabled = true;
        ui.split.primary_sheet_id = Some(SheetId::new("A"));
        ui.split.secondary_sheet_id = Some(SheetId::new("B"));
    }
    let split_fp = MacMenuFingerprint::capture(app.runtime.window(win1)?, gating);
    assert!(!base_fp.matches_window(app.runtime.window(win1)?, gating), "split.enabled must invalidate fingerprint");
    app.runtime.window_mut(win1)?.app_mut().egui_views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
    assert!(!split_fp.matches_window(app.runtime.window(win1)?, gating), "focused_split_pane change must invalidate fingerprint");

    // F36 / reviewer-2 #6: copied_graph_style and Info constant selection invalidate MacMenuFingerprint.
    let before_style_fp = MacMenuFingerprint::capture(app.runtime.window(win1)?, gating);
    app.runtime.window_mut(win1)?.app_mut().copied_graph_style = Some(curvebook_doc::GraphStyleSnapshot::default());
    assert!(!before_style_fp.matches_window(app.runtime.window(win1)?, gating), "copied_graph_style must invalidate fingerprint");
    app.runtime.window_mut(win1)?.app_mut().copied_graph_style = None;

    {
        let ui = app.runtime.window_mut(win1)?.app_mut();
        ui.split.enabled = false;
        let _ = ui.execute_command("info.create", json!({ "sheet_id": "info-1", "title": "Info 1" }))?;
        let _ = ui.execute_command("info.setConstant", json!({ "sheet_id": "info-1", "name": "Batch", "value": "A1" }))?;
        let _ = ui.execute_command("info.create", json!({ "sheet_id": "info-empty", "title": "Empty Info" }))?;
        let default_keys: Vec<String> =
            ui.document().info_sheet(&SheetId::new("info-empty")).map(|s| s.constants.iter().map(|c| c.name.clone()).collect()).unwrap_or_default();
        for name in default_keys {
            let _ = ui.execute_command("info.removeConstant", json!({ "sheet_id": "info-empty", "name": name }))?;
        }
        let _ = ui.execute_command("sheet.select", json!({ "sheet_id": "info-1" }))?;
        ui.egui_views.info_view.clear_selection();
    }
    let fp_info_unselected = MacMenuFingerprint::capture(app.runtime.window(win1)?, gating);
    {
        let ui = app.runtime.window_mut(win1)?.app_mut();
        ui.egui_views.info_view.select_row_for_sheet(&SheetId::new("info-1"), 0);
    }
    let fp_info_with_const = MacMenuFingerprint::capture(app.runtime.window(win1)?, gating);
    assert_ne!(
        fp_info_unselected.flags, fp_info_with_const.flags,
        "MacMenuFingerprint.flags must track info_remove_constant_enabled transition false -> true on row select"
    );
    {
        let ui = app.runtime.window_mut(win1)?.app_mut();
        let _ = ui.execute_command("sheet.select", json!({ "sheet_id": "info-empty" }))?;
        assert!(ui.document().info_sheet(&SheetId::new("info-empty")).is_some_and(|s| s.constants.is_empty()));
    }
    let fp_info_empty = MacMenuFingerprint::capture(app.runtime.window(win1)?, gating);
    assert_ne!(
        fp_info_with_const.flags, fp_info_empty.flags,
        "MacMenuFingerprint.flags must track info_remove_constant_enabled transition true -> false across Info sheets"
    );

    // F36 / reviewer-2 #5: `ui.split.toggle:two_up` (:variant form) is blocked during a background run with an open grid inline edit.
    {
        let ui = app.runtime.window_mut(win1)?.app_mut();
        let _ = ui.execute_command("sheet.select", json!({ "sheet_id": "A" }))?;
        ui.egui_views.column_grid.inline_edit = Some(GridInlineEditBuffer {
            sheet_id: SheetId::new("A"),
            target: GridInlineEditTarget::Cell(curvebook_ui_egui::GridCellCoord::new(0, 0, 0)),
            draft: String::from("19.5"),
            focused_once: true,
        });
    }
    let (bg_task, _bg_keep) = super::super::background_task::test_dummy_active_task(win1);
    app.background.active = Some(bg_task);
    let ctx_bg = egui::Context::default();
    assert!(
        !app.execute_menu_command_with_params(Some(&ctx_bg), win1, "ui.split.toggle:two_up", &json!({})),
        "ui.split.toggle:two_up must be blocked during background task with open grid inline edit"
    );
    assert!(!app.runtime.window(win1)?.app().split.enabled, "blocked ui.split.toggle:two_up must not enable split view");
    app.background.active = None;
    app.runtime.window_mut(win1)?.app_mut().egui_views.column_grid.inline_edit = None;

    // 3. F29 / blind-host #8: window switcher flushes pending grid inline edits to the originating window's table.
    let mut s2 = Session::new();
    s2.execute("sheet.createData", json!({ "sheet_id": "W2", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false }))?;
    let win2 = app.runtime.open_window_with_session(s2, ViewportMetrics::new(1024.0, 720.0, 1.0), false)?;
    assert!(app.runtime.focus_window(win1)?);
    app.runtime.window_mut(win1)?.app_mut().egui_views.column_grid.inline_edit = Some(GridInlineEditBuffer {
        sheet_id: SheetId::new("A"),
        target: GridInlineEditTarget::Cell(curvebook_ui_egui::GridCellCoord::new(0, 0, 0)),
        draft: String::from("42.5"),
        focused_once: true,
    });
    let ctx = egui::Context::default();
    app.apply_window_switcher_action(&ctx, Some(win2), None);
    assert_eq!(app.runtime.focused_window_id(), Some(win2));
    let w1_val = app
        .runtime
        .window(win1)?
        .app()
        .document()
        .data_sheet(&SheetId::new("A"))
        .and_then(|ds| ds.cell(CellCoord::new(0, 0, 0)))
        .and_then(|c| c.active_number());
    let w2_val = app
        .runtime
        .window(win2)?
        .app()
        .document()
        .data_sheet(&SheetId::new("W2"))
        .and_then(|ds| ds.cell(CellCoord::new(0, 0, 0)))
        .and_then(|c| c.active_number());
    assert_eq!(w1_val, Some(42.5), "window switch must flush win1's pending grid inline edit to win1 Table A");
    assert_eq!(w2_val, None, "window switch must not leak win1's inline edit into win2 Table W2");
    Ok(())
}

/// Every way to close a window whose recovery lock is gone must offer *Close Anyway*, on the window
/// that lost it.
#[test]
fn every_close_path_offers_close_anyway_when_the_recovery_lock_is_lost() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("cb-lost-lock-{}-{}", std::process::id(), crate::desktop_host::current_epoch_ms()));
    std::fs::create_dir_all(&root)?;
    let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: vp,
        recovery_root: Some(root.clone()),
        ..DesktopHostConfig::default()
    });
    let healthy = rt.open_window(None, vp)?;
    let lost = rt.open_window(None, vp)?;
    let lock = rt.window(lost)?.recovery_dir().ok_or("no recovery folder")?.join(curvebook_format::LOCKFILE_NAME);
    std::fs::remove_file(lock)?;
    let mut app = CurveBookNativeApp::new(rt, lost, None);

    let offers_close_anyway = |app: &mut CurveBookNativeApp, id| -> Result<bool, String> {
        let modals = &mut app.runtime.window_mut(id).map_err(|e| e.to_string())?.app_mut().egui_views.app_modals;
        let offered = std::mem::take(&mut modals.unsaved_changes_open) && modals.recovery_lock_lost_detail.take().is_some();
        app.lifecycle.close_dialog_open = false;
        Ok(offered)
    };

    app.resume_window_close_after_save(None, lost);
    assert!(offers_close_anyway(&mut app, lost)?, "closing after a save");
    app.execute_menu_command(None, lost, "window.close");
    assert!(offers_close_anyway(&mut app, lost)?, "closing from the menu");

    // Quitting from the healthy window fails on the other one, so that one shows the dialog.
    app.runtime.focus_window(healthy)?;
    app.execute_menu_command(None, healthy, "app.quit");
    assert!(offers_close_anyway(&mut app, lost)?, "quitting");
    assert_eq!(app.active_window_id(), lost);

    drop(app);
    std::fs::remove_dir_all(&root)?;
    Ok(())
}
