//! Multi-window lifecycle, switcher, quit confirmation, crash recovery journals, zero-copy frames, and path policy.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;

use curvebook::desktop_host::{
    CloseDisposition, DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime, NativeFileDialogAdapter, StubNativeFileDialogAdapter,
    current_epoch_ms, default_recovery_ttl_ms, dir_has_unrecovered_crash, find_stale_recovery_dirs, open_document_from_files,
    open_fresh_journal_for_seeded_session,
};
use curvebook::gui_window::CurveBookNativeApp;
use curvebook::mac_menu::localized_app_submenu_labels;
use curvebook_doc::{CellCoord, SheetId};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::save_project_file;
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::{StubPlatformClipboardAdapter, UiApp};
use eframe::egui::{self, Key, Modifiers, Vec2, ViewportCommand};
use serde_json::json;

use crate::common::{NativeHarness, TempDirGuard, build_col_doc, build_xy_doc};

fn new_en_runtime(recovery_root: Option<PathBuf>) -> DesktopHostRuntime {
    DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        locale_override: Some(String::from("en")),
        recovery_root,
        initial_viewport: ViewportMetrics::new(1280.0, 820.0, 1.0),
        ..DesktopHostConfig::default()
    })
}

#[test]
fn multi_window_switcher_and_app_quit_walks_all_dirty_windows() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-multiwin-quit")?;
    let mut rt = new_en_runtime(None);
    let w1 = rt.open_window(None, ViewportMetrics::new(1280.0, 820.0, 1.0))?;
    rt.window_mut(w1)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-w1", "title": "Win1 Unsaved", "kind": "xy" }))?;
    let w2 =
        rt.dispatch(DesktopHostEvent::MenuAction { window_id: w1, command_id: String::from("window.new") })?.opened_window_id.ok_or("missing w2")?;
    rt.window_mut(w2)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-w2", "title": "Win2 Unsaved", "kind": "xy" }))?;
    assert_eq!((rt.window_count(), rt.focused_window_id()), (2, Some(w2)));

    let (save_w2, save_w1) = (dir.child("win2.curvebook"), dir.child("win1.curvebook"));
    let adapter = Arc::new(StubNativeFileDialogAdapter::new());
    adapter.push_response("project.save", Some(save_w2.clone()));
    adapter.push_response("project.save", Some(save_w1.clone()));
    rt.set_file_dialog_adapter(adapter as Arc<dyn NativeFileDialogAdapter>);

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, w1, None), Vec2::new(1280.0, 820.0));
    h.settle(4);
    let (w1_rect, _) = h.app.window_switcher_button_rects(w1).ok_or("missing switcher w1")?;
    let (w2_rect, _) = h.app.window_switcher_button_rects(w2).ok_or("missing switcher w2")?;
    assert!(h.app.is_window_switcher_visible() && !w1_rect.intersects(w2_rect));

    let _ = h.click_rect(w1_rect);
    assert_eq!(h.app.runtime().focused_window_id(), Some(w1));
    let _ = h.click_rect(w2_rect);
    assert_eq!(h.app.runtime().focused_window_id(), Some(w2));

    let w3 = h
        .app
        .runtime_mut()
        .dispatch(DesktopHostEvent::MenuAction { window_id: w2, command_id: String::from("window.new") })?
        .opened_window_id
        .ok_or("missing w3")?;
    h.settle(4);
    assert_eq!(
        h.app.runtime_mut().dispatch(DesktopHostEvent::MenuAction { window_id: w3, command_id: String::from("window.close") })?.close_disposition,
        Some(CloseDisposition::Closed)
    );
    assert_eq!(h.app.runtime().window_count(), 2);

    let _ = h.app.runtime_mut().focus_window(w2)?;
    h.settle(4);
    h.app.trigger_menu_action(&h.ctx, "file.quit");
    h.settle(4);
    assert!(h.app.close_dialog_open() && !h.app.close_confirmed());
    let _ = h.click_widget("dialog.button.cancel")?;
    assert!(!h.app.close_dialog_open() && !h.app.close_confirmed() && h.app.runtime().window_count() == 2);

    let _ = h.key_down(Key::Q, Modifiers::COMMAND);
    assert!(h.app.close_dialog_open() && h.app.runtime().focused_window_id() == Some(w2));
    let _ = h.click_widget("dialog.button.save")?;
    assert!(
        save_w2.exists()
            && h.app.runtime().window_count() == 1
            && h.app.runtime().focused_window_id() == Some(w1)
            && h.app.close_dialog_open()
            && !h.app.close_confirmed()
    );
    let cmds = h.click_widget("dialog.button.save")?;
    assert!(
        save_w1.exists()
            && h.app.runtime().window_count() == 0
            && h.app.close_confirmed()
            && cmds.iter().any(|c| matches!(c, ViewportCommand::Close))
    );
    Ok(())
}

#[test]
fn clean_multi_window_app_quit_and_startup_recovery_focus_preservation() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-clean-quit")?;
    let recovery_root = dir.child("recovery");
    {
        let mut crashed = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(recovery_root.clone()), ..DesktopHostConfig::default() });
        let cw = crashed.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;
        crashed
            .window_mut(cw)?
            .execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-crash", "title": "Recovered Table", "kind": "xy" }))?;
        std::mem::forget(crashed);
    }

    let mut rt = new_en_runtime(Some(recovery_root));
    let cli_win = rt.open_window_with_session(
        Session::from_document(build_xy_doc("ds-xy", "Dose", &[(1.0, 10.0), (2.0, 22.0)])?),
        ViewportMetrics::new(1280.0, 820.0, 1.0),
        false,
    )?;
    let recovered = rt.recover_stale_journals(
        ViewportMetrics::new(1280.0, 820.0, 1.0),
        current_epoch_ms().saturating_add(default_recovery_ttl_ms()).saturating_add(100),
    )?;
    assert!(!recovered.is_empty());
    let _ = rt.focus_window(cli_win)?;
    assert_eq!((rt.focused_window_id(), rt.window_count()), (Some(cli_win), 1 + recovered.len()));

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, cli_win, None), Vec2::new(1280.0, 820.0));
    h.settle(4);
    assert!(
        h.app.is_window_switcher_visible()
            && h.app.window_switcher_button_rects(cli_win).is_some()
            && h.app.window_switcher_button_rects(recovered[0]).is_some()
    );

    let mut clean_rt = new_en_runtime(None);
    let (c1, c2) = (
        clean_rt.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?,
        clean_rt.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?,
    );
    assert_ne!(c1, c2);
    let mut clean_h = NativeHarness::with_screen(CurveBookNativeApp::new(clean_rt, c1, None), Vec2::new(1280.0, 820.0));
    clean_h.settle(4);
    let quit_cmds = clean_h.key_down(Key::Q, Modifiers::COMMAND);
    assert!(
        clean_h.app.runtime().window_count() == 0 && clean_h.app.close_confirmed() && quit_cmds.iter().any(|c| matches!(c, ViewportCommand::Close))
    );
    Ok(())
}

