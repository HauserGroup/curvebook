//! Unit tests for native desktop window rendering, input routing, and status/banner behavior.

use std::sync::{OnceLock, mpsc};

use curvebook_doc::{CellCoord, CellValue, SheetId};
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::{BETA_ACTIVE_LOCALES, ControlAuth, UiApp, locale_picker_label, normalize_beta_gui_locale};
use serde_json::{Value, json};

use super::*;
use crate::desktop_host::DesktopHostConfig;

fn test_runtime(viewport: ViewportMetrics) -> Result<(DesktopHostRuntime, DesktopWindowId), String> {
    let mut runtime = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        recovery_root: None,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let outcome = runtime.dispatch(DesktopHostEvent::WindowOpened { initial_file: None, viewport })?;
    let id = outcome.window_id.ok_or_else(|| String::from("missing opened window id"))?;
    Ok((runtime, id))
}

struct GuiHarness {
    app: CurveBookNativeApp,
    win_id: DesktopWindowId,
    ctx: egui::Context,
    size: egui::Vec2,
    req_tx: Option<mpsc::Sender<LiveControlRequest>>,
    auth: ControlAuth,
}

impl GuiHarness {
    fn new<T>(
        w: f32,
        h: f32,
        with_control: bool,
        setup: impl FnOnce(&mut DesktopHostRuntime, DesktopWindowId) -> Result<T, String>,
    ) -> Result<Self, String> {
        let (mut runtime, win_id) = test_runtime(ViewportMetrics::new(f64::from(w), f64::from(h), 1.0))?;
        let _ = setup(&mut runtime, win_id)?;
        let mut app = CurveBookNativeApp::new(runtime, win_id, None);
        let req_tx = if with_control {
            let (tx, rx) = mpsc::channel();
            app = app.with_live_control(LiveControlChannel {
                request_rx: rx,
                egui_ctx_cell: Arc::new(OnceLock::new()),
                shutdown: Arc::new(AtomicBool::new(false)),
                post_hook: None,
            });
            Some(tx)
        } else {
            None
        };
        let ctx = egui::Context::default();
        install_desktop_font_definitions(&ctx, None);
        let auth = ControlAuth::from_token("test-token-gui-harness").map_err(|e| e.to_string())?;
        Ok(Self { app, win_id, ctx, size: egui::vec2(w, h), req_tx, auth })
    }

    fn step(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let mut raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)), events, ..Default::default() };
        self.app.drain_synthetic_events_into(&mut raw);
        let mut out = self.ctx.run_ui(raw, |ui| self.app.step_ui(ui));
        out.textures_delta.clear();
        out
    }

    fn settle(&mut self, n: usize) {
        for _ in 0..n {
            let _ = self.step(Vec::new());
        }
    }

    fn send_ctrl(&mut self, req: Value) -> Result<Value, String> {
        let raw_bytes = serde_json::to_vec(&req).map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel();
        self.req_tx
            .as_ref()
            .ok_or_else(|| String::from("live control not enabled"))?
            .send(LiveControlRequest { raw_bytes, auth: self.auth.clone(), conn_authenticated: true, evicted: None, reply_tx: tx })
            .map_err(|e| e.to_string())?;
        for _ in 0..24 {
            let _ = self.step(Vec::new());
            if let Ok(res) = rx.try_recv() {
                let out = res?;
                let txt = String::from_utf8_lossy(&out.response_bytes);
                return serde_json::from_str(&txt).map_err(|e| format!("invalid control reply `{txt}`: {e}"));
            }
        }
        Err(format!("timed out waiting for LiveControlRequest reply to {req}"))
    }

    fn send_ok(&mut self, req: Value, msg: &str) -> Result<Value, String> {
        let resp = self.send_ctrl(req)?;
        assert_eq!(resp.get("ok").and_then(Value::as_bool), Some(true), "{msg}: {resp}");
        Ok(resp)
    }

    fn open_edit_modal(&mut self, ds_id: &str, entry_id: &str) -> Result<SheetId, String> {
        self.send_ok(json!({ "id": "sw", "method": "ui.switch_tab", "params": { "sheet_id": ds_id } }), ds_id)?;
        self.send_ok(json!({ "id": "az", "method": "ui.pointer_gesture", "params": { "action": "click", "widget_id": "toolbar.analyze" } }), "az")?;
        let _ = self.step(Vec::new());
        self.send_ok(json!({ "id": "q", "method": "ui.pointer_gesture", "params": { "action": "click", "widget_id": "analyze.search" } }), "q")?;
        self.send_ok(json!({ "id": "qt", "method": "ui.type_text", "params": { "text": entry_id } }), "qt")?;
        let _ = self.step(Vec::new());
        self.send_ok(
            json!({ "id": "sel", "method": "ui.pointer_gesture", "params": { "action": "click", "widget_id": format!("analyze.entry.{entry_id}") } }),
            entry_id,
        )?;
        let _ = self.step(Vec::new());
        self.send_ok(json!({ "id": "ok", "method": "ui.pointer_gesture", "params": { "action": "click", "widget_id": "modal.ok" } }), "ok")?;
        let _ = self.step(Vec::new());
        let rs_id = if let ActiveDialog::EditAnalysisParameters { result_sheet_id } =
            &self.app.runtime().window(self.win_id)?.app().canvas_dialogs.active_dialog
        {
            result_sheet_id.clone()
        } else {
            let rs_id =
                self.app.runtime().window(self.win_id)?.app().document().result_sheets.last().map(|r| r.id.clone()).ok_or("missing result")?;
            let doc = self.app.runtime().window(self.win_id)?.app().document().clone();
            assert!(self.app.runtime_mut().window_mut(self.win_id)?.app_mut().canvas_dialogs.open_edit_parameters(&doc, &rs_id));
            let _ = self.step(Vec::new());
            rs_id
        };
        assert!(matches!(self.app.runtime().window(self.win_id)?.app().canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
        Ok(rs_id)
    }

    fn verify_two_enter_textbox_commit(&mut self, widget_id: &str, text: &str, by_coords: bool) -> Result<(), String> {
        if by_coords {
            let dlg = self.send_ok(json!({ "id": "di", "method": "ui.inspect", "params": { "scope": "dialog", "include_bounds": true } }), "di")?;
            let b = dlg
                .pointer("/result/dialog/controls")
                .and_then(Value::as_array)
                .and_then(|nodes| nodes.iter().find(|n| n.get("widget_id").and_then(Value::as_str) == Some(widget_id)))
                .and_then(|n| n.get("bounds"))
                .and_then(Value::as_array)
                .ok_or_else(|| format!("missing {widget_id} bounds in {dlg}"))?;
            let x = b.first().and_then(Value::as_f64).ok_or("x")? + b.get(2).and_then(Value::as_f64).ok_or("w")? * 0.5;
            let y = b.get(1).and_then(Value::as_f64).ok_or("y")? + b.get(3).and_then(Value::as_f64).ok_or("h")? * 0.5;
            self.send_ok(json!({ "id": "cc", "method": "ui.pointer_gesture", "params": { "action": "click", "x": x, "y": y } }), "coord click")?;
            let fi = self.send_ok(json!({ "id": "fi", "method": "ui.inspect", "params": { "scope": "dialog" } }), "fi")?;
            assert_eq!(fi.pointer("/result/focus_widget_id").and_then(Value::as_str), Some(widget_id), "focus mismatch: {fi}");
        } else {
            self.send_ok(json!({ "id": "wc", "method": "ui.pointer_gesture", "params": { "action": "click", "widget_id": widget_id } }), widget_id)?;
        }
        self.send_ok(json!({ "id": "tt", "method": "ui.type_text", "params": { "text": text, "clear_first": true } }), text)?;
        self.send_ok(json!({ "id": "e1", "method": "ui.press_key", "params": { "key": "Enter" } }), "1st Enter")?;
        assert!(matches!(self.app.runtime().window(self.win_id)?.app().canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
        let ie1 = self.send_ok(json!({ "id": "ie1", "method": "ui.inspect", "params": { "scope": "dialog" } }), "ie1")?;
        assert_eq!(ie1.pointer("/result/focus_widget_id"), Some(&Value::Null));
        self.send_ok(json!({ "id": "e2", "method": "ui.press_key", "params": { "key": "Enter" } }), "2nd Enter")?;
        assert_eq!(self.app.runtime().window(self.win_id)?.app().canvas_dialogs.active_dialog, ActiveDialog::None);
        Ok(())
    }
}

fn ptr_btn(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }
}

fn key_evt(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }
}

#[test]
fn inline_editor_42_key_plus_text_does_not_duplicate() -> Result<(), String> {
    let mut h = GuiHarness::new(960.0, 640.0, false, |rt, id| {
        Ok(rt.window_mut(id)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-inline", "kind": "column", "cols": 1, "rows": 3 }))?)
    })?;
    h.settle(2);
    let c = h.app.inspect_meta().find_by_widget_id("grid.cell.0.0.0").ok_or("missing grid.cell.0.0.0")?.clipped_rect.center();
    let _ = h.step(vec![egui::Event::PointerMoved(c), ptr_btn(c, true), ptr_btn(c, false), ptr_btn(c, true), ptr_btn(c, false)]);
    let _ = h.step(Vec::new());
    let _ = h.step(vec![
        key_evt(egui::Key::Num4, true, egui::Modifiers::NONE),
        egui::Event::Text(String::from("4")),
        key_evt(egui::Key::Num2, true, egui::Modifiers::NONE),
        egui::Event::Text(String::from("2")),
        key_evt(egui::Key::Enter, true, egui::Modifiers::NONE),
    ]);
    let _ = h.step(Vec::new());
    let ds = h.app.runtime.window(h.win_id)?.app().document().data_sheet(&SheetId::new("ds-inline")).ok_or("missing ds-inline")?;
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(42.0));
    Ok(())
}

#[test]
fn hidpi_canvas_resize_and_relative_pointer_offset() -> Result<(), String> {
    let mut h = GuiHarness::new(400.0, 300.0, false, |_, _| Ok(()))?;
    let mut out = h.ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0))),
            viewports: [(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(2.0), ..Default::default() })]
                .into_iter()
                .collect(),
            events: vec![egui::Event::PointerMoved(egui::pos2(120.0, 74.0))],
            ..Default::default()
        },
        |ui| h.app.step_ui(ui),
    );
    out.textures_delta.clear();
    assert!(!out.shapes.is_empty());
    let win = h.app.runtime.window(h.win_id)?;
    assert_eq!(win.viewport().scale_factor, 2.0);
    assert!(h.app.frame.last_frame_size[0] > 0 && h.app.frame.last_frame_size[1] > 0);
    assert!(win.viewport().logical_width > 0.0 && win.viewport().logical_width <= 800.0);
    assert!(win.viewport().logical_height > 0.0 && win.viewport().logical_height <= 500.0);
    Ok(())
}

#[test]
fn unsaved_close_request_opens_modal_and_cancels_os_close() -> Result<(), String> {
    let mut h = GuiHarness::new(960.0, 640.0, false, |rt, id| {
        Ok(rt.window_mut(id)?.execute_and_journal("table.importCsv", json!({ "csv": "X,Y\n1,2\n" }))?)
    })?;
    let mut raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, h.size)), ..Default::default() };
    raw.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    let mut out = h.ctx.run_ui(raw, |ui| h.app.handle_close_request(ui.ctx(), h.win_id));
    out.textures_delta.clear();
    assert!(h.app.lifecycle.close_dialog_open && !h.app.lifecycle.close_confirmed);
    assert!(out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.commands.contains(&egui::ViewportCommand::CancelClose)));
    Ok(())
}

#[derive(Debug)]
struct TestGuiClipboard {
    fail_writes: bool,
    available: bool,
}

impl crate::desktop_host::OsClipboardAdapter for TestGuiClipboard {
    fn write_text(&self, _text: &str) -> Result<curvebook_ui_egui::OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        if self.fail_writes {
            return Err(curvebook_ui_egui::UiOsError::Clipboard(String::from("pasteboard write denied")));
        }
        Ok(self.status())
    }

    fn write_bundle(&self, _bundle: &curvebook_ui_egui::ClipboardBundle) -> Result<curvebook_ui_egui::OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        if self.fail_writes {
            return Err(curvebook_ui_egui::UiOsError::Clipboard(String::from("bundle write denied")));
        }
        Ok(self.status())
    }

    fn read_text(&self) -> Result<curvebook_ui_egui::OsAdapterStatus, curvebook_ui_egui::UiOsError> {
        Ok(curvebook_ui_egui::OsAdapterStatus::unavailable("mock", "empty"))
    }
}

impl TestGuiClipboard {
    fn status(&self) -> curvebook_ui_egui::OsAdapterStatus {
        curvebook_ui_egui::OsAdapterStatus {
            available: self.available,
            availability: if self.available {
                curvebook_ui_egui::OsAdapterAvailability::Submitted
            } else {
                curvebook_ui_egui::OsAdapterAvailability::Unavailable
            },
            backend: String::from("mock"),
            detail: String::from(if self.available { "ok" } else { "headless" }),
            text: None,
            job_id: None,
        }
    }
}

