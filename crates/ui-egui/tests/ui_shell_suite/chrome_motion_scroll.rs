//! Regression tests for `R36.1`: instant `0 ms` chrome motion, unified muted scrollbars,
//! keyboard-only focus rings, and layer-owned multi-pane scrolling (`V2.6`, `V4.9`, `V7.3`, `V9.1`, `I4.8`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::prelude::*;
use curvebook_ui_egui::egui_shell::ui_kit::{
    ActionMenuAnchor, ActionMenuEntry, ActionMenuItem, ActionMenuSpec, action_menu_popup, paint_grid_horizontal_overflow_fade,
    paint_scroll_overflow_cue_axes_for_platform, paint_scroll_overflow_cue_for_platform,
};
use egui::{MouseWheelSource, MouseWheelUnit, PointerButton, TouchPhase};

fn collect_flat_shapes<'a>(shapes: &'a [Shape], out: &mut Vec<&'a Shape>) {
    for shape in shapes {
        match shape {
            Shape::Vec(children) => collect_flat_shapes(children, out),
            other => out.push(other),
        }
    }
}

fn has_large_focus_ring(shapes: &[Shape], color: egui::Color32, region: Rect, min_frac: f32) -> bool {
    let mut flat = Vec::new();
    collect_flat_shapes(shapes, &mut flat);
    flat.into_iter().any(|s| {
        matches!(
            s,
            Shape::Rect(r)
                if r.stroke.color == color
                    && r.stroke.width >= 0.9
                    && r.rect.width() >= region.width() * min_frac
                    && r.rect.height() >= region.height() * min_frac
                    && region.expand(4.0).contains(r.rect.center())
        )
    })
}

fn wheel_events(pos: Pos2, delta: Vec2, modifiers: Modifiers) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: Vec2::ZERO,
            phase: TouchPhase::Start,
            source: MouseWheelSource::Wheel,
            modifiers,
        },
        egui::Event::MouseWheel { unit: MouseWheelUnit::Point, delta, phase: TouchPhase::Move, source: MouseWheelSource::Wheel, modifiers },
    ]
}

fn click_and_settle(ctx: &egui::Context, app: &mut UiApp, vp: Vec2, pos: Pos2, t: f64) -> (Vec<Shape>, FrameInspectMeta) {
    let _ = run_shell_raw_frame(
        ctx,
        app,
        vp,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
        ],
        t,
    );
    settle_shell_raw_frames(ctx, app, vp, t + 0.02)
}

fn run_frame_with_non_zero_animation(
    ctx: &egui::Context,
    app: &mut UiApp,
    vp: Vec2,
    events: Vec<egui::Event>,
    time: f64,
    predicted_dt: f32,
) -> (Vec<Shape>, FrameInspectMeta) {
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale).with_reduced_motion(false);
    tokens.apply_to_ctx(ctx);
    ctx.all_styles_mut(|style| {
        style.animation_time = tokens.metrics.max_motion_sec;
        style.visuals.text_cursor.blink = false;
    });
    let mut views = std::mem::take(&mut app.egui_views);
    let mut meta = FrameInspectMeta::new();
    let mut intents = PendingUiIntents::new();
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)), time: Some(time), predicted_dt, events, ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        meta.begin_pass(ui.ctx());
        let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
    });
    out.textures_delta.clear();
    let shapes: Vec<Shape> = out.shapes.into_iter().map(|c| c.shape).collect();
    app.egui_views = views;
    let _ = intents.commit_all_if_settled(app, false);
    (shapes, meta)
}

#[test]
fn wheel_over_floating_note_atop_graph_canvas_does_not_pan_or_zoom_graph() -> Result<(), String> {
    let mut app = ShellFixture::rich_workspace_app();
    app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
    let note_body = (1..=18).map(|i| format!("Line {i}: dose-response observation details")).collect::<Vec<_>>().join("\n");
    let added = app
        .execute_command(
            "sheet.addFloatingNote",
            json!({
                "sheet_id": "gs-xy",
                "body_markdown": note_body,
                "bounds_pt": { "x": 40.0, "y": 40.0, "width": 260.0, "height": 150.0 }
            }),
        )
        .map_err(|e| e.to_string())?;
    let note_id = added.payload.get("note_id").and_then(|v| v.as_str()).ok_or("missing note_id")?.to_owned();
    app.egui_views.trailing_collapsed_rail = true;
    app.sync_views();

    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let vp = vec2(1280.0, 800.0);
    let (_, meta0) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);

    let note_wid = format!("floating_note.gs-xy.{note_id}.card");
    let note_rect = meta0.find_by_widget_id(&note_wid).ok_or_else(|| format!("missing `{note_wid}`"))?.clipped_rect;
    let canvas_rect = meta0.find_by_widget_id("canvas.viewport").ok_or("missing `canvas.viewport`")?.clipped_rect;
    assert!(canvas_rect.intersects(note_rect), "floating note must sit atop graph canvas");

    let initial_pan = (app.canvas_dialogs.canvas.pan_pt, app.egui_views.canvas_view.pan_pt);
    let initial_zoom = app.canvas_dialogs.canvas.zoom;

    // 1. Plain vertical wheel over FloatingNote must NOT pan the graph canvas underneath (`I4.8`).
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, wheel_events(note_rect.center(), vec2(0.0, -80.0), Modifiers::NONE), 0.12);
    let _ = settle_shell_raw_frames(&ctx, &mut app, vp, 0.14);
    assert_eq!((app.canvas_dialogs.canvas.pan_pt, app.egui_views.canvas_view.pan_pt), initial_pan, "wheel over FloatingNote must not pan graph");
    assert!((app.canvas_dialogs.canvas.zoom - initial_zoom).abs() < 1e-6, "wheel over FloatingNote must not zoom graph");

    // 2. Ctrl+wheel zoom over FloatingNote must NOT zoom the graph canvas underneath (`I4.8`).
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, wheel_events(note_rect.center(), vec2(0.0, 120.0), Modifiers::CTRL), 0.20);
    let _ = settle_shell_raw_frames(&ctx, &mut app, vp, 0.22);
    assert_eq!((app.canvas_dialogs.canvas.pan_pt, app.egui_views.canvas_view.pan_pt), initial_pan, "Ctrl+wheel over FloatingNote must not pan graph");
    assert!((app.canvas_dialogs.canvas.zoom - initial_zoom).abs() < 1e-6, "Ctrl+wheel over FloatingNote must not zoom graph");

    // 3. Control check: wheel directly on uncovered Graph canvas DOES pan the graph.
    let uncovered = pos2(canvas_rect.right() - 24.0, canvas_rect.bottom() - 24.0);
    assert!(!note_rect.contains(uncovered), "probe point must lie outside FloatingNote");
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, wheel_events(uncovered, vec2(0.0, -60.0), Modifiers::NONE), 0.28);
    let _ = settle_shell_raw_frames(&ctx, &mut app, vp, 0.30);
    assert_ne!((app.canvas_dialogs.canvas.pan_pt, app.egui_views.canvas_view.pan_pt), initial_pan, "wheel on unobstructed canvas must still pan");
    Ok(())
}

