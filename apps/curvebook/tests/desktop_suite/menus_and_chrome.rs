//! Desktop menu bar parity (`muda` vs `egui::MenuBar`), chrome, UI scale, fonts, pass settlement, and toast layering.
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use curvebook::desktop_host::{
    DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime, NativeFileDialogAdapter, NativeFileDialogKind, NativeFileDialogRequest,
};
use curvebook::gui_window::{CurveBookNativeApp, build_egui_font_definitions, install_desktop_font_definitions};
use curvebook::live_control::{LiveControlBridge, serve_live_control_io};
use curvebook::mac_menu::{NATIVE_MENU_BAR_TITLES, collect_egui_menubar_parity, collect_menu_parity_entries, verify_menu_parity};
use curvebook_doc::{AnalysisKind, ResultStatus, SheetId};
use curvebook_engine::Session;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::i18n::BETA_ACTIVE_LOCALES;
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::{ControlAuth, LOCALES, UiApp, inspect_ui_tree, normalize_beta_gui_locale};
use eframe::egui;
use serde_json::{Value, json};

use crate::common::{InteractiveControlClient, NativeHarness, build_xy_doc, click_events, find_bounds_in_snapshot, key_ev, wheel_ev};

#[derive(Debug)]
struct RecordingFileDialogAdapter(std::sync::mpsc::Sender<NativeFileDialogRequest>);
impl RecordingFileDialogAdapter {
    fn new() -> (Self, std::sync::mpsc::Receiver<NativeFileDialogRequest>) {
        let (tx, rx) = std::sync::mpsc::channel();
        (Self(tx), rx)
    }
}
impl NativeFileDialogAdapter for RecordingFileDialogAdapter {
    fn pick(&self, request: &NativeFileDialogRequest) -> Result<Option<PathBuf>, String> {
        self.0.send(request.clone()).map_err(|e| e.to_string())?;
        Ok(None)
    }
}

fn bounds_close(a: [f64; 4], b: [f64; 4], tol: f64) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() <= tol)
}

#[test]
fn muda_vs_egui_menubar_1_to_1_parity_across_locales_and_sheet_states() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(NATIVE_MENU_BAR_TITLES.len(), 10);
    let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

    for &loc in BETA_ACTIVE_LOCALES {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            in_window_menus: true,
            new_instance: true,
            locale_override: Some(loc.to_owned()),
            initial_viewport: metrics,
            ..DesktopHostConfig::default()
        });
        let win_id = rt.open_window(None, metrics)?;

        let (chrome_empty, egui_empty) = (rt.window(win_id)?.chrome_state(), collect_egui_menubar_parity(rt.window(win_id)?.app()));
        verify_menu_parity(&chrome_empty, &egui_empty)?;
        #[cfg(target_os = "macos")]
        {
            let mut mac_host = curvebook::mac_menu::MacNativeMenuHost::new();
            mac_host.sync_from_chrome(&chrome_empty)?;
            assert!(!mac_host.is_installed_for_nsapp() && mac_host.items_parity_entries() == egui_empty.as_slice());
            verify_menu_parity(&chrome_empty, mac_host.items_parity_entries())?;
            assert!(mac_host.muda_section_specs().iter().flat_map(|s| s.items.iter()).filter(|i| i.accelerator.is_some()).count() >= 10);
        }

        {
            let win = rt.window_mut(win_id)?;
            win.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-p", "kind": "column", "cols": 2, "rows": 4 }))?;
            for c in 0..2 {
                for r in 0..4 {
                    win.execute_and_journal("table.setCell", json!({ "sheet_id": "ds-p", "row": r, "col": c, "value": 5.0 + (r + c) as f64 }))?;
                }
            }
            win.execute_and_journal("analysis.run", json!({ "source_sheet_id": "ds-p", "kind": "unpaired_t_test", "sheet_id": "rs-p" }))?;
            win.execute_and_journal("graph.create", json!({ "sheet_id": "gs-p", "data_sheet_id": "ds-p" }))?;
        }
        let (chrome_rich, egui_rich) = (rt.window(win_id)?.chrome_state(), collect_egui_menubar_parity(rt.window(win_id)?.app()));
        verify_menu_parity(&chrome_rich, &egui_rich)?;
        #[cfg(target_os = "macos")]
        {
            let mut mac_host = curvebook::mac_menu::MacNativeMenuHost::new();
            mac_host.sync_from_chrome(&chrome_rich)?;
            verify_menu_parity(&chrome_rich, mac_host.items_parity_entries())?;
            assert_eq!(mac_host.items_parity_entries(), egui_rich.as_slice());
            assert!(mac_host.items_parity_entries().iter().flat_map(|s| s.items.iter()).any(|i| i.command_id == "ui.editParams.open" && i.enabled));
            assert!(egui_rich.iter().flat_map(|s| s.items.iter()).any(|i| i.command_id == "ui.editParams.open" && i.enabled));
        }
    }

    assert_eq!(collect_egui_menubar_parity(&UiApp::new()).len(), 10);
    let mut helper_rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let helper_win = helper_rt.open_window(None, ViewportMetrics::new(800.0, 600.0, 1.0))?;
    let _ = collect_menu_parity_entries(&helper_rt.window(helper_win)?.chrome_state());
    Ok(())
}

