//! Universal `egui_kittest` short-screen dialog & panel scroll-to-bottom layout invariants.
//!
//! Guards two high-value ergonomics invariants across CurveBook's `egui` shell:
//! 1. Short-screen (`800 × 480`) modals always keep footer actions (`OK`/`Cancel`/`Close`)
//!    inside the viewport bounds and expose non-empty accessible labels on recorded interactive
//!    controls.
//! 2. Cramped (`360 pt` tall) Navigator and Inspector docks scroll smoothly to reach their
//!    bottom-most controls inside the visible viewport.

use crate::prelude::*;
use egui::{MouseWheelSource, MouseWheelUnit};
use egui_kittest::Harness;

type TestRes = Result<(), String>;

struct LayoutKitState {
    app: UiApp,
    views: EguiShellViewState,
    meta: FrameInspectMeta,
}

fn build_rich_sample_app(extra_data_tables: usize) -> Result<(UiApp, SheetId, SheetId), String> {
    let mut session = Session::new();
    let cmds = [
        ("sheet.createData", json!({ "sheet_id": "xy-1", "kind": "xy", "cols": 2, "rows": 8, "auto_graph": false })),
        ("table.setXCells", json!({ "sheet_id": "xy-1", "values": [0.1, 0.3, 1.0, 3.0, 10.0, 30.0] })),
        (
            "table.setCells",
            json!({
                "sheet_id": "xy-1",
                "rows": [
                    [5.0, 6.0],
                    [15.0, 14.0],
                    [45.0, 48.0],
                    [78.0, 81.0],
                    [94.0, 96.0],
                    [99.0, 98.0]
                ]
            }),
        ),
        ("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "xy-1", "title": "Dose-Response Curve" })),
    ];
    for (cmd_id, params) in cmds {
        session.execute(cmd_id, params).map_err(|e| format!("{cmd_id}: {e}"))?;
    }
    for idx in 2..=(extra_data_tables + 1) {
        let sid = format!("xy-{idx}");
        let title = format!("Table {idx}");
        session
            .execute("sheet.createData", json!({ "sheet_id": sid, "title": title, "kind": "xy", "cols": 2, "rows": 4, "auto_graph": false }))
            .map_err(|e| format!("create {sid}: {e}"))?;
    }
    session.execute("sheet.select", json!({ "sheet_id": "g-1" })).map_err(|e| format!("select g-1: {e}"))?;

    let mut app = UiApp::from_session(session);
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.sync_views();
    Ok((app, SheetId::from("xy-1"), SheetId::from("g-1")))
}

fn build_shell_harness(size: Vec2, app: UiApp, views: EguiShellViewState) -> Harness<'static, LayoutKitState> {
    let mut harness = Harness::builder().with_size(size).allow_missing_glyphs().build_ui_state(
        |ui, st: &mut LayoutKitState| {
            let tokens = Tokens::from_theme_spec(&st.app.theme, &st.app.locale);
            tokens.apply_to_ctx(ui.ctx());
            tokens.apply_to_ui(ui);
            st.meta.begin_pass(ui.ctx());
            let mut intents = PendingUiIntents::new();
            let _ = render_egui_shell_frame(ui, &st.app, &mut st.views, &mut st.meta, &mut intents);
            let _ = intents.commit_if_settled(&mut st.app, ui.ctx().will_discard());
        },
        LayoutKitState { app, views, meta: FrameInspectMeta::new() },
    );
    harness.ctx.set_fonts(build_driver_font_definitions());
    harness.run_ok();
    harness
}

fn rect_within_viewport(r: Rect, viewport: Vec2) -> bool {
    let tol = 1.0_f32;
    r.width() > 1.0 && r.height() > 1.0 && r.left() >= -tol && r.top() >= -tol && r.right() <= viewport.x + tol && r.bottom() <= viewport.y + tol
}

fn is_interactive_role(role: &str) -> bool {
    matches!(role, "button" | "checkbox" | "radio" | "combobox" | "tab" | "menuitem" | "textbox" | "slider" | "switch" | "option")
}