#[test]
fn menu_ui_command_checkpoints_recovery_journal_across_crash() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-menu-checkpoint")?;
    let rec_root = dir.child("recovery");
    let vp = ViewportMetrics::new(1280.0, 800.0, 2.0);
    let target_graph_id = {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(rec_root.clone()), ..DesktopHostConfig::default() });
        let win_id = rt.open_window(None, vp)?;
        let gid = {
            let win = rt.window_mut(win_id)?;
            win.execute_and_journal("sheet.createData", json!({ "sheet_id": "b2-ds", "kind": "column", "cols": 1, "rows": 3, "auto_graph": true }))?;
            let gid = win.app().document().graph_sheets.first().ok_or("missing auto graph")?.id.clone();
            win.execute_and_journal("sheet.select", json!({ "sheet_id": gid.as_str() }))?;
            gid
        };
        let before_w = rt.window(win_id)?.app().document().graph_sheet(&gid).ok_or("missing graph")?.spec.canvas_size_pt.width;
        let outcome = rt.dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from("ui.canvas.applyPreset") })?;
        let win = rt.window(win_id)?;
        let after_w = win.app().document().graph_sheet(&gid).ok_or("missing graph")?.spec.canvas_size_pt.width;
        assert!(
            outcome.handled
                && outcome.action == "menu.ui_command"
                && (after_w - before_w).abs() > 1.0
                && win.dirty_commands().iter().any(|c| c == "ui.canvas.applyPreset")
        );
        gid
    };

    let mut rec_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let rec_id = rec_rt.recover_window_from_dir(rec_root, vp, u64::MAX / 2)?;
    let rec_win = rec_rt.window(rec_id)?;
    let w = rec_win.app().document().graph_sheet(&target_graph_id).ok_or("missing recovered graph")?.spec.canvas_size_pt.width;
    assert!(rec_win.recovered_from_crash() && (w - (88.0 * 72.0 / 25.4)).abs() < 0.25);
    rec_rt.close_all_force()?;
    Ok(())
}

#[test]
fn pasted_graph_style_survives_a_crash() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-paste-style-checkpoint")?;
    let rec_root = dir.child("recovery");
    let vp = ViewportMetrics::new(1280.0, 800.0, 2.0);
    let palette = |rt: &DesktopHostRuntime, id| -> Result<_, Box<dyn std::error::Error>> {
        Ok(rt.window(id)?.app().document().graph_sheet(&curvebook_doc::SheetId::new("g2")).ok_or("missing graph")?.spec.palette)
    };
    let pasted = {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(rec_root.clone()), ..DesktopHostConfig::default() });
        let win_id = rt.open_window(None, vp)?;
        let win = rt.window_mut(win_id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "d", "kind": "xy", "auto_graph": false }))?;
        win.execute_and_journal("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d", "kind": "xy" }))?;
        win.execute_and_journal("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d", "kind": "xy" }))?;
        win.execute_and_journal("graph.setSpec", json!({ "sheet_id": "g1", "spec": { "palette": "PaulTolMuted" } }))?;
        for (sheet, command) in [("g1", "edit.copyGraphStyle"), ("g2", "edit.pasteGraphStyle")] {
            rt.window_mut(win_id)?.execute_and_journal("sheet.select", json!({ "sheet_id": sheet }))?;
            rt.dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from(command) })?;
        }
        palette(&rt, win_id)?
    };

    let mut rec_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let rec_id = rec_rt.recover_window_from_dir(rec_root, vp, u64::MAX / 2)?;
    assert_eq!(format!("{pasted:?}"), "PaulTolMuted");
    assert_eq!(palette(&rec_rt, rec_id)?, pasted);
    rec_rt.close_all_force()?;
    Ok(())
}

#[test]
fn render_frame_shares_rgba_arc_zero_copy_with_last_frame() -> Result<(), Box<dyn std::error::Error>> {
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let wid = rt.open_window(None, ViewportMetrics::new(640.0, 400.0, 2.0))?;
    let frame = rt.dispatch(DesktopHostEvent::RedrawRequested { window_id: wid })?.frame.ok_or("missing frame")?;
    let cached = rt.window(wid)?.last_frame().ok_or("missing cached frame")?;
    assert!(Arc::ptr_eq(&frame.rgba_bytes, &cached.rgba_bytes));
    let decoded: curvebook::desktop_host::DesktopFrameOutput = serde_json::from_str(&serde_json::to_string(&frame)?)?;
    assert_eq!((decoded.width_px, decoded.rgba_bytes.len()), (frame.width_px, frame.rgba_bytes.len()));
    Ok(())
}

#[test]
fn recovery_attaches_cli_file_preserves_crashes_and_scans_stale_dirs() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-rec-stale")?;
    let (rec_root, clean_sub, proj_path) = (dir.child("recovery-root"), dir.child("clean-sub-root"), dir.child("opened.curvebook"));
    let vp = ViewportMetrics::new(1280.0, 800.0, 2.0);
    save_project_file(&proj_path, &build_col_doc("open-s1", "Opened", &[("A", &[1.0, 2.0])])?)?;

    {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(clean_sub.clone()), ..DesktopHostConfig::default() });
        let w1 = rt.open_window(Some(proj_path.clone()), vp)?;
        assert!(rt.window(w1)?.has_recovery_journal());
        rt.window_mut(w1)?.execute_and_journal("table.setCell", json!({ "sheet_id": "open-s1", "row": 0, "col": 0, "value": 31.25 }))?;
    }
    let mut recheck = DesktopHostRuntime::new(DesktopHostConfig::default());
    let rec_open = recheck.recover_window_from_dir(clean_sub, vp, u64::MAX / 2)?;
    assert_eq!(
        recheck
            .window(rec_open)?
            .app()
            .document()
            .data_sheet(&SheetId::new("open-s1"))
            .and_then(|s| s.cell(CellCoord::new(0, 0, 0)))
            .and_then(|c| c.active_number()),
        Some(31.25)
    );
    recheck.close_all_force()?;

    let (win2_crash_dir, pid_crash_dir) = (rec_root.join("win-2"), rec_root.join("instance-99999-win-1"));
    {
        let (mut s2, mut j2, _) = Session::open_dir_with_recovery(&win2_crash_dir, "crashed-win2", 1_000, 100)?;
        s2.execute_and_record(&mut j2, "sheet.createData", json!({ "sheet_id": "win2-lost", "title": "Win2 Crashed" }))?;
        s2.execute_and_record(&mut j2, "table.setCell", json!({ "sheet_id": "win2-lost", "row": 0, "col": 0, "value": 64.5 }))?;
        drop(j2.abandon());
        let (mut sp, mut jp, _) = Session::open_dir_with_recovery(&pid_crash_dir, "crashed-inst", 1_000, 100)?;
        sp.execute_and_record(&mut jp, "sheet.createData", json!({ "sheet_id": "inst-lost", "title": "Inst Crashed" }))?;
        drop(jp.abandon());
    }

    let now_stale = 10_000_000;
    assert!(dir_has_unrecovered_crash(&win2_crash_dir, now_stale) && dir_has_unrecovered_crash(&pid_crash_dir, now_stale));
    assert_eq!(find_stale_recovery_dirs(&rec_root, now_stale), vec![pid_crash_dir, win2_crash_dir.clone()]);

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(rec_root.clone()), ..DesktopHostConfig::default() });
    let w1 = rt.open_window(None, vp)?;
    let w2 = rt.open_window(Some(proj_path), vp)?;
    assert!(
        rt.window(w1)?.recovery_dir().map(std::path::Path::to_path_buf) == Some(rec_root)
            && !rt.window(w2)?.recovered_from_crash()
            && rt.window(w2)?.recovery_dir() != Some(win2_crash_dir.as_path())
            && dir_has_unrecovered_crash(&win2_crash_dir, now_stale)
    );
    let recovered = rt.recover_stale_journals(vp, now_stale)?;
    assert_eq!(recovered.len(), 2);
    assert!(recovered.iter().any(|&id| rt.window(id).is_ok_and(|w| w.app().document().data_sheet(&SheetId::new("inst-lost")).is_some())));
    assert!(recovered.iter().any(|&id| rt.window(id).is_ok_and(|w| {
        w.app().document().data_sheet(&SheetId::new("win2-lost")).and_then(|s| s.cell(CellCoord::new(0, 0, 0))).and_then(|c| c.active_number())
            == Some(64.5)
    })));
    rt.close_all_force()?;
    Ok(())
}