#[test]
fn muda_and_egui_menubar_enforce_single_gallery_data_moves_and_unified_export_figure() -> Result<(), Box<dyn std::error::Error>> {
    let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        locale_override: Some(String::from("en")),
        initial_viewport: metrics,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window(None, metrics)?;
    {
        let win = rt.window_mut(win_id)?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "mv-1", "kind": "multiple_variables", "title": "Cohort" }))?;
        win.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-1", "kind": "xy", "title": "Assay", "auto_graph": true }))?;
        win.execute_and_journal("layout.create", json!({ "sheet_id": "lay-1", "title": "Layout 1" }))?;
    }

    let (chrome, egui_sections) = (rt.window(win_id)?.chrome_state(), collect_egui_menubar_parity(rt.window(win_id)?.app()));
    verify_menu_parity(&chrome, &egui_sections)?;

    let check_sections = |sections: &[curvebook::mac_menu::MenuSectionParityEntry], tag: &str| -> Result<(), String> {
        let find_sec = |k: &str| sections.iter().find(|s| s.menu_key == k).ok_or_else(|| format!("{tag}: missing {k}"));
        let file = find_sec("menu.file")?;
        assert!(file.items.iter().any(|i| i.command_id == "ui.export.figure.open" && i.label == "Figure…" && i.enabled));
        for removed in ["export.pdf", "export.png", "export.svg", "export.tiff"] {
            assert!(!file.items.iter().any(|i| i.command_id == removed), "{tag}: duplicate `{removed}`");
        }
        for req in [
            "ui.export.tableCsv.open",
            "ui.export.allTablesCsv.open",
            "ui.export.resultsCsv.open",
            "analysis.exportJson",
            "ui.export.pzfx.open",
            "ui.export.archive.open",
            "result.generateReport",
            "project.saveTemplate",
        ] {
            assert!(file.items.iter().any(|i| i.command_id == req), "{tag}: missing `{req}`");
        }
        assert!(find_sec("menu.view")?.items.iter().any(|i| i.command_id == "ui.gallery.toggle" && i.label == "Gallery" && i.enabled));
        let change = find_sec("menu.change")?;
        assert!(change.items.iter().any(|i| i.command_id == "ui.table.randomizeGroups" && i.label == "Randomize Groups…" && i.enabled));
        assert!(change.items.iter().any(|i| i.command_id == "ui.table.randomSampleRows" && i.label == "Sample Rows…" && i.enabled));
        assert!(change.items.iter().any(|i| i.command_id == "ui.graph.bubblePlot.open"));
        assert!(find_sec("menu.family")?.items.iter().any(|i| i.command_id == "ui.family.toggle"));
        let window = find_sec("menu.window")?;
        assert!(window.items.iter().any(|i| i.command_id == "ui.split.toggle"));
        assert!(window.items.iter().any(|i| i.command_id == "ui.workspace.preset"));
        assert!(window.items.iter().any(|i| i.command_id == "ui.workspace.reset"));
        assert!(window.items.iter().any(|i| i.command_id == "ui.pane.cycle"));
        Ok(())
    };
    check_sections(&egui_sections, "egui::MenuBar")?;

    #[cfg(target_os = "macos")]
    {
        let mut mac_host = curvebook::mac_menu::MacNativeMenuHost::new();
        mac_host.sync_from_chrome(&chrome)?;
        verify_menu_parity(&chrome, mac_host.items_parity_entries())?;
        assert_eq!(mac_host.items_parity_entries(), egui_sections.as_slice());
        check_sections(mac_host.items_parity_entries(), "macOS muda")?;
    }
    Ok(())
}