#[test]
fn r2_s11_07_graph_copy_skips_ctx_copy_text_surfaces_errors_and_cut_clears_selection() -> Result<(), String> {
    let mut graph_id = SheetId::new("g");
    let mut h = GuiHarness::new(960.0, 640.0, false, |rt, id| {
        rt.set_clipboard_adapter(Box::new(TestGuiClipboard { available: true, fail_writes: false }));
        let win = rt.window_mut(id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-1", "kind": "column", "cols": 1, "rows": 3, "auto_graph": true }))?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "value": 11.0 }))?;
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "ds-1", "row": 1, "col": 0, "value": 22.0 }))?;
        graph_id = win.app().document().graph_sheets.first().ok_or("missing graph")?.id.clone();
        Ok(win.execute_and_journal("sheet.select", json!({ "sheet_id": graph_id.as_str() }))?)
    })?;

    // 1. Copy on GraphSheet must NOT emit OutputCommand::CopyText.
    let _ = h.step(Vec::new());
    let out_graph = h.step(vec![egui::Event::Copy]);
    assert!(h.app.runtime.clipboard_bundle().is_some() && h.app.runtime.clipboard_text().is_none());
    assert!(!out_graph.platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(_))));

    // 2. Cut on DataSheet clears ONLY the selected cell.
    h.app.runtime.window_mut(h.win_id)?.execute_and_journal("sheet.select", json!({ "sheet_id": "ds-1" }))?;
    let _ = h.step(Vec::new());
    let pt = h.app.inspect_meta().find_by_widget_id("grid.cell.0.0.0").ok_or("missing grid.cell.0.0.0")?.clipped_rect.center();
    let _ = h.step(vec![egui::Event::PointerMoved(pt), ptr_btn(pt, true), ptr_btn(pt, false)]);
    let _ = h.step(vec![egui::Event::Cut]);
    let ds = h.app.runtime.window(h.win_id)?.app().document().data_sheet(&SheetId::new("ds-1")).ok_or("missing ds-1")?;
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), None);
    assert_eq!(ds.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.active_number()), Some(22.0));

    // 3. Failing OS clipboard surfaced in status_banner.
    h.app.runtime.window_mut(h.win_id)?.execute_and_journal("sheet.select", json!({ "sheet_id": graph_id.as_str() }))?;
    h.app.runtime.set_clipboard_adapter(Box::new(TestGuiClipboard { available: true, fail_writes: true }));
    let _ = h.step(Vec::new());
    let _ = h.step(vec![egui::Event::Copy]);
    assert!(h.app.status_banner().is_some_and(|s| s.contains("denied")));
    Ok(())
}

#[test]
fn r2_s11_02_cmd_s_writes_archive_and_unpacked_dir_and_respects_all_modals() -> Result<(), String> {
    let base_dir = std::env::temp_dir().join(format!("cb-gui-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base_dir);
    std::fs::create_dir_all(&base_dir).map_err(|e| e.to_string())?;
    let archive_path = base_dir.join("project.curvebook");
    let unpacked_path = base_dir.join("project.curvebook.d");

    let mut h = GuiHarness::new(960.0, 640.0, false, |rt, id| {
        let win = rt.window_mut(id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "sv-1", "kind": "column", "cols": 1, "rows": 2 }))?;
        win.execute_and_journal("project.save", json!({ "path": archive_path.to_string_lossy(), "unpacked": false }))?;
        win.app_mut().session_mut().set_file_path(Some(archive_path.clone()), true);
        Ok(win.execute_and_journal("table.setCell", json!({ "sheet_id": "sv-1", "row": 0, "col": 0, "value": 77.25 }))?)
    })?;
    let cmd_s = key_evt(egui::Key::S, true, egui::Modifiers::COMMAND);

    for is_vars in [false, true] {
        let g = &mut h.app.runtime.window_mut(h.win_id)?.app_mut().grid;
        if is_vars {
            g.variables_dialog.open = true;
        } else {
            g.import.open = true;
        }
        h.app.dispatch_egui_events(&h.ctx, h.win_id, std::slice::from_ref(&cmd_s));
        assert!(h.app.runtime.window(h.win_id)?.has_unsaved_changes());
        let g = &mut h.app.runtime.window_mut(h.win_id)?.app_mut().grid;
        if is_vars {
            g.variables_dialog.open = false;
        } else {
            g.import.open = false;
        }
    }

    h.app.dispatch_egui_events(&h.ctx, h.win_id, std::slice::from_ref(&cmd_s));
    assert!(!h.app.runtime.window(h.win_id)?.has_unsaved_changes());
    let reopened = curvebook_format::open_project_file(&archive_path).map_err(|e| e.to_string())?;
    assert_eq!(reopened.data_sheet(&SheetId::new("sv-1")).and_then(|s| s.cell(CellCoord::new(0, 0, 0))).and_then(|c| c.active_number()), Some(77.25));

    {
        let win = h.app.runtime.window_mut(h.win_id)?;
        win.execute_and_journal("project.save", json!({ "path": unpacked_path.to_string_lossy(), "unpacked": true }))?;
        win.app_mut().session_mut().set_file_path(Some(unpacked_path.clone()), true);
        win.execute_and_journal("table.setCell", json!({ "sheet_id": "sv-1", "row": 1, "col": 0, "value": 88.5 }))?;
    }
    h.app.dispatch_egui_events(&h.ctx, h.win_id, &[cmd_s]);
    assert!(!h.app.runtime.window(h.win_id)?.has_unsaved_changes());
    let reopened_dir = curvebook_format::open_project_unpacked_dir(&unpacked_path).map_err(|e| e.to_string())?;
    assert_eq!(
        reopened_dir.data_sheet(&SheetId::new("sv-1")).and_then(|s| s.cell(CellCoord::new(1, 0, 0))).and_then(|c| c.active_number()),
        Some(88.5)
    );
    let _ = std::fs::remove_dir_all(&base_dir);
    Ok(())
}

#[cfg(feature = "accessibility")]
#[test]
fn r10_w5_accesskit_tree_sync_preserves_single_parent_and_focus() -> Result<(), String> {
    let mut h = GuiHarness::new(1024.0, 640.0, false, |rt, id| {
        Ok(rt.window_mut(id)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "ak-1", "kind": "column", "cols": 2, "rows": 3 }))?)
    })?;
    h.ctx.enable_accesskit();
    let mut last_update = None;
    for _ in 0..3 {
        last_update = h.step(Vec::new()).platform_output.accesskit_update;
    }
    let update = last_update.ok_or("expected accesskit_update")?;
    assert!(!update.nodes.is_empty());
    let mut parent_counts: std::collections::BTreeMap<egui::accesskit::NodeId, usize> = std::collections::BTreeMap::new();
    for (_, node) in &update.nodes {
        for &child_id in node.children() {
            *parent_counts.entry(child_id).or_default() += 1;
        }
    }
    assert!(parent_counts.values().all(|&c| c == 1));
    let analyze = h.app.inspect_meta().find_by_widget_id("toolbar.analyze").ok_or("missing toolbar.analyze")?.clone();
    assert!(update.nodes.iter().any(|(nid, _)| *nid == analyze.accesskit_id));

    let req = egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target_tree: egui::accesskit::TreeId::ROOT,
        target_node: analyze.accesskit_id,
        data: None,
    };
    let _ = h.step(vec![egui::Event::AccessKitActionRequest(req)]);
    let _ = h.step(Vec::new());
    assert!(matches!(h.app.runtime.window(h.win_id)?.app().canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }));
    Ok(())
}

#[test]
fn language_picker_labels_format_locales_cleanly_without_draft_suffix() {
    use curvebook_ui_egui::LOCALES;
    assert_eq!((LOCALES.len(), locale_picker_label("en").as_str()), (17, "English (en)"));
    assert_eq!((locale_picker_label("es").as_str(), locale_picker_label("da").as_str()), ("Español (es)", "Dansk (da)"));
    for &loc in LOCALES.iter().skip(1) {
        let label = locale_picker_label(loc);
        assert!(label.contains(&format!("({loc})")));
        assert!(!label.contains("[Draft]"), "unexpected draft marker for {loc}: {label}");
    }
    assert_eq!((BETA_ACTIVE_LOCALES.len(), BETA_ACTIVE_LOCALES.first().copied()), (15, Some("en")));
    for &loc in BETA_ACTIVE_LOCALES.iter().skip(1) {
        assert!(!curvebook_ui_egui::i18n::is_rtl_locale(loc));
        assert!(!locale_picker_label(loc).contains("[Draft]"), "unexpected draft marker for {loc}");
    }
    for (raw, expected) in [("ar", "en"), ("he", "en"), ("fa", "en"), ("ur", "en"), ("pt", "pt-BR")] {
        assert_eq!(normalize_beta_gui_locale(raw), expected);
    }
}