#[test]
fn secondary_window_close_and_menu_bar_visibility() -> Result<(), Box<dyn std::error::Error>> {
    let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { in_window_menus: true, new_instance: true, ..DesktopHostConfig::default() });
    let w1 = rt.open_window(None, vp)?;
    rt.window_mut(w1)?.execute_and_journal("table.importCsv", json!({ "csv": "X,Y\n1,2\n" }))?;
    let w2 = rt.open_window(None, vp)?;
    assert_eq!((rt.window_count(), rt.focused_window_id()), (2, Some(w2)));

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, w1, None), egui::vec2(960.0, 640.0));
    let close_raw = || {
        let mut raw = egui::RawInput::default();
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
        raw
    };
    let out1 = h.step_raw(close_raw());
    assert!(
        h.app.runtime().window_count() == 1
            && !h.app.close_confirmed()
            && h.app.runtime().window(w1)?.has_unsaved_changes()
            && out1.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.commands.contains(&ViewportCommand::CancelClose))
    );
    let _ = h.step_raw(close_raw());
    assert!(h.app.close_dialog_open() && !h.app.close_confirmed());

    let (mut h_vis, wv) =
        NativeHarness::from_config(DesktopHostConfig { in_window_menus: true, initial_viewport: vp, ..DesktopHostConfig::default() }, None)?;
    let _ = h_vis.step_events(Vec::new());
    let visible_h = h_vis.app.runtime().window(wv)?.viewport().logical_height;
    assert!(
        h_vis.app.runtime().window(wv)?.chrome_state().menu_bar_visible
            && visible_h < 630.0
            && h_vis.app.inspect_meta().find_by_widget_id("menu.file").is_some()
    );

    let (mut h_hid, wh) =
        NativeHarness::from_config(DesktopHostConfig { in_window_menus: false, initial_viewport: vp, ..DesktopHostConfig::default() }, None)?;
    let _ = h_hid.step_events(Vec::new());
    let hid_h = h_hid.app.runtime().window(wh)?.viewport().logical_height;
    assert!(
        !h_hid.app.runtime().window(wh)?.chrome_state().menu_bar_visible
            && (visible_h - hid_h - 10.0).abs() <= 1.0
            && h_hid.app.inspect_meta().find_by_widget_id("menu.file").is_none()
            && h_hid.app.inspect_meta().find_by_widget_id("toolbar.project_title").is_some()
    );
    Ok(())
}

#[test]
fn unified_zoom_dirty_policy_and_localized_submenu_checks() -> Result<(), Box<dyn std::error::Error>> {
    let mut zoom_app = UiApp::new();
    zoom_app.canvas_dialogs.canvas.set_zoom(100.0);
    zoom_app.canvas_dialogs.pan_zoom.set_zoom_percent(5000.0);
    assert!((zoom_app.canvas_dialogs.canvas.zoom - 32.0).abs() < f64::EPSILON && (zoom_app.canvas_dialogs.pan_zoom.zoom - 32.0).abs() < f64::EPSILON);

    let tmp = TempDirGuard::new("cb-unified-host")?;
    let (csv_path, archive_path, tpl_path) = (tmp.child("startup.csv"), tmp.child("drop-target.curvebook"), tmp.child("startup.cbtemplate"));
    std::fs::write(&csv_path, "X,Y\n1,2\n3,4\n")?;
    let mut save_sess = Session::new();
    save_sess.execute("sheet.createData", json!({ "sheet_id": "ds-drop", "title": "Dropped", "kind": "xy", "auto_graph": false }))?;
    save_sess.execute("project.save", json!({ "path": archive_path.to_string_lossy(), "unpacked": false }))?;
    save_sess.execute("project.saveTemplate", json!({ "path": tpl_path.to_string_lossy() }))?;
    assert!(
        open_document_from_files(std::slice::from_ref(&csv_path))?.is_dirty()
            && open_document_from_files(std::slice::from_ref(&tpl_path))?.is_dirty()
    );

    let wd_policy = ExternalPathPolicy::workdir(tmp.path())?;
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        path_policy: wd_policy.clone(),
        human_path_only: true,
        clipboard_adapter: Some(Arc::new(StubPlatformClipboardAdapter::new())),
        ..DesktopHostConfig::default()
    });
    let wid = rt.open_window_with_session(Session::new(), ViewportMetrics::new(1024.0, 640.0, 1.0), false)?;
    for _ in 0..2 {
        assert!(
            rt.window(wid)?.app().session().path_policy() == &wd_policy
                && rt.window(wid)?.app().is_human_path_only()
                && rt.window(wid)?.app().has_custom_clipboard_adapter()
        );
        rt.dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: archive_path.clone() })?;
    }

    let reject_policy = ExternalPathPolicy::reject_external();
    let mut rt_reject = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        path_policy: reject_policy.clone(),
        human_path_only: true,
        clipboard_adapter: Some(Arc::new(StubPlatformClipboardAdapter::new())),
        ..DesktopHostConfig::default()
    });
    let wid_reject = rt_reject.open_window_with_session(Session::new(), ViewportMetrics::new(1024.0, 640.0, 1.0), false)?;
    assert!(rt_reject.dispatch(DesktopHostEvent::FileDropped { window_id: wid_reject, path: archive_path }).is_err());
    assert_eq!(rt_reject.window(wid_reject)?.app().session().path_policy(), &reject_policy);

    let (en, de, fr) = (localized_app_submenu_labels("en"), localized_app_submenu_labels("de"), localized_app_submenu_labels("fr"));
    assert!(en.0 != de.0 && en.1 != de.1 && en.2 != de.2 && en.2 != fr.2);
    #[cfg(target_os = "macos")]
    {
        let mut host = curvebook::mac_menu::MacNativeMenuHost::new();
        let mut chrome = rt.window(wid)?.chrome_state();
        chrome.locale = String::from("en");
        host.sync_from_chrome(&chrome)?;
        assert_eq!(host.app_submenu_labels(), en);
        chrome.locale = String::from("de");
        host.sync_from_chrome(&chrome)?;
        assert_eq!((host.active_locale(), host.app_submenu_labels(), host.is_installed_for_nsapp()), ("de", de, false));
    }
    Ok(())
}