#[test]
fn in_window_menus_and_native_mode_inspect_coordinate_parity() -> Result<(), Box<dyn std::error::Error>> {
    for &use_bundled_fonts in &[false, true] {
        for &in_window_menus in &[true, false] {
            for &scale in &[1.0_f64, 1.5] {
                let (logical_w, logical_h) = (1200.0_f32, 680.0_f32);
                let initial = ViewportMetrics::new(f64::from(logical_w), f64::from(logical_h), scale);
                let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
                    in_window_menus,
                    new_instance: true,
                    initial_viewport: initial,
                    ..DesktopHostConfig::default()
                });
                let win_id = rt.open_window(None, initial)?;
                {
                    let win = rt.window_mut(win_id)?;
                    win.execute_and_journal("sheet.createData", json!({ "sheet_id": "ds-qa3", "kind": "column", "cols": 3, "rows": 8 }))?;
                    for col in 0..3 {
                        for row in 0..5 {
                            win.execute_and_journal(
                                "table.setCell",
                                json!({ "sheet_id": "ds-qa3", "row": row, "col": col, "value": 12.0 + col as f64 + row as f64 }),
                            )?;
                        }
                    }
                }
                let auth = ControlAuth::generate()?;
                let (bridge, channel) = LiveControlBridge::new(auth.clone());
                let (mut client, mut srv_reader, mut srv_writer) = InteractiveControlClient::pair(None);
                let bridge_srv = bridge.clone();
                let srv_handle =
                    std::thread::spawn(move || -> io::Result<()> { serve_live_control_io(&mut srv_reader, &mut srv_writer, &bridge_srv, |_| {}) });
                let token = auth.as_str().to_owned();
                let client_handle = std::thread::spawn(move || -> Result<Value, String> {
                    assert_eq!(client.send(&json!({ "id": "0", "method": "auth", "params": { "token": token } }))?.get("ok"), Some(&json!(true)));
                    let insp = client.send(&json!({
                        "id": "1", "method": "ui.inspect",
                        "params": { "include_bounds": true, "metrics": { "logical_width": f64::from(logical_w), "logical_height": f64::from(logical_h), "scale_factor": scale } }
                    }))?;
                    assert_eq!(insp.get("ok"), Some(&json!(true)));
                    let ab = find_bounds_in_snapshot(&insp, "toolbar.analyze").ok_or("missing toolbar.analyze")?;
                    assert_eq!(client.send(&json!({ "id": "2", "method": "ui.pointer_gesture", "params": { "action": "click", "x": (ab[0] + ab[2] * 0.5) / scale, "y": (ab[1] + ab[3] * 0.5) / scale } }))?.get("ok"), Some(&json!(true)));
                    let _ = client.send(&json!({ "id": "3", "method": "app.quit", "params": {} }));
                    Ok(insp)
                });

                let mut native_app = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);
                let ctx = egui::Context::default();
                if use_bundled_fonts {
                    ctx.set_fonts(build_egui_font_definitions(None));
                }
                let step_once = |native: &mut CurveBookNativeApp| {
                    let mut raw = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(logical_w, logical_h))),
                        ..Default::default()
                    };
                    if let Some(vp) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
                        vp.native_pixels_per_point = Some(scale as f32);
                    }
                    native.drain_synthetic_events_into(&mut raw);
                    let mut out = ctx.run_ui(raw, |ui| native.step_ui(ui));
                    out.textures_delta.clear();
                };
                for _ in 0..4 {
                    step_once(&mut native_app);
                }

                let mut offscreen_app = native_app.runtime().window(win_id)?.app().clone();
                let offscreen_val = json!({ "result": serde_json::to_value(offscreen_app.inspect_egui_shell_snapshot(initial, None, true))? });
                let mut live_bounds_before = HashMap::new();
                for wid in ["toolbar.home", "toolbar.command_palette", "toolbar.analyze", "toolbar.split"] {
                    let e = native_app.inspect_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?;
                    let live_px = [
                        f64::from(e.clipped_rect.min.x) * scale,
                        f64::from(e.clipped_rect.min.y) * scale,
                        f64::from(e.clipped_rect.width()) * scale,
                        f64::from(e.clipped_rect.height()) * scale,
                    ];
                    live_bounds_before.insert(wid, live_px);
                    let off_px = find_bounds_in_snapshot(&offscreen_val, wid).ok_or("missing offscreen")?;
                    assert!((live_px[1] - off_px[1]).abs() <= 0.5 && (live_px[3] - off_px[3]).abs() <= 0.5);
                    if use_bundled_fonts {
                        assert!(bounds_close(live_px, off_px, 0.5));
                    }
                }
                let home_y_pt =
                    f64::from(native_app.inspect_meta().find_by_widget_id("toolbar.home").ok_or("missing toolbar.home")?.clipped_rect.top());
                if in_window_menus {
                    assert!(home_y_pt >= 28.0 && native_app.inspect_meta().entries.iter().any(|e| e.widget_id == "menu.file"));
                } else {
                    assert!(home_y_pt >= 38.0 && !native_app.inspect_meta().entries.iter().any(|e| e.widget_id.starts_with("menu.")));
                }

                let deadline = Instant::now() + Duration::from_secs(10);
                while !client_handle.is_finished() && Instant::now() < deadline {
                    step_once(&mut native_app);
                    std::thread::sleep(Duration::from_millis(2));
                }
                bridge.signal_shutdown();
                let live_insp = client_handle.join().map_err(|_| "client panic")??;
                let _ = srv_handle.join();

                for wid in ["toolbar.home", "toolbar.analyze", "toolbar.command_palette"] {
                    let ctrl_px = find_bounds_in_snapshot(&live_insp, wid).ok_or("missing ctrl bounds")?;
                    let off_px = find_bounds_in_snapshot(&offscreen_val, wid).ok_or("missing offscreen bounds")?;
                    assert!(
                        bounds_close(ctrl_px, live_bounds_before[wid], 0.5)
                            && (ctrl_px[1] - off_px[1]).abs() <= 0.5
                            && (ctrl_px[3] - off_px[3]).abs() <= 0.5
                    );
                    if use_bundled_fonts {
                        assert!(bounds_close(ctrl_px, off_px, 0.5));
                    }
                }
                assert!(matches!(native_app.runtime().window(win_id)?.app().canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }));
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn mac_menu_accelerator_parses_plus_and_slash() {
    use curvebook::mac_menu::parse_muda_accelerator;
    for (spec, expected) in [
        ("Cmd++", true),
        ("Cmd+Shift++", true),
        ("+", true),
        ("Cmd+/", true),
        ("Cmd+Shift+/", true),
        ("/", true),
        ("Cmd+/ / Ctrl+/", true),
        ("Cmd+K / Ctrl+K", true),
        ("Cmd+", false),
        ("++", false),
    ] {
        assert_eq!(parse_muda_accelerator(spec).is_some(), expected, "{spec}");
    }
}

#[test]
fn live_desktop_app_installs_bold_and_numeral_font_metadata() -> Result<(), Box<dyn std::error::Error>> {
    let vp = ViewportMetrics::new(1024.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: vp,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window(None, vp)?;
    let mut native_app = CurveBookNativeApp::new(rt, win_id, None);
    let ctx = egui::Context::default();
    install_desktop_font_definitions(&ctx, None);
    let mut raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 640.0))), ..Default::default() };
    native_app.drain_synthetic_events_into(&mut raw);
    let mut out = ctx.run_ui(raw, |ui| native_app.step_ui(ui));
    out.textures_delta.clear();

    let expected = curvebook_ui_egui::egui_shell::fonts::build_egui_font_definitions().report;
    assert_eq!(curvebook_ui_egui::egui_shell::fonts::has_bold_font(&ctx), expected.bold_face_loaded);
    assert!(curvebook_ui_egui::egui_shell::fonts::has_aligned_numeral_font(&ctx));
    if cfg!(target_os = "macos") {
        assert!(curvebook_ui_egui::egui_shell::fonts::has_bold_font(&ctx));
    }
    let tokens = curvebook_ui_egui::egui_shell::Tokens::default();
    assert_eq!(
        curvebook_ui_egui::egui_shell::fonts::aligned_numeral_font_id(&ctx, &tokens).family,
        egui::FontFamily::Name(Arc::from(curvebook_ui_egui::egui_shell::fonts::ALIGNED_NUMERAL_FONT_FAMILY))
    );
    if expected.bold_face_loaded {
        assert_eq!(
            curvebook_ui_egui::egui_shell::fonts::section_heading_font_id(&ctx, &tokens).family,
            egui::FontFamily::Name(Arc::from(curvebook_ui_egui::egui_shell::fonts::BOLD_FONT_FAMILY))
        );
    }
    Ok(())
}

