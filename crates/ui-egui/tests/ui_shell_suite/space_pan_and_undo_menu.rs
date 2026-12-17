//! Regression tests for `R36.12`: hold-to-engage `Space`-drag (A-B-A) canvas panning on Graph
//! and Layout canvases (`I4.8`, `DP4.4`) and command-aware `Edit > Undo <action>` / `Redo <action>`
//! menu labels across locales (`DP4.4`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use curvebook_doc::SheetId;
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::canvas_view::InlineTextBoxEditState;
use curvebook_ui_egui::egui_shell::driver::build_driver_font_definitions;
use curvebook_ui_egui::egui_shell::top_chrome::collect_in_window_menu_sections;
use curvebook_ui_egui::menus::curated_menu_bar;
use egui::{Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use serde_json::json;

use crate::common::{ShellFixture, run_shell_raw_frame, settle_shell_raw_frames};

fn key_event(key: Key, pressed: bool) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
}

fn drag_step(pos: Pos2, pressed: Option<bool>) -> Vec<egui::Event> {
    let mut evs = vec![egui::Event::PointerMoved(pos)];
    if let Some(p) = pressed {
        evs.push(egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: p, modifiers: Modifiers::NONE });
    }
    evs
}

#[test]
fn space_drag_pans_graph_canvas_aba_without_touching_undo_stack() -> Result<(), String> {
    let mut app = ShellFixture::rich_workspace_app();
    app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
    app.egui_views.trailing_collapsed_rail = true;
    app.sync_views();

    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let vp = vec2(1280.0, 800.0);
    let (_, meta0) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);
    let canvas_rect = meta0.find_by_widget_id("canvas.viewport").ok_or("missing `canvas.viewport`")?.clipped_rect;
    let start = canvas_rect.center();

    let initial_pan = app.canvas_dialogs.canvas.pan_pt;
    let initial_undo = app.session().undo_depth();
    let initial_redo = app.session().redo_depth();

    // 1. Engage Space over canvas: enters hold-to-engage pan mode.
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![egui::Event::PointerMoved(start), key_event(Key::Space, true)], 0.10);
    assert!(app.egui_views.canvas_view.space_pan_active, "Space held over graph canvas must engage space pan");

    // 2. Drag with primary mouse button while Space is held -> pans viewport.
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(start, Some(true)), 0.12);
    let mid = pos2(start.x + 64.0, start.y - 40.0);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(mid, None), 0.14);
    let end = pos2(start.x + 96.0, start.y - 52.0);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(end, Some(false)), 0.16);

    assert!(
        (app.canvas_dialogs.canvas.pan_pt.x - initial_pan.x).abs() > 10.0 || (app.canvas_dialogs.canvas.pan_pt.y - initial_pan.y).abs() > 10.0,
        "Space-drag must pan graph viewport (before={initial_pan:?}, after={:?})",
        app.canvas_dialogs.canvas.pan_pt
    );
    assert_eq!(app.session().undo_depth(), initial_undo, "Space-drag panning must not push onto document Undo stack");
    assert_eq!(app.session().redo_depth(), initial_redo, "Space-drag panning must not modify Redo stack");

    // 3. Release Space -> immediately exits pan mode (A-B-A return to prior tool).
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![key_event(Key::Space, false)], 0.18);
    assert!(!app.egui_views.canvas_view.space_pan_active, "Releasing Space must immediately disengage pan mode");
    assert!(!app.egui_views.canvas_view.space_pan_dragging, "Releasing Space must clear active pan drag");
    Ok(())
}