#[test]
fn r15_5_gui_window_pure_egui_live_gesture_analyze_and_edit_params() -> Result<(), String> {
    let mut h = GuiHarness::new(1024.0, 640.0, true, |rt, id| {
        let win = rt.window_mut(id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "col-h1", "kind": "column", "cols": 3, "rows": 4 }))?;
        for col in 0..3 {
            for row in 0..4 {
                let val = 10.0 + (col as f64) * 3.0 + (row as f64) * 0.25;
                win.execute_and_journal("table.setCell", json!({ "sheet_id": "col-h1", "row": row, "col": col, "value": val }))?;
            }
        }
        Ok(())
    })?;
    h.settle(3);
    assert!(h.app.inspect_meta().find_by_widget_id("toolbar.analyze").is_some());

    let g1 = h.send_ok(json!({"id":"g1","method":"ui.pointer_gesture","params":{"action":"click","widget_id":"toolbar.analyze"}}), "g1")?;
    assert_eq!(g1.pointer("/result/egui_dispatched").and_then(Value::as_bool), Some(true));
    let _ = h.step(Vec::new());
    assert!(matches!(h.app.runtime().window(h.win_id)?.app().canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }));

    h.send_ok(json!({"id":"sel","method":"ui.pointer_gesture","params":{"action":"click","widget_id":"analyze.entry.stats.one_way_anova"}}), "sel")?;
    let _ = h.step(Vec::new());
    h.send_ok(json!({"id":"run","method":"ui.pointer_gesture","params":{"action":"click","widget_id":"modal.ok"}}), "run")?;
    let _ = h.step(Vec::new());
    assert!(matches!(h.app.runtime().window(h.win_id)?.app().canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    assert!(h.app.runtime().window(h.win_id)?.app().canvas_dialogs.edit_params.pending_create);
    h.send_ok(json!({"id":"commit","method":"ui.pointer_gesture","params":{"action":"click","widget_id":"modal.ok"}}), "commit")?;
    let _ = h.step(Vec::new());
    let active_rs = h.app.runtime().window(h.win_id)?.app().document().active_sheet_id.clone().ok_or("expected ResultSheet")?;
    assert!(h.app.runtime().window(h.win_id)?.app().document().result_sheet(&active_rs).is_some());

    let _ = h.step(vec![
        key_evt(egui::Key::R, true, egui::Modifiers::COMMAND | egui::Modifiers::SHIFT),
        key_evt(egui::Key::R, false, egui::Modifiers::COMMAND | egui::Modifiers::SHIFT),
    ]);
    let _ = h.step(Vec::new());
    assert!(matches!(h.app.runtime().window(h.win_id)?.app().canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    Ok(())
}

#[test]
fn runtime_app_icon_decodes_from_assets_logo() {
    let icon = super::app_icon();
    #[cfg(target_os = "macos")]
    assert_eq!((icon.width, icon.height), (512, 512));
    #[cfg(not(target_os = "macos"))]
    assert_eq!((icon.width, icon.height), (256, 256));
    assert_eq!(icon.rgba.len(), (icon.width as usize) * (icon.height as usize) * 4);
    assert_eq!(icon.rgba[3], 0);
    assert!(icon.rgba.as_chunks::<4>().0.iter().any(|px| px[3] == 255));
}

#[test]
fn macos_app_bundle_exe_detection_requires_icns() -> Result<(), Box<dyn std::error::Error>> {
    let base = std::env::temp_dir().join(format!("curvebook-bundle-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let exe = base.join("CurveBook.app").join("Contents").join("MacOS").join("curvebook");
    let resources = base.join("CurveBook.app").join("Contents").join("Resources");
    std::fs::create_dir_all(exe.parent().ok_or("missing parent")?)?;
    std::fs::create_dir_all(&resources)?;
    std::fs::write(&exe, b"")?;

    assert!(!super::is_macos_app_bundle_exe(&exe));
    std::fs::write(resources.join("curvebook.icns"), b"icns")?;
    assert!(super::is_macos_app_bundle_exe(&exe));
    assert!(!super::is_macos_app_bundle_exe(std::path::Path::new("/usr/local/bin/curvebook")));
    let _ = std::fs::remove_dir_all(&base);
    Ok(())
}

#[test]
fn r15_6_a1_host_records_checkpoint_and_banner_on_partial_batch_error() -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::atomic::AtomicUsize;

    let rec_dir = std::env::temp_dir().join(format!("curvebook-r15-6-a1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&rec_dir);
    let mut runtime = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: Some(rec_dir.clone()), ..DesktopHostConfig::default() });
    let pref_calls = Arc::new(AtomicUsize::new(0));
    let pref_hook = Arc::clone(&pref_calls);
    runtime.set_preferences_persist_hook(move |_| {
        pref_hook.fetch_add(1, Ordering::Relaxed);
    });
    let win_id = runtime.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;
    let mut native = CurveBookNativeApp::new(runtime, win_id, None);
    let ctx = egui::Context::default();

    native
        .live
        .pending_intents
        .push_engine("sheet.createData", json!({ "sheet_id": "ds-a1-host", "title": "A1 Host", "kind": "column", "auto_graph": false }));
    native.live.pending_intents.push_engine("sheet.delete", json!({ "sheet_id": "missing-sheet" }));
    native.live.pending_intents.push(UiIntent::SetUiScale(1.25));
    native.commit_pending_intents(&ctx, win_id, false);

    assert!(native.status_banner().is_some());
    let win = native.runtime().window(win_id)?;
    assert!(win.app().document().data_sheet(&SheetId::from("ds-a1-host")).is_some());
    assert!(win.dirty_commands().iter().any(|c| c == "sheet.createData"));
    assert!((win.app().ui_scale() - 1.25).abs() < 1e-4 && pref_calls.load(Ordering::Relaxed) >= 1);
    let _ = std::fs::remove_dir_all(&rec_dir);
    Ok(())
}

#[test]
fn r15_6_a3_welcome_open_by_path_honors_dirty_check_and_emf_routes_to_host_save() -> Result<(), Box<dyn std::error::Error>> {
    use crate::desktop_host::{NativeFileDialogKind, StubNativeFileDialogAdapter};

    let tmp_dir = std::env::temp_dir().join(format!("curvebook-r15-6-a3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir)?;
    let saved_project = tmp_dir.join("saved-assay.curvebook");
    let second_project = tmp_dir.join("second-assay.curvebook");
    let emf_out = tmp_dir.join("figure-out.emf");
    {
        let mut seed = UiApp::new();
        let _ = seed.execute_command(
            "sheet.createData",
            json!({ "sheet_id": "ds-saved", "title": "Saved Assay", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false }),
        )?;
        let _ = seed.execute_command("table.setXCells", json!({ "sheet_id": "ds-saved", "values": [1.0, 2.0, 3.0] }))?;
        let _ = seed.execute_command("table.setCells", json!({ "sheet_id": "ds-saved", "rows": [[5.0], [10.0], [15.0]] }))?;
        let _ = seed.execute_command("graph.create", json!({ "sheet_id": "gs-emf", "data_sheet_id": "ds-saved", "title": "EMF Graph" }))?;
        let _ = seed.execute_command("project.save", json!({ "path": saved_project.to_string_lossy(), "unpacked": false }))?;
        let _ = seed.execute_command("project.save", json!({ "path": second_project.to_string_lossy(), "unpacked": false }))?;
    }

    let adapter = Arc::new(StubNativeFileDialogAdapter::new());
    let mut runtime = DesktopHostRuntime::new(DesktopHostConfig::default());
    runtime.set_file_dialog_adapter(Arc::clone(&adapter) as Arc<dyn NativeFileDialogAdapter>);
    let win_id = runtime.open_window(None, ViewportMetrics::new(1024.0, 640.0, 1.0))?;
    let mut native = CurveBookNativeApp::new(runtime, win_id, None);
    let ctx = egui::Context::default();

    // 1. Clean window: Welcome Hub `project.open` with explicit `path` loads directly without OS picker.
    native.live.pending_intents.push_engine("project.open", json!({ "path": saved_project.to_string_lossy() }));
    native.commit_pending_intents(&ctx, win_id, false);
    assert!(native.status_banner().is_none() && adapter.requests().is_empty() && native.runtime().window_count() == 1);
    assert!(native.runtime().window(win_id)?.app().document().data_sheet(&SheetId::from("ds-saved")).is_some());

    // 2. Dirty window preserves edit: reopening the same file focuses it (CB-1969), another opens a new window.
    native
        .runtime_mut()
        .window_mut(win_id)?
        .execute_and_journal("table.setCell", json!({ "sheet_id": "ds-saved", "row": 0, "col": 0, "value": 999.0 }))?;
    native.live.pending_intents.push_engine("project.open", json!({ "path": saved_project.to_string_lossy() }));
    native.commit_pending_intents(&ctx, win_id, false);
    assert!(native.status_banner().is_none() && adapter.requests().is_empty() && native.runtime().window_count() == 1);
    native.live.pending_intents.push_engine("project.open", json!({ "path": second_project.to_string_lossy() }));
    native.commit_pending_intents(&ctx, win_id, false);
    assert!(native.status_banner().is_none() && adapter.requests().is_empty() && native.runtime().window_count() == 2);
    let orig = native
        .runtime()
        .window(win_id)?
        .app()
        .document()
        .data_sheet(&SheetId::from("ds-saved"))
        .and_then(|d| d.cell(CellCoord::new(0, 0, 0)))
        .ok_or("missing")?;
    assert_eq!(orig.value, CellValue::Number(999.0));

    // 3. EMF option routes through SaveFile dialog and writes EMF bytes.
    adapter.push_response("graph.exportEmf", Some(emf_out.clone()));
    native.live.pending_intents.push_engine("graph.exportEmf", json!({ "sheet_id": "gs-emf" }));
    native.commit_pending_intents(&ctx, win_id, false);
    assert!(native.status_banner().is_none());
    let reqs = adapter.requests();
    assert!(reqs.len() == 1 && reqs[0].command_id == "graph.exportEmf" && reqs[0].kind == NativeFileDialogKind::SaveFile);
    assert!(std::fs::read(&emf_out)?.len() > 80);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(())
}

#[test]
fn m2_gui_window_remediation_guards_drag_alias_hover_and_pinch() -> Result<(), String> {
    let mut h = GuiHarness::new(1024.0, 640.0, true, |rt, id| {
        let win = rt.window_mut(id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-m2", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false }))?;
        win.execute_and_journal("table.setXCells", json!({ "sheet_id": "ds-m2", "values": [1.0, 2.0, 3.0] }))?;
        win.execute_and_journal("table.setCells", json!({ "sheet_id": "ds-m2", "rows": [[4.0], [5.0], [6.0]] }))?;
        win.execute_and_journal("graph.create", json!({ "sheet_id": "gs-m2", "data_sheet_id": "ds-m2" }))?;
        win.execute_and_journal("layout.create", json!({ "sheet_id": "ly-m2", "title": "Layout M2" }))?;
        let item = curvebook_doc::LayoutItem::LiveGraph {
            id: String::from("item-1"),
            graph_sheet_id: SheetId::from("gs-m2"),
            bounds_pt: curvebook_doc::RectPt::new(40.0, 40.0, 200.0, 150.0),
            scale_percent: 100.0,
            badge_override: None,
        };
        win.execute_and_journal("layout.setSpec", json!({ "sheet_id": "ly-m2", "spec": { "items": [item] } }))?;
        Ok(win.execute_and_journal("sheet.select", json!({ "sheet_id": "ly-m2" }))?)
    })?;
    h.settle(3);

    // 1. human_path_only blocks widget_id / to_widget_id.
    h.app.runtime_mut().window_mut(h.win_id)?.app_mut().set_human_path_only(true);
    for req in [
        json!({"id":"h1","method":"ui.pointer_gesture","params":{"action":"click","widget_id":"toolbar.analyze"}}),
        json!({"id":"h2","method":"ui.pointer_gesture","params":{"action":"drag","x":100.0,"y":100.0,"to_widget_id":"toolbar.analyze"}}),
    ] {
        let r = h.send_ctrl(req)?;
        assert_eq!(r.pointer("/error_detail/code").and_then(Value::as_str), Some("conflict"));
        assert_eq!(r.pointer("/error_detail/details/code").and_then(Value::as_str), Some("human_path_only_policy"));
    }
    h.app.runtime_mut().window_mut(h.win_id)?.app_mut().set_human_path_only(false);

    // 2. Drag rejects missing destination (BadInput) and unknown to_widget_id (NotFound).
    for (req, code) in [
        (json!({"id":"d1","method":"ui.pointer_gesture","params":{"action":"drag","widget_id":"canvas.layout_panel.0"}}), "bad_input"),
        (
            json!({"id":"d2","method":"ui.pointer_gesture","params":{"action":"drag","widget_id":"canvas.layout_panel.0","to_widget_id":"nonexistent.target"}}),
            "not_found",
        ),
    ] {
        assert_eq!(h.send_ctrl(req)?.pointer("/error_detail/code").and_then(Value::as_str), Some(code));
    }

    // 3. Short drags (7.5pt, 9.0pt) and diagonal drag genuinely translate layout item.
    let panel_bounds = |app: &CurveBookNativeApp, wid: DesktopWindowId| -> Result<curvebook_doc::RectPt, String> {
        app.runtime()
            .window(wid)?
            .app()
            .document()
            .layout_sheet(&SheetId::from("ly-m2"))
            .and_then(|ls| ls.spec.items.first())
            .and_then(|it| match it {
                curvebook_doc::LayoutItem::LiveGraph { bounds_pt, .. } => Some(*bounds_pt),
                _ => None,
            })
            .ok_or_else(|| String::from("missing layout item 0"))
    };
    for dist_pt in [7.5_f64, 9.0_f64] {
        let before_x = panel_bounds(&h.app, h.win_id)?.x;
        let c = h.app.inspect_meta().find_by_widget_id("canvas.layout_panel.0").ok_or("missing panel 0")?.clipped_rect.center();
        h.send_ok(json!({"id":format!("short_{dist_pt}"),"method":"ui.pointer_gesture","params":{"action":"drag","widget_id":"canvas.layout_panel.0","to_x":f64::from(c.x)+dist_pt,"to_y":f64::from(c.y)}}), "short drag")?;
        let _ = h.step(Vec::new());
        assert!(panel_bounds(&h.app, h.win_id)?.x > before_x);
    }
    let c = h.app.inspect_meta().find_by_widget_id("canvas.layout_panel.0").ok_or("missing panel 0")?.clipped_rect.center();
    h.send_ok(json!({"id":"d3","method":"ui.pointer_gesture","params":{"action":"drag","widget_id":"canvas.layout_panel.0","to_x":f64::from(c.x)+80.0,"to_y":f64::from(c.y)+50.0}}), "diag drag")?;
    let _ = h.step(Vec::new());
    let moved = panel_bounds(&h.app, h.win_id)?;
    assert!(moved.x > 60.0 && moved.y > 60.0);

    // 4. Pinch rejects non-positive scale_delta and accepts positive values.
    for bad in [0.0_f64, -1.5] {
        let r = h.send_ctrl(json!({"id":"pb","method":"ui.pointer_gesture","params":{"action":"pinch","x":400.0,"y":300.0,"scale_delta":bad}}))?;
        assert_eq!(r.pointer("/error_detail/code").and_then(Value::as_str), Some("bad_input"));
    }
    h.send_ok(json!({"id":"p1","method":"ui.pointer_gesture","params":{"action":"pinch","x":400.0,"y":300.0,"scale_delta":1.25}}), "pinch")?;

    // 5. Alias resolution, disabled hover, and `power.curve_hover` parity.
    h.app.runtime_mut().window_mut(h.win_id)?.app_mut().canvas_dialogs.open_power_wizard();
    let _ = h.step(Vec::new());
    h.send_ok(json!({"id":"hb","method":"ui.pointer_gesture","params":{"action":"hover","widget_id":"dialog.button.back"}}), "disabled hover")?;
    for wid in ["dialog.button.next", "power.pilot.preset.medium", "dialog.button.next", "dialog.button.next"] {
        h.send_ok(json!({"id":"nxt","method":"ui.pointer_gesture","params":{"action":"click","widget_id":wid}}), wid)?;
        let _ = h.step(Vec::new());
    }
    h.send_ok(json!({"id":"pt","method":"ui.pointer_gesture","params":{"action":"click","widget_id":"power.tab.curve"}}), "power tab")?;
    let _ = h.step(Vec::new());
    let ch = h.send_ok(
        json!({"id":"pch","method":"ui.pointer_gesture","params":{"action":"hover","widget_id":"power.curve_hover","hover_fraction_x":0.25}}),
        "curve hover",
    )?;
    assert!(ch.pointer("/result/hover_n").and_then(Value::as_f64).is_some() && ch.pointer("/result/hover_power").and_then(Value::as_f64).is_some());
    assert!(h.app.runtime().window(h.win_id)?.app().canvas_dialogs.power_wizard.hover_n.is_some());
    h.send_ok(json!({"id":"c1","method":"ui.pointer_gesture","params":{"action":"click","widget_id":"dialog.button.cancel"}}), "cancel")?;
    let _ = h.step(Vec::new());
    assert_eq!(h.app.runtime().window(h.win_id)?.app().canvas_dialogs.active_dialog, ActiveDialog::None);
    Ok(())
}

#[test]
fn m2_w5_gui_window_live_context_unified_focus_type_key_inspect_switch_tab() -> Result<(), String> {
    let mut h = GuiHarness::new(1280.0, 800.0, true, |rt, id| {
        let win = rt.window_mut(id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-col-w5", "kind": "column", "cols": 2, "rows": 4, "auto_graph": false }))?;
        win.execute_and_journal("table.setCells", json!({ "sheet_id": "ds-col-w5", "rows": [[1.0, 4.0], [2.0, 5.0], [3.0, 6.0]] }))?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-fit-w5", "kind": "xy", "cols": 1, "rows": 6, "auto_graph": false }))?;
        win.execute_and_journal("table.setXCells", json!({ "sheet_id": "ds-fit-w5", "values": [0.01, 0.1, 1.0, 10.0, 100.0, 1000.0] }))?;
        win.execute_and_journal("table.setCells", json!({ "sheet_id": "ds-fit-w5", "rows": [[5.0], [12.0], [48.0], [88.0], [97.0], [99.0]] }))?;
        Ok(win.execute_and_journal("sheet.select", json!({ "sheet_id": "ds-col-w5" }))?)
    })?;
    h.settle(4);

    // 1. Grid click -> type_text(submit: true) -> ArrowDown.
    h.send_ok(json!({ "id": "gc1", "method": "ui.pointer_gesture", "params": { "action": "click", "widget_id": "grid.cell.0.0.0" } }), "grid click")?;
    h.send_ok(json!({ "id": "gt1", "method": "ui.type_text", "params": { "text": "123", "submit": true } }), "grid type")?;
    h.send_ok(json!({ "id": "gd1", "method": "ui.press_key", "params": { "key": "ArrowDown" } }), "grid ArrowDown")?;
    let insp = h.send_ok(json!({ "id": "gi1", "method": "ui.inspect", "params": { "scope": "grid" } }), "grid inspect")?;
    assert_eq!(insp.pointer("/result/grid_selection/active_cell/row").and_then(Value::as_u64), Some(2));
    let cell_val = h
        .app
        .runtime()
        .window(h.win_id)?
        .app()
        .document()
        .data_sheet(&SheetId::from("ds-col-w5"))
        .and_then(|ds| ds.cell(CellCoord::new(0, 0, 0)))
        .map(|c| c.value.clone());
    assert_eq!(cell_val, Some(CellValue::Number(123.0)));

    // 2. `stats.two_group`: two-Enter textbox commit (`R10.44` defers creation until commit).
    let _pending_tg_id = h.open_edit_modal("ds-col-w5", "stats.two_group")?;
    h.verify_two_enter_textbox_commit("edit.custom_title", "GwTitle", false)?;
    let tg_rs_id = h.app.runtime().window(h.win_id)?.app().document().result_sheets.last().map(|rs| rs.id.clone()).ok_or("expected ResultSheet")?;
    assert_eq!(
        h.app.runtime().window(h.win_id)?.app().document().result_sheet(&tg_rs_id).and_then(|rs| rs.analysis.custom_title.as_deref()),
        Some("GwTitle")
    );

    // 3. Coordinate-only human-path (`human_path_only = true`).
    let doc = h.app.runtime().window(h.win_id)?.app().document().clone();
    assert!(h.app.runtime_mut().window_mut(h.win_id)?.app_mut().canvas_dialogs.open_edit_parameters(&doc, &tg_rs_id));
    h.app.runtime_mut().window_mut(h.win_id)?.app_mut().set_human_path_only(true);
    let _ = h.step(Vec::new());
    let blocked = h.send_ctrl(json!({ "id": "gob", "method": "ui.type_text", "params": { "widget_id": "edit.custom_title", "text": "Bad" } }))?;
    assert_eq!(blocked.pointer("/error_detail/code").and_then(Value::as_str), Some("conflict"));
    assert_eq!(blocked.pointer("/error_detail/details/code").and_then(Value::as_str), Some("human_path_only_policy"));
    h.verify_two_enter_textbox_commit("edit.custom_title", "HumanPathGw", true)?;
    assert_eq!(
        h.app.runtime().window(h.win_id)?.app().document().result_sheet(&tg_rs_id).and_then(|rs| rs.analysis.custom_title.as_deref()),
        Some("HumanPathGw")
    );
    h.app.runtime_mut().window_mut(h.win_id)?.app_mut().set_human_path_only(false);

    // 4. `FitModal` -> `ui.switch_tab("fit.tab.output")` -> expand Advanced -> `"0.95"` -> Enter -> Enter (`R20.20` defers creation until commit).
    let _pending_nl_id = h.open_edit_modal("ds-fit-w5", "fit.nonlinear")?;
    h.send_ok(json!({ "id": "ft1", "method": "ui.switch_tab", "params": { "tab_id": "fit.tab.output" } }), "fit.tab.output")?;
    h.send_ok(
        json!({ "id": "ft_adv", "method": "ui.pointer_gesture", "params": { "action": "click", "widget_id": "fit.output.advanced_toggle" } }),
        "fit.output.advanced_toggle",
    )?;
    h.verify_two_enter_textbox_commit("fit.diagnostics.r2.input", "0.95", false)?;
    let committed_r2 = h.app.runtime().window(h.win_id)?.app().document().result_sheets.last().and_then(|rs| match &rs.analysis.kind {
        curvebook_doc::AnalysisKind::NonlinearRegression(fit) => fit.flag_r_squared_below,
        _ => None,
    });
    assert!(committed_r2.is_some_and(|v| (v - 0.95).abs() < 1e-9));
    Ok(())
}

#[test]
fn graphics_init_and_runtime_diagnostics_include_actionable_gpu_metal_guidance() {
    let msg = super::format_graphics_init_error(&eframe::Error::Wgpu(eframe::egui_wgpu::WgpuError::NoSurfaceFormatsAvailable));
    for needle in ["no compatible GPU surface format found", "Metal", "WGPU_BACKEND", "curvebook-cli", "troubleshooting.md#gpu-graphics"] {
        assert!(msg.contains(needle), "missing `{needle}` in {msg}");
    }
    let adapter_msg = super::format_graphics_init_error(&eframe::Error::Wgpu(eframe::egui_wgpu::WgpuError::CustomNativeAdapterSelectionError(
        String::from("no Metal adapter"),
    )));
    assert!(adapter_msg.contains("no Metal adapter") && adapter_msg.contains("WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1"));
    let lost_msg = super::format_graphics_runtime_diagnostic("GPU device lost", "Unknown: Metal device reset");
    assert!(lost_msg.contains("GPU device lost") && lost_msg.contains("Metal") && lost_msg.contains("curvebook-cli"));

    // GAP-07-08: macOS diagnostics must never advise unavailable `WGPU_BACKEND=gl`, and must clarify `--headless-once`.
    let mac_init = super::format_graphics_init_diagnostic_for_platform(true, "GPU adapter selection failed", "no Metal adapter");
    assert!(!mac_init.contains("WGPU_BACKEND=gl"), "macOS init diagnostic must not advise WGPU_BACKEND=gl: {mac_init}");
    assert!(mac_init.contains("WGPU_BACKEND=metal") && mac_init.contains("WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1"));
    assert!(mac_init.contains("curvebook-cli mcp") && mac_init.contains("discarded 800x520 smoke frame"));

    let mac_runtime = super::format_graphics_runtime_diagnostic_for_platform(true, "GPU device lost", "Metal reset");
    assert!(!mac_runtime.contains("WGPU_BACKEND=gl"), "macOS runtime diagnostic must not advise WGPU_BACKEND=gl: {mac_runtime}");
    assert!(mac_runtime.contains("Metal") && mac_runtime.contains("WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1"));

    let non_mac_init = super::format_graphics_init_diagnostic_for_platform(false, "GPU adapter selection failed", "no Vulkan adapter");
    assert!(non_mac_init.contains("WGPU_BACKEND=gl") && non_mac_init.contains("WGPU_BACKEND=vulkan"));
}

#[test]
fn classify_wgpu_surface_status_maps_recovery_actions_and_diagnostics() {
    use eframe::egui_wgpu::{SurfaceErrorAction, wgpu::CurrentSurfaceTexture};
    for (status, expected_action, expect_msg) in [
        (CurrentSurfaceTexture::Outdated, SurfaceErrorAction::Reconfigure, false),
        (CurrentSurfaceTexture::Occluded, SurfaceErrorAction::SkipFrame, false),
        (CurrentSurfaceTexture::Lost, SurfaceErrorAction::RecreateSurface, true),
        (CurrentSurfaceTexture::Timeout, SurfaceErrorAction::SkipFrame, true),
        (CurrentSurfaceTexture::Validation, SurfaceErrorAction::SkipFrame, true),
    ] {
        let (action, msg) = super::classify_wgpu_surface_status(&status);
        assert_eq!(std::mem::discriminant(&action), std::mem::discriminant(&expected_action));
        assert_eq!(msg.is_some(), expect_msg);
    }
}

#[test]
fn build_wgpu_configuration_preserves_low_latency_surface_config() {
    let repaint_ctx = Arc::new(curvebook_platform::sync::Mutex::new(None));
    let config = super::build_wgpu_configuration(repaint_ctx, super::GpuFallbackRung::PlatformDefault, None, Default::default());
    assert_eq!(config.surface, eframe::egui_wgpu::SurfaceConfig::LOW_LATENCY);
}

#[test]
fn windows_backend_resolution_defaults_to_dx12_and_ignores_empty_env_override() {
    use eframe::egui_wgpu::wgpu::Backends;

    assert_eq!(super::resolve_windows_wgpu_backends(None, super::GpuFallbackRung::Dx12Hardware), (Backends::DX12, false));
    assert_eq!(super::resolve_windows_wgpu_backends(None, super::GpuFallbackRung::Dx12Warp), (Backends::DX12, false));
    assert_eq!(super::resolve_windows_wgpu_backends(None, super::GpuFallbackRung::Gl), (Backends::GL, false));
    assert_eq!(super::resolve_windows_wgpu_backends(None, super::GpuFallbackRung::Vulkan), (Backends::VULKAN, false));

    // Empty/unrecognized WGPU_BACKEND parses to Backends::empty() in wgpu-types; must fall back to the active rung.
    assert_eq!(super::resolve_windows_wgpu_backends(Some(Backends::empty()), super::GpuFallbackRung::Dx12Hardware), (Backends::DX12, true));
    assert_eq!(super::resolve_wgpu_backends(Some(Backends::empty()), super::GpuFallbackRung::Gl), (Some(Backends::GL), true));

    // Valid explicit overrides still win.
    assert_eq!(super::resolve_windows_wgpu_backends(Some(Backends::VULKAN), super::GpuFallbackRung::Dx12Hardware), (Backends::VULKAN, false));
    assert_eq!(
        super::resolve_windows_wgpu_backends(Some(Backends::DX12 | Backends::VULKAN), super::GpuFallbackRung::Dx12Hardware),
        (Backends::DX12 | Backends::VULKAN, false)
    );
}

#[test]
fn windows_adapter_selector_probes_lazily_in_ranked_order_and_supports_warp_mode() {
    use super::windows_display_gpu::DisplayGpuRank;
    use eframe::egui_wgpu::wgpu::{Backend, DeviceType, PowerPreference};
    let mk = |backend, device_type, surface_supported, name| AdapterCandidate {
        backend,
        device_type,
        vendor: 0,
        device: 0,
        display_rank: DisplayGpuRank::None,
        surface_supported,
        name,
    };
    let mut hybrid = [
        mk(Backend::Vulkan, DeviceType::IntegratedGpu, false, "Intel Iris Xe (Vk)"),
        mk(Backend::Dx12, DeviceType::DiscreteGpu, false, "NVIDIA RTX"),
        mk(Backend::Dx12, DeviceType::IntegratedGpu, false, "Intel Iris Xe (DX12)"),
        mk(Backend::Dx12, DeviceType::Cpu, false, "Microsoft Basic Render Driver"),
    ];
    assert!(!super::GpuFallbackRung::Dx12Hardware.prefers_cpu_adapter());
    assert!(super::GpuFallbackRung::Dx12Warp.prefers_cpu_adapter());
    assert_eq!(super::rank_windows_adapter_indices(&hybrid, PowerPreference::LowPower, false, false), vec![2, 0, 1, 3]);
    assert_eq!(super::rank_windows_adapter_indices(&hybrid, PowerPreference::HighPerformance, false, false), vec![1, 2, 0, 3]);
    assert_eq!(
        super::rank_windows_adapter_indices(&hybrid, PowerPreference::LowPower, super::GpuFallbackRung::Dx12Warp.prefers_cpu_adapter(), false),
        vec![3, 2, 0, 1]
    );
    let mut probed = Vec::new();
    let chosen = super::select_windows_adapter_index_with(&mut hybrid, PowerPreference::LowPower, false, false, |idx| {
        probed.push(idx);
        true
    });
    assert_eq!(chosen, Some(2));
    assert_eq!(probed, vec![2]);
    assert!(hybrid[2].surface_supported);
    probed.clear();
    let chosen_warp = super::select_windows_adapter_index_with(&mut hybrid, PowerPreference::HighPerformance, true, false, |idx| {
        probed.push(idx);
        true
    });
    assert_eq!(chosen_warp, Some(3));
    assert_eq!(probed, vec![3]);
    let mut warp_fallback = [
        mk(Backend::Dx12, DeviceType::DiscreteGpu, false, "NVIDIA RTX"),
        mk(Backend::Vulkan, DeviceType::IntegratedGpu, false, "Intel Iris Xe"),
        mk(Backend::Dx12, DeviceType::Cpu, false, "Microsoft Basic Render Driver"),
    ];
    probed.clear();
    let chosen = super::select_windows_adapter_index_with(&mut warp_fallback, PowerPreference::LowPower, false, false, |idx| {
        probed.push(idx);
        idx == 2
    });
    assert_eq!(chosen, Some(2));
    assert_eq!(probed, vec![1, 0, 2]);
    let mut incompatible = [mk(Backend::Dx12, DeviceType::DiscreteGpu, true, "Broken GPU"), mk(Backend::Gl, DeviceType::Cpu, true, "Software GL")];
    assert_eq!(super::select_windows_adapter_index_with(&mut incompatible, PowerPreference::LowPower, false, false, |_| false), None);
    let err = super::format_no_compatible_windows_adapter_error(&incompatible);
    assert!(err.contains("Broken GPU") && err.contains("Software GL") && err.contains("surface_supported=false"));
    assert!(super::format_no_compatible_windows_adapter_error(&[]).contains("no wgpu adapters"));
}

#[test]
fn gpu_startup_sentinel_steps_down_ladder_disarms_and_resets_on_upgrade() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!(
        "cb-gpu-sentinel-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&dir)?;
    let state_path = dir.join(super::GPU_STARTUP_STATE_FILE);

    // 1. Fresh Windows launch starts on Dx12Hardware and arms in_progress = true.
    let s1 = super::GpuStartupSentinel::from_state_path(Some(state_path.clone()), "windows", "0.1.0-beta.4", false);
    assert_eq!(s1.active_rung(), super::GpuFallbackRung::Dx12Hardware);
    assert!(s1.compatibility_notice().is_none());
    s1.arm();
    assert!(s1.is_armed());
    assert!(matches!(
        super::load_gpu_startup_state(&state_path),
        super::GpuStartupLoadOutcome::Loaded(super::GpuStartupState { in_progress: true, active_rung: super::GpuFallbackRung::Dx12Hardware, .. })
    ));

    // 1b. CB-631: A concurrent live launch while `s1` still holds the startup lock must NOT
    // misclassify `in_progress = true` as a crash, must NOT step down to WARP, and must NOT
    // overwrite `gpu-startup-state.json`.
    let before_peer = std::fs::read(&state_path)?;
    let s_peer = super::GpuStartupSentinel::from_state_path(Some(state_path.clone()), "windows", "0.1.0-beta.4", false);
    assert_eq!(s_peer.active_rung(), super::GpuFallbackRung::Dx12Hardware);
    assert!(s_peer.compatibility_notice().is_none());
    s_peer.arm();
    assert!(!s_peer.is_armed());
    s_peer.mark_frame_survived();
    assert_eq!(std::fs::read(&state_path)?, before_peer);
    drop(s_peer);

    // 2. Simulated hard crash before frame 2 (process exit releases OS lock) -> next launch steps down to Dx12Warp.
    drop(s1);
    let s2 = super::GpuStartupSentinel::from_state_path(Some(state_path.clone()), "windows", "0.1.0-beta.4", false);
    assert_eq!(s2.active_rung(), super::GpuFallbackRung::Dx12Warp);
    assert!(s2.compatibility_notice().is_some_and(|n| n.contains("WARP")));
    s2.arm();
    drop(s2);

    // 3. Another crash -> steps down to Gl, then Vulkan.
    let s3 = super::GpuStartupSentinel::from_state_path(Some(state_path.clone()), "windows", "0.1.0-beta.4", false);
    assert_eq!(s3.active_rung(), super::GpuFallbackRung::Gl);
    s3.arm();
    drop(s3);

    let s4 = super::GpuStartupSentinel::from_state_path(Some(state_path.clone()), "windows", "0.1.0-beta.4", false);
    assert_eq!(s4.active_rung(), super::GpuFallbackRung::Vulkan);
    s4.arm();
    // Surviving frame 2 disarms, persists last_good_rung = Some(Vulkan), and releases the OS lock.
    s4.mark_frame_survived();
    assert!(!s4.is_armed());

    // 4. Subsequent launch on the same version reuses last_good_rung = Vulkan.
    let s5 = super::GpuStartupSentinel::from_state_path(Some(state_path.clone()), "windows", "0.1.0-beta.4", false);
    assert_eq!(s5.active_rung(), super::GpuFallbackRung::Vulkan);
    drop(s5);

    // 5. Version upgrade resets ladder back to Dx12Hardware.
    let s6 = super::GpuStartupSentinel::from_state_path(Some(state_path.clone()), "windows", "0.1.0-beta.5", false);
    assert_eq!(s6.active_rung(), super::GpuFallbackRung::Dx12Hardware);
    drop(s6);

    // 6. Explicit WGPU_BACKEND override bypasses sentinel without mutating the file on disk.
    let before_override = std::fs::read(&state_path)?;
    let s_env = super::GpuStartupSentinel::from_state_path(Some(state_path.clone()), "windows", "0.1.0-beta.4", true);
    s_env.arm();
    assert!(!s_env.is_armed());
    assert_eq!(std::fs::read(&state_path)?, before_override);

    // 7. Forward-incompatible newer format_version is never overwritten.
    let future_payload = format!(
        "{{\"format_version\":{},\"app_version\":\"9.9.9\",\"in_progress\":true,\"active_rung\":\"dx12_hardware\"}}",
        super::CURRENT_GPU_STARTUP_STATE_VERSION + 1
    );
    std::fs::write(&state_path, future_payload.as_bytes())?;
    let s_future = super::GpuStartupSentinel::from_state_path(Some(state_path.clone()), "windows", "0.1.0-beta.4", false);
    assert_eq!(s_future.active_rung(), super::GpuFallbackRung::Dx12Hardware);
    s_future.arm();
    assert_eq!(std::fs::read_to_string(&state_path)?, future_payload);

    // 8. Corrupt JSON recovers cleanly to default rung and can persist again.
    std::fs::write(&state_path, b"{not valid json")?;
    let s_corrupt = super::GpuStartupSentinel::from_state_path(Some(state_path.clone()), "windows", "0.1.0-beta.4", false);
    assert_eq!(s_corrupt.active_rung(), super::GpuFallbackRung::Dx12Hardware);
    s_corrupt.arm();
    assert!(s_corrupt.is_armed());
    s_corrupt.disarm_on_clean_exit();
    assert!(!s_corrupt.is_armed());

    // 9. Pure planner check for Linux fallback ladder (PlatformDefault -> Gl).
    let linux_plan = super::plan_gpu_startup(
        super::GpuStartupLoadOutcome::Loaded(super::GpuStartupState {
            format_version: super::CURRENT_GPU_STARTUP_STATE_VERSION,
            app_version: String::from("0.1.0-beta.4"),
            in_progress: true,
            active_rung: super::GpuFallbackRung::PlatformDefault,
            last_good_rung: None,
            consecutive_failures: 0,
        }),
        "linux",
        "0.1.0-beta.4",
        false,
    );
    assert_eq!(linux_plan.active_rung, super::GpuFallbackRung::Gl);
    assert!(linux_plan.stepped_down);

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn runtime_gpu_errors_queue_once_and_surface_as_graphics_device_notice() -> Result<(), String> {
    let mut h = GuiHarness::new(960.0, 640.0, false, |_, _| Ok(()))?;
    let lost_slot = Arc::new(curvebook_platform::sync::Mutex::new(None));
    let uncaptured_slot = Arc::new(curvebook_platform::sync::Mutex::new(None));
    h.app = h.app.with_device_lost_slot(Arc::clone(&lost_slot), false).with_uncaptured_gpu_error_slot(Arc::clone(&uncaptured_slot));
    let queue = |rep: &AtomicBool, slot: &Arc<_>, cat, ev, det| super::queue_runtime_graphics_error(rep, slot, &h.ctx, cat, ev, det);

    // 1. Uncaptured GPU error queues once, surfaces notice, and must NOT set `device_lost_recovered`.
    let uncaptured_reported = AtomicBool::new(false);
    queue(&uncaptured_reported, &uncaptured_slot, "wgpu.uncaptured_error", "uncaptured GPU error", "DX12 validation error: invalid swapchain state");
    queue(&uncaptured_reported, &uncaptured_slot, "wgpu.uncaptured_error", "uncaptured GPU error", "secondary noise");
    h.app.step_logic(&h.ctx);
    let notice = h.app.graphics_device_notice().ok_or("expected graphics_device_notice for uncaptured GPU error")?;
    assert!(
        notice.severity == NoticeSeverity::Error && notice.message.contains("DX12 validation error") && !notice.message.contains("secondary noise")
    );
    assert!(!h.app.graphics.device_lost_recovered, "CB-1256: non-fatal uncaptured error must not set device_lost_recovered");

    // 2. Subsequent GPU device-lost event surfaces cleanly and sets `device_lost_recovered` on clean window.
    let device_lost_reported = AtomicBool::new(false);
    queue(&device_lost_reported, &lost_slot, "wgpu.device_lost", "GPU device lost", "Unknown: DXGI_ERROR_DEVICE_REMOVED");
    h.app.step_logic(&h.ctx);
    let lost_notice = h.app.graphics_device_notice().ok_or("expected graphics_device_notice for device lost")?;
    assert!(lost_notice.severity == NoticeSeverity::Error && lost_notice.message.contains("DXGI_ERROR_DEVICE_REMOVED"));
    assert!(h.app.graphics.device_lost_recovered);
    Ok(())
}

#[test]
fn aud_13_12_live_screenshot_frame_budget_overflow_branches() {
    let req_id = serde_json::json!("shot-overflow");
    let png = vec![0x89u8; 512];

    let shot = |region_raw, validated_path, max_line_bytes| crate::live_control::LiveScreenshotPayloadInput {
        request_id: &req_id,
        region_raw,
        width_px: 640,
        height_px: 480,
        dpi: 144,
        png: &png,
        validated_path,
        max_line_bytes,
    };

    // 1. Fits within frame limit -> emits exact parity schema with single `data_base64` (no `png_base64`).
    let ok_inline = crate::live_control::finalize_live_screenshot_payload_with_limit(&shot("workspace", None, 16 * 1024))
        .expect("inline screenshot fits within limit");
    assert_eq!(ok_inline["region"], serde_json::json!("workspace"));
    assert_eq!(ok_inline["width_px"], serde_json::json!(640));
    assert_eq!(ok_inline["height_px"], serde_json::json!(480));
    assert_eq!(ok_inline["dpi"], serde_json::json!(144));
    assert_eq!(ok_inline["format"], serde_json::json!("png"));
    assert_eq!(ok_inline["mime_type"], serde_json::json!("image/png"));
    assert_eq!(ok_inline["bytes_len"], serde_json::json!(png.len()));
    assert!(ok_inline["path"].is_null());
    assert!(ok_inline["data_base64"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(ok_inline.get("png_base64").is_none());
    assert!(ok_inline.get("inline_omitted").is_none());

    // 2. Exceeds inline limit WITH `path` -> falls back cleanly to path-only metadata (`inline_omitted: true`).
    let path_only = crate::live_control::finalize_live_screenshot_payload_with_limit(&shot("full_window", Some("/tmp/out.png"), 512))
        .expect("path-only fallback fits within metadata budget");
    assert_eq!(path_only["inline_omitted"], serde_json::json!(true));
    assert_eq!(path_only["path"], serde_json::json!("/tmp/out.png"));
    assert_eq!(path_only["bytes_len"], serde_json::json!(png.len()));
    assert!(path_only.get("data_base64").is_none());
    assert!(path_only.get("png_base64").is_none());

    // 3. Exceeds inline limit WITHOUT `path` -> ResourceLimit error (caller never writes disk).
    let pathless_err = crate::live_control::finalize_live_screenshot_payload_with_limit(&shot("full_window", None, 512))
        .expect_err("pathless overflow must fail with ResourceLimit");
    assert_eq!(pathless_err.code, curvebook_doc::ErrorCode::ResourceLimit);

    // 4. Even metadata overflows limit WITH `path` -> ResourceLimit error BEFORE disk write!
    let meta_err = crate::live_control::finalize_live_screenshot_payload_with_limit(&shot("full_window", Some("/tmp/out.png"), 64))
        .expect_err("metadata overflow must fail before write");
    assert_eq!(meta_err.code, curvebook_doc::ErrorCode::ResourceLimit);
}

#[test]
fn r20_8_gui_window_grid_drag_commit_repaints_immediately_and_settles_zero_idle() -> Result<(), String> {
    let mut h = GuiHarness::new(1024.0, 640.0, true, |rt, id| {
        let win = rt.window_mut(id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-r208", "kind": "column", "cols": 3, "rows": 6, "auto_graph": false }))?;
        Ok(win.execute_and_journal("sheet.select", json!({ "sheet_id": "ds-r208" }))?)
    })?;
    let mut sim_time = 1.0_f64;
    let step_at = |h: &mut GuiHarness, sim_time: &mut f64, dt: f64, events: Vec<egui::Event>| -> egui::FullOutput {
        *sim_time += dt;
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, h.size)),
            time: Some(*sim_time),
            predicted_dt: dt as f32,
            focused: true,
            events,
            ..Default::default()
        };
        h.app.drain_synthetic_events_into(&mut raw);
        let mut out = h.ctx.run_ui(raw, |ui| h.app.step_ui(ui));
        out.textures_delta.clear();
        out
    };
    for _ in 0..20 {
        let out = step_at(&mut h, &mut sim_time, 0.05, Vec::new());
        if out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.repaint_delay == std::time::Duration::MAX) {
            break;
        }
    }

    let c0 = h.app.inspect_meta().find_by_widget_id("grid.cell.0.0.0").ok_or("missing cell 0,0")?.clipped_rect.center();
    let c1 = h.app.inspect_meta().find_by_widget_id("grid.cell.2.1.0").ok_or("missing cell 2,1")?.clipped_rect.center();

    let out = step_at(
        &mut h,
        &mut sim_time,
        1.0 / 60.0,
        vec![
            egui::Event::PointerMoved(c0),
            egui::Event::PointerButton { pos: c0, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerMoved(c1),
        ],
    );
    let immediate_repaint = out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.repaint_delay == std::time::Duration::ZERO);
    assert!(immediate_repaint, "grid drag intent commit must request immediate repaint");

    let bounds = h.app.runtime().window(h.win_id)?.app().grid.tool.selection_bounds();
    assert_eq!(bounds.map(|(a, b)| ((a.row, a.col, a.subcol), (b.row, b.col, b.subcol))), Some(((0, 0, 0), (2, 1, 0))));

    let _ = step_at(
        &mut h,
        &mut sim_time,
        1.0 / 60.0,
        vec![egui::Event::PointerButton { pos: c1, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }],
    );
    for _ in 0..24 {
        let settle_out = step_at(&mut h, &mut sim_time, 0.05, Vec::new());
        if settle_out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.repaint_delay == std::time::Duration::MAX) {
            break;
        }
    }
    let idle_out = step_at(&mut h, &mut sim_time, 0.1, Vec::new());
    let idle_delay = idle_out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
    assert_eq!(idle_delay, Some(std::time::Duration::MAX), "settled grid selection must request zero idle repaints");
    Ok(())
}

#[test]
fn r20_13_gui_harness_installs_bold_and_numeral_font_metadata() -> Result<(), String> {
    let mut h = GuiHarness::new(1024.0, 640.0, false, |_, _| Ok(()))?;
    let _ = h.step(Vec::new());
    let expected_report = curvebook_ui_egui::egui_shell::fonts::build_egui_font_definitions().report;
    assert_eq!(
        curvebook_ui_egui::egui_shell::fonts::has_bold_font(&h.ctx),
        expected_report.bold_face_loaded,
        "live GuiHarness context must mirror BOLD_FONT_FAMILY availability"
    );
    assert!(
        curvebook_ui_egui::egui_shell::fonts::has_aligned_numeral_font(&h.ctx),
        "live GuiHarness context must register ALIGNED_NUMERAL_FONT_FAMILY"
    );
    if cfg!(target_os = "macos") {
        assert!(curvebook_ui_egui::egui_shell::fonts::has_bold_font(&h.ctx));
    }
    let tokens = curvebook_ui_egui::egui_shell::Tokens::default();
    let numeral_font = curvebook_ui_egui::egui_shell::fonts::aligned_numeral_font_id(&h.ctx, &tokens);
    assert_eq!(numeral_font.family, egui::FontFamily::Name(Arc::from(curvebook_ui_egui::egui_shell::fonts::ALIGNED_NUMERAL_FONT_FAMILY)));
    if expected_report.bold_face_loaded {
        let heading_font = curvebook_ui_egui::egui_shell::fonts::section_heading_font_id(&h.ctx, &tokens);
        assert_eq!(heading_font.family, egui::FontFamily::Name(Arc::from(curvebook_ui_egui::egui_shell::fonts::BOLD_FONT_FAMILY)));
    }
    Ok(())
}

fn collect_shape_texts(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
        egui::Shape::Vec(children) => {
            for child in children {
                collect_shape_texts(child, out);
            }
        }
        _ => {}
    }
}

fn live_accesskit_nodes(out: &egui::FullOutput) -> Vec<(egui::accesskit::NodeId, egui::accesskit::Live, String)> {
    let Some(upd) = out.platform_output.accesskit_update.as_ref() else {
        return Vec::new();
    };
    upd.nodes
        .iter()
        .filter_map(|(id, node)| {
            let live = node.live()?;
            if live == egui::accesskit::Live::Off {
                return None;
            }
            Some((*id, live, node.label().unwrap_or("").to_owned()))
        })
        .collect()
}

fn has_accesskit_button(out: &egui::FullOutput, expected: &str) -> bool {
    out.platform_output
        .accesskit_update
        .as_ref()
        .is_some_and(|upd| upd.nodes.iter().any(|(_, node)| node.role() == egui::accesskit::Role::Button && node.label() == Some(expected)))
}

fn click_gui_point(h: &mut GuiHarness, pos: egui::Pos2) {
    let _ = h.step(vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
    ]);
    let _ = h.step(Vec::new());
}

fn verify_toast_de_and_severities(h: &mut GuiHarness) -> Result<(), String> {
    // 3. German locale: 2-error batch uses localized "(und 1 weitere)" and localized Copy/Dismiss names.
    h.app.runtime_mut().window_mut(h.win_id)?.app_mut().locale = String::from("de");
    h.app.live.pending_intents.push_engine("sheet.rename", json!({ "sheet_id": "ds-toast", "title": "   " }));
    h.app.live.pending_intents.push_engine("sheet.delete", json!({ "sheet_id": "missing-sheet" }));
    h.app.commit_pending_intents(&h.ctx, h.win_id, false);
    assert!(
        h.app.status_banner().is_some_and(|s| s.ends_with("(und 1 weitere)")),
        "expected localized German '(und 1 weitere)' banner, got {:?}",
        h.app.status_banner()
    );
    let _ = h.step(Vec::new());
    let out_de = h.step(Vec::new());
    let mut texts_de = Vec::new();
    for clipped in &out_de.shapes {
        collect_shape_texts(&clipped.shape, &mut texts_de);
    }
    assert!(texts_de.iter().any(|t| t == "Kopieren"), "German toast must render localized 'Kopieren' button; rendered: {texts_de:?}");
    assert!(has_accesskit_button(&out_de, "Kopieren"), "German Copy button must expose accessible name 'Kopieren'");
    assert!(has_accesskit_button(&out_de, "Schließen"), "German Dismiss button must expose accessible name 'Schließen'");
    assert!(texts_de.iter().any(|t| t.contains("Provide a non-empty sheet title.")), "German toast must still render remediation text");

    // 4. Severity per outcome: clean `.pzfx` export summary = Info (Polite), export warning = Warning (Polite),
    //    and retry clearing clears only the matching operation key.
    h.app.runtime_mut().window_mut(h.win_id)?.app_mut().locale = String::from("en");
    h.app.live.pending_intents.push_engine("project.exportPzfx", json!({ "return_bytes": true }));
    h.app.commit_pending_intents(&h.ctx, h.win_id, false);
    assert_eq!(h.app.active_notice().map(|n| n.severity), Some(NoticeSeverity::Info), "clean pzfx export summary must be Info");
    let out_info = h.step(Vec::new());
    let live_info = live_accesskit_nodes(&out_info);
    assert_eq!(live_info.len(), 1);
    assert_eq!(live_info[0].1, egui::accesskit::Live::Polite, "Info summary must announce politely");

    h.app.set_window_notice(
        h.win_id,
        NoticeSeverity::Warning,
        String::from("Export completed with 1 warning(s): pending_regression_result"),
        None,
        Some(NoticeKey::FigureExport),
    );
    assert_eq!(h.app.active_notice().map(|n| n.severity), Some(NoticeSeverity::Warning));
    let out_warn = h.step(Vec::new());
    let live_warn = live_accesskit_nodes(&out_warn);
    assert_eq!(live_warn.len(), 1);
    assert_eq!(live_warn[0].1, egui::accesskit::Live::Polite, "Warning notice must announce politely");

    // Unrelated successful retry does NOT clear the FigureExport warning; matching key DOES clear it.
    h.app.clear_window_notice_if_key(h.win_id, &NoticeKey::Operation(String::from("project.save")));
    assert!(h.app.status_banner().is_some(), "unrelated operation success must leave FigureExport warning intact");
    h.app.clear_window_notice_if_key(h.win_id, &NoticeKey::FigureExport);
    assert_eq!(h.app.status_banner(), None, "matching FigureExport retry must clear the warning");

    // 5. Setting a plain notice without remediation clears any stale remediation, and Dismiss restores
    //    focus to the previous control when it still exists.
    h.app.set_window_status_banner(h.win_id, String::from("Plain notice without remediation"));
    assert_eq!(h.app.status_banner(), Some("Plain notice without remediation"));
    assert_eq!(h.app.status_banner_remediation(), None);
    let _ = h.step(Vec::new());
    let prev_focus_id = h.app.inspect_meta().find_by_widget_id("toolbar.analyze").ok_or("missing toolbar.analyze")?.egui_id;
    h.ctx.memory_mut(|m| m.request_focus(prev_focus_id));
    let _ = h.step(Vec::new());
    let toast_rect = h.ctx.memory(|m| m.area_rect(egui::Id::unique("desktop.status_banner"))).ok_or("missing toast rect")?;
    click_gui_point(h, egui::pos2(toast_rect.right() - 18.0, toast_rect.center().y));
    assert_eq!(h.app.status_banner(), None);
    assert_eq!(h.ctx.memory(|m| m.focused()), Some(prev_focus_id), "Dismiss must return focus to the previous control");
    Ok(())
}

#[test]
fn status_banner_toast_surfaces_remediation_multi_error_batch_and_localized_actions() -> Result<(), String> {
    let mut h = GuiHarness::new(1024.0, 640.0, false, |rt, id| {
        rt.set_clipboard_adapter(Box::new(TestGuiClipboard { available: true, fail_writes: false }));
        Ok(rt.window_mut(id)?.execute_and_journal(
            "sheet.createData",
            json!({ "sheet_id": "ds-toast", "title": "Toast Data", "kind": "column", "auto_graph": false }),
        )?)
    })?;
    h.ctx.enable_accesskit();

    // 1. Multi-error batch in English: Error severity, first error's remediation + "(+2 more)",
    //    one assertive AccessKit live node carrying message + recovery text, localized button names.
    h.app.live.pending_intents.push_engine("sheet.rename", json!({ "sheet_id": "ds-toast", "title": "   " }));
    h.app.live.pending_intents.push_engine("sheet.delete", json!({ "sheet_id": "missing-sheet-1" }));
    h.app.live.pending_intents.push_engine("sheet.delete", json!({ "sheet_id": "missing-sheet-2" }));
    h.app.commit_pending_intents(&h.ctx, h.win_id, false);

    assert_eq!(h.app.active_notice().map(|n| n.severity), Some(NoticeSeverity::Error));
    assert!(
        h.app.status_banner().is_some_and(|s| s.contains("title") && s.ends_with("(+2 more)")),
        "expected multi-error banner with '(+2 more)', got {:?}",
        h.app.status_banner()
    );
    assert_eq!(h.app.status_banner_remediation(), Some("Provide a non-empty sheet title."));

    let _ = h.step(Vec::new()); // First frame sizes the anchored toast area.
    let out_en_1 = h.step(Vec::new());
    let out_en_2 = h.step(Vec::new());
    let mut texts_en = Vec::new();
    for clipped in &out_en_2.shapes {
        collect_shape_texts(&clipped.shape, &mut texts_en);
    }
    assert!(texts_en.iter().any(|t| t.contains("(+2 more)")), "toast must render multi-error banner message; rendered texts: {texts_en:?}");
    assert!(
        texts_en.iter().any(|t| t.contains("Provide a non-empty sheet title.")),
        "toast must render remediation text under message; rendered texts: {texts_en:?}"
    );
    assert!(texts_en.iter().any(|t| t == "Copy"), "English toast must render 'Copy' button");

    let live_1 = live_accesskit_nodes(&out_en_1);
    let live_2 = live_accesskit_nodes(&out_en_2);
    assert_eq!(live_1.len(), 1, "expected exactly one live node on first render, got {live_1:?}");
    assert_eq!(live_2.len(), 1, "expected exactly one live node on repaint, got {live_2:?}");
    assert_eq!(live_1[0].1, egui::accesskit::Live::Assertive);
    assert!(live_1[0].2.contains("(+2 more)") && live_1[0].2.contains("Provide a non-empty sheet title."));
    assert_eq!(live_1[0].0, live_2[0].0, "repaint must keep the same live NodeId");
    assert_eq!(live_1[0].2, live_2[0].2, "repaint must keep the same live label");
    assert!(has_accesskit_button(&out_en_2, "Copy"), "Copy button must expose localized accessible name 'Copy'");
    assert!(has_accesskit_button(&out_en_2, "Dismiss"), "Dismiss button must expose localized accessible name 'Dismiss'");
    assert!(!has_accesskit_button(&out_en_2, "×"), "Dismiss button must not expose '×' as its accessible name");

    // Clicking Copy copies message + recovery text, and an unrelated successful commit does NOT reset Copied.
    let toast_rect = h.ctx.memory(|m| m.area_rect(egui::Id::unique("desktop.status_banner"))).ok_or("missing toast rect")?;
    click_gui_point(&mut h, egui::pos2(toast_rect.right() - 52.0, toast_rect.center().y));
    assert!(
        h.app.runtime().clipboard_text().is_some_and(|c| c.contains("(+2 more)") && c.contains("Provide a non-empty sheet title.")),
        "Copy must include recovery text; got {:?}",
        h.app.runtime().clipboard_text()
    );
    assert_eq!(h.app.active_notice().map(|n| n.copied), Some(true));
    h.app.live.pending_intents.push_engine("sheet.rename", json!({ "sheet_id": "ds-toast", "title": "Renamed Toast Data" }));
    h.app.commit_pending_intents(&h.ctx, h.win_id, false);
    assert_eq!(h.app.active_notice().map(|n| n.copied), Some(true), "unrelated commit must not reset Copied state");

    // 2. Repeated failure with identical text gets a fresh event_id and new AccessKit live NodeId.
    let prev_event_id = h.app.active_notice().map(|n| n.event_id).ok_or("missing event_id")?;
    h.app.live.pending_intents.push_engine("sheet.rename", json!({ "sheet_id": "ds-toast", "title": "   " }));
    h.app.live.pending_intents.push_engine("sheet.delete", json!({ "sheet_id": "missing-sheet-1" }));
    h.app.live.pending_intents.push_engine("sheet.delete", json!({ "sheet_id": "missing-sheet-2" }));
    h.app.commit_pending_intents(&h.ctx, h.win_id, false);
    let repeat_event_id = h.app.active_notice().map(|n| n.event_id).ok_or("missing repeat event_id")?;
    assert_ne!(prev_event_id, repeat_event_id, "repeated failure must allocate a fresh event_id");
    let out_repeat = h.step(Vec::new());
    let live_repeat = live_accesskit_nodes(&out_repeat);
    assert_eq!(live_repeat.len(), 1);
    assert_ne!(live_repeat[0].0, live_1[0].0, "repeated failure with same text must emit a fresh live NodeId");
    assert_eq!(live_repeat[0].1, egui::accesskit::Live::Assertive);

    verify_toast_de_and_severities(&mut h)
}

#[test]
fn two_window_notices_stay_with_their_project_and_dismiss_independently() -> Result<(), String> {
    let vp = ViewportMetrics::new(1024.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        recovery_root: None,
        initial_viewport: vp,
        ..DesktopHostConfig::default()
    });
    let w1 = rt.dispatch(DesktopHostEvent::WindowOpened { initial_file: None, viewport: vp })?.window_id.ok_or("missing w1")?;
    let w2 = rt.dispatch(DesktopHostEvent::WindowOpened { initial_file: None, viewport: vp })?.window_id.ok_or("missing w2")?;
    rt.window_mut(w1)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-w1", "title": "Project A", "auto_graph": false }))?;
    rt.window_mut(w2)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-w2", "title": "Project B", "auto_graph": false }))?;
    rt.focus_window(w1)?;

    let device_lost = Arc::new(curvebook_platform::sync::Mutex::new(None));
    let mut app = CurveBookNativeApp::new(rt, w1, None).with_device_lost_slot(Arc::clone(&device_lost), false);
    let ctx = egui::Context::default();
    install_desktop_font_definitions(&ctx, None);
    ctx.enable_accesskit();

    let step = |app: &mut CurveBookNativeApp, events: Vec<egui::Event>| -> egui::FullOutput {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 640.0))),
            events,
            ..Default::default()
        };
        app.drain_synthetic_events_into(&mut raw);
        let mut out = ctx.run_ui(raw, |ui| app.step_ui(ui));
        out.textures_delta.clear();
        out
    };

    // Publish an export warning on Window 1 and a save failure on Window 2.
    app.set_window_notice(
        w1,
        NoticeSeverity::Warning,
        String::from("Export completed with 1 warning(s): pending_regression_result"),
        None,
        Some(NoticeKey::FigureExport),
    );
    app.set_window_notice(
        w2,
        NoticeSeverity::Error,
        String::from("Failed to save Project B: disk full"),
        Some(String::from("Free space or choose another folder.")),
        Some(NoticeKey::Operation(String::from("project.save"))),
    );

    let _ = step(&mut app, Vec::new()); // First frame sizes the anchored toast area.
    let out_w1_initial = step(&mut app, Vec::new());
    assert_eq!(app.active_window_id(), w1);
    assert_eq!(app.active_notice().map(|n| n.severity), Some(NoticeSeverity::Warning));
    assert!(app.status_banner().is_some_and(|s| s.contains("pending_regression_result")));
    assert!(
        out_w1_initial
            .platform_output
            .accesskit_update
            .as_ref()
            .is_some_and(|u| u.nodes.iter().any(|(_, n)| n.live() == Some(egui::accesskit::Live::Polite))),
        "Window 1 export warning must announce politely on initial render"
    );

    // Opening a menu / running an unrelated menu action on Window 1 must leave its notice in place.
    app.execute_menu_command(Some(&ctx), w1, "ui.rulers.toggle");
    assert!(app.window_notice(w1).is_some_and(|n| n.message.contains("pending_regression_result")));

    // Switch to Window 2: Window 2's save failure is shown and Window 1's warning survives.
    let (w2_switch_rect, _) = app.window_switcher_button_rects(w2).ok_or("missing w2 switcher rect")?;
    let click_w2 = w2_switch_rect.center();
    let _ = step(
        &mut app,
        vec![
            egui::Event::PointerMoved(click_w2),
            egui::Event::PointerButton { pos: click_w2, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos: click_w2, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
    );
    let _ = step(&mut app, Vec::new());
    assert_eq!(app.active_window_id(), w2);
    assert_eq!(app.active_notice().map(|n| n.severity), Some(NoticeSeverity::Error));
    assert!(app.status_banner().is_some_and(|s| s.contains("disk full")));
    assert!(app.window_notice(w1).is_some_and(|n| n.message.contains("pending_regression_result")));

    // Switch back to Window 1: Window 1's warning is still there AND stays silent in AccessKit (already announced).
    let (w1_switch_rect, _) = app.window_switcher_button_rects(w1).ok_or("missing w1 switcher rect")?;
    let click_w1 = w1_switch_rect.center();
    let _ = step(
        &mut app,
        vec![
            egui::Event::PointerMoved(click_w1),
            egui::Event::PointerButton { pos: click_w1, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos: click_w1, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
    );
    let out_w1_return = step(&mut app, Vec::new());
    assert_eq!(app.active_window_id(), w1);
    assert!(app.status_banner().is_some_and(|s| s.contains("pending_regression_result")));
    assert!(
        out_w1_return.platform_output.accesskit_update.as_ref().is_some_and(|u| !u
            .nodes
            .iter()
            .any(|(_, n)| matches!(n.live(), Some(egui::accesskit::Live::Polite | egui::accesskit::Live::Assertive)))),
        "returning to Window 1 must stay silent for an already-announced notice"
    );

    // Dismissing Window 1's notice clears Window 1 while leaving Window 2's save failure intact.
    let toast_rect = ctx.memory(|m| m.area_rect(egui::Id::unique("desktop.status_banner"))).ok_or("missing w1 toast rect")?;
    let dismiss_w1 = egui::pos2(toast_rect.right() - 18.0, toast_rect.center().y);
    let _ = step(
        &mut app,
        vec![
            egui::Event::PointerMoved(dismiss_w1),
            egui::Event::PointerButton { pos: dismiss_w1, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos: dismiss_w1, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
    );
    let _ = step(&mut app, Vec::new());
    assert_eq!(app.window_notice(w1), None);
    assert!(app.window_notice(w2).is_some_and(|n| n.message.contains("disk full")));

    // Host-owned graphics-device error is visible regardless of active window and dismissing it leaves Window 2's notice intact.
    app.runtime_mut().focus_window(w2)?;
    if let Ok(mut guard) = device_lost.lock() {
        *guard = Some(String::from("GPU device lost: Metal reset"));
    }
    let _ = step(&mut app, Vec::new());
    assert!(app.graphics_device_notice().is_some());
    assert!(app.status_banner().is_some_and(|s| s.contains("Metal reset")));
    let gpu_toast_rect = ctx.memory(|m| m.area_rect(egui::Id::unique("desktop.status_banner"))).ok_or("missing gpu toast rect")?;
    let dismiss_gpu = egui::pos2(gpu_toast_rect.right() - 18.0, gpu_toast_rect.center().y);
    let _ = step(
        &mut app,
        vec![
            egui::Event::PointerMoved(dismiss_gpu),
            egui::Event::PointerButton { pos: dismiss_gpu, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos: dismiss_gpu, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
    );
    let _ = step(&mut app, Vec::new());
    assert_eq!(app.graphics_device_notice(), None);
    assert!(app.status_banner().is_some_and(|s| s.contains("disk full")), "dismissing host graphics notice must reveal Window 2's notice");
    Ok(())
}

#[test]
fn viewport_builder_merges_titlebar_only_for_macos_native_chrome() {
    let mac = configure_native_viewport_builder(egui::ViewportBuilder::default(), String::from("Study"), true, false);
    assert_eq!(mac.fullsize_content_view, Some(true));
    assert_eq!(mac.titlebar_shown, Some(false));
    assert_eq!(mac.title_shown, Some(false));
    assert_eq!(mac.title.as_deref(), Some("Study"));

    let mac_in_win = configure_native_viewport_builder(egui::ViewportBuilder::default(), String::from("Study"), true, true);
    assert_eq!(mac_in_win.fullsize_content_view, None);
    assert_eq!(mac_in_win.titlebar_shown, None);
    assert_eq!(mac_in_win.title_shown, None);

    let win_or_linux = configure_native_viewport_builder(egui::ViewportBuilder::default(), String::from("Study"), false, false);
    assert_eq!(win_or_linux.fullsize_content_view, None);
    assert_eq!(win_or_linux.titlebar_shown, None);
    assert_eq!(win_or_linux.title_shown, None);
}

#[test]
fn sync_window_title_updates_viewport_title_when_dirty_toggles() -> Result<(), String> {
    let vp = ViewportMetrics::new(1024.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: false,
        new_instance: true,
        recovery_root: None,
        initial_viewport: vp,
        ..DesktopHostConfig::default()
    });
    let outcome = rt.dispatch(DesktopHostEvent::WindowOpened { initial_file: None, viewport: vp })?;
    let win_id = outcome.window_id.ok_or_else(|| String::from("missing opened window id"))?;
    let mut app = CurveBookNativeApp::new(rt, win_id, None);
    let ctx = egui::Context::default();
    install_desktop_font_definitions(&ctx, None);

    let mut out0 = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 640.0))), ..Default::default() },
        |ui| app.step_ui(ui),
    );
    out0.textures_delta.clear();
    let cmds0 = &out0.viewport_output.get(&egui::ViewportId::ROOT).ok_or("missing root viewport")?.commands;
    assert!(cmds0.contains(&egui::ViewportCommand::Title(String::from("Untitled — CurveBook"))), "expected initial title command: {cmds0:?}");

    app.runtime_mut().window_mut(win_id)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-title", "kind": "xy" }))?;
    let mut out1 = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 640.0))), ..Default::default() },
        |ui| app.step_ui(ui),
    );
    out1.textures_delta.clear();
    let cmds1 = &out1.viewport_output.get(&egui::ViewportId::ROOT).ok_or("missing root viewport")?.commands;
    assert!(
        cmds1.contains(&egui::ViewportCommand::Title(String::from("Untitled * — CurveBook"))),
        "expected dirty ViewportCommand::Title sync: {cmds1:?}"
    );
    Ok(())
}