#[test]
fn desktop_menu_bar_sets_host_draws_flag_suppresses_canvas_duplicates_and_drives_actions() -> Result<(), Box<dyn std::error::Error>> {
    let metrics = ViewportMetrics::new(1200.0, 760.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { in_window_menus: true, initial_viewport: metrics, ..DesktopHostConfig::default() });
    let (adapter, dialog_rx) = RecordingFileDialogAdapter::new();
    rt.set_file_dialog_adapter(Arc::new(adapter));
    let win_id = rt.open_window(None, metrics)?;

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, win_id, None), egui::vec2(1200.0, 760.0));
    let _ = h.step_events(Vec::new());
    assert!(
        !h.ui_app(win_id)?.host_draws_menu_bar
            && inspect_ui_tree(h.ui_app(win_id)?, Some("menus"), true).menus.as_ref().is_some_and(|m| !m.is_empty())
    );
    assert_eq!((LOCALES.len(), BETA_ACTIVE_LOCALES.len()), (17, 15));
    assert_eq!((normalize_beta_gui_locale("ar"), normalize_beta_gui_locale("he")), ("en", "en"));

    h.app.runtime_mut().dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from("ui.theme.set:dark") })?;
    h.app.runtime_mut().dispatch(DesktopHostEvent::MenuAction { window_id: win_id, command_id: String::from("ui.locale.set:de") })?;
    assert_eq!(h.ui_app(win_id)?.locale, "de");

    h.ui_app_mut(win_id)?.execute_command("sheet.createData", json!({ "sheet_id": "ds-menu", "kind": "xy" }))?;
    h.ui_app_mut(win_id)?.execute_command("graph.create", json!({ "sheet_id": "gs-menu", "data_sheet_id": "ds-menu", "kind": "xy" }))?;
    for cmd in ["project.open", "file.save_as", "export.pdf"] {
        let _ = h.app.runtime_mut().dispatch_native_file_command(win_id, cmd)?;
    }
    assert_eq!(
        dialog_rx.try_iter().map(|r| r.kind).collect::<Vec<_>>(),
        vec![NativeFileDialogKind::OpenFile, NativeFileDialogKind::SaveFile, NativeFileDialogKind::SaveFile]
    );

    h.ctx.enable_accesskit();
    let out_ak = h.step_events(Vec::new());
    let ak_update = out_ak.platform_output.accesskit_update.as_ref().ok_or("missing AccessKit update")?;
    let localized_file = curvebook_ui_egui::tr("de", "menu.file");
    let fb = ak_update
        .nodes
        .iter()
        .find_map(|(_, n)| {
            (n.label().is_some_and(|l| l.contains(localized_file)) && n.bounds().is_some_and(|b| b.y1 <= 40.0)).then(|| n.bounds()).flatten()
        })
        .ok_or("missing File menu button in AccessKit")?;
    let click_pt = egui::pos2(((fb.x0 + fb.x1) * 0.5) as f32, ((fb.y0 + fb.y1) * 0.5) as f32);
    let _ = h.step_events(click_events(click_pt));
    assert!(egui::Popup::is_any_open(&h.ctx));

    let active_before = inspect_ui_tree(h.ui_app(win_id)?, None, false).grid_selection.active_cell;
    let _ = h.step_events(vec![key_ev(egui::Key::ArrowDown, egui::Modifiers::NONE), key_ev(egui::Key::Escape, egui::Modifiers::NONE)]);
    assert_eq!(inspect_ui_tree(h.ui_app(win_id)?, None, false).grid_selection.active_cell, active_before);
    Ok(())
}

#[test]
fn cmd_ctrl_ui_scale_hotkeys_apply_to_ctx_and_survive_theme_switch() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = DesktopHostConfig { in_window_menus: true, initial_viewport: ViewportMetrics::new(1000.0, 680.0, 1.0), ..DesktopHostConfig::default() };
    let (mut h, win_id) = NativeHarness::from_config(cfg, None)?;
    let cmd_mods = egui::Modifiers { command: true, ctrl: true, ..Default::default() };

    let _ = h.step_events(vec![key_ev(egui::Key::Plus, cmd_mods), key_ev(egui::Key::Equals, cmd_mods)]);
    assert!((h.ui_app(win_id)?.ui_scale() - 1.2).abs() < 1e-4);
    let _ = h.step_events(Vec::new());
    assert!((h.ctx.zoom_factor() - 1.2).abs() < 1e-3);

    let _ = h.step_events(vec![key_ev(egui::Key::Minus, cmd_mods)]);
    assert!((h.ui_app(win_id)?.ui_scale() - 1.1).abs() < 1e-4);
    h.ui_app_mut(win_id)?.set_theme_mode(curvebook_ui_egui::UiThemeMode::Dark);
    assert!((h.ui_app(win_id)?.ui_scale() - 1.1).abs() < 1e-4);

    let _ = h.step_events(vec![key_ev(egui::Key::Num0, cmd_mods)]);
    assert!((h.ui_app(win_id)?.ui_scale() - 1.0).abs() < 1e-4);
    Ok(())
}