#[test]
fn wheel_over_floating_note_atop_frozen_grid_header_does_not_scroll_grid() -> Result<(), String> {
    let mut app = ShellFixture::new("Tall Grid").with_column_grid("col-tall", "Tall Table", 12, 80).select_in_navigator("col-tall").into_app();
    let added = app
        .execute_command(
            "sheet.addFloatingNote",
            json!({
                "sheet_id": "col-tall",
                "body_markdown": "Line 1\nLine 2\nLine 3\nLine 4\nLine 5\nLine 6\nLine 7\nLine 8",
                "bounds_pt": { "x": 6.0, "y": 6.0, "width": 240.0, "height": 110.0 }
            }),
        )
        .map_err(|e| e.to_string())?;
    let note_id = added.payload.get("note_id").and_then(|v| v.as_str()).ok_or("missing note_id")?.to_owned();
    app.egui_views.trailing_collapsed_rail = true;
    app.sync_views();

    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let vp = vec2(1280.0, 600.0);
    let (_, meta0) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);

    let note_wid = format!("floating_note.col-tall.{note_id}.card");
    let note_rect = meta0.find_by_widget_id(&note_wid).ok_or_else(|| format!("missing `{note_wid}`"))?.clipped_rect;
    let initial_scroll = app.egui_views.column_grid.scroll_offset_pt;

    // Wheel over the FloatingNote positioned over the frozen top-left grid gutter/headers must not scroll the grid.
    let _ = run_shell_raw_frame(
        &ctx,
        &mut app,
        vp,
        wheel_events(pos2(note_rect.left() + 24.0, note_rect.top() + 56.0), vec2(-80.0, -120.0), Modifiers::NONE),
        0.12,
    );
    let _ = settle_shell_raw_frames(&ctx, &mut app, vp, 0.14);
    assert_eq!(app.egui_views.column_grid.scroll_offset_pt, initial_scroll, "wheel over FloatingNote must not scroll frozen grid headers/gutter");

    // Control check: wheel directly on the unobstructed frozen row gutter below the FloatingNote DOES scroll vertically.
    let gutter_probe = pos2(note_rect.left() + 14.0, note_rect.bottom() + 40.0);
    assert!(!note_rect.contains(gutter_probe), "gutter probe must lie below FloatingNote");
    let _ = run_shell_raw_frame(&ctx, &mut app, vp, wheel_events(gutter_probe, vec2(0.0, -120.0), Modifiers::NONE), 0.22);
    let _ = settle_shell_raw_frames(&ctx, &mut app, vp, 0.24);
    assert!(app.egui_views.column_grid.scroll_offset_pt.y > initial_scroll.y, "wheel on unobstructed frozen row gutter must scroll vertically");
    Ok(())
}

#[test]
fn mouse_clicks_in_trailing_studio_and_single_pane_center_stage_never_draw_whole_pane_focus_ring() -> Result<(), String> {
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let mut app = ShellFixture::rich_workspace_app();
        app.set_theme_mode(mode);
        app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
        app.nav.inspector_open = true;
        app.egui_views.trailing_collapsed_rail = false;
        app.sync_views();

        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let ctx = egui::Context::default();
        ctx.set_fonts(build_driver_font_definitions());
        let vp = vec2(1360.0, 820.0);

        let (shapes0, meta0) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);
        let canvas_rect = meta0.find_by_widget_id("canvas.viewport").ok_or("missing `canvas.viewport`")?.clipped_rect;
        let studio_hdr = meta0.find_by_widget_id("inspector.panel_header").ok_or("missing `inspector.panel_header`")?.clipped_rect;
        let studio_rect = Rect::from_min_max(studio_hdr.min, pos2(studio_hdr.right(), canvas_rect.bottom()));

        // Startup must not draw whole-pane focus rings on CenterStage or Trailing Studio.
        assert!(!has_large_focus_ring(&shapes0, tokens.focus_ring, canvas_rect, 0.8), "{mode:?}: startup must not draw whole-pane CenterStage ring");
        assert!(!has_large_focus_ring(&shapes0, tokens.focus_ring, studio_rect, 0.8), "{mode:?}: startup must not draw whole-pane Studio ring");

        // 1. Clicking inside single-pane CenterStage must NOT draw a whole-pane focus ring (`V2.6`, `V7.3`).
        let (shapes1, _) = click_and_settle(&ctx, &mut app, vp, canvas_rect.center(), 0.12);
        assert_eq!(app.nav.active_pane, ActiveWorkspacePane::MainCanvasOrGrid);
        assert!(!app.egui_views.center_stage.keyboard_focus_visible, "{mode:?}: mouse click must clear keyboard_focus_visible");
        assert!(
            !has_large_focus_ring(&shapes1, tokens.focus_ring, canvas_rect, 0.8),
            "{mode:?}: mouse click in single-pane CenterStage must not paint whole-pane focus_ring"
        );

        // 2. Focusing Trailing Studio must NOT paint a full-pane focus_ring border around the Inspector (`V2.6`, `DPD5`).
        app.nav.active_pane = ActiveWorkspacePane::Inspector;
        let (shapes2, _) = click_and_settle(&ctx, &mut app, vp, studio_hdr.center(), 0.18);
        assert!(
            !has_large_focus_ring(&shapes2, tokens.focus_ring, studio_rect, 0.8),
            "{mode:?}: Trailing Studio must not paint a full-pane focus_ring border"
        );

        // 3. Keyboard `F6` pane focus to CenterStage MUST show the pixel-snapped 2 pt focus ring (`V7.3`),
        //    and a subsequent mouse click must suppress it again.
        let mut t = 0.26;
        let mut last_shapes = Vec::new();
        for _ in 0..5 {
            let _ = run_shell_raw_frame(
                &ctx,
                &mut app,
                vp,
                vec![egui::Event::Key { key: Key::F6, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
                t,
            );
            let (s, _) = settle_shell_raw_frames(&ctx, &mut app, vp, t + 0.02);
            last_shapes = s;
            t += 0.08;
            if app.nav.active_pane == ActiveWorkspacePane::MainCanvasOrGrid {
                break;
            }
        }
        assert_eq!(app.nav.active_pane, ActiveWorkspacePane::MainCanvasOrGrid, "{mode:?}: F6 must reach MainCanvasOrGrid");
        assert!(app.egui_views.center_stage.keyboard_focus_visible, "{mode:?}: F6 must enable keyboard_focus_visible");
        assert!(
            has_large_focus_ring(&last_shapes, tokens.focus_ring, canvas_rect, 0.8),
            "{mode:?}: F6 keyboard focus on CenterStage must paint 2 pt focus_ring"
        );

        let (shapes_after_click, _) = click_and_settle(&ctx, &mut app, vp, canvas_rect.center(), t + 0.06);
        assert!(!app.egui_views.center_stage.keyboard_focus_visible);
        assert!(
            !has_large_focus_ring(&shapes_after_click, tokens.focus_ring, canvas_rect, 0.8),
            "{mode:?}: mouse click after F6 must dismiss whole-pane focus_ring"
        );
    }
    Ok(())
}