#[test]
fn step_logic_runs_once_per_frame_and_independently_of_ui_pass() -> Result<(), String> {
    let (rt, win_id) = test_runtime(ViewportMetrics::new(1024.0, 640.0, 1.0))?;
    let device_lost = std::sync::Arc::new(curvebook_platform::sync::Mutex::new(Some(String::from("GPU device lost test"))));
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_device_lost_slot(std::sync::Arc::clone(&device_lost), false);
    let ctx = egui::Context::default();
    install_desktop_font_definitions(&ctx, None);

    // Calling step_logic without ui() drains device-lost state and advances frame_seq once.
    app.step_logic(&ctx);
    assert_eq!(app.frame.frame_seq, 1);
    assert!(app.graphics_device_notice().is_some_and(|n| n.message.contains("GPU device lost test")));
    assert!(app.status_banner().is_some_and(|s| s.contains("GPU device lost test")));

    // Following step_logic with step_ui in the same frame must not double-increment frame_seq.
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 640.0))), ..Default::default() },
        |ui| app.step_ui(ui),
    );
    out.textures_delta.clear();
    assert_eq!(app.frame.frame_seq, 1, "step_ui must not re-run step_logic in the same frame");
    Ok(())
}

fn write_test_curvebook_project(path: &std::path::Path, sheet_id: &str, title: &str) -> Result<(), String> {
    let mut session = curvebook_engine::Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": sheet_id, "title": title, "kind": "xy" })).map_err(|err| err.to_string())?;
    curvebook_format::save_project_file(path, session.document()).map_err(|err| err.to_string())
}