#[test]
fn step_ui_clears_discarded_pass_intents_without_double_or_stale_execution() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = DesktopHostConfig { in_window_menus: true, initial_viewport: ViewportMetrics::new(960.0, 640.0, 1.0), ..DesktopHostConfig::default() };
    let (mut h, win_id) = NativeHarness::from_config(cfg, None)?;
    let _ = h.step_events(Vec::new());

    let home_center = h.app.inspect_meta().find_by_widget_id("toolbar.home").map(|n| n.clipped_rect.center()).ok_or("missing toolbar.home")?;
    let raw_click = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 640.0))),
        events: click_events(home_center),
        ..Default::default()
    };
    let mut pass_records = Vec::new();
    let mut out_discard = h.ctx.run_ui(raw_click.clone(), |ui| {
        if pass_records.is_empty() {
            ui.ctx().request_discard("simulated multi-pass resize discard");
        }
        h.app.step_ui(ui);
        pass_records.push((
            h.app.geometry_stamp().is_some_and(|s| s.settled),
            h.app.runtime().window(win_id).is_ok_and(|w| w.app().egui_views.launcher_open),
        ));
    });
    out_discard.textures_delta.clear();
    assert_eq!(pass_records, vec![(false, false), (true, true)]);

    h.ui_app_mut(win_id)?.egui_views.launcher_open = false;
    h.ui_app_mut(win_id)?.nav.welcome.open = false;
    let _ = h.step_events(Vec::new());
    assert!(!h.ui_app(win_id)?.egui_views.launcher_open && h.app.geometry_stamp().ok_or("missing stamp")?.settled);
    let _ = h.step_raw(raw_click);
    assert!(h.ui_app(win_id)?.egui_views.launcher_open);
    Ok(())
}

#[test]
fn egui_backend_suppresses_phantom_legacy_pointer_wheel_and_non_global_keys() -> Result<(), Box<dyn std::error::Error>> {
    let metrics = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { in_window_menus: true, initial_viewport: metrics, ..DesktopHostConfig::default() });
    let (adapter, dialog_rx) = RecordingFileDialogAdapter::new();
    rt.set_file_dialog_adapter(Arc::new(adapter));
    let win_id = rt.open_window(None, metrics)?;

    let mut h = NativeHarness::with_screen(CurveBookNativeApp::new(rt, win_id, None), egui::vec2(960.0, 640.0));
    let _ = h.step_events(Vec::new());
    let (active_before, zoom_before, inline_before) = {
        let app = h.ui_app(win_id)?;
        let snap = inspect_ui_tree(app, None, false);
        (snap.grid_selection.active_cell, snap.zoom, (app.inline_editor.active, app.inline_editor.buffer.clone()))
    };

    let mut evs = click_events(egui::pos2(500.0, 340.0));
    evs.extend([
        wheel_ev(egui::vec2(18.0, -72.0), egui::Modifiers::NONE),
        key_ev(egui::Key::ArrowDown, egui::Modifiers::NONE),
        key_ev(egui::Key::Num4, egui::Modifiers::NONE),
        egui::Event::Text(String::from("4")),
        egui::Event::Ime(egui::ImeEvent::Commit(String::from("z"))),
    ]);
    let _ = h.step_events(evs);
    let app = h.ui_app(win_id)?;
    let snap = inspect_ui_tree(app, None, false);
    assert!(
        snap.grid_selection.active_cell == active_before
            && (snap.zoom - zoom_before).abs() < 1e-9
            && (app.inline_editor.active, app.inline_editor.buffer.clone()) == inline_before
    );

    let cmd_mods = egui::Modifiers { command: true, ctrl: true, ..Default::default() };
    let _ = h.step_events(vec![key_ev(egui::Key::Plus, cmd_mods), key_ev(egui::Key::O, cmd_mods)]);
    assert!((h.ui_app(win_id)?.ui_scale() - 1.1).abs() < 1e-4 && dialog_rx.try_iter().next().map(|r| r.kind) == Some(NativeFileDialogKind::OpenFile));
    Ok(())
}