#[test]
fn command_palette_and_popups_open_at_full_opacity_with_instant_scroll() -> Result<(), String> {
    let mut app = ShellFixture::rich_workspace_app();
    app.host_draws_menu_bar = false;
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-xy" })).map_err(|e| e.to_string())?;
    app.sync_views();

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale).with_reduced_motion(false);
    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let vp = vec2(1280.0, 800.0);

    // Warm up frame 0 before opening Command Palette.
    let _ = run_frame_with_non_zero_animation(&ctx, &mut app, vp, Vec::new(), 1.0, 0.002);

    // Open Command Palette and render Frame 1 only 2 ms later (vs 150 ms `animation_time`).
    app.canvas_dialogs.active_dialog = ActiveDialog::CommandPalette;
    app.egui_views.command_palette.just_opened = true;
    let (pal_shapes, pal_meta) = run_frame_with_non_zero_animation(&ctx, &mut app, vp, Vec::new(), 1.002, 0.002);
    let dialog_rect = pal_meta.find_by_widget_id("palette.dialog").ok_or("missing `palette.dialog`")?.clipped_rect;

    let mut flat = Vec::new();
    collect_flat_shapes(&pal_shapes, &mut flat);
    let has_full_opacity_card = flat.iter().any(|s| {
        matches!(
            s,
            Shape::Rect(r) if r.fill == tokens.surface_card && r.fill.a() == 255 && dialog_rect.expand(4.0).contains(r.rect.center())
        )
    });
    assert!(has_full_opacity_card, "Command Palette must paint at full opacity on frame 1 (`.fade_in(false)`, `V9.1`)");

    // Stepping selection past the visible rows must scroll immediately without multi-frame lerp lag (`.animated(false)`).
    let mut t = 1.01;
    for _ in 0..14 {
        let _ = run_frame_with_non_zero_animation(
            &ctx,
            &mut app,
            vp,
            vec![egui::Event::Key { key: Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
            t,
            0.002,
        );
        t += 0.004;
    }
    let (_, after_nav_meta) = run_frame_with_non_zero_animation(&ctx, &mut app, vp, Vec::new(), t + 0.002, 0.002);
    let sel_idx = app.canvas_dialogs.command_palette.selected_index;
    let sel_wid = format!("palette.item.{sel_idx}");
    let sel_node =
        after_nav_meta.find_by_widget_id(&sel_wid).ok_or_else(|| format!("selected `{sel_wid}` should be scrolled into view instantly"))?;
    assert!(dialog_rect.contains_rect(sel_node.clipped_rect.shrink(1.0)), "selected palette item must be fully visible inside dialog");

    // Close palette and check SheetFindBar instant full-opacity paint on Frame 1 (`V9.1`).
    app.canvas_dialogs.close_dialog();
    app.egui_views.sheet_find.open = true;
    app.egui_views.sheet_find.last_sheet_id = Some(SheetId::new("ds-xy"));
    let (find_shapes, find_meta) = run_frame_with_non_zero_animation(&ctx, &mut app, vp, Vec::new(), 2.002, 0.002);
    let find_input = find_meta.find_by_widget_id("sheet_find.query").ok_or("missing `sheet_find.query`")?.clipped_rect;
    let mut flat_find = Vec::new();
    collect_flat_shapes(&find_shapes, &mut flat_find);
    let has_full_opacity_find_card = flat_find.iter().any(|s| {
        matches!(
            s,
            Shape::Rect(r) if r.fill == tokens.panel_bg && r.fill.a() == 255 && r.rect.contains(find_input.center())
        )
    });
    assert!(has_full_opacity_find_card, "SheetFindBar must paint at full opacity on frame 1 (`.fade_in(false)`, `V9.1`)");

    // Also verify in-window File menu popup opens at full opacity on its first visible frame (`V9.1`).
    app.egui_views.sheet_find.open = false;
    let (_, base_meta) = run_frame_with_non_zero_animation(&ctx, &mut app, vp, Vec::new(), 3.0, 0.002);
    let file_btn = base_meta.find_by_widget_id("menu.file").ok_or("missing `menu.file`")?.clipped_rect;
    let _ = run_frame_with_non_zero_animation(
        &ctx,
        &mut app,
        vp,
        vec![
            egui::Event::PointerMoved(file_btn.center()),
            egui::Event::PointerButton { pos: file_btn.center(), button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            egui::Event::PointerButton { pos: file_btn.center(), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
        ],
        3.002,
        0.002,
    );
    // Sizing pass happens on click frame; next frame is the first visible frame (only 2 ms elapsed).
    let (menu_shapes, menu_meta) = run_frame_with_non_zero_animation(&ctx, &mut app, vp, Vec::new(), 3.004, 0.002);
    let menu_popup = menu_meta.find_by_widget_id("popup.menu.file").ok_or("missing `popup.menu.file`")?.clipped_rect;
    let mut flat_menu = Vec::new();
    collect_flat_shapes(&menu_shapes, &mut flat_menu);
    let has_full_opacity_menu = flat_menu.iter().any(|s| {
        matches!(
            s,
            Shape::Rect(r) if r.fill == tokens.surface_card && r.fill.a() == 255 && menu_popup.expand(6.0).contains(r.rect.center())
        )
    });
    assert!(has_full_opacity_menu, "In-window File menu popup must open at full opacity on its first visible frame (`V9.1`)");
    Ok(())
}

#[test]
fn unified_muted_scrollbars_hover_grab_geometry_and_overflow_cue() -> Result<(), String> {
    for mode in UiThemeMode::ALL {
        let tokens = Tokens::for_mode(mode);
        let mac = tokens.platform_scroll_style_for(true);
        let desktop = tokens.platform_scroll_style_for(false);

        assert!(!mac.foreground_color && !desktop.foreground_color, "{mode:?}: muted scrollbars must use foreground_color=false");
        assert_eq!(mac.bar_width, 9.0, "{mode:?}: macOS hover grab target must be 9 pt");
        assert_eq!(desktop.bar_width, 9.0, "{mode:?}: desktop hover grab target must be 9 pt");
        assert!((5.0..=6.0).contains(&mac.floating_width), "{mode:?}: macOS resting bar must be 5–6 pt");
        assert!((5.0..=6.0).contains(&desktop.floating_width), "{mode:?}: desktop resting bar must be 5–6 pt");
        assert_eq!(mac.allocated_width(), mac.bar_width + mac.bar_inner_margin + mac.bar_outer_margin);
        assert_eq!(desktop.allocated_width(), desktop.bar_width + desktop.bar_inner_margin + desktop.bar_outer_margin);

        if mode == UiThemeMode::HighContrast {
            assert_eq!(mac.fade.strength, 0.0);
        } else {
            assert!(mac.fade.strength > 0.0 && mac.fade.size > 0.0, "{mode:?}: macOS overlay scrollbar must signal overflow with fade");
        }

        // Verify `paint_scroll_overflow_cue_for_platform` emits bottom+right cues ONLY when clipped on macOS
        // (both 1 pt hairlines and, in Light/Dark, 4-step soft edge fades per edge).
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 120.0));
        let paint_cue_counts = |is_macos: bool, content_size: Vec2, offset: Vec2| -> (usize, usize) {
            let mut out =
                ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0))), ..Default::default() }, |ui| {
                    paint_scroll_overflow_cue_for_platform(ui, &tokens, rect, content_size, offset, is_macos);
                });
            out.textures_delta.clear();
            let shapes: Vec<Shape> = out.shapes.into_iter().map(|c| c.shape).collect();
            let mut flat = Vec::new();
            collect_flat_shapes(&shapes, &mut flat);
            let lines = flat.iter().filter(|s| matches!(s, Shape::LineSegment { .. })).count();
            let fade_rects = flat.iter().filter(|s| matches!(s, Shape::Rect(r) if r.fill.a() > 0 && rect.expand(0.5).contains_rect(r.rect))).count();
            (lines, fade_rects)
        };
        let expected_mac_fades = if mode == UiThemeMode::HighContrast { 0 } else { 8 };
        assert_eq!(
            paint_cue_counts(true, vec2(400.0, 300.0), Vec2::ZERO),
            (2, expected_mac_fades),
            "{mode:?}: macOS clipped bottom+right must emit 2 hairlines and {expected_mac_fades} fade bands"
        );
        assert_eq!(paint_cue_counts(true, vec2(400.0, 300.0), vec2(200.0, 180.0)), (0, 0), "{mode:?}: scrolled to end emits 0 cues");
        assert_eq!(paint_cue_counts(false, vec2(400.0, 300.0), Vec2::ZERO), (0, 0), "{mode:?}: desktop visible bars need 0 extra overlay cues");

        // Vertical-only scroll areas (`axes = [false, true]`) MUST NOT emit a right-edge cue when
        // content is slightly wider than `inner_rect`, and auto-shrunk `inner_rect`s MUST clamp
        // painted cues to `content_size` so cues never shoot past the visible container bottom.
        let mut vert_only_out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0))), ..Default::default() }, |ui| {
                paint_scroll_overflow_cue_axes_for_platform(ui, &tokens, rect, vec2(220.0, 60.0), Vec2::ZERO, [false, true], true);
            });
        vert_only_out.textures_delta.clear();
        let mut vert_only_flat = Vec::new();
        let vert_only_shapes: Vec<Shape> = vert_only_out.shapes.into_iter().map(|c| c.shape).collect();
        collect_flat_shapes(&vert_only_shapes, &mut vert_only_flat);
        assert!(vert_only_flat.is_empty(), "{mode:?}: vertical-only scroll area must emit 0 cues when only horizontally wider than inner_rect");

        let mut shrunk_out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0))), ..Default::default() }, |ui| {
                paint_scroll_overflow_cue_axes_for_platform(ui, &tokens, rect, vec2(400.0, 60.0), Vec2::ZERO, [true, true], true);
            });
        shrunk_out.textures_delta.clear();
        let mut shrunk_flat = Vec::new();
        let shrunk_shapes: Vec<Shape> = shrunk_out.shapes.into_iter().map(|c| c.shape).collect();
        collect_flat_shapes(&shrunk_shapes, &mut shrunk_flat);
        let max_expected_y = rect.top() + 60.0 + 1.0;
        assert!(!shrunk_flat.is_empty(), "{mode:?}: horizontally clipped both-axis area must still paint right cue");
        for shape in shrunk_flat {
            assert!(
                shape.visual_bounding_rect().bottom() <= max_expected_y,
                "{mode:?}: cue shape {:?} extended below auto-shrunk content bottom {max_expected_y}",
                shape.visual_bounding_rect()
            );
        }

        // Unwrapped `ScrollArea`s under `V3.6` (`TRANSPARENT` in Light/Dark; dark `button_bg` in
        // HighContrast) MUST still paint a visible resting thumb when configured via `Tokens`.
        let scroll_ctx = egui::Context::default();
        scroll_ctx.set_fonts(build_driver_font_definitions());
        tokens.apply_theme_to_ctx(&scroll_ctx);
        let expected_inactive_bg = if matches!(mode, UiThemeMode::HighContrast) { tokens.button_bg } else { egui::Color32::TRANSPARENT };
        assert_eq!(
            scroll_ctx.global_style().visuals.widgets.inactive.bg_fill,
            expected_inactive_bg,
            "{mode:?}: apply_theme_to_ctx preserves V3.6/V2.10 inactive.bg_fill"
        );
        assert!(
            scroll_ctx.global_style().spacing.scroll.foreground_color,
            "{mode:?}: unwrapped ScrollAreas fall back to foreground_color for visible resting thumbs"
        );
        if !cfg!(target_os = "macos") {
            let mut last_shapes = Vec::new();
            for step in 0..3 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(240.0, 140.0))),
                    time: Some(f64::from(step) * 0.05),
                    ..Default::default()
                };
                let mut out = scroll_ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("unwrapped_scroll_resting_thumb_probe", mode as u8))
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.allocate_exact_size(vec2(180.0, 600.0), egui::Sense::hover());
                            });
                    });
                });
                out.textures_delta.clear();
                last_shapes = out.shapes.into_iter().map(|c| c.shape).collect();
            }
            let mut flat = Vec::new();
            collect_flat_shapes(&last_shapes, &mut flat);
            let visible_thumb = flat.into_iter().any(|s| {
                matches!(
                    s,
                    Shape::Rect(r)
                        if r.fill.a() > 0
                            && r.rect.left() >= 220.0
                            && r.rect.width() >= 3.0
                            && r.rect.width() <= tokens.metrics.scroll_bar_hover_thickness + 1.0
                            && r.rect.height() >= 12.0
                            && r.rect.height() < 120.0
                )
            });
            assert!(visible_thumb, "{mode:?}: unwrapped ScrollArea must paint a visible non-transparent resting thumb");
        }
    }

    // Verify Trailing Studio inner widgets are NOT polluted with `tokens.border` resting bg_fill (`DPD2`).
    for mode in [UiThemeMode::Light, UiThemeMode::Dark] {
        let mut app = ShellFixture::rich_workspace_app();
        app.set_theme_mode(mode);
        app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
        app.nav.inspector_open = true;
        app.egui_views.trailing_collapsed_rail = false;
        app.sync_views();

        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let ctx = egui::Context::default();
        ctx.set_fonts(build_driver_font_definitions());
        let vp = vec2(1360.0, 820.0);
        let _ = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);
        assert_eq!(
            ctx.global_style().visuals.widgets.inactive.bg_fill,
            egui::Color32::TRANSPARENT,
            "{mode:?}: global inactive.bg_fill must stay transparent (`V3.6`)"
        );
        assert_eq!(
            ctx.global_style().spacing.scroll.bar_width,
            tokens.metrics.scroll_bar_hover_thickness,
            "{mode:?}: global scroll.bar_width must use scroll_bar_hover_thickness"
        );
        assert!(
            ctx.global_style().spacing.scroll.foreground_color,
            "{mode:?}: global scroll.foreground_color must remain true for unwrapped ScrollAreas"
        );
    }
    Ok(())
}