fn test_os_open_app(initial_file: Option<PathBuf>) -> Result<(CurveBookNativeApp, DesktopWindowId), String> {
    let vp = ViewportMetrics::new(1024.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: false,
        recovery_root: None,
        initial_viewport: vp,
        ..DesktopHostConfig::default()
    });
    let outcome = rt.dispatch(DesktopHostEvent::WindowOpened { initial_file, viewport: vp })?;
    let win_id = outcome.window_id.ok_or_else(|| String::from("missing opened window id"))?;
    Ok((CurveBookNativeApp::new(rt, win_id, None), win_id))
}

fn test_file_url(host: &str, path: &std::path::Path) -> String {
    let slash_path = path.to_string_lossy().replace('\\', "/").replace(' ', "%20");
    if slash_path.starts_with('/') { format!("file://{host}{slash_path}") } else { format!("file://{host}/{slash_path}") }
}

#[test]
fn os_open_file_cold_launch_loads_in_place_and_splits_multi_project_batch() -> Result<(), String> {
    let temp = curvebook_testkit::harness::TempDirGuard::new("cb-os-open-cold").map_err(|err| err.to_string())?;
    let proj_a = temp.path().join("alpha assay.curvebook");
    let proj_b = temp.path().join("beta assay.curvebook");
    write_test_curvebook_project(&proj_a, "ds-alpha", "Alpha")?;
    write_test_curvebook_project(&proj_b, "ds-beta", "Beta")?;

    let (mut app, win_id) = test_os_open_app(None)?;
    let ctx = egui::Context::default();

    // Cold launch: two `.curvebook` files queued (with percent-encoded space in `file://` URL).
    let url_a = test_file_url("", &proj_a);
    let url_b = test_file_url("localhost", &proj_b);
    assert_eq!(app.enqueue_os_open_file_urls([url_a.as_str(), url_b.as_str()]), 2);

    app.step_logic(&ctx);
    assert_eq!(app.runtime().window_count(), 2, "first project replaces empty Welcome, second opens a new window");
    let ids = app.runtime().window_ids();
    assert!(app.runtime().window(win_id)?.app().document().data_sheet(&SheetId::new("ds-alpha")).is_some());
    let second_id = ids.into_iter().find(|&id| id != win_id).ok_or_else(|| String::from("missing second window"))?;
    assert!(app.runtime().window(second_id)?.app().document().data_sheet(&SheetId::new("ds-beta")).is_some());
    assert_eq!(app.runtime().focused_window_id(), Some(second_id));
    Ok(())
}