#[test]
fn failed_nonlinear_fit_unblocks_parameters_and_toast_stays_above_modal_and_copyable() -> Result<(), Box<dyn std::error::Error>> {
    let mut doc = build_xy_doc("xy-osc", "Oscillating", &[(1.0, 100.0), (2.0, 1.0), (3.0, 99.0), (4.0, 2.0), (5.0, 98.0), (6.0, 3.0)])?;
    doc.active_sheet_id = Some(SheetId::new("xy-osc"));
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let wid = rt.open_window_with_session(Session::from_document(doc), ViewportMetrics::new(1280.0, 800.0, 1.0), false)?;
    rt.window_mut(wid)?.execute_and_journal("analysis.run", json!({ "sheet_id": "res_1", "source_sheet_id": "xy-osc", "kind": "straight_line" }))?;
    rt.window_mut(wid)?.execute_and_journal("sheet.select", json!({ "sheet_id": "res_1" }))?;
    rt.window_mut(wid)?.app_mut().nav.welcome.open = false;
    rt.window_mut(wid)?.app_mut().egui_views.launcher_open = false;

    let mut h = NativeHarness::new(CurveBookNativeApp::new(rt, wid, None));
    h.settle(2);
    let open_params = |h: &mut NativeHarness, eq: &str, max_iters: usize| -> Result<(), String> {
        let doc_snap = h.ui_app(wid)?.document().clone();
        assert!(h.ui_app_mut(wid)?.canvas_dialogs.open_edit_parameters(&doc_snap, &SheetId::new("res_1")));
        if let Some(draft) = h.ui_app_mut(wid)?.canvas_dialogs.edit_params.draft.as_mut()
            && let AnalysisKind::NonlinearRegression(nl) = &mut draft.kind
        {
            nl.equation_id = eq.to_owned();
            nl.max_iters = max_iters;
        }
        h.settle(2);
        Ok(())
    };

    open_params(&mut h, "log_agonist_vs_response_4pl", 1)?;
    assert!(matches!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));

    let _ = h.click_widget("modal.apply")?;
    assert!(matches!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    let banner_msg = h.app.status_banner().ok_or("expected failure toast")?.to_owned();
    assert!(banner_msg.contains("analysis `res_1` failed (solver_failed):"));

    let toast_layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("desktop.status_banner"));
    let (top_modal, above_modal, toast_rect) =
        h.ctx.memory(|mem| (mem.top_modal_layer(), mem.is_above_modal_layer(toast_layer), mem.area_rect(egui::Id::unique("desktop.status_banner"))));
    assert!(top_modal.is_some() && above_modal);
    let toast_rect = toast_rect.ok_or("missing toast_rect")?;

    let drag_start = egui::pos2(toast_rect.left() + 16.0, toast_rect.center().y);
    let drag_end = egui::pos2((toast_rect.left() + 160.0).min(toast_rect.right() - 80.0), toast_rect.center().y);
    let _ = h.step_events(vec![
        egui::Event::PointerMoved(drag_start),
        egui::Event::PointerButton { pos: drag_start, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        egui::Event::PointerMoved(drag_end),
        egui::Event::PointerButton { pos: drag_end, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
    ]);
    assert!(curvebook_ui_egui::egui_shell::has_label_text_selection(&h.ctx));
    let ctx_clone = h.ctx.clone();
    h.app.trigger_menu_action(&ctx_clone, "edit.copy");
    assert!(h.app.status_banner().is_some());
    let copied: Vec<String> = h
        .step_events(Vec::new())
        .platform_output
        .commands
        .into_iter()
        .filter_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t),
            _ => None,
        })
        .collect();
    assert!(copied.iter().any(|t| !t.is_empty() && banner_msg.contains(t.as_str())));

    let _ = h.click_pos(egui::pos2(toast_rect.right() - 52.0, toast_rect.center().y));
    assert_eq!(h.app.runtime().clipboard_text(), Some(banner_msg.as_str()));
    let _ = h.click_pos(egui::pos2(toast_rect.right() - 18.0, toast_rect.center().y));
    assert_eq!(h.app.status_banner(), None);

    // Re-trigger the failure while Parameters is open and verify Copy and Dismiss are reachable by
    // keyboard (`Tab` + `Enter`) while the modal is open, and Dismiss returns focus to the modal (`R10.58`).
    h.ctx.enable_accesskit();
    let _ = h.click_widget("modal.apply")?;
    assert!(matches!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    assert!(h.app.status_banner().is_some_and(|s| s.contains("analysis `res_1` failed (solver_failed):")));
    let modal_apply_id = h.app.inspect_meta().find_by_widget_id("modal.apply").ok_or("missing modal.apply")?.egui_id;
    h.ctx.memory_mut(|m| m.request_focus(modal_apply_id));
    let _ = h.step_events(Vec::new());

    let tab_ev = || {
        vec![
            egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
            egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE },
        ]
    };
    let enter_ev = || {
        vec![
            egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
            egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE },
        ]
    };

    let mut reached_copy = false;
    let mut reached_dismiss = false;
    for _ in 0..80 {
        let out = h.step_events(tab_ev());
        let focused_label = out.platform_output.accesskit_update.as_ref().and_then(|upd| {
            let fid = upd.focus;
            upd.nodes.iter().find(|(id, _)| *id == fid).and_then(|(_, n)| n.label().map(str::to_owned))
        });
        if focused_label.as_deref() == Some("Copy") {
            reached_copy = true;
            let _ = h.step_events(enter_ev());
            let _ = h.step_events(Vec::new());
            assert_eq!(h.app.active_notice().map(|n| n.copied), Some(true), "keyboard Enter on Copy must mark notice Copied");
            assert_eq!(h.app.runtime().clipboard_text(), Some(banner_msg.as_str()));
            // One more Tab moves from Copy to Dismiss.
            let out_dismiss = h.step_events(tab_ev());
            let dismiss_label = out_dismiss.platform_output.accesskit_update.as_ref().and_then(|upd| {
                let fid = upd.focus;
                upd.nodes.iter().find(|(id, _)| *id == fid).and_then(|(_, n)| n.label().map(str::to_owned))
            });
            if dismiss_label.as_deref() == Some("Dismiss") {
                reached_dismiss = true;
                let _ = h.step_events(enter_ev());
                let _ = h.step_events(Vec::new());
                break;
            }
        }
    }
    assert!(
        reached_copy && reached_dismiss,
        "Copy ({reached_copy}) and Dismiss ({reached_dismiss}) must be reachable by Tab while Parameters modal is open"
    );
    assert_eq!(h.app.status_banner(), None, "keyboard Enter on Dismiss must clear the notice");
    assert!(matches!(h.ui_app(wid)?.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));

    let _ = h.click_widget("modal.ok")?;
    assert!(
        h.ui_app(wid)?.canvas_dialogs.active_dialog == ActiveDialog::None
            && matches!(
                h.ui_app(wid)?.document().result_sheet(&SheetId::new("res_1")).map(|r| &r.status),
                Some(ResultStatus::Failed { code: curvebook_doc::ErrorCode::SolverFailed, .. })
            )
            && h.app.status_banner().is_some_and(|s| s.contains("analysis `res_1` failed (solver_failed):"))
    );

    open_params(&mut h, "straight_line", 500)?;
    let _ = h.click_widget("modal.ok")?;
    assert!(
        h.ui_app(wid)?.canvas_dialogs.active_dialog == ActiveDialog::None
            && h.ui_app(wid)?.document().result_sheet(&SheetId::new("res_1")).map(|r| &r.status) == Some(&ResultStatus::UpToDate)
            && h.app.status_banner().is_none()
    );
    Ok(())
}