#[test]
fn wide_grid_horizontal_overflow_fade_and_popup_hover_gutter() -> Result<(), String> {
    let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 120.0));
    for mode in UiThemeMode::ALL {
        let tokens = Tokens::for_mode(mode);
        let ctx = egui::Context::default();
        let paint_grid_fade = |content_size: Vec2, offset: Vec2| -> (usize, Vec<u8>) {
            let mut out =
                ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 200.0))), ..Default::default() }, |ui| {
                    paint_grid_horizontal_overflow_fade(ui, &tokens, rect, content_size, offset);
                });
            out.textures_delta.clear();
            let shapes: Vec<Shape> = out.shapes.into_iter().map(|c| c.shape).collect();
            let mut flat = Vec::new();
            collect_flat_shapes(&shapes, &mut flat);
            let lines = flat.iter().filter(|s| matches!(s, Shape::LineSegment { .. })).count();
            let alphas: Vec<u8> = flat
                .iter()
                .filter_map(|s| match s {
                    Shape::Rect(r)
                        if r.fill.a() > 0
                            && r.rect.left() >= rect.right() - tokens.metrics.space_lg - 0.5
                            && r.rect.right() <= rect.right() + 0.5 =>
                    {
                        Some(r.fill.a())
                    }
                    _ => None,
                })
                .collect();
            (lines, alphas)
        };
        let (grid_lines, grid_alphas) = paint_grid_fade(vec2(500.0, 120.0), Vec2::ZERO);
        if mode == UiThemeMode::HighContrast {
            assert_eq!(grid_lines, 1, "{mode:?}: HighContrast grid horizontal overflow must emit 1 border hairline");
            assert!(grid_alphas.is_empty(), "{mode:?}: HighContrast grid overflow must not paint translucent fade bands");
        } else {
            assert_eq!(grid_lines, 0, "{mode:?}: Light/Dark grid horizontal overflow emits fade bands without extra hairline");
            assert_eq!(grid_alphas.len(), 4, "{mode:?}: Light/Dark grid horizontal overflow must emit 4 fade bands");
            assert!(grid_alphas.windows(2).all(|w| w[0] < w[1]), "{mode:?}: fade bands must intensify toward right edge: {grid_alphas:?}");
        }
        assert_eq!(
            paint_grid_fade(vec2(500.0, 120.0), vec2(300.0, 0.0)),
            (0, Vec::new()),
            "{mode:?}: scrolled to right end emits 0 grid fade shapes"
        );
        assert_eq!(paint_grid_fade(vec2(180.0, 120.0), Vec2::ZERO), (0, Vec::new()), "{mode:?}: fitting grid emits 0 grid fade shapes");
    }

    // Verify scrolling `action_menu_popup` reserves the full hover grab gutter (`scrollbar_gutter_pt()`, #5.2).
    let popup_ctx = egui::Context::default();
    popup_ctx.set_fonts(build_driver_font_definitions());
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    tokens.apply_theme_to_ctx(&popup_ctx);
    let anchor = Rect::from_min_size(pos2(20.0, 20.0), vec2(120.0, 24.0));
    let labels: Vec<String> = (0..12).map(|i| format!("Action Option {i:02}")).collect();
    let measure_popup_width = |area_salt: &str, max_height: Option<f32>| -> Result<f32, String> {
        let entries: Vec<ActionMenuEntry<'_>> = labels
            .iter()
            .enumerate()
            .map(|(i, lbl)| ActionMenuEntry::Item(ActionMenuItem::menu_item(if i == 0 { "m.first" } else { "m.other" }, lbl)))
            .collect();
        let mut meta = FrameInspectMeta::new();
        let mut out =
            popup_ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 600.0))), ..Default::default() }, |ui| {
                let mut spec = ActionMenuSpec::dropdown(egui::Id::unique(area_salt), "m.popup", "Popup", ActionMenuAnchor::Trigger(anchor));
                if let Some(mh) = max_height {
                    spec = spec.max_height(mh);
                }
                let _ = action_menu_popup(ui.ctx(), &tokens, Some(&mut meta), spec, &entries);
            });
        out.textures_delta.clear();
        Ok(meta.find_by_widget_id("m.popup").ok_or("missing m.popup")?.unclipped_rect.width())
    };
    let noscroll_w = measure_popup_width("popup_gutter_noscroll", None)?;
    let scroll_w = measure_popup_width("popup_gutter_scroll", Some(120.0))?;
    let reserved = scroll_w - noscroll_w;
    assert!(
        reserved >= tokens.metrics.scrollbar_gutter_pt() - 0.5 && reserved <= tokens.metrics.scrollbar_gutter_pt() + 1.0,
        "scrolling action_menu_popup must reserve full hover grab gutter ({} pt), got {reserved} pt (noscroll={noscroll_w}, scroll={scroll_w})",
        tokens.metrics.scrollbar_gutter_pt()
    );

    // Verify a wide data grid with off-screen columns renders right-edge horizontal overflow fade shapes in the live shell.
    let mut wide_app = ShellFixture::new("Wide Grid").with_column_grid("col-wide", "Wide Table", 16, 12).select_in_navigator("col-wide").into_app();
    wide_app.egui_views.trailing_collapsed_rail = true;
    wide_app.sync_views();
    let grid_ctx = egui::Context::default();
    grid_ctx.set_fonts(build_driver_font_definitions());
    let (wide_shapes, _) = settle_shell_raw_frames(&grid_ctx, &mut wide_app, vec2(960.0, 600.0), 0.05);
    let mut wide_flat = Vec::new();
    collect_flat_shapes(&wide_shapes, &mut wide_flat);
    let fade_color_max = Tokens::for_mode(UiThemeMode::Light).elevation_card.key.color;
    let grid_fade_bands = wide_flat
        .iter()
        .filter(|s| {
            matches!(
                s,
                Shape::Rect(r)
                    if r.fill.a() > 0
                        && r.fill.a() <= fade_color_max.a()
                        && r.rect.width() >= 2.0
                        && r.rect.width() <= 4.0
                        && r.rect.height() >= 200.0
            )
        })
        .count();
    assert!(grid_fade_bands >= 4, "wide data grid with off-screen columns must paint 4-step right-edge overflow fade, found {grid_fade_bands}");
    Ok(())
}