fn assert_modal_short_screen_invariants(modal_name: &str, meta: &FrameInspectMeta, viewport: Vec2, required_footer_ids: &[&str]) -> TestRes {
    for &wid in required_footer_ids {
        let node = meta.find_by_widget_id(wid).ok_or_else(|| {
            let modal_ids: Vec<&str> = meta.entries.iter().map(|n| n.widget_id.as_str()).collect();
            format!("[{modal_name}] missing expected footer control `{wid}` at {}x{} (recorded: {modal_ids:?})", viewport.x, viewport.y)
        })?;
        assert!(
            rect_within_viewport(node.clipped_rect, viewport),
            "[{modal_name}] footer control `{wid}` rect {:?} escaped {}x{} viewport",
            node.clipped_rect,
            viewport.x,
            viewport.y
        );
    }

    for node in &meta.entries {
        if is_interactive_role(&node.role) {
            assert!(
                !node.label.trim().is_empty(),
                "[{modal_name}] interactive control `{}` (role `{}`) has empty accessible label",
                node.widget_id,
                node.role
            );
        }
    }
    Ok(())
}

#[test]
fn short_screen_dialogs_keep_footers_in_reach_and_controls_labeled() -> TestRes {
    let viewport = egui::vec2(800.0, 480.0);

    // 1. Preferences
    {
        let (app, _, _) = build_rich_sample_app(0)?;
        let mut views = EguiShellViewState::default();
        views.app_modals.open_preferences(&app.shortcuts, None);
        let h = build_shell_harness(viewport, app, views);
        assert_modal_short_screen_invariants("Preferences", &h.state().meta, viewport, &["modal.cancel", "modal.ok"])?;
    }

    // 2. Analyze Picker
    {
        let (mut app, data_id, _) = build_rich_sample_app(0)?;
        let doc = app.document().clone();
        assert!(app.canvas_dialogs.open_analyze_dialog(&doc, &data_id), "failed to open Analyze Picker");
        let h = build_shell_harness(viewport, app, EguiShellViewState::default());
        assert_modal_short_screen_invariants("Analyze Picker", &h.state().meta, viewport, &["modal.cancel", "modal.ok"])?;
    }

    // 3. Fit Modal (Nonlinear Regression)
    {
        let (mut app, data_id, _) = build_rich_sample_app(0)?;
        let doc = app.document().clone();
        let fit_spec = AnalysisSpec::new(
            "fit-short-screen",
            data_id.as_str(),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )
        .map_err(|e| format!("AnalysisSpec: {e}"))?;
        let _ = app.canvas_dialogs.open_edit_parameters_for_create(&doc, fit_spec, None);
        let h = build_shell_harness(viewport, app, EguiShellViewState::default());
        assert_modal_short_screen_invariants("Fit Modal", &h.state().meta, viewport, &["modal.cancel", "modal.ok"])?;
    }

    // 4. Change Graph Type
    {
        let (mut app, _, graph_id) = build_rich_sample_app(0)?;
        let doc = app.document().clone();
        let graph = doc.graph_sheet(&graph_id).ok_or("missing sample graph")?.clone();
        app.canvas_dialogs.change_graph_type.open_for_graph(&graph, &doc);
        app.canvas_dialogs.active_dialog = ActiveDialog::ChangeGraphType { graph_sheet_id: graph_id };
        let h = build_shell_harness(viewport, app, EguiShellViewState::default());
        assert_modal_short_screen_invariants("Change Graph Type", &h.state().meta, viewport, &["modal.cancel", "modal.ok"])?;
    }

    // 5. Export Figure
    {
        let (mut app, _, graph_id) = build_rich_sample_app(0)?;
        let doc = app.document().clone();
        app.canvas_dialogs.open_export_figure_for_doc(&doc, &graph_id);
        let h = build_shell_harness(viewport, app, EguiShellViewState::default());
        assert_modal_short_screen_invariants("Export Figure", &h.state().meta, viewport, &["modal.cancel", "modal.ok"])?;
    }

    // 6. Checkpoints
    {
        let (mut app, _, _) = build_rich_sample_app(0)?;
        let doc = app.document().clone();
        app.canvas_dialogs.open_checkpoints(&doc);
        let h = build_shell_harness(viewport, app, EguiShellViewState::default());
        let close_id = if h.state().meta.find_by_widget_id("modal.cancel").is_some() { "modal.cancel" } else { "modal.close" };
        assert_modal_short_screen_invariants("Checkpoints", &h.state().meta, viewport, &[close_id])?;
    }

    // 7. About CurveBook (lightweight panel per I5.5: closes via × / Esc, no OK button)
    {
        let (mut app, _, _) = build_rich_sample_app(0)?;
        app.canvas_dialogs.active_dialog = ActiveDialog::About;
        let h = build_shell_harness(viewport, app, EguiShellViewState::default());
        assert_modal_short_screen_invariants("About", &h.state().meta, viewport, &["dialog.about.close"])?;
    }

    Ok(())
}