#[test]
fn desktop_cli_ttf_override_survives_cjk_locale_switches() -> Result<(), Box<dyn std::error::Error>> {
    let vp = ViewportMetrics::new(1024.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: vp,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window(None, vp)?;
    // Set locale to Japanese before the very first frame to reproduce `--ttf-font` + CJK startup.
    rt.window_mut(win_id)?.app_mut().locale = String::from("ja");
    let mut native_app = CurveBookNativeApp::new(rt, win_id, None);
    let extra_ttf = curvebook_text::metrics::build_minimal_truetype_font();

    // Measure reference glyph widths with the CLI override installed directly.
    let ref_ctx = egui::Context::default();
    ref_ctx.set_fonts(build_egui_font_definitions(Some(&extra_ttf)));
    let mut expected_i = 0.0_f32;
    let mut expected_w = 0.0_f32;
    ref_ctx
        .run_ui(egui::RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|f| {
                let id = egui::FontId::proportional(13.0);
                expected_i = f.glyph_width(&id, 'i');
                expected_w = f.glyph_width(&id, 'W');
            });
        })
        .drop_without_applying_deltas();
    assert!(expected_i > 0.0 && expected_w > 0.0, "CLI TTF override must measure positive glyph widths");

    let ctx = egui::Context::default();
    install_desktop_font_definitions(&ctx, Some(&extra_ttf));
    let step_and_measure = |ctx: &egui::Context, app: &mut CurveBookNativeApp| -> (f32, f32) {
        let mut wi = 0.0_f32;
        let mut ww = 0.0_f32;
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 640.0))), ..Default::default() },
            |ui| {
                app.step_ui(ui);
                ui.ctx().fonts_mut(|f| {
                    let id = egui::FontId::proportional(13.0);
                    wi = f.glyph_width(&id, 'i');
                    ww = f.glyph_width(&id, 'W');
                });
            },
        );
        out.textures_delta.clear();
        (wi, ww)
    };

    // Frame 1 with Japanese locale triggers follow_locale(Default -> Japanese): override must survive.
    let (ja_i, ja_w) = step_and_measure(&ctx, &mut native_app);
    assert!((ja_i - expected_i).abs() < 1e-3 && (ja_w - expected_w).abs() < 1e-3, "ja startup dropped --ttf-font: ({ja_i}, {ja_w})");

    // Switching to zh-CN and back to en must also retain the override.
    for loc in ["zh-CN", "ko", "en"] {
        native_app.runtime_mut().window_mut(win_id)?.app_mut().locale = String::from(loc);
        let (li, lw) = step_and_measure(&ctx, &mut native_app);
        assert!((li - expected_i).abs() < 1e-3 && (lw - expected_w).abs() < 1e-3, "{loc} switch dropped --ttf-font: ({li}, {lw})");
    }
    Ok(())
}