#[test]
fn space_drag_pans_layout_canvas_and_suppresses_panel_drag_and_selection() -> Result<(), String> {
    let mut app = ShellFixture::rich_workspace_app();
    let created = app.execute_command("layout.create", json!({ "title": "Figure 1" })).map_err(|e| e.to_string())?;
    let layout_id = created.payload.get("sheet_id").and_then(|v| v.as_str()).ok_or("missing layout sheet_id")?.to_owned();
    app.execute_command(
        "layout.addPanel",
        json!({ "sheet_id": layout_id, "graph_sheet_id": "gs-xy", "bounds_pt": { "x": 40.0, "y": 40.0, "width": 260.0, "height": 200.0 } }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("sheet.select", json!({ "sheet_id": layout_id })).map_err(|e| e.to_string())?;
    app.egui_views.trailing_collapsed_rail = true;
    app.egui_views.canvas_view.selected_panel_index = None;
    app.sync_views();

    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let vp = vec2(1280.0, 800.0);
    let (_, meta0) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);
    let panel_rect = meta0.find_by_widget_id("canvas.layout_panel.0").ok_or("missing `canvas.layout_panel.0`")?.clipped_rect;
    let start = panel_rect.center();

    let initial_pan = app.canvas_dialogs.canvas.pan_pt;
    let initial_undo = app.session().undo_depth();

    // Hold Space directly over panel 0 and primary-drag: must pan canvas, NOT select or drag panel 0.
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![egui::Event::PointerMoved(start), key_event(Key::Space, true)], 0.10);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(start, Some(true)), 0.12);
    let moved = pos2(start.x + 56.0, start.y + 34.0);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(moved, None), 0.14);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(moved, Some(false)), 0.16);

    assert!(app.egui_views.canvas_view.space_pan_active, "Space pan must engage over layout panel");
    assert!(app.egui_views.canvas_view.layout_drag.is_none(), "Space-drag must suppress layout panel drag");
    assert!(app.egui_views.canvas_view.selected_panel_index.is_none(), "Space-drag must suppress layout panel selection");
    assert!(
        (app.canvas_dialogs.canvas.pan_pt.x - initial_pan.x).abs() > 10.0 || (app.canvas_dialogs.canvas.pan_pt.y - initial_pan.y).abs() > 10.0,
        "Space-drag over layout panel must pan viewport"
    );
    assert_eq!(app.session().undo_depth(), initial_undo, "Space-drag on layout must stay off Undo stack");

    // Release Space -> prior tool restored immediately.
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![key_event(Key::Space, false)], 0.18);
    assert!(!app.egui_views.canvas_view.space_pan_active);
    Ok(())
}

#[test]
fn space_pan_gated_when_modal_or_inline_text_edit_active() -> Result<(), String> {
    let mut app = ShellFixture::rich_workspace_app();
    app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
    app.egui_views.trailing_collapsed_rail = true;
    app.sync_views();

    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let vp = vec2(1280.0, 800.0);
    let (_, meta0) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);
    let center = meta0.find_by_widget_id("canvas.viewport").ok_or("missing `canvas.viewport`")?.clipped_rect.center();

    // 1. Active modal must block Space-pan (`pitfalls.md` #21).
    app.canvas_dialogs.active_dialog = ActiveDialog::CommandPalette;
    let pan_before_modal = app.canvas_dialogs.canvas.pan_pt;
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![egui::Event::PointerMoved(center), key_event(Key::Space, true)], 0.10);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(center, Some(true)), 0.12);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(pos2(center.x + 50.0, center.y + 30.0), Some(false)), 0.14);
    assert!(!app.egui_views.canvas_view.space_pan_active, "Space pan must not engage while a modal is open");
    assert_eq!(app.canvas_dialogs.canvas.pan_pt, pan_before_modal, "Modal must prevent Space-drag panning");
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![key_event(Key::Space, false)], 0.16);
    app.canvas_dialogs.active_dialog = ActiveDialog::None;

    // 2. Active inline textbox edit must block Space-pan (`pitfalls.md` #21).
    app.egui_views.canvas_view.editing_textbox = Some(InlineTextBoxEditState {
        sheet_id: SheetId::new("gs-xy"),
        annotation_index: 0,
        original_markdown: String::from("Note"),
        draft_markdown: String::from("Note"),
        needs_focus: false,
    });
    let pan_before_edit = app.canvas_dialogs.canvas.pan_pt;
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![egui::Event::PointerMoved(center), key_event(Key::Space, true)], 0.20);
    assert!(!app.egui_views.canvas_view.space_pan_active, "Space pan must not engage during inline text edit");
    assert_eq!(app.canvas_dialogs.canvas.pan_pt, pan_before_edit);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![key_event(Key::Space, false)], 0.22);
    Ok(())
}