#[test]
fn cb_1256_uncaptured_gpu_error_and_missing_journal_preserve_unsaved_close_prompt() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook::gui_window::CurveBookNativeApp;

    let viewport = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        recovery_root: None,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let wid = rt.open_window_with_session(Session::new(), viewport, false)?;
    rt.window_mut(wid)?.execute_and_journal("table.importCsv", json!({ "csv": "X,Y\n1,2\n" }))?;
    assert!(rt.window(wid)?.has_unsaved_changes());
    // Without an attached recovery journal, checkpoint_recovery_journal must report Ok(false).
    assert!(!rt.window_mut(wid)?.checkpoint_recovery_journal()?);

    let lost_slot = Arc::new(curvebook_platform::sync::Mutex::new(None));
    let uncaptured_slot = Arc::new(curvebook_platform::sync::Mutex::new(Some(String::from("uncaptured GPU error: validation warning"))));
    let mut app = CurveBookNativeApp::new(rt, wid, None)
        .with_device_lost_slot(Arc::clone(&lost_slot), false)
        .with_uncaptured_gpu_error_slot(Arc::clone(&uncaptured_slot));
    let ctx = eframe::egui::Context::default();

    // 1. Non-fatal uncaptured error surfaces a notice but must NOT set device_lost_recovered.
    app.step_logic(&ctx);
    assert!(!app.is_device_lost_recovered(), "CB-1256: non-fatal uncaptured GPU error must not bypass close prompt");
    assert!(app.graphics_device_notice().is_some_and(|n| n.message.contains("validation warning")));

    // 2. Fatal device loss on a dirty window WITHOUT a recovery journal must NOT set device_lost_recovered.
    if let Ok(mut guard) = lost_slot.lock() {
        *guard = Some(String::from("GPU device lost: Unknown"));
    }
    app.step_logic(&ctx);
    assert!(
        !app.is_device_lost_recovered(),
        "CB-1256: device loss without an active recovery journal on a dirty window must keep unsaved close prompt"
    );

    // Closing the dirty window without a journal must open the unsaved-changes prompt, not bypass it.
    let mut raw = eframe::egui::RawInput {
        screen_rect: Some(eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(960.0, 640.0))),
        ..Default::default()
    };
    raw.viewports.entry(eframe::egui::ViewportId::ROOT).or_default().events.push(eframe::egui::ViewportEvent::Close);
    let mut out = ctx.run_ui(raw, |ui| {
        app.step_logic(ui.ctx());
        app.step_ui(ui);
    });
    out.textures_delta.clear();
    assert!(
        out.viewport_output.get(&eframe::egui::ViewportId::ROOT).is_some_and(|v| v.commands.contains(&eframe::egui::ViewportCommand::CancelClose)),
        "CB-1256: dirty window without recovery journal must prompt/CancelClose instead of silently closing"
    );
    Ok(())
}

#[test]
fn cb_1256_post_device_loss_edits_recheckpoint_or_prompt_before_close() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook::gui_window::CurveBookNativeApp;
    use curvebook_format::{CrashRecoveryJournal, DirectoryJournalBackend, JournalBackend};

    let tmp = TempDirGuard::new("cb1256-post-loss-edit")?;
    let viewport = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        recovery_root: None,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let wid = rt.open_window_with_session(Session::new(), viewport, false)?;
    rt.window_mut(wid)?.execute_and_journal("table.importCsv", json!({ "csv": "X,Y\n1,2\n" }))?;
    let backend = DirectoryJournalBackend::open_dir(tmp.path())?;
    let (journal, _) = CrashRecoveryJournal::open_or_recover(backend, "cb1256-post-edit", 60_000, 1_000)?;
    rt.window_mut(wid)?.attach_recovery_journal(journal);

    let lost_slot = Arc::new(curvebook_platform::sync::Mutex::new(Some(String::from("GPU device lost: reset"))));
    let mut app = CurveBookNativeApp::new(rt, wid, None).with_device_lost_slot(lost_slot, false);
    let ctx = eframe::egui::Context::default();
    app.step_logic(&ctx);
    assert!(app.is_device_lost_recovered());

    // Make another edit AFTER device loss (without saving).
    app.runtime_mut()
        .window_mut(wid)?
        .execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-after-loss", "kind": "column", "cols": 1, "rows": 2 }))?;
    let snap_before_close = DirectoryJournalBackend::open_dir(tmp.path())?.read_snapshot()?.ok_or("missing snapshot")?;

    // Request close: close must re-checkpoint the post-loss edit so recovery preserves `ds-after-loss`.
    let mut raw = eframe::egui::RawInput {
        screen_rect: Some(eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(960.0, 640.0))),
        ..Default::default()
    };
    raw.viewports.entry(eframe::egui::ViewportId::ROOT).or_default().events.push(eframe::egui::ViewportEvent::Close);
    let mut out = ctx.run_ui(raw, |ui| {
        app.step_logic(ui.ctx());
        app.step_ui(ui);
    });
    out.textures_delta.clear();

    let snap_after_close = DirectoryJournalBackend::open_dir(tmp.path())?.read_snapshot()?.ok_or("missing snapshot after close")?;
    assert_ne!(snap_before_close, snap_after_close, "CB-1256: post-device-loss edit must be checkpointed before close");
    Ok(())
}

#[test]
fn in_place_clean_archive_open_overwrites_stale_prior_project_snapshot() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_format::open_archive_bytes;

    let tmp = TempDirGuard::new("stale-snapshot")?;
    let recovery_root = tmp.path().join("recovery");
    let proj_a_path = tmp.path().join("project_a.curvebook");
    let proj_b_path = tmp.path().join("project_b.curvebook");

    // Save Project B on disk first with a distinct sheet.
    {
        let mut s_b = Session::new();
        let _ = s_b.execute("sheet.createData", json!({ "sheet_id": "sheet-b", "kind": "column", "cols": 1, "rows": 2 }))?;
        let _ = s_b.execute("project.save", json!({ "path": proj_b_path.to_string_lossy() }))?;
    }

    let viewport = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: false,
        recovery_root: Some(recovery_root),
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let wid = rt.open_window(None, viewport)?;
    rt.window_mut(wid)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "sheet-a", "kind": "column", "cols": 1, "rows": 2 }))?;
    rt.window_mut(wid)?.execute_and_journal("project.save", json!({ "path": proj_a_path.to_string_lossy() }))?;
    let recovery_dir = rt.window(wid)?.recovery_dir().ok_or("expected active recovery dir")?.to_path_buf();

    // Open clean Project B in-place into the clean window that still holds Project A's journal.
    let outcome = rt.handle_os_open_file(wid, proj_b_path.clone(), false)?;
    assert_eq!(outcome.action, "file.dropped_loaded_in_window");
    assert!(rt.window(wid)?.app().session().document().data_sheet(&curvebook_doc::SheetId::new("sheet-b")).is_some());

    // Inspect the recovery snapshot on disk immediately (simulating a crash before any edit to
    // Project B): it MUST contain Project B, never closed Project A.
    let snap_bytes = curvebook_format::JournalBackend::read_snapshot(&curvebook_format::DirectoryJournalBackend::open_dir(&recovery_dir)?)?
        .ok_or("expected recovery snapshot after in-place open")?;
    let (_, recovered_doc) = open_archive_bytes(&snap_bytes)?;
    assert!(recovered_doc.data_sheet(&curvebook_doc::SheetId::new("sheet-b")).is_some(), "snapshot.cbj must contain newly opened Project B");
    assert!(
        recovered_doc.data_sheet(&curvebook_doc::SheetId::new("sheet-a")).is_none(),
        "stale Project A snapshot must not survive in-place open of Project B"
    );
    Ok(())
}

#[test]
fn dropping_cbplate_returns_unsupported_file_instead_of_zip_template_error() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = TempDirGuard::new("unsupported-cbplate")?;
    let plate_path = tmp.path().join("assay.cbplate");
    std::fs::write(&plate_path, br#"{"schema_version":1,"rows":8,"cols":12}"#)?;

    let viewport = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        recovery_root: None,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let wid = rt.open_window(None, viewport)?;
    let err = rt
        .dispatch(DesktopHostEvent::FileDropped { window_id: wid, path: plate_path.clone() })
        .expect_err(".cbplate must be rejected as unsupported project file");
    assert!(matches!(err, curvebook::desktop_host::DesktopHostError::UnsupportedFile { .. }), "expected UnsupportedFile for .cbplate, got {err:?}");
    Ok(())
}