#[test]
fn linked_sheets_divider_persists_on_drag_end_preserves_preset_and_survives_restart() -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use curvebook_ui_egui::{
        DEFAULT_NAV_SPLIT_FRACTION, WorkspacePreset, extract_workspace_layout_from_preferences_extra, write_workspace_layout_to_preferences_extra,
    };

    // 1. Legacy preferences without `nav_split_fraction` load cleanly and default to 0.68.
    let legacy_extra: serde_json::Map<String, serde_json::Value> = serde_json::from_value(json!({
        "workspace_layout": { "family_open": true, "leading_collapsed_rail": false }
    }))?;
    let legacy_loaded =
        extract_workspace_layout_from_preferences_extra(&legacy_extra).map_err(std::io::Error::other)?.ok_or("expected legacy workspace_layout")?;
    assert_eq!(legacy_loaded.nav_split_fraction, None);
    assert!((legacy_loaded.effective_nav_split_fraction() - DEFAULT_NAV_SPLIT_FRACTION).abs() < 1e-6);

    // 2. Drive live `CurveBookNativeApp` drag on `nav.splitter` and count persist hook calls.
    let vp = ViewportMetrics::new(1440.0, 900.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { in_window_menus: true, initial_viewport: vp, ..DesktopHostConfig::default() });
    let win_id = rt.open_window(None, vp)?;
    {
        let app = rt.window_mut(win_id)?.app_mut();
        app.execute_command(
            "sheet.createData",
            json!({ "sheet_id": "ds-1", "title": "Dose", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": true, "graph_sheet_id": "gs-1", "auto_info": false }),
        )?;
        app.nav.welcome.open = false;
        app.egui_views.launcher_open = false;
        app.family_open = true;
        app.sync_views();
    }

    let save_count = Arc::new(AtomicUsize::new(0));
    let saved_extra = Arc::new(curvebook_platform::sync::Mutex::named("test_nav_split_prefs", serde_json::Map::new()));
    let hook_count = Arc::clone(&save_count);
    let hook_extra = Arc::clone(&saved_extra);
    rt.set_preferences_persist_hook(move |app| {
        hook_count.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut guard) = hook_extra.lock() {
            write_workspace_layout_to_preferences_extra(&mut guard, app.workspace_layout_preferences());
        }
    });

    let ctx = egui::Context::default();
    install_desktop_font_definitions(&ctx, None);
    let mut native = CurveBookNativeApp::new(rt, win_id, None).with_interactive_accesskit_gating(false);
    let mut sim_time = 0.0_f64;
    let mut step = |native: &mut CurveBookNativeApp, events: Vec<egui::Event>, size: egui::Vec2| {
        sim_time += 0.016;
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(sim_time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| native.step_ui(ui));
        out.textures_delta.clear();
    };
    let size = egui::vec2(1440.0, 900.0);
    step(&mut native, Vec::new(), size);
    step(&mut native, Vec::new(), size);

    let split_center = native.inspect_meta().find_by_widget_id("nav.splitter").ok_or("missing nav.splitter in live window")?.clipped_rect.center();
    let baseline_saves = save_count.load(Ordering::SeqCst);
    assert_eq!(native.runtime().window(win_id)?.app().active_workspace_preset(), Some(WorkspacePreset::Default));

    // Press and drag across multiple frames while holding pointer down -> 0 saves during drag!
    step(&mut native, vec![egui::Event::PointerMoved(split_center)], size);
    step(
        &mut native,
        vec![egui::Event::PointerButton { pos: split_center, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }],
        size,
    );
    let mid = egui::pos2(split_center.x, split_center.y - 60.0);
    let end = egui::pos2(split_center.x, split_center.y - 120.0);
    step(&mut native, vec![egui::Event::PointerMoved(mid)], size);
    step(&mut native, vec![egui::Event::PointerMoved(end)], size);
    assert_eq!(save_count.load(Ordering::SeqCst), baseline_saves, "dragging nav.splitter must NOT persist preferences on every frame during drag");

    // Release pointer -> persists ONCE on drag end!
    step(
        &mut native,
        vec![egui::Event::PointerButton { pos: end, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }],
        size,
    );
    step(&mut native, Vec::new(), size);
    assert_eq!(save_count.load(Ordering::SeqCst), baseline_saves + 1, "releasing nav.splitter drag must persist preferences exactly once");

    let dragged_frac = native.runtime().window(win_id)?.app().egui_views.leading_dock.nav_split_fraction;
    assert!((0.30..DEFAULT_NAV_SPLIT_FRACTION - 0.10).contains(&dragged_frac), "dragged_frac={dragged_frac}");
    assert_eq!(
        native.runtime().window(win_id)?.app().active_workspace_preset(),
        Some(WorkspacePreset::Default),
        "dragging divider must save cleanly without clearing the active preset checkmark"
    );

    // 3. Saved split survives restart (hydrate fresh UiApp from saved preferences JSON).
    let saved_snapshot = saved_extra.lock().map_err(|_| "mutex poisoned")?.clone();
    let persisted =
        extract_workspace_layout_from_preferences_extra(&saved_snapshot).map_err(std::io::Error::other)?.ok_or("expected saved workspace_layout")?;
    let mut relaunched = curvebook_ui_egui::UiApp::new();
    relaunched.apply_workspace_layout_preferences(persisted);
    assert!(
        (relaunched.egui_views.leading_dock.nav_split_fraction - dragged_frac).abs() < 0.002,
        "relaunched nav_split_fraction ({}) must match dragged ({dragged_frac})",
        relaunched.egui_views.leading_dock.nav_split_fraction
    );
    assert_eq!(relaunched.active_workspace_preset(), Some(WorkspacePreset::Default));

    // 4. Temporary small-window clamp does not overwrite saved split or trigger a save.
    let saves_before_resize = save_count.load(Ordering::SeqCst);
    step(&mut native, Vec::new(), egui::vec2(1440.0, 440.0));
    step(&mut native, Vec::new(), egui::vec2(1440.0, 440.0));
    assert_eq!(save_count.load(Ordering::SeqCst), saves_before_resize, "temporary clamp must not persist a mutated split");
    assert!(
        (native.runtime().window(win_id)?.app().egui_views.leading_dock.nav_split_fraction - dragged_frac).abs() < 1e-4,
        "temporary small-window clamp must not overwrite saved nav_split_fraction"
    );

    // 5. Double-clicking `nav.splitter` resets to 0.68 and persists the reset.
    step(&mut native, Vec::new(), size);
    let current_split_center =
        native.inspect_meta().find_by_widget_id("nav.splitter").ok_or("missing nav.splitter after resize")?.clipped_rect.center();
    let saves_before_dclick = save_count.load(Ordering::SeqCst);
    for _ in 0..2 {
        step(
            &mut native,
            vec![
                egui::Event::PointerMoved(current_split_center),
                egui::Event::PointerButton {
                    pos: current_split_center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            size,
        );
        step(
            &mut native,
            vec![egui::Event::PointerButton {
                pos: current_split_center,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            size,
        );
    }
    step(&mut native, Vec::new(), size);
    assert!(
        (native.runtime().window(win_id)?.app().egui_views.leading_dock.nav_split_fraction - DEFAULT_NAV_SPLIT_FRACTION).abs() < 1e-4,
        "double-clicking nav.splitter must reset nav_split_fraction to 0.68"
    );
    assert_eq!(save_count.load(Ordering::SeqCst), saves_before_dclick + 1, "double-click reset must persist preferences once");
    assert!(
        saved_extra.lock().map_err(|_| "mutex poisoned")?.get("workspace_layout").is_none(),
        "resetting back to default 0.68 omits default workspace_layout from preferences"
    );
    Ok(())
}