#[test]
fn edit_menu_displays_command_aware_undo_and_redo_labels_across_locales() -> Result<(), String> {
    let mut app = UiApp::new();

    let find_edit_label = |app: &UiApp, cmd_id: &str| -> Result<String, String> {
        let sections = curated_menu_bar(app);
        let edit = sections.iter().find(|s| s.menu_key == "menu.edit").ok_or("missing Edit menu")?;
        let item = edit.flat_actions().into_iter().find(|a| a.command_id == cmd_id).ok_or_else(|| format!("missing `{cmd_id}`"))?;
        Ok(item.localized_label.to_string())
    };

    // Empty stacks fall back to plain Undo / Redo.
    assert_eq!(find_edit_label(&app, "edit.undo")?, "Undo");
    assert_eq!(find_edit_label(&app, "edit.redo")?, "Redo");

    // Mutate: create table, then rename it.
    let created = app.execute_command("sheet.createData", json!({ "title": "Assay", "kind": "xy" })).map_err(|e| e.to_string())?;
    let sid = created.payload.get("sheet_id").and_then(|v| v.as_str()).ok_or("missing sheet_id")?.to_owned();
    assert_eq!(find_edit_label(&app, "edit.undo")?, "Undo New Data Table");
    assert_eq!(find_edit_label(&app, "edit.redo")?, "Redo");

    app.execute_command("sheet.rename", json!({ "sheet_id": sid, "title": "IC50 Assay" })).map_err(|e| e.to_string())?;
    assert_eq!(find_edit_label(&app, "edit.undo")?, "Undo Rename Sheet");
    assert_eq!(find_edit_label(&app, "edit.redo")?, "Redo");

    // Undo once -> Undo shows previous action, Redo shows undone action.
    app.execute_command("edit.undo", json!({})).map_err(|e| e.to_string())?;
    assert_eq!(find_edit_label(&app, "edit.undo")?, "Undo New Data Table");
    assert_eq!(find_edit_label(&app, "edit.redo")?, "Redo Rename Sheet");

    // Verify in-window menu parity sections match as well.
    let win_sections = collect_in_window_menu_sections(&app);
    let win_edit = win_sections.iter().find(|s| s.menu_key == "menu.edit").ok_or("missing window Edit menu")?;
    let win_undo = win_edit.items.iter().find(|i| i.command_id == "edit.undo").ok_or("missing window edit.undo")?;
    let win_redo = win_edit.items.iter().find(|i| i.command_id == "edit.redo").ok_or("missing window edit.redo")?;
    assert_eq!(win_undo.label, "Undo New Data Table");
    assert_eq!(win_redo.label, "Redo Rename Sheet");

    // Verify German (`de`) localization uses localized template + localized command label.
    app.locale = String::from("de");
    let de_undo = find_edit_label(&app, "edit.undo")?;
    let de_redo = find_edit_label(&app, "edit.redo")?;
    assert!(de_undo.starts_with("Rückgängig: "), "expected German Undo template, got `{de_undo}`");
    assert!(de_redo.starts_with("Wiederholen: "), "expected German Redo template, got `{de_redo}`");
    assert_ne!(de_undo, "Rückgängig");
    assert_ne!(de_redo, "Wiederholen");
    Ok(())
}