#[test]
fn os_open_file_warm_launch_clean_replaces_and_focuses_already_open() -> Result<(), String> {
    let temp = curvebook_testkit::harness::TempDirGuard::new("cb-os-open-warm-clean").map_err(|err| err.to_string())?;
    let proj_a = temp.path().join("clean_a.curvebook");
    let proj_b = temp.path().join("clean_b.curvebook");
    write_test_curvebook_project(&proj_a, "ds-clean-a", "Clean A")?;
    write_test_curvebook_project(&proj_b, "ds-clean-b", "Clean B")?;

    let (mut app, win_id) = test_os_open_app(Some(proj_a))?;
    let ctx = egui::Context::default();

    assert!(!app.runtime().window(win_id)?.has_unsaved_changes());
    assert!(app.enqueue_os_open_file(proj_b.clone()));
    app.step_logic(&ctx);

    assert_eq!(app.runtime().window_count(), 1, "clean window opens second project in place");
    assert!(app.runtime().window(win_id)?.app().document().data_sheet(&SheetId::new("ds-clean-b")).is_some());
    assert!(app.status_banner().is_none(), "unexpected banner: {:?}", app.status_banner());

    // Re-opening the already-open project focuses it without duplicating the window.
    assert!(app.enqueue_os_open_file(proj_b));
    app.step_logic(&ctx);
    assert_eq!(app.runtime().window_count(), 1);
    assert_eq!(app.runtime().focused_window_id(), Some(win_id));
    Ok(())
}