#[test]
fn accesskit_ui_inspect_on_inspector_and_command_palette_meets_section_9_1() -> Result<(), String> {
    use curvebook_ui_egui::inspect::{UiTreeSnapshot, UiWidgetNode};
    use curvebook_ui_egui::interaction::ViewportMetrics;

    fn collect_snapshot_nodes(snap: &UiTreeSnapshot) -> Vec<&UiWidgetNode> {
        let mut out = Vec::new();
        if let Some(tb) = &snap.toolbar {
            out.extend(tb.iter());
        }
        if let Some(tabs) = &snap.tabs {
            out.extend(tabs.iter());
        }
        if let Some(canvas) = &snap.canvas_elements {
            out.extend(canvas.iter());
        }
        if let Some(grid) = &snap.grid_cells {
            out.extend(grid.iter());
        }
        if let Some(menus) = &snap.menus {
            for m in menus {
                out.extend(m.items.iter());
            }
        }
        if let Some(dlg) = &snap.dialog {
            out.extend(dlg.tabs.iter());
            out.extend(dlg.controls.iter());
            out.extend(dlg.buttons.iter());
        }
        out
    }

    let mut app = ShellFixture::rich_workspace_app();
    app.host_draws_menu_bar = false;
    app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.nav.active_pane = ActiveWorkspacePane::Inspector;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();

    let metrics = ViewportMetrics::new(1440.0, 900.0, 1.0);
    let snap = app.inspect_egui_shell_snapshot(metrics, Some("all"), true);
    assert_eq!(snap.active_dialog, "none");
    assert_eq!(snap.active_sheet_kind.as_deref(), Some("graph"));
    let has_inspector_tab = snap.tabs.as_deref().unwrap_or(&[]).iter().any(|w| w.widget_id.starts_with("inspector."));
    assert!(has_inspector_tab, "ui.inspect should expose inspector tabs in snap.tabs");
    let nodes = collect_snapshot_nodes(&snap);
    let unlabelled: Vec<_> = nodes
        .iter()
        .filter(|w| matches!(w.role.as_str(), "button" | "textbox" | "checkbox" | "combobox" | "tab" | "menuitem") && w.label.trim().is_empty())
        .collect();
    assert!(unlabelled.is_empty(), "§9.1: unlabelled interactive controls in Inspector state: {unlabelled:?}");
    let missing_disabled_reason: Vec<_> = nodes
        .iter()
        .filter(|w| !w.enabled && w.disabled_reason.as_deref().is_none_or(|s| s.trim().is_empty()))
        .map(|w| (w.widget_id.as_str(), w.role.as_str(), w.label.as_str()))
        .collect();
    assert!(missing_disabled_reason.is_empty(), "§9.1: disabled controls missing disabled_reason: {missing_disabled_reason:?}");

    // Check FrameInspectMeta + raw AccessKit tree for Inspector header, interactive labels, and ScrollBar roles.
    let ak_ctx = egui::Context::default();
    ak_ctx.enable_accesskit();
    ak_ctx.set_fonts(build_driver_font_definitions());
    let mut ak_update = None;
    let mut ak_meta = FrameInspectMeta::default();
    for step in 0..3 {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
            time: Some(f64::from(step) * 0.05),
            ..Default::default()
        };
        let mut frame_meta = FrameInspectMeta::default();
        let mut out = ak_ctx.run_ui(raw, |ui| {
            let mut views = std::mem::take(&mut app.egui_views);
            let mut intents = PendingUiIntents::default();
            let _ = render_egui_shell_frame(ui, &app, &mut views, &mut frame_meta, &mut intents);
            app.egui_views = views;
        });
        out.textures_delta.clear();
        ak_update = out.platform_output.accesskit_update.take();
        ak_meta = frame_meta;
    }
    assert!(ak_meta.find_by_widget_id("inspector.panel_header").is_some(), "FrameInspectMeta should expose inspector.panel_header");
    let unlabelled_inspector: Vec<_> = ak_meta
        .entries
        .iter()
        .filter(|e| {
            e.widget_id.starts_with("inspector.")
                && matches!(e.role.as_str(), "button" | "textbox" | "checkbox" | "combobox" | "tab")
                && e.label.trim().is_empty()
        })
        .map(|e| e.widget_id.as_str())
        .collect();
    assert!(unlabelled_inspector.is_empty(), "§9.1: unlabelled inspector controls: {unlabelled_inspector:?}");
    let ak_update = ak_update.ok_or("missing accesskit_update")?;
    let scrollbar_count = ak_update.nodes.iter().filter(|(_, n)| n.role() == egui::accesskit::Role::ScrollBar).count();
    assert!(scrollbar_count >= 1, "expected at least one AccessKit Role::ScrollBar node in Inspector workspace");

    // Open Command Palette in Light mode and verify §9.1 modal dialog focus + roles + labels.
    app.set_theme_mode(UiThemeMode::Light);
    app.canvas_dialogs.active_dialog = ActiveDialog::CommandPalette;
    app.egui_views.command_palette.just_opened = true;
    let pal_snap = app.inspect_egui_shell_snapshot(metrics, Some("all"), true);
    assert_eq!(pal_snap.active_dialog, "command_palette");
    let pal_dlg = pal_snap.dialog.as_ref().ok_or("missing Command Palette dialog snapshot")?;
    assert_eq!(pal_dlg.dialog_kind, "command_palette");
    assert!(!pal_dlg.title.trim().is_empty(), "§9.1: Command Palette dialog must expose a non-empty title");
    let pal_query = pal_snap.find_widget("palette.query").ok_or("missing palette.query")?;
    assert_eq!(pal_query.role, "textbox");
    assert!(!pal_query.label.trim().is_empty(), "§9.1: palette.query must expose a non-empty accessible label");
    assert_eq!(
        pal_snap.focus_widget_id.as_deref(),
        Some("palette.query"),
        "§9.1: opening Command Palette must move keyboard focus inside the modal to palette.query"
    );
    let pal_unlabelled: Vec<_> = pal_dlg.controls.iter().chain(&pal_dlg.buttons).filter(|w| w.label.trim().is_empty()).collect();
    assert!(pal_unlabelled.is_empty(), "§9.1: unlabelled controls in Command Palette: {pal_unlabelled:?}");
    let pal_missing_reason: Vec<_> = pal_dlg
        .controls
        .iter()
        .filter(|w| w.widget_id.starts_with("palette.item.") && !w.enabled && w.disabled_reason.as_deref().is_none_or(|s| s.trim().is_empty()))
        .collect();
    assert!(pal_missing_reason.is_empty(), "§9.1: disabled palette rows missing disabled_reason: {pal_missing_reason:?}");
    Ok(())
}