#[test]
fn open_edit_menu_shows_action_labels_on_space_panned_canvas_and_inspect() -> Result<(), String> {
    use curvebook_ui_egui::egui_shell::rasterizer::EguiSoftwareRasterizer;
    use curvebook_ui_egui::theme::UiThemeMode;
    use curvebook_ui_egui::{RenderTargetSpec, ScreenshotRegionTarget};

    let capture_dir = std::env::var_os("CURVEBOOK_R36_12_CAPTURE_DIR").map(std::path::PathBuf::from);
    let variants: &[(&str, UiThemeMode, &str)] = if capture_dir.is_some() {
        &[
            ("light_en", UiThemeMode::Light, "en"),
            ("dark_en", UiThemeMode::Dark, "en"),
            ("light_de", UiThemeMode::Light, "de"),
            ("dark_de", UiThemeMode::Dark, "de"),
        ]
    } else {
        &[("light_en", UiThemeMode::Light, "en"), ("dark_de", UiThemeMode::Dark, "de")]
    };

    for &(tag, mode, locale) in variants {
        let mut app = ShellFixture::rich_workspace_app();
        app.set_theme_mode(mode);
        app.set_locale(locale);
        app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
        app.execute_command("sheet.rename", json!({ "sheet_id": "gs-xy", "title": "Dose Response Curve" })).map_err(|e| e.to_string())?;
        app.execute_command("sheet.rename", json!({ "sheet_id": "gs-xy", "title": "IC50 Curve" })).map_err(|e| e.to_string())?;
        app.execute_command("edit.undo", json!({})).map_err(|e| e.to_string())?;
        app.egui_views.trailing_collapsed_rail = true;
        app.sync_views();

        let ctx = egui::Context::default();
        ctx.set_fonts(build_driver_font_definitions());
        let vp = vec2(1280.0, 800.0);
        let (_, meta0) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);
        let canvas_center = meta0.find_by_widget_id("canvas.viewport").ok_or("missing `canvas.viewport`")?.clipped_rect.center();

        // Pan canvas via hold-to-engage Space-drag (must leave undo/redo stacks untouched).
        let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![egui::Event::PointerMoved(canvas_center), key_event(Key::Space, true)], 0.10);
        let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(canvas_center, Some(true)), 0.12);
        let moved = pos2(canvas_center.x + 84.0, canvas_center.y + 42.0);
        let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(moved, None), 0.14);
        let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(moved, Some(false)), 0.16);
        let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![key_event(Key::Space, false)], 0.18);
        assert!(!app.egui_views.canvas_view.space_pan_active);

        // Open Edit menu via its rendered menu bar button.
        let edit_btn = meta0
            .find_by_widget_id("menu.edit")
            .or_else(|| meta0.entries.iter().find(|e| e.widget_id.ends_with("menu.edit")))
            .ok_or("missing Edit menu bar button")?
            .clipped_rect
            .center();
        let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(edit_btn, Some(true)), 0.20);
        let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(edit_btn, Some(false)), 0.22);
        let (_, meta_open) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.25);

        let undo_entry = meta_open
            .entries
            .iter()
            .find(|e| e.command_id.as_deref() == Some("edit.undo"))
            .ok_or_else(|| format!("[{tag}] missing open edit.undo entry"))?;
        let redo_entry = meta_open
            .entries
            .iter()
            .find(|e| e.command_id.as_deref() == Some("edit.redo"))
            .ok_or_else(|| format!("[{tag}] missing open edit.redo entry"))?;

        if locale == "en" {
            assert_eq!(undo_entry.label, "Undo Rename Sheet", "[{tag}]");
            assert_eq!(redo_entry.label, "Redo Rename Sheet", "[{tag}]");
        } else {
            assert!(undo_entry.label.starts_with("Rückgängig: "), "[{tag}] got `{}`", undo_entry.label);
            assert!(redo_entry.label.starts_with("Wiederholen: "), "[{tag}] got `{}`", redo_entry.label);
        }

        if let Some(ref dir) = capture_dir {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            let cap_ctx = egui::Context::default();
            cap_ctx.set_fonts(build_driver_font_definitions());
            cap_ctx.set_pixels_per_point(2.0);
            let tokens = curvebook_ui_egui::egui_shell::Tokens::from_theme_spec(&app.theme, &app.locale);
            tokens.apply_to_ctx(&cap_ctx);
            app.egui_views.canvas_view.synchronous_raster = true;
            app.egui_views.canvas_view.slot.cached_texture = None;
            let mut rasterizer = EguiSoftwareRasterizer::new();
            let run_cap_frame = |app: &mut UiApp, events: Vec<egui::Event>, t: f64| {
                let mut views = std::mem::take(&mut app.egui_views);
                let mut meta_cap = curvebook_ui_egui::egui_shell::FrameInspectMeta::new();
                let mut intents = curvebook_ui_egui::egui_shell::PendingUiIntents::new();
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vp)),
                    time: Some(t),
                    predicted_dt: 1.0 / 60.0,
                    events,
                    viewports: [(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(2.0), ..Default::default() })]
                        .into_iter()
                        .collect(),
                    ..Default::default()
                };
                let full_output = cap_ctx.run_ui(raw, |ui| {
                    meta_cap.begin_pass(ui.ctx());
                    let _ = curvebook_ui_egui::egui_shell::inspect_bridge::render_egui_shell_frame(ui, app, &mut views, &mut meta_cap, &mut intents);
                });
                app.egui_views = views;
                let _ = intents.commit_all_if_settled(app, false);
                (full_output, meta_cap)
            };
            let (mut out0, cap_meta0) = run_cap_frame(&mut app, Vec::new(), 0.05);
            rasterizer.consume_textures_set(&mut out0.textures_delta);
            rasterizer.consume_textures_free(&mut out0.textures_delta);
            let (mut out1, cap_meta1) = run_cap_frame(&mut app, Vec::new(), 0.08);
            rasterizer.consume_textures_set(&mut out1.textures_delta);
            rasterizer.consume_textures_free(&mut out1.textures_delta);
            let cap_edit_btn = cap_meta1
                .find_by_widget_id("menu.edit")
                .or_else(|| cap_meta0.find_by_widget_id("menu.edit"))
                .ok_or("missing menu.edit in capture")?
                .clipped_rect
                .center();
            let (mut out2, _) = run_cap_frame(&mut app, drag_step(cap_edit_btn, Some(true)), 0.12);
            rasterizer.consume_textures_set(&mut out2.textures_delta);
            rasterizer.consume_textures_free(&mut out2.textures_delta);
            let (mut out3, _) = run_cap_frame(&mut app, drag_step(cap_edit_btn, Some(false)), 0.15);
            rasterizer.consume_textures_set(&mut out3.textures_delta);
            rasterizer.consume_textures_free(&mut out3.textures_delta);
            let (mut full_output, meta_cap) = run_cap_frame(&mut app, Vec::new(), 0.18);
            let target = RenderTargetSpec { width_px: 2560, height_px: 1600, dpi: 192 };
            let (png, _, _) = rasterizer
                .render_egui_screenshot_png(
                    &cap_ctx,
                    &mut full_output,
                    target,
                    ScreenshotRegionTarget::FullWindow,
                    Default::default(),
                    tokens.surface_bg,
                )
                .map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("r36_12_{tag}.png")), png).map_err(|e| e.to_string())?;
            let cap_undo = meta_cap.entries.iter().find(|e| e.command_id.as_deref() == Some("edit.undo")).unwrap_or(undo_entry);
            let cap_redo = meta_cap.entries.iter().find(|e| e.command_id.as_deref() == Some("edit.redo")).unwrap_or(redo_entry);
            let widgets_json: Vec<serde_json::Value> = meta_cap
                .entries
                .iter()
                .map(|e| {
                    json!({
                        "widget_id": e.widget_id,
                        "role": e.role,
                        "label": e.label,
                        "command_id": e.command_id,
                        "enabled": e.enabled,
                        "disabled_reason": e.disabled_reason,
                        "z_layer": format!("{:?}", e.z_layer),
                        "rect": [e.clipped_rect.min.x, e.clipped_rect.min.y, e.clipped_rect.width(), e.clipped_rect.height()],
                    })
                })
                .collect();
            let inspect_json = serde_json::to_string_pretty(&json!({
                "tag": tag,
                "locale": locale,
                "pixels_per_point": 2.0,
                "viewport_px": [2560, 1600],
                "pan_pt": [app.canvas_dialogs.canvas.pan_pt.x, app.canvas_dialogs.canvas.pan_pt.y],
                "undo_action_label": app.session().undo_action_label(),
                "redo_action_label": app.session().redo_action_label(),
                "edit_undo_widget": {
                    "widget_id": cap_undo.widget_id,
                    "label": cap_undo.label,
                    "enabled": cap_undo.enabled,
                    "rect": [cap_undo.clipped_rect.min.x, cap_undo.clipped_rect.min.y, cap_undo.clipped_rect.width(), cap_undo.clipped_rect.height()],
                },
                "edit_redo_widget": {
                    "widget_id": cap_redo.widget_id,
                    "label": cap_redo.label,
                    "enabled": cap_redo.enabled,
                    "rect": [cap_redo.clipped_rect.min.x, cap_redo.clipped_rect.min.y, cap_redo.clipped_rect.width(), cap_redo.clipped_rect.height()],
                },
                "widget_count": widgets_json.len(),
                "widgets": widgets_json,
            }))
            .map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("r36_12_{tag}.inspect.json")), inspect_json).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[test]