#[test]
fn os_open_file_warm_launch_dirty_and_modal_preserve_unsaved_edits() -> Result<(), String> {
    let temp = curvebook_testkit::harness::TempDirGuard::new("cb-os-open-warm-dirty").map_err(|err| err.to_string())?;
    let proj_a = temp.path().join("dirty_a.curvebook");
    let proj_b = temp.path().join("dirty_b.curvebook");
    let proj_c = temp.path().join("dirty_c.curvebook");
    let csv_path = temp.path().join("extra.csv");
    write_test_curvebook_project(&proj_a, "ds-dirty-a", "Dirty A")?;
    write_test_curvebook_project(&proj_b, "ds-dirty-b", "Dirty B")?;
    write_test_curvebook_project(&proj_c, "ds-dirty-c", "Dirty C")?;
    std::fs::write(&csv_path, "X,Y\n1,2\n3,4\n").map_err(|err| err.to_string())?;

    let (mut app, win_a) = test_os_open_app(Some(proj_a))?;
    app.runtime_mut()
        .window_mut(win_a)?
        .execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-unsaved", "title": "Unsaved", "kind": "column" }))?;
    assert!(app.runtime().window(win_a)?.has_unsaved_changes());
    let ctx = egui::Context::default();

    // 1. Warm launch `.curvebook` on a dirty window opens a new window and preserves dirty edits.
    assert!(app.enqueue_os_open_file(proj_b));
    app.step_logic(&ctx);
    assert_eq!(app.runtime().window_count(), 2, "dirty window must not be overwritten");
    assert!(app.runtime().window(win_a)?.has_unsaved_changes());
    assert!(app.runtime().window(win_a)?.app().document().data_sheet(&SheetId::new("ds-unsaved")).is_some());
    let win_b = app.runtime().focused_window_id().ok_or_else(|| String::from("missing focused window"))?;
    assert_ne!(win_b, win_a);
    assert!(app.runtime().window(win_b)?.app().document().data_sheet(&SheetId::new("ds-dirty-b")).is_some());

    // 2. Warm launch `.curvebook` while `close_dialog_open` (unsaved-changes modal) is active opens
    //    a new window rather than discarding edits or clobbering the modal window.
    let _ = app.runtime_mut().focus_window(win_a)?;
    app.lifecycle.close_dialog_open = true;
    assert!(app.enqueue_os_open_file(proj_c));
    app.step_logic(&ctx);
    assert_eq!(app.runtime().window_count(), 3);
    assert!(app.runtime().window(win_a)?.has_unsaved_changes());

    // 3. Warm launch `.csv` on a dirty window opens the Import Data dialog (never silently
    //    replacing the dirty project).
    let _ = app.runtime_mut().focus_window(win_a)?;
    app.lifecycle.close_dialog_open = false;
    assert!(app.enqueue_os_open_file(csv_path));
    app.step_logic(&ctx);
    assert!(app.runtime().window(win_a)?.has_unsaved_changes());
    assert!(app.runtime().window(win_a)?.app().has_open_modal(), "CSV warm open should present Import Data modal");
    Ok(())
}