#[test]
fn accesskit_data_grid_and_results_view_expose_grid_row_and_cell_indices() -> Result<(), String> {
    use egui::accesskit::Role as AkRole;
    use std::collections::HashMap;

    let mut app = ShellFixture::rich_workspace_app();
    // Add an XY table with X error subcolumns (`MeanSdN`) so we also verify `SP1.2` non-`±` header labels.
    app.execute_command(
        "sheet.createData",
        json!({
            "kind": "xy",
            "title": "Dose Response",
            "x_mode": curvebook_doc::XColumnMode::Numbers { subcolumn_mode: curvebook_doc::SubcolumnMode::MeanSdN },
            "subcolumn_mode": curvebook_doc::SubcolumnMode::Single,
            "cols": 2,
            "rows": 3
        }),
    )
    .map_err(|e| e.to_string())?;
    let xy_id = app.document().data_sheets.last().ok_or("missing created XY sheet")?.id.as_str().to_owned();
    app.execute_command("sheet.select", json!({ "sheet_id": xy_id })).map_err(|e| e.to_string())?;
    app.sync_views();

    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    ctx.enable_accesskit();
    let vp = vec2(1280.0, 800.0);
    let mut last_update = None;
    for step in 0..3 {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)), time: Some(f64::from(step) * 0.05), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            let mut views = std::mem::take(&mut app.egui_views);
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
            app.egui_views = views;
        });
        out.textures_delta.clear();
        last_update = out.platform_output.accesskit_update.take();
    }
    let upd = last_update.ok_or("missing data_grid accesskit_update")?;
    let by_id: HashMap<_, _> = upd.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let grid_nodes: Vec<_> = upd.nodes.iter().filter(|(_, n)| n.role() == AkRole::Grid).collect();
    assert!(!grid_nodes.is_empty(), "I9.5: data_grid must emit a Role::Grid container");
    assert!(
        grid_nodes.iter().any(|(_, n)| n.row_count().is_some_and(|r| r >= 4) && n.column_count().is_some_and(|c| c >= 3)),
        "I9.5: Role::Grid must report row_count and column_count"
    );
    let row_nodes: Vec<_> = upd.nodes.iter().filter(|(_, n)| n.role() == AkRole::Row && n.row_index().is_some()).collect();
    assert!(row_nodes.len() >= 3, "I9.5: data_grid must emit Role::Row containers with row_index, got {}", row_nodes.len());
    let grid_has_row_child = grid_nodes.iter().any(|(_, g)| g.children().iter().any(|cid| by_id.get(cid).is_some_and(|c| c.role() == AkRole::Row)));
    assert!(grid_has_row_child, "I9.5: Role::Grid must contain Role::Row children");

    let indexed_col_hdrs =
        upd.nodes.iter().filter(|(_, n)| n.role() == AkRole::ColumnHeader && n.row_index().is_some() && n.column_index().is_some()).count();
    let indexed_row_hdrs =
        upd.nodes.iter().filter(|(_, n)| n.role() == AkRole::RowHeader && n.row_index().is_some() && n.column_index() == Some(0)).count();
    let indexed_cells = upd.nodes.iter().filter(|(_, n)| n.role() == AkRole::Cell && n.row_index().is_some() && n.column_index().is_some()).count();
    assert!(indexed_col_hdrs >= 3, "I9.5: expected indexed ColumnHeader nodes, got {indexed_col_hdrs}");
    assert!(indexed_row_hdrs >= 2, "I9.5: expected indexed RowHeader nodes, got {indexed_row_hdrs}");
    assert!(indexed_cells >= 4, "I9.5: expected indexed Cell nodes, got {indexed_cells}");
    assert!(!upd.nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains("±X Error"))), "SP1.2: bare ±X Error header label must not appear");
    assert!(
        upd.nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains("X (SD)"))),
        "SP1.2: MeanSdN X error header must name explicit error metric `X (SD)`"
    );

    // Switch to a ResultSheet and verify Role::Grid + Role::Row + indexed cells/headers (`I9.5`).
    let rs_id = app.document().result_sheets.first().ok_or("missing fixture ResultSheet")?.id.as_str().to_owned();
    app.execute_command("sheet.select", json!({ "sheet_id": rs_id })).map_err(|e| e.to_string())?;
    app.sync_views();
    let mut rs_update = None;
    for step in 3..6 {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)), time: Some(f64::from(step) * 0.05), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            let mut views = std::mem::take(&mut app.egui_views);
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
            app.egui_views = views;
        });
        out.textures_delta.clear();
        rs_update = out.platform_output.accesskit_update.take();
    }
    let rs_upd = rs_update.ok_or("missing results_view accesskit_update")?;
    let rs_by_id: HashMap<_, _> = rs_upd.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let rs_grids: Vec<_> = rs_upd.nodes.iter().filter(|(_, n)| n.role() == AkRole::Grid).collect();
    assert!(!rs_grids.is_empty(), "I9.5: results_view must emit Role::Grid");
    assert!(
        rs_grids.iter().any(|(_, g)| g.children().iter().any(|cid| rs_by_id.get(cid).is_some_and(|c| c.role() == AkRole::Row))),
        "I9.5: results_view Role::Grid must contain Role::Row children"
    );
    assert!(
        rs_upd.nodes.iter().any(|(_, n)| n.role() == AkRole::Cell && n.row_index().is_some() && n.column_index().is_some()),
        "I9.5: results_view cells must carry row_index and column_index"
    );
    Ok(())
}