#[test]
fn device_loss_close_bypass_checks_all_windows_before_closing_root_viewport() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook::gui_window::CurveBookNativeApp;

    let viewport = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        recovery_root: None,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let win_a = rt.open_window_with_session(Session::new(), viewport, false)?;
    let win_b = rt.open_window_with_session(Session::new(), viewport, false)?;

    // Device loss while BOTH windows are clean arms `device_lost_recovered`.
    let lost_slot = Arc::new(curvebook_platform::sync::Mutex::new(Some(String::from("GPU device lost: reset"))));
    let mut app = CurveBookNativeApp::new(rt, win_a, None).with_device_lost_slot(lost_slot, false);
    let ctx = eframe::egui::Context::default();
    app.step_logic(&ctx);
    assert!(app.is_device_lost_recovered());

    // Now edit window B (without a recovery journal), focus clean window A, and request root close.
    app.runtime_mut()
        .window_mut(win_b)?
        .execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-b-unsaved", "kind": "column", "cols": 1, "rows": 2 }))?;
    assert!(app.runtime_mut().focus_window(win_a)?);

    let mut raw = eframe::egui::RawInput {
        screen_rect: Some(eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(960.0, 640.0))),
        ..Default::default()
    };
    raw.viewports.entry(eframe::egui::ViewportId::ROOT).or_default().events.push(eframe::egui::ViewportEvent::Close);
    let mut out = ctx.run_ui(raw, |ui| {
        app.step_logic(ui.ctx());
        app.step_ui(ui);
    });
    out.textures_delta.clear();

    assert!(
        out.viewport_output.get(&eframe::egui::ViewportId::ROOT).is_some_and(|v| v.commands.contains(&eframe::egui::ViewportCommand::CancelClose)),
        "CB-1368: root close must CancelClose when another window has unjournaled unsaved edits"
    );
    assert!(!app.is_device_lost_recovered(), "CB-1368: bypass flag must clear once an unjournaled dirty window is detected");
    assert!(app.runtime_mut().window(win_b).is_ok(), "CB-1368: dirty window B must remain open");
    Ok(())
}

fn seed_separate_instance_kept_work(
    rec_root: &std::path::Path,
    vp: ViewportMetrics,
) -> Result<(std::path::PathBuf, std::path::PathBuf, std::path::PathBuf), Box<dyn std::error::Error>> {
    let sep_cfg = DesktopHostConfig { recovery_root: Some(rec_root.to_path_buf()), new_instance: true, ..DesktopHostConfig::default() };
    let mut sep_rt = DesktopHostRuntime::new(sep_cfg);
    let w_a = sep_rt.open_window(None, vp)?;
    let w_b = sep_rt.open_window(None, vp)?;
    let w_c = sep_rt.open_window(None, vp)?;
    let w_clean = sep_rt.open_window(None, vp)?;
    let dir_a = sep_rt.window(w_a)?.recovery_dir().ok_or("missing dir_a")?.to_path_buf();
    let dir_b = sep_rt.window(w_b)?.recovery_dir().ok_or("missing dir_b")?.to_path_buf();
    let dir_c = sep_rt.window(w_c)?.recovery_dir().ok_or("missing dir_c")?.to_path_buf();
    let dir_clean = sep_rt.window(w_clean)?.recovery_dir().ok_or("missing dir_clean")?.to_path_buf();

    for (wid, title, sheet_id, sheet_title) in
        [(w_a, "Assay Alpha", "kept-a", "Alpha Data"), (w_b, "Assay Beta", "kept-b", "Beta Data"), (w_c, "Assay Gamma", "kept-c", "Gamma Data")]
    {
        sep_rt.window_mut(wid)?.execute_and_journal("project.new", json!({ "title": title }))?;
        sep_rt.window_mut(wid)?.execute_and_journal("sheet.createData", json!({ "sheet_id": sheet_id, "title": sheet_title }))?;
    }
    sep_rt.close_all_force()?;

    assert!(!dir_clean.exists(), "clean isolated window leaves nothing behind");
    for d in [&dir_a, &dir_b, &dir_c] {
        assert!(d.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file(), "unsaved isolated window must stay on disk: {}", d.display());
    }
    Ok((dir_a, dir_b, dir_c))
}

#[test]
fn issue_647_forced_exit_liveness_guards_never_offer_or_touch_live_peers() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook::desktop_host::scan_kept_recovery_work_with;

    let dir = TempDirGuard::new("cb-issue-647-live-peer-guards")?;
    let rec_root = dir.child("recovery");
    std::fs::create_dir_all(&rec_root)?;
    let vp = ViewportMetrics::new(1120.0, 720.0, 1.0);
    let (dir_a, _dir_b, _dir_c) = seed_separate_instance_kept_work(&rec_root, vp)?;

    // A live separate instance with an active lock must NEVER be offered or collided with.
    let sep_cfg = DesktopHostConfig { recovery_root: Some(rec_root.clone()), new_instance: true, ..DesktopHostConfig::default() };
    let mut live_rt = DesktopHostRuntime::new(sep_cfg);
    let live_win = live_rt.open_window(None, vp)?;
    let live_dir = live_rt.window(live_win)?.recovery_dir().ok_or("missing live_dir")?.to_path_buf();
    live_rt.window_mut(live_win)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "live-s", "title": "Live" }))?;
    assert_ne!(live_dir, dir_a, "new isolated window must not collide with left-behind snapshot dir");

    // A lockless snapshot whose owning PID is still alive must NEVER be offered or deleted.
    let live_pid_dir = rec_root.join("instance-88888-win-1");
    std::fs::create_dir_all(&live_pid_dir)?;
    std::fs::copy(dir_a.join(curvebook_format::SNAPSHOT_FILE_NAME), live_pid_dir.join(curvebook_format::SNAPSHOT_FILE_NAME))?;
    let now_ms = curvebook::desktop_host::current_epoch_ms();
    let scan_while_alive = scan_kept_recovery_work_with(&rec_root, &[], now_ms, std::process::id(), &|pid| Some(pid == 88_888));
    assert!(!scan_while_alive.iter().any(|e| e.dir == live_pid_dir), "must not offer left-behind work while owning PID is still alive");
    assert!(!scan_while_alive.iter().any(|e| e.dir == live_dir), "must not offer work from a live instance holding an active lease");
    assert!(live_pid_dir.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file(), "must never auto-delete live peer snapshot");

    let scan_after_exit = scan_kept_recovery_work_with(&rec_root, &[], now_ms, std::process::id(), &|_| Some(false));
    assert!(scan_after_exit.iter().any(|e| e.dir == live_pid_dir), "once owning PID is closed and lockless, snapshot is eligible to be offered");

    live_rt.close_all_force()?;
    Ok(())
}