fn scroll_panel_down(harness: &mut Harness<'_, LayoutKitState>, hover_pos: Pos2, steps: usize, delta_y: f32) {
    harness.input_mut().events.push(Event::PointerMoved(hover_pos));
    harness.step();
    for _ in 0..steps {
        harness.input_mut().events.push(Event::PointerMoved(hover_pos));
        harness.input_mut().events.push(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: Vec2::new(0.0, delta_y),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: MouseWheelSource::Wheel,
        });
        harness.step();
    }
    harness.run_ok();
}

#[test]
fn short_inspector_and_navigator_panels_scroll_to_last_control() -> TestRes {
    let viewport = egui::vec2(1280.0, 360.0);
    let (app, _, _) = build_rich_sample_app(14)?;
    let views = EguiShellViewState { leading_collapsed_rail: false, trailing_collapsed_rail: false, ..Default::default() };
    let mut h = build_shell_harness(viewport, app, views);

    let layout = h.state().views.last_shell_layout.ok_or("missing solved ResponsiveShellLayout")?;
    assert!(layout.leading_visible && !layout.leading_collapsed_to_rail, "Navigator must be visible and expanded");
    assert!(layout.trailing_visible && !layout.trailing_collapsed_to_rail, "Inspector must be visible and expanded");

    // 1. Navigator: verify scrolling down inside the cramped 360 pt viewport reaches the last sheet (`nav.sheet.g-1`).
    let nav_center = Pos2::new((layout.leading_dock_w_pt * 0.5).max(32.0), viewport.y * 0.65);
    let target_bottom_nav = "nav.sheet.g-1";
    let initial_nav_bottom_visible =
        h.state().meta.find_by_widget_id(target_bottom_nav).is_some_and(|n| rect_within_viewport(n.clipped_rect, viewport));
    let initial_first_nav_y = h.state().meta.find_by_widget_id("nav.sheet.xy-1").map(|n| n.clipped_rect.top());

    scroll_panel_down(&mut h, nav_center, 18, -80.0);

    let after_nav_node = h
        .state()
        .meta
        .find_by_widget_id(target_bottom_nav)
        .ok_or_else(|| format!("scrolling Navigator down at 360 pt height failed to bring `{target_bottom_nav}` into view"))?;
    assert!(
        rect_within_viewport(after_nav_node.clipped_rect, viewport),
        "Navigator bottom item `{target_bottom_nav}` rect {:?} not within {}x{} viewport after scrolling",
        after_nav_node.clipped_rect,
        viewport.x,
        viewport.y
    );
    if !initial_nav_bottom_visible && let Some(y0) = initial_first_nav_y {
        let scrolled_up = h.state().meta.find_by_widget_id("nav.sheet.xy-1").is_none_or(|n| n.clipped_rect.top() < y0 - 1.0);
        assert!(scrolled_up, "Navigator scroll offset did not advance when scrolling down");
    }

    // 2. Inspector: capture initial visible inspector controls on the right side, scroll down, and verify controls advance into view.
    let inspector_left_x = viewport.x - layout.trailing_dock_w_pt;
    let inspector_center = Pos2::new(inspector_left_x + layout.trailing_dock_w_pt * 0.5, viewport.y * 0.68);
    let inspector_nodes_before: Vec<(String, f32)> = h
        .state()
        .meta
        .entries
        .iter()
        .filter(|n| n.clipped_rect.left() >= inspector_left_x - 2.0 && n.clipped_rect.top() >= 110.0)
        .map(|n| (n.widget_id.clone(), n.clipped_rect.top()))
        .collect();
    assert!(!inspector_nodes_before.is_empty(), "expected visible Inspector controls inside trailing dock");

    scroll_panel_down(&mut h, inspector_center, 18, -80.0);

    let inspector_nodes_after: Vec<(String, Rect)> = h
        .state()
        .meta
        .entries
        .iter()
        .filter(|n| n.clipped_rect.left() >= inspector_left_x - 2.0 && n.clipped_rect.top() >= 110.0)
        .map(|n| (n.widget_id.clone(), n.clipped_rect))
        .collect();
    assert!(!inspector_nodes_after.is_empty(), "expected Inspector controls to remain visible after scrolling");

    // Verify scrolling actually moved content upward or revealed new bottom controls within viewport.
    let moved_or_revealed = inspector_nodes_after.iter().any(|(id, rect)| match inspector_nodes_before.iter().find(|(bid, _)| bid == id) {
        Some((_, prev_y)) => rect.top() < *prev_y - 1.0,
        None => rect_within_viewport(*rect, viewport),
    });
    assert!(
        moved_or_revealed,
        "Inspector panel at 360 pt height did not scroll to reveal lower controls (before={}, after={})",
        inspector_nodes_before.len(),
        inspector_nodes_after.len()
    );

    Ok(())
}