#[test]
fn modal_escape_restores_opener_focus_and_hygiene_invariants_hold() -> Result<(), String> {
    let mut app = ShellFixture::rich_workspace_app();
    app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
    app.sync_views();

    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let vp = vec2(1280.0, 800.0);

    // 1. Settle workspace and capture a real workspace widget ID (`status.zoom.fit`), then focus it.
    let mut last_meta = FrameInspectMeta::default();
    for step in 0..2 {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)), time: Some(f64::from(step) * 0.05), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            let mut views = std::mem::take(&mut app.egui_views);
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
            app.egui_views = views;
            last_meta = meta;
        });
        out.textures_delta.clear();
    }
    let opener_id = last_meta.find_by_widget_id("status.zoom.fit").ok_or("missing status.zoom.fit opener")?.egui_id;
    ctx.memory_mut(|m| m.request_focus(opener_id));

    // Render one non-modal frame with opener focused so opener is recorded.
    let raw_focused = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)), time: Some(0.15), ..Default::default() };
    let mut out = ctx.run_ui(raw_focused, |ui| {
        let mut views = std::mem::take(&mut app.egui_views);
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
        app.egui_views = views;
    });
    out.textures_delta.clear();
    assert!(ctx.memory(|m| m.has_focus(opener_id)), "opener must hold focus before modal opens");

    // 2. Open Preferences modal (`app_modals`), move focus away, then press Escape.
    let shortcuts_snap = app.shortcuts.clone();
    app.egui_views.app_modals.open_preferences(&shortcuts_snap, None);
    let raw_open = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)), time: Some(0.20), ..Default::default() };
    let mut out = ctx.run_ui(raw_open, |ui| {
        let mut views = std::mem::take(&mut app.egui_views);
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
        app.egui_views = views;
    });
    out.textures_delta.clear();
    ctx.memory_mut(|m| m.request_focus(egui::Id::unique("temp_inside_prefs_modal")));

    let raw_esc = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)),
        time: Some(0.25),
        events: vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        ..Default::default()
    };
    let mut esc_intents = PendingUiIntents::default();
    let mut out = ctx.run_ui(raw_esc, |ui| {
        let mut views = std::mem::take(&mut app.egui_views);
        let mut meta = FrameInspectMeta::default();
        let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut esc_intents);
        app.egui_views = views;
    });
    out.textures_delta.clear();
    let _ = esc_intents.commit_all_if_settled(&mut app, false);
    assert!(!app.egui_views.app_modals.preferences_open, "Escape must close Preferences modal");
    assert!(ctx.memory(|m| m.has_focus(opener_id)), "I3.2: Escape must restore focus to opener widget");

    // 3. Verify localized hygiene strings (`status.zoom.fit_tooltip` has no leaked command ID,
    // and `inspector.cvd.normal` replaces ad-hoc zh-CN override).
    let fit_tip = curvebook_ui_egui::tr("en", "status.zoom.fit_tooltip");
    assert!(!fit_tip.trim().is_empty() && fit_tip != "status.zoom.fit_tooltip", "fit tooltip must resolve from catalog: {fit_tip}");
    assert!(!fit_tip.contains("ui.zoom.fitSheet"), "I6.8: fit tooltip must not leak internal command ID: {fit_tip}");
    let cvd_zh = curvebook_ui_egui::tr("zh-CN", "inspector.cvd.normal");
    assert!(!cvd_zh.trim().is_empty() && cvd_zh != "inspector.cvd.normal", "zh-CN cvd label must resolve from catalog: {cvd_zh}");
    Ok(())
}