#[test]
fn issue_647_forced_exit_separate_instance_offered_at_next_launch() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_ui_egui::ActiveModalKind;
    use curvebook_ui_egui::egui_shell::inspect_bridge::{HybridCoexistenceArbiter, HybridModalSurface};

    let dir = TempDirGuard::new("cb-issue-647-kept-recovery")?;
    let rec_root = dir.child("recovery");
    std::fs::create_dir_all(&rec_root)?;
    let vp = ViewportMetrics::new(1120.0, 720.0, 1.0);
    let (dir_a, dir_b, dir_c) = seed_separate_instance_kept_work(&rec_root, vp)?;

    let corrupt_dir = rec_root.join("instance-77777-win-1");
    std::fs::create_dir_all(&corrupt_dir)?;
    std::fs::write(corrupt_dir.join(curvebook_format::SNAPSHOT_FILE_NAME), b"corrupt-bytes")?;

    let now_ms = curvebook::desktop_host::current_epoch_ms();
    let mut next_rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(rec_root.clone()), ..DesktopHostConfig::default() });
    let w1 = next_rt.open_window(None, vp)?;
    let offered = next_rt.scan_and_offer_kept_recovery_work_with(w1, now_ms, std::process::id(), &|_| Some(false));
    assert_eq!(offered.len(), 4, "expected 3 valid left-behind items + 1 unreadable item");
    assert_eq!(next_rt.window(w1)?.app().active_modal_kind(), Some(ActiveModalKind::RecoveryPrompt));
    let decision = HybridCoexistenceArbiter::evaluate(next_rt.window(w1)?.app(), false);
    assert_eq!(decision.modal_surface, HybridModalSurface::EguiAppModal);
    assert!(decision.modal_backdrop_active);

    let idx_of = |app: &curvebook_ui_egui::UiApp, target_dir: &std::path::Path| -> Result<usize, Box<dyn std::error::Error>> {
        let target_id = target_dir.file_name().and_then(|n| n.to_str()).ok_or("missing dir name")?;
        let prompt = app.egui_views.app_modals.recovery_prompt.as_ref().ok_or("missing recovery prompt")?;
        prompt.items.iter().position(|it| it.id == target_id).ok_or_else(|| format!("missing item `{target_id}`").into())
    };

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(next_rt, w1, None), egui::vec2(1120.0, 720.0));
    h.settle(2);
    assert!(h.app.inspect_meta().find_by_widget_id("dialog.recovery_prompt").is_some(), "recovery prompt modal must render");

    let corrupt_idx = idx_of(h.ui_app(w1)?, &corrupt_dir)?;
    let corrupt_restore =
        h.app.inspect_meta().find_by_widget_id(&format!("recovery_prompt.restore.{corrupt_idx}")).ok_or("missing unreadable restore button")?;
    assert!(!corrupt_restore.enabled && corrupt_restore.disabled_reason.is_some(), "disabled Restore button must state why (I5.9)");
    assert!(corrupt_dir.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file(), "unreadable snapshot must never be auto-deleted");

    // Discard asks first: a second click in the same place, Cancel, and Escape all keep the work.
    h.click_widget(&format!("recovery_prompt.discard.{corrupt_idx}"))?;
    h.settle(2);
    h.click_widget(&format!("recovery_prompt.discard.{corrupt_idx}"))?;
    h.settle(2);
    assert!(corrupt_dir.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file(), "Discard alone must not delete anything");
    h.click_widget(&format!("recovery_prompt.discard_cancel.{corrupt_idx}"))?;
    h.settle(2);
    assert!(h.app.inspect_meta().find_by_widget_id(&format!("recovery_prompt.discard_confirm.{corrupt_idx}")).is_none());
    assert!(corrupt_dir.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file());

    // Discard unreadable item and Assay Beta individually; Alpha & Gamma remain untouched.
    h.click_widget(&format!("recovery_prompt.discard.{corrupt_idx}"))?;
    h.settle(2);
    h.click_widget(&format!("recovery_prompt.discard_confirm.{corrupt_idx}"))?;
    h.settle(2);
    assert!(!corrupt_dir.exists(), "explicit Discard must remove unreadable snapshot dir");

    let beta_idx = idx_of(h.ui_app(w1)?, &dir_b)?;
    h.click_widget(&format!("recovery_prompt.discard.{beta_idx}"))?;
    h.settle(2);
    h.click_widget(&format!("recovery_prompt.discard_confirm.{beta_idx}"))?;
    h.settle(2);
    assert!(!dir_b.exists(), "explicit Discard must remove Assay Beta dir");
    assert!(dir_a.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file() && dir_c.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file());

    // Restore Assay Alpha into a new unsaved window; Gamma stays untouched on disk.
    let alpha_idx = idx_of(h.ui_app(w1)?, &dir_a)?;
    h.click_widget(&format!("recovery_prompt.restore.{alpha_idx}"))?;
    h.settle(2);
    let restored_id = h.app.runtime().focused_window_id().ok_or("missing restored window")?;
    assert_ne!(restored_id, w1, "Restore must open left-behind item in a new window");
    assert!(h.ui_app(restored_id)?.document().data_sheet(&SheetId::new("kept-a")).is_some());
    assert!(h.app.runtime().window(restored_id)?.has_unsaved_changes(), "restored unsaved workspace must prompt to save on close");
    assert!(dir_c.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file(), "restoring Alpha must leave Gamma untouched on disk");

    // Switch back to w1 and click Decide Later -> modal closes, Gamma remains for the next launch.
    let _ = h.app.runtime_mut().focus_window(w1)?;
    h.settle(2);
    assert_eq!(h.ui_app(w1)?.egui_views.app_modals.recovery_prompt.as_ref().map(|p| p.items.len()), Some(1));
    h.click_widget("recovery_prompt.close")?;
    h.settle(2);
    assert!(h.ui_app(w1)?.egui_views.app_modals.recovery_prompt.is_none());
    assert!(dir_c.join(curvebook_format::SNAPSHOT_FILE_NAME).is_file(), "Decide Later must never delete remaining left-behind items");

    h.app.runtime_mut().close_all_force()?;
    let mut relaunch_rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(rec_root), ..DesktopHostConfig::default() });
    let w_re = relaunch_rt.open_window(None, vp)?;
    let relaunch_offered = relaunch_rt.scan_and_offer_kept_recovery_work(w_re, now_ms);
    assert!(relaunch_offered.iter().any(|e| e.dir == dir_c), "Decide Later item Gamma must still be offered on next launch");
    relaunch_rt.close_all_force()?;
    Ok(())
}

/// Leave unsaved sheets `unsaved-1` (window 1, recovery root) and `unsaved-2` (window 2, `win-2`)
/// behind the way Dock > Quit, logging out, or a forced `app.quit` does.
fn force_exit_normal_app_with_two_unsaved_windows(root: &std::path::Path, vp: ViewportMetrics) -> Result<(), Box<dyn std::error::Error>> {
    let mut rt = new_en_runtime(Some(root.to_path_buf()));
    for id in ["unsaved-1", "unsaved-2"] {
        let win = rt.open_window(None, vp)?;
        rt.window_mut(win)?.execute_and_journal("sheet.createData", json!({ "sheet_id": id, "title": id }))?;
    }
    let _ = rt.request_app_quit(None, true)?;
    assert!(snapshot_holds(root, "unsaved-1")? && snapshot_holds(&root.join("win-2"), "unsaved-2")?);
    Ok(())
}

fn snapshot_holds(dir: &std::path::Path, sheet_id: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let path = dir.join(curvebook_format::SNAPSHOT_FILE_NAME);
    if !path.exists() {
        return Ok(false);
    }
    Ok(curvebook_format::open_project_bytes(&std::fs::read(path)?)?.data_sheet(&SheetId::new(sheet_id)).is_some())
}

fn window_holds(rt: &DesktopHostRuntime, win: curvebook::desktop_host::DesktopWindowId, sheet_id: &str) -> bool {
    rt.window(win).is_ok_and(|w| w.app().document().data_sheet(&SheetId::new(sheet_id)).is_some())
}

fn offered_ids(rt: &mut DesktopHostRuntime, win: curvebook::desktop_host::DesktopWindowId) -> Vec<String> {
    rt.scan_and_offer_kept_recovery_work(win, current_epoch_ms()).into_iter().map(|entry| entry.id).collect()
}