#[test]
fn os_open_file_macos_delegate_seam_drains_through_step_logic() -> Result<(), String> {
    let temp = curvebook_testkit::harness::TempDirGuard::new("cb-macos-delegate-seam").map_err(|err| err.to_string())?;
    let proj = temp.path().join("finder_clicked.curvebook");
    write_test_curvebook_project(&proj, "ds-finder", "Finder Clicked")?;

    let (mut app, win_id) = test_os_open_app(None)?;
    let ctx = egui::Context::default();

    crate::os_open_file::install_os_open_file_repaint_ctx(ctx.clone());
    let file_url = test_file_url("", &proj);
    assert_eq!(crate::os_open_file::handle_macos_delegate_open_urls([file_url.as_str()]), 1);

    app.step_logic(&ctx);
    crate::os_open_file::clear_os_open_file_repaint_ctx();

    assert!(app.runtime().window(win_id)?.app().document().data_sheet(&SheetId::new("ds-finder")).is_some());
    assert_eq!(app.runtime().window_count(), 1);
    Ok(())
}

#[test]
fn device_loss_flushes_dirty_recovery_journal_and_bypasses_close_prompt() -> Result<(), String> {
    use curvebook_format::{CrashRecoveryJournal, DirectoryJournalBackend, JournalBackend};
    let temp = curvebook_testkit::harness::TempDirGuard::new("cb-device-loss-close").map_err(|err| err.to_string())?;
    let (mut rt, win_id) = test_runtime(ViewportMetrics::new(960.0, 640.0, 1.0))?;
    rt.window_mut(win_id)?.execute_and_journal("table.importCsv", json!({ "csv": "X,Y\n1,2\n" }))?;
    let backend = DirectoryJournalBackend::open_dir(temp.path()).map_err(|e| e.to_string())?;
    let (journal, _) = CrashRecoveryJournal::open_or_recover(backend, "device-loss-test", 60_000, 1_000).map_err(|e| e.to_string())?;
    rt.window_mut(win_id)?.attach_recovery_journal(journal);
    assert!(rt.window(win_id)?.has_unsaved_changes());
    let read_snap = || DirectoryJournalBackend::open_dir(temp.path()).and_then(|b| b.read_snapshot()).map_err(|e| e.to_string());
    assert!(read_snap()?.is_none(), "fresh recovery journal must not have a snapshot before device loss");
    let device_lost = Arc::new(curvebook_platform::sync::Mutex::new(Some(String::from("GPU device lost: driver reset"))));
    let mut app = CurveBookNativeApp::new(rt, win_id, None).with_device_lost_slot(Arc::clone(&device_lost), false);
    assert!(!app.graphics.device_lost_recovered);
    let ctx = egui::Context::default();
    app.step_logic(&ctx);
    assert!(app.graphics.device_lost_recovered, "device loss must set device_lost_recovered");
    assert!(app.graphics_device_notice().is_some_and(|n| n.message.contains("driver reset")));
    assert!(read_snap()?.as_ref().is_some_and(|bytes| !bytes.is_empty()), "device loss must flush recovery snapshot for dirty window");
    let mut raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 640.0))), ..Default::default() };
    raw.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    let mut out = ctx.run_ui(raw, |ui| app.handle_close_request(ui.ctx(), win_id));
    out.textures_delta.clear();
    assert!(app.lifecycle.close_confirmed && !app.lifecycle.close_dialog_open, "close_requested after device loss must confirm close cleanly");
    assert!(
        !out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.commands.contains(&egui::ViewportCommand::CancelClose)),
        "close_requested after device loss must not send CancelClose"
    );
    app.finish_exit();
    assert!(read_snap()?.as_ref().is_some_and(|bytes| !bytes.is_empty()), "finish_exit after device loss must preserve flushed snapshot");
    Ok(())
}

#[test]
fn sync_window_document_edited_tracks_dirty_transitions_and_resets_on_switch() -> Result<(), String> {
    let mut h = GuiHarness::new(1024.0, 640.0, false, |_, _| Ok(()))?;
    assert_eq!(h.app.frame.last_document_edited, None);
    let _ = h.step(Vec::new());
    assert_eq!(h.app.frame.last_document_edited, Some(false));
    h.app.runtime_mut().window_mut(h.win_id)?.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-dot", "kind": "xy" }))?;
    let _ = h.step(Vec::new());
    assert_eq!(h.app.frame.last_document_edited, Some(true));
    h.app.runtime_mut().window_mut(h.win_id)?.app_mut().session_mut().set_file_path(None, true);
    let _ = h.step(Vec::new());
    assert_eq!(h.app.frame.last_document_edited, Some(false));
    h.app.on_active_window_switched();
    assert_eq!((h.app.frame.last_document_edited, h.app.frame.last_system_theme), (None, None));
    Ok(())
}