fn cb_1309_live_buffered_edit_overrides_edit_menu_undo_redo_labels() -> Result<(), String> {
    let mut app = ShellFixture::rich_workspace_app();
    app.host_draws_menu_bar = false;
    app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
    app.execute_command("sheet.rename", json!({ "sheet_id": "gs-xy", "title": "Curve A" })).map_err(|e| e.to_string())?;
    app.execute_command("sheet.rename", json!({ "sheet_id": "gs-xy", "title": "Curve B" })).map_err(|e| e.to_string())?;
    app.execute_command("edit.undo", json!({})).map_err(|e| e.to_string())?;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();

    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let vp = vec2(1280.0, 800.0);
    let (_, meta0) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);

    // Trigger a live buffered Trailing Studio edit (as on desktop frames where views are moved out via std::mem::take).
    let mut cur_t = 0.08_f64;
    let mut click_id = |app: &mut UiApp, wid: &str| -> Result<(), String> {
        for _ in 0..8 {
            cur_t += 0.02;
            let (_, m) = settle_shell_raw_frames(&ctx, app, vp, cur_t);
            cur_t += 0.08;
            if let Some(entry) = m.find_by_widget_id(wid) {
                let pos = entry.clipped_rect.center();
                cur_t += 0.02;
                let _ = run_shell_raw_frame(&ctx, app, vp, drag_step(pos, Some(true)), cur_t);
                cur_t += 0.02;
                let _ = run_shell_raw_frame(&ctx, app, vp, drag_step(pos, Some(false)), cur_t);
                return Ok(());
            }
            if let Some(tab) = m.find_by_widget_id("inspector.graph.tab.axes") {
                let scroll_pt = pos2(tab.clipped_rect.center().x, tab.clipped_rect.bottom() + 80.0);
                cur_t += 0.02;
                let _ = run_shell_raw_frame(
                    &ctx,
                    app,
                    vp,
                    vec![
                        egui::Event::PointerMoved(scroll_pt),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: vec2(0.0, -180.0),
                            modifiers: Modifiers::NONE,
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Wheel,
                        },
                    ],
                    cur_t,
                );
            }
        }
        Err(format!("missing `{wid}`"))
    };
    click_id(&mut app, "inspector.graph.tab.axes")?;
    click_id(&mut app, "inspector.graph.axes.target.Y")?;
    click_id(&mut app, "inspector.graph.axes.advanced_toggle")?;
    click_id(&mut app, "inspector.graph.axes.minor_ticks.plus")?;
    assert!(
        app.egui_views.trailing_studio.has_effective_pending_edit(app.document()),
        "expected live buffered studio edit after clicking minor_ticks.plus"
    );

    let edit_btn = meta0.find_by_widget_id("menu.edit").ok_or("missing menu.edit")?.clipped_rect.center();
    cur_t += 0.02;
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(edit_btn, Some(true)), cur_t);
    cur_t += 0.02;
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(edit_btn, Some(false)), cur_t);
    cur_t += 0.02;
    let (_, meta_open) = settle_shell_raw_frames(&ctx, &mut app, vp, cur_t);

    let undo_entry = meta_open.entries.iter().find(|e| e.command_id.as_deref() == Some("edit.undo")).ok_or("missing edit.undo")?;
    let redo_entry = meta_open.entries.iter().find(|e| e.command_id.as_deref() == Some("edit.redo")).ok_or("missing edit.redo")?;
    assert_eq!(undo_entry.label, "Undo", "CB-1309: live buffered studio edit must reset Edit > Undo label to plain Undo");
    assert!(undo_entry.enabled);
    assert_eq!(redo_entry.label, "Redo", "CB-1309: live buffered studio edit must reset Edit > Redo label to plain Redo");
    assert!(!redo_entry.enabled);
    Ok(())
}