#[test]
fn forced_exit_of_the_normal_app_shows_the_work_as_unsaved_at_next_launch() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-forced-exit-relaunch")?;
    let root = dir.child("recovery");
    let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
    force_exit_normal_app_with_two_unsaved_windows(&root, vp)?;

    let mut rt = new_en_runtime(Some(root.clone()));
    let w1 = rt.open_window(None, vp)?;
    assert!(window_holds(&rt, w1, "unsaved-1"));
    assert!(rt.window(w1)?.has_unsaved_changes(), "work kept by a forced exit is still unsaved");
    assert!(rt.window(w1)?.app().session().is_dirty(), "commands that replace the project must ask first");
    assert!(rt.recover_stale_journals(vp, current_epoch_ms())?.is_empty(), "a forced exit is not a crash");
    assert_eq!(offered_ids(&mut rt, w1), ["win-2"]);
    let close = rt.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w1, force: false })?;
    assert!(matches!(close.close_disposition, Some(CloseDisposition::PromptUnsaved { .. })), "{close:?}");

    // A new empty window must not take over the folder that still holds window 2's work.
    let blank = rt.open_window(None, vp)?;
    assert_eq!(rt.window(blank)?.app().document().total_sheet_count(), 0);
    assert!(snapshot_holds(&root.join("win-2"), "unsaved-2")?);

    let restored = rt.restore_kept_recovery_work(w1, "win-2", vp, current_epoch_ms())?;
    assert!(window_holds(&rt, restored, "unsaved-2") && rt.window(restored)?.has_unsaved_changes());

    // Forced out again without touching anything: everything is still there and still unsaved.
    rt.close_all_force()?;
    let mut again = new_en_runtime(Some(root.clone()));
    let w1 = again.open_window(None, vp)?;
    assert!(window_holds(&again, w1, "unsaved-1") && again.window(w1)?.has_unsaved_changes());
    assert_eq!(offered_ids(&mut again, w1), ["win-2"]);

    // Don't Save is the user's decision to drop it.
    let _ = again.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: w1, force: true })?;
    assert!(!root.join(curvebook_format::SNAPSHOT_FILE_NAME).exists());
    assert!(snapshot_holds(&root.join("win-2"), "unsaved-2")?);
    Ok(())
}

#[test]
fn opening_a_file_after_a_forced_exit_never_overwrites_the_kept_work() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-forced-exit-open-file")?;
    let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let file = dir.child("other.curvebook");
    save_project_file(&file, &build_col_doc("other", "Other", &[("A", &[1.0, 2.0])])?)?;

    // The file opens in window 1.
    let root = dir.child("first-window");
    force_exit_normal_app_with_two_unsaved_windows(&root, vp)?;
    let mut rt = new_en_runtime(Some(root.clone()));
    let w1 = rt.open_window(Some(file.clone()), vp)?;
    rt.window_mut(w1)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "edit", "title": "Edit" }))?;
    assert!(window_holds(&rt, w1, "other") && !window_holds(&rt, w1, "unsaved-1"));
    assert!(snapshot_holds(&root, "unsaved-1")? && snapshot_holds(&root.join("win-2"), "unsaved-2")?);
    assert_eq!(offered_ids(&mut rt, w1), ["primary", "win-2"]);
    let restored = rt.restore_kept_recovery_work(w1, "primary", vp, current_epoch_ms())?;
    assert!(window_holds(&rt, restored, "unsaved-1") && rt.window(restored)?.has_unsaved_changes());
    rt.discard_kept_recovery_work(w1, "win-2", current_epoch_ms())?;
    assert!(!root.join("win-2").exists());
    drop(rt);

    // The file opens in window 2 while window 1 shows its own kept work.
    let root = dir.child("second-window");
    force_exit_normal_app_with_two_unsaved_windows(&root, vp)?;
    let mut rt = new_en_runtime(Some(root.clone()));
    let _ = rt.open_window(None, vp)?;
    let w2 = rt.open_window(Some(file.clone()), vp)?;
    rt.window_mut(w2)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "edit", "title": "Edit" }))?;
    assert!(snapshot_holds(&root.join("win-2"), "unsaved-2")?);
    assert_eq!(offered_ids(&mut rt, w2), ["win-2"]);
    drop(rt);

    // The launch itself opens the file, before any window exists.
    let root = dir.child("launch");
    force_exit_normal_app_with_two_unsaved_windows(&root, vp)?;
    let session = open_document_from_files(std::slice::from_ref(&file))?;
    let now_ms = current_epoch_ms();
    let (used, journal) =
        open_fresh_journal_for_seeded_session(&root, &root, curvebook::desktop_host::DesktopWindowId(1), "launch", 300_000, now_ms, &session)?;
    assert_ne!(used, root);
    assert!(snapshot_holds(&root, "unsaved-1")? && !root.join(curvebook_format::LOCKFILE_NAME).exists());
    drop(journal);

    // Discarding the item in the recovery root removes only its own files.
    let root = dir.child("discard-primary");
    force_exit_normal_app_with_two_unsaved_windows(&root, vp)?;
    let mut rt = new_en_runtime(Some(root.clone()));
    let w1 = rt.open_window(Some(file), vp)?;
    assert_eq!(offered_ids(&mut rt, w1), ["primary", "win-2"]);
    rt.discard_kept_recovery_work(w1, "primary", current_epoch_ms())?;
    assert!(!root.join(curvebook_format::SNAPSHOT_FILE_NAME).exists() && snapshot_holds(&root.join("win-2"), "unsaved-2")?);
    assert_eq!(offered_ids(&mut rt, w1), ["win-2"]);
    Ok(())
}

#[test]
fn kept_work_without_a_record_is_unsaved_and_clean_exits_leave_nothing_to_offer() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-forced-exit-no-record")?;
    let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let file = dir.child("saved.curvebook");
    save_project_file(&file, &build_col_doc("saved", "Saved", &[("A", &[1.0, 2.0])])?)?;

    // Version 0.3.0 left the same snapshots without a `kept_work.json` record.
    let root = dir.child("older-version");
    force_exit_normal_app_with_two_unsaved_windows(&root, vp)?;
    for folder in [root.clone(), root.join("win-2")] {
        let _ = std::fs::remove_file(folder.join("kept_work.json"));
    }
    let mut rt = new_en_runtime(Some(root.clone()));
    let w1 = rt.open_window(Some(file.clone()), vp)?;
    assert_eq!(offered_ids(&mut rt, w1), ["primary", "win-2"]);
    assert!(snapshot_holds(&root, "unsaved-1")?);
    drop(rt);

    // An empty snapshot holds no work, so its folder is reused.
    let root = dir.child("older-version-empty");
    std::fs::create_dir_all(&root)?;
    let empty = curvebook_format::save_recovery_snapshot_bytes(Session::new().document())?;
    std::fs::write(root.join(curvebook_format::SNAPSHOT_FILE_NAME), empty)?;
    let mut rt = new_en_runtime(Some(root.clone()));
    let w1 = rt.open_window(None, vp)?;
    assert!(!rt.window(w1)?.has_unsaved_changes());
    assert!(offered_ids(&mut rt, w1).is_empty());
    drop(rt);

    // Leaving with only saved or empty windows keeps no copy that could later look unsaved.
    let root = dir.child("clean");
    let mut rt = new_en_runtime(Some(root.clone()));
    let _ = rt.open_window(Some(file), vp)?;
    let _ = rt.open_window(None, vp)?;
    rt.close_all_force()?;
    let mut next = new_en_runtime(Some(root));
    let w1 = next.open_window(None, vp)?;
    assert_eq!(next.window(w1)?.app().document().total_sheet_count(), 0);
    assert!(!next.window(w1)?.has_unsaved_changes());
    assert!(offered_ids(&mut next, w1).is_empty());
    Ok(())
}