#[test]
fn command_palette_traps_tab_focus_and_restores_opener_on_escape() -> TestRes {
    let mut app = ShellFixture::rich_workspace_app();
    app.host_draws_menu_bar = false;
    let ctx = egui::Context::default();
    let vp = egui::vec2(1280.0, 800.0);
    let mut opener_id = None;
    let mut out =
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)), time: Some(0.0), ..Default::default() }, |ui| {
            let mut views = std::mem::take(&mut app.egui_views);
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
            opener_id = meta.find_by_widget_id("toolbar.analyze").map(|e| e.egui_id);
            app.egui_views = views;
        });
    out.textures_delta.clear();
    let opener_id = opener_id.ok_or("missing toolbar.analyze opener")?;
    ctx.memory_mut(|m| m.request_focus(opener_id));
    let mut out =
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)), time: Some(0.05), ..Default::default() }, |ui| {
            let mut views = std::mem::take(&mut app.egui_views);
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
            app.egui_views = views;
        });
    out.textures_delta.clear();

    app.canvas_dialogs.open_command_palette();
    app.egui_views.command_palette.just_opened = true;
    let mut allowed_ids = Vec::new();
    for step in 0..2 {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)),
                time: Some(0.10 + f64::from(step) * 0.05),
                ..Default::default()
            },
            |ui| {
                let mut views = std::mem::take(&mut app.egui_views);
                let mut meta = FrameInspectMeta::default();
                let mut intents = PendingUiIntents::default();
                let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
                allowed_ids = meta
                    .entries
                    .iter()
                    .filter(|e| e.widget_id == "palette.query" || e.widget_id.starts_with("palette.scope."))
                    .map(|e| e.egui_id)
                    .collect();
                app.egui_views = views;
            },
        );
        out.textures_delta.clear();
    }
    assert!(allowed_ids.len() >= 6, "expected query + 5 scope pills in palette");

    // Tab and Shift+Tab must remain trapped inside the Command Palette focus ring.
    // Each press moves exactly one stop: query -> 1st pill -> 2nd pill -> back to 1st pill.
    for (idx, (mods, expected_stop)) in [(egui::Modifiers::NONE, 1), (egui::Modifiers::NONE, 2), (egui::Modifiers::SHIFT, 1)].into_iter().enumerate()
    {
        let raw_tab = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)),
            time: Some(0.25 + (idx as f64) * 0.05),
            events: vec![egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: mods }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_tab, |ui| {
            let mut views = std::mem::take(&mut app.egui_views);
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
            app.egui_views = views;
        });
        out.textures_delta.clear();
        let focused = ctx.memory(|m| m.focused()).ok_or("focus lost inside Command Palette on Tab")?;
        assert!(allowed_ids.contains(&focused), "I3.3: Tab escaped Command Palette modal to {focused:?}");
        assert_eq!(allowed_ids.iter().position(|id| *id == focused), Some(expected_stop), "key press {idx} must move focus by one stop");
    }

    // Escape closes Command Palette and restores opener focus.
    let raw_esc = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)),
        time: Some(0.50),
        events: vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        ..Default::default()
    };
    let mut esc_intents = PendingUiIntents::default();
    let mut out = ctx.run_ui(raw_esc, |ui| {
        let mut views = std::mem::take(&mut app.egui_views);
        let mut meta = FrameInspectMeta::default();
        let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut esc_intents);
        app.egui_views = views;
    });
    out.textures_delta.clear();
    let _ = esc_intents.commit_all_if_settled(&mut app, false);
    assert!(!app.has_open_modal(), "Escape must close Command Palette");
    assert!(ctx.memory(|m| m.has_focus(opener_id)), "I3.2: Escape must restore focus to opener widget");
    Ok(())
}

#[test]
fn progress_modal_exposes_progress_indicator_live_polite_escape_cancel_and_disabled_reason() -> TestRes {
    let mut app = ShellFixture::rich_workspace_app();
    app.egui_views.progress_modal = Some(curvebook_ui_egui::egui_shell::center_stage::ProgressModalState {
        operation_label: String::from("Opening CurveBook Archive"),
        detail: String::from("Parsing 48 sheets…"),
        progress_0_to_1: Some(0.42),
        cancellable: true,
        cancel_requested: false,
    });
    let mut driver = ShellFixture::driver_at(app, 960.0, 600.0);
    assert!(driver.frame_meta().find_by_widget_id("modal.backdrop").is_some());
    assert!(driver.frame_meta().find_by_widget_id("modal.progress.card").is_some());
    let ak_nodes = driver.accesskit_tree().ok_or("missing AccessKit tree")?.nodes.as_slice();
    assert!(
        ak_nodes.iter().any(|(_, n)| n.role() == egui::accesskit::Role::ProgressIndicator && n.numeric_value() == Some(42.0)),
        "determinate ProgressModal must expose Role::ProgressIndicator with numeric value"
    );
    assert!(ak_nodes.iter().any(|(_, n)| n.live() == Some(egui::accesskit::Live::Polite)), "ProgressModal must expose Live::Polite status updates");
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(driver.state().app.egui_views.progress_modal.as_ref().is_some_and(|p| p.cancel_requested));
    let cancel_after = driver.frame_meta().find_by_widget_id("modal.progress.cancel").ok_or("missing cancel button after Esc")?;
    assert!(!cancel_after.enabled && cancel_after.disabled_reason.as_deref().is_some_and(|r| !r.trim().is_empty()));
    Ok(())
}