#[test]
fn cb_1310_space_pan_ignores_unfocused_window_and_preserves_active_annotation_drag() -> Result<(), String> {
    use curvebook_doc::{AnnotationShapeKind, GraphAnnotation, RectPt};

    let mut app = ShellFixture::rich_workspace_app();
    app.execute_command(
        "graph.setSpec",
        json!({
            "sheet_id": "gs-xy",
            "spec": {
                "annotations": [
                    GraphAnnotation::Shape {
                        kind: AnnotationShapeKind::Rectangle,
                        bounds_pt: RectPt { x: 80.0, y: 80.0, width: 120.0, height: 80.0 },
                        stroke_color: curvebook_palette::Rgba8::rgba(20, 40, 80, 255),
                        fill_color: None,
                        stroke_width_pt: 1.5,
                        dash: curvebook_palette::LineDashStyle::Solid,
                    }
                ]
            }
        }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
    app.egui_views.trailing_collapsed_rail = true;
    app.sync_views();

    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let vp = vec2(1280.0, 800.0);
    let (_, meta0) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);
    let canvas_center = meta0.find_by_widget_id("canvas.viewport").ok_or("missing canvas.viewport")?.clipped_rect.center();
    let ann_center = meta0.find_by_widget_id("canvas.graph_ann.0").ok_or("missing canvas.graph_ann.0")?.clipped_rect.center();

    // 1. Mid-drag annotation gesture: start real pointer drag on annotation, then press Space mid-drag.
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(ann_center, Some(true)), 0.08);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(pos2(ann_center.x + 18.0, ann_center.y + 12.0), None), 0.10);
    assert!(app.egui_views.canvas_view.image_gesture.is_some(), "expected active image_gesture during annotation drag");
    let _ = run_shell_raw_frame(
        &ctx,
        &mut app,
        vp,
        vec![egui::Event::PointerMoved(pos2(ann_center.x + 24.0, ann_center.y + 16.0)), key_event(Key::Space, true)],
        0.12,
    );
    assert!(!app.egui_views.canvas_view.space_pan_active, "CB-1310: Space must not engage space-pan during active annotation drag");
    assert!(app.egui_views.canvas_view.image_gesture.is_some(), "CB-1310: active annotation drag must survive Space press");
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, drag_step(pos2(ann_center.x + 24.0, ann_center.y + 16.0), Some(false)), 0.14);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![key_event(Key::Space, false)], 0.16);

    // 2. Unfocused window: WindowFocused(false) must disengage space_pan_active even while Space key_down is true.
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![egui::Event::PointerMoved(canvas_center), key_event(Key::Space, true)], 0.18);
    assert!(app.egui_views.canvas_view.space_pan_active);
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, vec![egui::Event::WindowFocused(false)], 0.20);
    assert!(!app.egui_views.canvas_view.space_pan_active, "CB-1310: WindowFocused(false) must disengage space-pan");
    Ok(())
}