#[test]
fn kept_work_is_offered_while_another_program_has_the_old_process_number() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook::desktop_host::scan_kept_recovery_work_with;

    let dir = TempDirGuard::new("cb-kept-work-reused-pid")?;
    let root = dir.child("recovery");
    let (dir_a, dir_b, dir_c) = seed_separate_instance_kept_work(&root, ViewportMetrics::new(1024.0, 720.0, 1.0))?;
    let other_pid = std::process::id().wrapping_add(1);
    let mut found: Vec<_> =
        scan_kept_recovery_work_with(&root, &[], current_epoch_ms(), other_pid, &|_| Some(true)).into_iter().map(|entry| entry.dir).collect();
    let mut expected = vec![dir_a, dir_b, dir_c];
    found.sort();
    expected.sort();
    assert_eq!(found, expected, "a released folder with a kept-work record does not depend on the old process number");
    Ok(())
}

#[cfg(unix)]
#[test]
fn recovery_root_is_private_to_the_user() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDirGuard::new("cb-recovery-root-mode")?;
    let vp = ViewportMetrics::new(1024.0, 720.0, 1.0);
    let mode = |path: &std::path::Path| std::fs::metadata(path).map(|meta| meta.permissions().mode() & 0o777);
    // (mode of an existing folder, expected mode): created privately, tightened when an older version
    // left it readable, but still usable by a group (or everyone) that shares it for writing.
    let cases = [(None, 0o700), (Some(0o755), 0o700), (Some(0o775), 0o770), (Some(0o777), 0o777)];
    for (idx, (existing, expected)) in cases.into_iter().enumerate() {
        for new_instance in [false, true] {
            let root = dir.child(&format!("data-{idx}-{new_instance}")).join("recovery");
            if let Some(bits) = existing {
                std::fs::create_dir_all(&root)?;
                std::fs::set_permissions(&root, std::fs::Permissions::from_mode(bits))?;
            }
            let mut rt =
                DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(root.clone()), new_instance, ..DesktopHostConfig::default() });
            let _ = rt.open_window(None, vp)?;
            assert_eq!(mode(&root)?, expected, "existing {existing:?}, new_instance {new_instance}");
        }
    }
    Ok(())
}

#[test]
fn kept_work_from_a_newer_version_is_named_as_such_and_not_as_damaged() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-kept-work-newer-version")?;
    let root = dir.child("recovery");
    let vp = ViewportMetrics::new(1120.0, 720.0, 1.0);
    let newer = curvebook_doc::CURRENT_SCHEMA_VERSION + 1;
    let mut archive = curvebook_format::ZipWriter::new();
    archive.add_file("manifest.json", format!(r#"{{"schema_version":{newer}}}"#).into_bytes())?;
    archive.add_file("document.json", format!(r#"{{"schema_version":{newer},"title":"Later"}}"#).into_bytes())?;
    let newer_bytes = archive.finish()?;
    for (folder, bytes) in [("win-2", newer_bytes.as_slice()), ("win-3", b"not a project".as_slice())] {
        std::fs::create_dir_all(root.join(folder))?;
        std::fs::write(root.join(folder).join(curvebook_format::SNAPSHOT_FILE_NAME), bytes)?;
    }

    let mut rt = new_en_runtime(Some(root.clone()));
    let w1 = rt.open_window(None, vp)?;
    let offered = rt.scan_and_offer_kept_recovery_work(w1, current_epoch_ms());
    let flags: Vec<_> = offered.iter().map(|entry| (entry.id.as_str(), entry.unreadable, entry.newer_version)).collect();
    assert_eq!(flags, [("win-2", true, true), ("win-3", true, false)]);

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, w1, None), egui::vec2(1120.0, 720.0));
    h.settle(2);
    let restore_reason = |h: &NativeHarness, idx: usize| {
        h.app.inspect_meta().find_by_widget_id(&format!("recovery_prompt.restore.{idx}")).and_then(|w| w.disabled_reason.clone())
    };
    assert_eq!(restore_reason(&h, 0).as_deref(), Some("To restore this work, open CurveBook in the newer version that saved it."));
    assert_eq!(restore_reason(&h, 1).as_deref(), Some("This recovery snapshot is damaged and cannot be restored."));
    let detail = h.app.inspect_meta().find_by_widget_id("recovery_prompt.item_detail.0").ok_or("missing detail")?.label.clone();
    assert_eq!(detail, "Saved by a newer version of CurveBook and left untouched.");
    assert_eq!(std::fs::read(root.join("win-2").join(curvebook_format::SNAPSHOT_FILE_NAME))?, newer_bytes);
    Ok(())
}

#[test]
fn opening_newer_schema_file_surfaces_upgrade_remediation() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("cb-newer-schema-open-remediation")?;
    let newer = curvebook_doc::CURRENT_SCHEMA_VERSION + 1;
    let mut archive = curvebook_format::ZipWriter::new();
    archive.add_file(
        "manifest.json",
        format!(r#"{{"format":"curvebook-archive","schema_version":{newer},"kind":"project","title":"Future","document_crc32":0,"sheets":[]}}"#)
            .into_bytes(),
    )?;
    archive.add_file("document.json", format!(r#"{{"schema_version":{newer},"title":"Future"}}"#).into_bytes())?;
    let future_path = dir.child("future.curvebook");
    std::fs::write(&future_path, archive.finish()?)?;

    let current = curvebook_doc::CURRENT_SCHEMA_VERSION;
    let expected_remediation = format!(
        "This file uses schema v{newer} (this version of CurveBook supports up to v{current}). Visit https://curvebook.org to find the newest version for your platform."
    );
    let vp = ViewportMetrics::new(1120.0, 720.0, 1.0);
    let mut rt = new_en_runtime(None);
    let w1 = rt.open_window(None, vp)?;
    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, w1, None), egui::vec2(1120.0, 720.0));

    // 1. OS open-file path (e.g., double-clicking a newer-schema `.curvebook` file).
    assert!(h.app.enqueue_os_open_file(future_path.clone()));
    h.settle(1);
    assert!(
        h.app.status_banner().is_some_and(|m| m.contains("unsupported schema version")),
        "expected unsupported schema version banner, got {:?}",
        h.app.status_banner()
    );
    assert_eq!(h.app.status_banner_remediation(), Some(expected_remediation.as_str()));

    // 2. Drag-and-drop of a newer-schema `.curvebook` file into the desktop window.
    h.app.runtime_mut().window_mut(w1)?.app_mut().canvas_dialogs.clear_notice();
    assert_eq!(h.app.status_banner(), None);
    h.drop_files(&[&future_path]);
    assert!(
        h.app.status_banner().is_some_and(|m| m.contains("unsupported schema version")),
        "expected unsupported schema version banner from file drop, got {:?}",
        h.app.status_banner()
    );
    assert_eq!(h.app.status_banner_remediation(), Some(expected_remediation.as_str()));

    // 3. Native `project.open` command returns a structured DesktopHostError with upgrade remediation.
    let err = h
        .app
        .runtime_mut()
        .dispatch_native_file_command_with_params(w1, "project.open", &json!({ "path": future_path.to_string_lossy() }))
        .err()
        .ok_or("expected project.open to refuse newer schema")?;
    assert!(err.to_string().contains("unsupported schema version"), "unexpected error: {err}");
    assert_eq!(err.remediation().as_deref(), Some(expected_remediation.as_str()));
    Ok(())
}