#[test]
fn toolbar_interpret_preserves_active_result_tab_and_narrow_strip_scrolls_active_tab() -> TestRes {
    let mut app = ShellFixture::rich_workspace_app();
    app.execute_command("sheet.select", json!({ "sheet_id": "rs-fit" })).map_err(|e| e.to_string())?;
    app.nav.inspector_open = false;
    app.egui_views.trailing_collapsed_rail = true;
    app.sync_views();

    let rs_tabs: Vec<String> =
        app.document().result_sheet(&SheetId::new("rs-fit")).ok_or("missing rs-fit")?.tabs.iter().map(|t| t.id.clone()).collect();
    assert!(rs_tabs.len() >= 3, "expected multi-tab fit result, got {rs_tabs:?}");

    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);
    assert_eq!(driver.state().app.canvas_dialogs.result_view.active_tab_index, 0);

    // Clicking toolbar Interpret must open/focus Interpret WITHOUT switching active Result tab to Residuals.
    driver.click_widget_id("toolbar.interpret")?;
    assert!(driver.state().app.nav.inspector_open && !driver.state().views.trailing_collapsed_rail, "Interpret panel must open");
    assert_eq!(driver.state().app.canvas_dialogs.result_view.active_tab_index, 0, "toolbar.interpret must preserve the active Result tab");

    // Explicit diagnostic jump with `tab_id` (used by Inspect Details links) must still switch tabs.
    let target_idx = rs_tabs.len() - 1;
    let target_tab_id = rs_tabs[target_idx].clone();
    curvebook_ui_egui::dispatch_ui_command(
        &mut driver.state_mut().app,
        "ui.result.inspectDiagnostics",
        &json!({ "result_sheet_id": "rs-fit", "tab_id": target_tab_id }),
    )?;
    driver.run_settled();
    assert_eq!(driver.state().app.canvas_dialogs.result_view.active_tab_index, target_idx);

    // Active tab must auto-scroll into view when viewport narrows to 1280x800 and 640x420,
    // and settle without continuous repaint retries (V9.4).
    let active_tab_wid = format!("result.tab.{target_tab_id}");
    for &(w, h) in &[(1280.0_f64, 800.0_f64), (640.0, 420.0)] {
        driver.set_viewport(ViewportMetrics::new(w, h, 1.0));
        driver.run_settled();
        assert_eq!(
            driver.state().views.results_view.tab_strip_scroll_retries,
            0,
            "{w}x{h}: Result tab strip must converge without lingering repaint retries (V9.4)"
        );
        // Run additional idle frames to confirm the active tab remains rendered and retries stay 0.
        driver.run_settled();
        assert_eq!(driver.state().views.results_view.tab_strip_scroll_retries, 0);
        let tab_entry = driver
            .frame_meta()
            .find_by_widget_id(&active_tab_wid)
            .ok_or_else(|| format!("{w}x{h}: active Result tab `{active_tab_wid}` vanished into overflow instead of auto-scrolling into view"))?;
        assert!(
            tab_entry.clipped_rect.width() >= 24.0 && tab_entry.clipped_rect.height() >= 20.0,
            "{w}x{h}: active Result tab `{active_tab_wid}` clipped: {:?}",
            tab_entry.clipped_rect
        );
    }
    Ok(())
}
