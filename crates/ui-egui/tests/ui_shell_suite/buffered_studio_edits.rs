//! Integration tests for buffered small-edit bursts in the Trailing Studio (`R17.10`, `#125`):
//! spinner flush boundaries, whole-struct overlays on axes & multivariate controls, and layout
//! margin stepper + stable-`item_id` panel-size flush on selection switch.

use crate::prelude::*;

use crate::studio_and_footer::{click_studio_inspector, scroll_inspector_for_studio_test, seed_r10_40_inspector_app};

type BoxRes = Result<(), Box<dyn std::error::Error>>;

#[test]
fn spinner_pending_step_flushes_on_panel_close_selection_and_os_focus_loss() -> BoxRes {
    let app = seed_r10_40_inspector_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    let g_xy = SheetId::new("g-xy-40");

    let series_size = |d: &EguiHumanPathDriver<'_, ShellTestState>, idx: usize| -> Result<f64, Box<dyn std::error::Error>> {
        let gs = d.state().app.document().graph_sheet(&g_xy).ok_or("missing g-xy-40")?;
        match &gs.spec.series[idx].gdo {
            curvebook_doc::GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } => Ok(m.size_pt),
            other => Err(format!("unexpected gdo: {other:?}").into()),
        }
    };
    let focus_symbol_size = |d: &mut EguiHumanPathDriver<'_, ShellTestState>| -> BoxRes {
        click_studio_inspector(d, "inspector.graph.symbol_size_pt")?;
        d.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
        Ok(())
    };

    // 1. Collapse studio while symbol_size_pt step is pending -> saved to series 0.
    let s0_start = series_size(&driver, 0)?;
    let s1_start = series_size(&driver, 1)?;
    focus_symbol_size(&mut driver)?;
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    assert!(driver.state().views.trailing_studio.has_effective_pending_edit(driver.state().app.document()));
    assert!((series_size(&driver, 0)? - s0_start).abs() < 1e-6);
    driver.click_widget_id("inspector.collapse_rail")?;
    assert!((series_size(&driver, 0)? - (s0_start + 1.0)).abs() < 1e-6, "collapse studio must flush pending step");
    driver.click_widget_id("inspector.expand_rail")?;

    // 2. Switch tab while symbol_size_pt step is pending -> saved to series 0.
    let s0_after_collapse = series_size(&driver, 0)?;
    focus_symbol_size(&mut driver)?;
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    driver.click_widget_id("inspector.graph.tab.axes")?;
    assert!((series_size(&driver, 0)? - (s0_after_collapse + 1.0)).abs() < 1e-6, "tab switch must flush pending step");
    driver.click_widget_id("inspector.graph.tab.data")?;

    // 3. Switch series while series 0 step is pending -> saved to series 0, series 1 untouched.
    let s0_after_tab = series_size(&driver, 0)?;
    focus_symbol_size(&mut driver)?;
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    click_studio_inspector(&mut driver, "inspector.graph.series.1")?;
    assert!((series_size(&driver, 0)? - (s0_after_tab + 1.0)).abs() < 1e-6, "series switch must flush to original series 0");
    assert!((series_size(&driver, 1)? - s1_start).abs() < 1e-6, "series 1 must stay untouched");
    click_studio_inspector(&mut driver, "inspector.graph.series.0")?;

    // 4. Switch sheet while step is pending -> saved to original sheet g-xy-40.
    let s0_after_series = series_size(&driver, 0)?;
    focus_symbol_size(&mut driver)?;
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    let _ = driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "g-col-40" }))?;
    driver.run_settled();
    assert!((series_size(&driver, 0)? - (s0_after_series + 1.0)).abs() < 1e-6, "sheet switch must flush to original graph sheet");

    // 5. Lose OS window focus while step is pending -> flushed immediately.
    let _ = driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "g-xy-40" }))?;
    driver.run_settled();
    let s0_after_sheet = series_size(&driver, 0)?;
    focus_symbol_size(&mut driver)?;
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    assert!(driver.state().views.trailing_studio.has_effective_pending_edit(driver.state().app.document()));
    driver.dispatch_events(vec![egui::Event::WindowFocused(false)]);
    assert!((series_size(&driver, 0)? - (s0_after_sheet + 1.0)).abs() < 1e-6, "OS focus loss must flush pending step immediately");
    assert!(!driver.state().views.trailing_studio.has_effective_pending_edit(driver.state().app.document()));
    Ok(())
}

#[test]
fn minor_ticks_and_mv_radius_survive_sibling_whole_struct_edits() -> BoxRes {
    // Part A: Axes minor_ticks stepper + sibling add_tick.save + anchor no-op + pause Undo/Redo.
    let app = seed_r10_40_inspector_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    let g_xy = SheetId::new("g-xy-40");

    driver.click_widget_id("inspector.graph.tab.axes")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.target.Y")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.advanced_toggle")?;

    // + + - - returns to anchor -> 0 undo entries.
    let undo_0 = driver.state().app.session().undo_depth();
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.minus")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.minus")?;
    driver.advance_time(0.6);
    assert_eq!(driver.state().app.session().undo_depth(), undo_0, "+ + - - must produce 0 undo entries");

    // + + + then pause -> 1 undo step -> 1 Undo / 1 Redo.
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    assert_eq!(driver.state().app.session().undo_depth(), undo_0, "minor_ticks burst must buffer before pause");
    driver.advance_time(0.6);
    assert_eq!(driver.state().app.session().undo_depth(), undo_0 + 1, "minor_ticks burst must commit as 1 undo step");
    assert_eq!(driver.state().app.document().graph_sheet(&g_xy).ok_or("g-xy-40")?.spec.y_axis.segments[0].minor_ticks_per_interval, 3);
    driver.click_widget_id("toolbar.undo")?;
    assert_eq!(driver.state().app.document().graph_sheet(&g_xy).ok_or("g-xy-40")?.spec.y_axis.segments[0].minor_ticks_per_interval, 0);
    driver.click_widget_id("toolbar.redo")?;
    assert_eq!(driver.state().app.document().graph_sheet(&g_xy).ok_or("g-xy-40")?.spec.y_axis.segments[0].minor_ticks_per_interval, 3);

    // + + + then immediately add_tick.save -> both minor_ticks=6 and new tick=50 survive!
    scroll_inspector_for_studio_test(&mut driver, "inspector.graph.axes.add_tick.value")?;
    driver.click_widget_id("inspector.graph.axes.add_tick.value")?;
    driver.type_text("50")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.add_tick.save")?;
    {
        let y = &driver.state().app.document().graph_sheet(&g_xy).ok_or("g-xy-40")?.spec.y_axis;
        assert_eq!(y.segments[0].minor_ticks_per_interval, 6, "buffered minor_ticks must survive sibling add_tick.save");
        assert!(y.additional_ticks.iter().any(|t| (t.value - 50.0).abs() < 1e-6), "new additional tick must survive alongside buffered minor_ticks");
    }

    // Part B: Non-axis whole-struct overlay (MV min_radius spinner -> immediately toggle confidence ellipses).
    let mut mv_doc = ProjectDocument::new("MV Overlay Test")?;
    let mut mv = MultipleVariablesTable::new(3, 4)?;
    mv.variables[0].title = String::from("X");
    mv.variables[1].title = String::from("Y");
    mv.variables[2].title = String::from("Size");
    for r in 0..4 {
        mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
        mv.variables[1].cells[r] = Cell::number((r + 1) as f64 * 2.0);
        mv.variables[2].cells[r] = Cell::number((r + 1) as f64 * 3.0);
    }
    mv_doc.add_data_sheet(DataSheet::new("mv-ov", "MV Data", TableArchetype::MultipleVariables(mv))?)?;
    let mut mv_app = UiApp::from_session(Session::from_document(mv_doc));
    mv_app.host_draws_menu_bar = false;
    mv_app.nav.welcome.open = false;
    mv_app.egui_views.launcher_open = false;
    mv_app.nav.inspector_open = true;
    mv_app.egui_views.trailing_collapsed_rail = false;
    let _ = mv_app.execute_command(
        "graph.create",
        json!({ "sheet_id": "g-mv-ov", "data_sheet_id": "mv-ov", "kind": "multiple_variables", "title": "MV Plot" }),
    )?;
    let _ = mv_app.execute_command("sheet.select", json!({ "sheet_id": "g-mv-ov" }))?;
    mv_app.sync_views();
    let mv_tokens = Tokens::from_theme_spec(&mv_app.theme, &mv_app.locale);
    let mut mv_driver =
        make_shell_driver_with_state(ShellTestState::new(mv_app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), mv_tokens);
    let g_mv = SheetId::new("g-mv-ov");

    click_studio_inspector(&mut mv_driver, "inspector.graph.data.advanced_toggle")?;
    click_studio_inspector(&mut mv_driver, "inspector.graph.mv.size_variable")?;
    let orig_min_r = match mv_driver.state().app.document().graph_sheet(&g_mv).ok_or("g-mv-ov")?.spec.multivariate.as_ref().ok_or("mv")?.size {
        curvebook_doc::SizeChannelMapping::Variable { min_radius_pt, .. } => min_radius_pt,
        other => return Err(format!("expected Variable size, got {other:?}").into()),
    };
    // Focus mv.min_radius chip (click -> Escape) and step ArrowUp x2.
    click_studio_inspector(&mut mv_driver, "inspector.graph.mv.min_radius")?;
    mv_driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    mv_driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    mv_driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    assert!(mv_driver.state().views.trailing_studio.has_effective_pending_edit(mv_driver.state().app.document()));
    // Immediately click sibling confidence_ellipses checkbox (whole-struct multivariate update).
    click_studio_inspector(&mut mv_driver, "inspector.graph.mv.confidence_ellipses")?;
    {
        let enc = mv_driver.state().app.document().graph_sheet(&g_mv).ok_or("g-mv-ov")?.spec.multivariate.as_ref().ok_or("mv")?;
        assert!(enc.show_confidence_ellipses, "sibling confidence_ellipses toggle must apply");
        match enc.size {
            curvebook_doc::SizeChannelMapping::Variable { min_radius_pt, .. } => {
                assert!(
                    (min_radius_pt - (orig_min_r + 2.0)).abs() < 1e-6,
                    "pending mv_min_radius must survive sibling whole-struct edit, got {min_radius_pt}"
                );
            }
            other => return Err(format!("expected Variable size, got {other:?}").into()),
        }
    }
    Ok(())
}

#[test]
fn layout_margin_stepper_and_panel_size_flush_on_selection_switch() -> BoxRes {
    let mut app = seed_r10_40_inspector_app()?;
    let _ = app.execute_command("layout.create", json!({ "sheet_id": "lay-r17", "title": "Layout R17" }))?;
    let _ = app.execute_command("layout.addPanel", json!({ "sheet_id": "lay-r17", "kind": "graph", "graph_sheet_id": "g-xy-40" }))?;
    let _ = app.execute_command("layout.addPanel", json!({ "sheet_id": "lay-r17", "kind": "graph", "graph_sheet_id": "g-col-40" }))?;
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": "lay-r17" }))?;
    app.sync_views();

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);
    let lay_id = SheetId::new("lay-r17");
    let panel_bounds = |d: &EguiHumanPathDriver<'_, ShellTestState>, idx: usize| -> Result<curvebook_doc::RectPt, Box<dyn std::error::Error>> {
        let ls = d.state().app.document().layout_sheet(&lay_id).ok_or("lay-r17")?;
        match ls.spec.items[idx] {
            curvebook_doc::LayoutItem::LiveGraph { bounds_pt, .. } => Ok(bounds_pt),
            _ => Err("expected LiveGraph".into()),
        }
    };

    // 1. + + - - returns to anchor -> 0 undo entries.
    let undo_0 = driver.state().app.session().undo_depth();
    driver.click_widget_id("inspector.layout.margin.inc")?;
    driver.click_widget_id("inspector.layout.margin.inc")?;
    driver.click_widget_id("inspector.layout.margin.dec")?;
    driver.click_widget_id("inspector.layout.margin.dec")?;
    driver.advance_time(0.6);
    assert_eq!(driver.state().app.session().undo_depth(), undo_0, "layout margin + + - - must produce 0 undo entries");

    // 2. + + + then 0.6s pause -> 1 undo step -> 1 Undo restores original -> 1 Redo restores final.
    let b0_orig = panel_bounds(&driver, 0)?;
    driver.click_widget_id("inspector.layout.margin.inc")?;
    driver.click_widget_id("inspector.layout.margin.inc")?;
    driver.click_widget_id("inspector.layout.margin.inc")?;
    assert_eq!(driver.state().app.session().undo_depth(), undo_0, "margin burst must buffer before pause");
    driver.advance_time(0.6);
    assert_eq!(driver.state().app.session().undo_depth(), undo_0 + 1, "margin burst must commit as 1 undo step");
    let b0_final = panel_bounds(&driver, 0)?;
    assert_ne!(b0_final, b0_orig);
    driver.click_widget_id("toolbar.undo")?;
    assert_eq!(panel_bounds(&driver, 0)?, b0_orig, "1 Undo must restore original layout bounds");
    driver.click_widget_id("toolbar.redo")?;
    assert_eq!(panel_bounds(&driver, 0)?, b0_final, "1 Redo must restore final layout bounds");

    // 3. Dirty LayoutPanelSizeDraft keyed by stable item_id flushes to panel A when selection switches to panel B.
    let item_a_id = driver.state().app.document().layout_sheet(&lay_id).ok_or("lay-r17")?.spec.items[0].id().to_owned();
    let b_a_before = panel_bounds(&driver, 0)?;
    let b_b_before = panel_bounds(&driver, 1)?;
    driver.state_mut().views.canvas_view.selected_panel_index = Some(0);
    driver.state_mut().views.trailing_studio.layout.panel_size_draft = Some(curvebook_ui_egui::egui_shell::trailing_studio::LayoutPanelSizeDraft {
        sheet_id: lay_id.clone(),
        item_id: item_a_id,
        panel_index: 0,
        width_pt: b_a_before.width + 42.0,
        height_pt: b_a_before.height,
        dragging_w: false,
        dragging_h: false,
        editing_w: true,
        editing_h: false,
    });
    assert!(driver.state().views.trailing_studio.has_effective_pending_edit(driver.state().app.document()));
    // Switch selection to panel B -> panel A must flush cleanly and panel B must remain untouched.
    driver.state_mut().views.canvas_view.selected_panel_index = Some(1);
    driver.run_settled();
    let b_a_after = panel_bounds(&driver, 0)?;
    let b_b_after = panel_bounds(&driver, 1)?;
    assert!((b_a_after.width - (b_a_before.width + 42.0)).abs() < 1e-6, "panel A width must flush on selection switch");
    assert!((b_b_after.width - b_b_before.width).abs() < 1e-6, "panel B width must remain untouched");
    Ok(())
}

#[test]
fn two_buffered_controls_survive_one_shot_journal_failure_and_retry_in_order() -> BoxRes {
    use std::cell::Cell as StdCell;
    use std::rc::Rc;

    let mut app = seed_r10_40_inspector_app()?;
    // Pass 1 F1 aligned default XY graphs to points-only; enable a connecting line so line_width_pt is active.
    app.execute_command("graph.setSeries", json!({ "sheet_id": "g-xy-40", "all_series": true, "connecting_line": { "kind": "PointToPoint" } }))?;
    app.sync_views();
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut state = ShellTestState::new(app).with_merge_passes();
    state.auto_commit = false;
    let mut driver = make_shell_driver_with_state(state, ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);

    let fail_next_journal = Rc::new(StdCell::new(false));
    let fail_flag = Rc::clone(&fail_next_journal);
    let sim_time = Rc::new(StdCell::new(0.0_f64));
    let time_flag = Rc::clone(&sim_time);

    // Mirror the native desktop host preflush + batch commit + rollback + restore_failed_flush protocol.
    driver.set_post_frame_hook(move |st, settled| {
        if !settled {
            return;
        }
        st.app.egui_views = st.views.clone();
        if !st.intents.is_empty() {
            let staged_this_frame = st.app.egui_views.trailing_studio.take_staged_this_frame();
            let _ = time_flag.get();
            let mut preflush_failed = false;
            loop {
                let doc = st.app.document().clone();
                let next_cmd = if staged_this_frame {
                    st.app.egui_views.trailing_studio.take_next_queued_buffered_command(&doc)
                } else {
                    st.app.egui_views.trailing_studio.take_pending_buffered_command(&doc)
                };
                let Some((cmd_id, params)) = next_cmd else {
                    break;
                };
                let snap = st.app.snapshot_for_rollback();
                let res = st.app.execute_command(cmd_id, params);
                if res.is_err() || fail_flag.replace(false) {
                    st.app.restore_rollback_snapshot(snap);
                    st.app.egui_views.trailing_studio.restore_failed_flush(None);
                    preflush_failed = true;
                    break;
                }
                st.app.egui_views.trailing_studio.acknowledge_flushed_edits();
            }
            if preflush_failed {
                st.app.egui_views.trailing_studio.restore_failed_flush(None);
                st.intents.clear();
            } else {
                let snap = st.app.snapshot_for_rollback();
                let batch = st.intents.commit_all_if_settled(&mut st.app, false);
                if batch.first_error().is_some() || fail_flag.replace(false) {
                    st.app.restore_rollback_snapshot(snap);
                    st.app.egui_views.trailing_studio.restore_failed_flush(None);
                } else {
                    st.app.egui_views.trailing_studio.acknowledge_flushed_edits();
                }
            }
        }
        st.views = st.app.egui_views.clone();
    });

    let g_xy = SheetId::new("g-xy-40");
    let series_metrics = |d: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<(f64, f64), Box<dyn std::error::Error>> {
        let doc = d.state().app.document();
        let gs = doc.graph_sheet(&g_xy).ok_or("missing g-xy-40")?;
        let s = &gs.spec.series[0];
        let fig = curvebook_chart::resolve_figure_style(doc, &gs.spec);
        match &s.gdo {
            curvebook_doc::GraphicalDataObject::ScatterAndLine { marker: Some(m), line: Some(l), .. } => {
                // `CB-1813`: line width steps from the drawn figure-style width (1.0 pt on default UnifiedV1).
                let drawn_lw = fig.resolve_data_line_pt(l.stroke_width_pt, 1.5, s.style_overrides.line_stroke_width_pt);
                Ok((m.size_pt, drawn_lw))
            }
            other => Err(format!("unexpected gdo: {other:?}").into()),
        }
    };
    let (s0, lw0) = series_metrics(&driver)?;

    // 1. Nudge control A (symbol_size_pt +2) -> stays buffered.
    click_studio_inspector(&mut driver, "inspector.graph.symbol_size_pt")?;
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    assert!(driver.state().views.trailing_studio.buffered.pending_edit.is_some());
    assert_eq!(series_metrics(&driver)?, (s0, lw0));

    // 2. Arm a one-shot journal failure when focus moves to control B (lost-focus direct commit),
    // verifying retain_pending_for_direct_commit keeps A intact, then arm a second failure when
    // editing control B before A's retry expires.
    fail_next_journal.set(true);
    click_studio_inspector(&mut driver, "inspector.graph.line_width_pt")?;
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(series_metrics(&driver)?, (s0, lw0), "doc must roll back on lost-focus journal failure");
    assert!(driver.state().views.trailing_studio.buffered.pending_edit.is_some(), "control A must survive lost-focus journal failure");

    fail_next_journal.set(true);
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);

    // Document must still be unchanged (journal failed), AND BOTH A (queued) and B (pending) must be preserved in order!
    assert_eq!(series_metrics(&driver)?, (s0, lw0), "doc must roll back on one-shot journal failure");
    assert_eq!(
        driver.state().views.trailing_studio.buffered.queued_pending_edits.len(),
        1,
        "earlier buffered control A must remain queued after transition failure"
    );
    assert!(driver.state().views.trailing_studio.buffered.pending_edit.is_some(), "newer buffered control B must remain active in pending_edit");
    assert!(driver.state().views.trailing_studio.has_effective_pending_edit(driver.state().app.document()));

    // 3. Journal recovers -> advancing time past pause retries BOTH edits in order and commits both to the document.
    sim_time.set(0.6);
    driver.advance_time(0.6);
    let (s_after, lw_after) = series_metrics(&driver)?;
    assert!((s_after - (s0 + 2.0)).abs() < 1e-6, "control A symbol_size_pt must commit after retry: expected {}, got {s_after}", s0 + 2.0);
    assert!((lw_after - (lw0 + 0.5)).abs() < 1e-6, "control B line_width_pt must commit after retry: expected {}, got {lw_after}", lw0 + 0.5);
    assert!(driver.state().views.trailing_studio.buffered.queued_pending_edits.is_empty());
    assert!(driver.state().views.trailing_studio.buffered.pending_edit.is_none());
    assert!(driver.state().views.trailing_studio.buffered.flushing_pending_edits.is_empty());
    Ok(())
}

#[test]
fn two_same_axis_buffered_edits_survive_journal_failure_and_timed_retry() -> BoxRes {
    use std::cell::Cell as StdCell;
    use std::rc::Rc;

    let app = seed_r10_40_inspector_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut state = ShellTestState::new(app).with_merge_passes();
    state.auto_commit = false;
    let mut driver = make_shell_driver_with_state(state, ViewportMetrics::new(1280.0, 900.0, 1.0), tokens);

    let fail_next_journal = Rc::new(StdCell::new(false));
    let fail_flag = Rc::clone(&fail_next_journal);

    driver.set_post_frame_hook(move |st, settled| {
        if !settled {
            return;
        }
        st.app.egui_views = st.views.clone();
        if !st.intents.is_empty() {
            let staged_this_frame = st.app.egui_views.trailing_studio.take_staged_this_frame();
            let mut preflush_failed = false;
            loop {
                let doc = st.app.document().clone();
                let next_cmd = if staged_this_frame {
                    st.app.egui_views.trailing_studio.take_next_queued_buffered_command(&doc)
                } else {
                    st.app.egui_views.trailing_studio.take_pending_buffered_command(&doc)
                };
                let Some((cmd_id, params)) = next_cmd else {
                    break;
                };
                let snap = st.app.snapshot_for_rollback();
                let res = st.app.execute_command(cmd_id, params);
                if res.is_err() || fail_flag.replace(false) {
                    st.app.restore_rollback_snapshot(snap);
                    st.app.egui_views.trailing_studio.restore_failed_flush(None);
                    preflush_failed = true;
                    break;
                }
                st.app.egui_views.trailing_studio.acknowledge_flushed_edits();
            }
            if preflush_failed {
                st.app.egui_views.trailing_studio.restore_failed_flush(None);
                st.intents.clear();
            } else {
                let snap = st.app.snapshot_for_rollback();
                let batch = st.intents.commit_all_if_settled(&mut st.app, false);
                if batch.first_error().is_some() || fail_flag.replace(false) {
                    st.app.restore_rollback_snapshot(snap);
                    st.app.egui_views.trailing_studio.restore_failed_flush(None);
                } else {
                    st.app.egui_views.trailing_studio.acknowledge_flushed_edits();
                }
            }
        }
        st.views = st.app.egui_views.clone();
    });

    let g_xy = SheetId::new("g-xy-40");
    let y_axis_metrics = |d: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<(f64, u8), Box<dyn std::error::Error>> {
        let y = &d.state().app.document().graph_sheet(&g_xy).ok_or("missing g-xy-40")?.spec.y_axis;
        Ok((y.stroke_width_pt, y.segments[0].minor_ticks_per_interval))
    };
    let (sw0, mt0) = y_axis_metrics(&driver)?;

    driver.click_widget_id("inspector.graph.tab.axes")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.target.Y")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.advanced_toggle")?;

    // 1. Nudge Y-axis stroke_width_pt (+0.50 -> sw0 + 0.50) and keep it buffered.
    click_studio_inspector(&mut driver, "inspector.graph.axes.stroke_width_pt")?;
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    assert!(driver.state().views.trailing_studio.buffered.pending_edit.is_some());
    assert_eq!(y_axis_metrics(&driver)?, (sw0, mt0));

    // 2. Arm a one-shot journal failure and click minor_ticks.plus twice (same Y axis!) before pause expires.
    fail_next_journal.set(true);
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    assert_eq!(y_axis_metrics(&driver)?, (sw0, mt0), "doc must remain rolled back after journal failure");
    assert_eq!(
        driver.state().views.trailing_studio.buffered.queued_pending_edits.len(),
        1,
        "earlier Y-axis stroke_width edit must stay queued ahead of minor_ticks"
    );
    assert!(driver.state().views.trailing_studio.buffered.pending_edit.is_some(), "newer Y-axis minor_ticks edit must stay in pending_edit");

    // 3. Timed retry flushes both queued stroke_width and active minor_ticks sequentially without overwriting stroke_width.
    driver.advance_time(0.6);
    let (sw_after, mt_after) = y_axis_metrics(&driver)?;
    assert!(
        (sw_after - (sw0 + 1.0)).abs() < 1e-6,
        "timed retry of minor_ticks must preserve queued Y-axis stroke_width_pt ({} -> {}), got {sw_after}",
        sw0,
        sw0 + 1.0
    );
    assert_eq!(mt_after, mt0 + 2, "minor_ticks must also commit to Y-axis");
    assert!(driver.state().views.trailing_studio.buffered.queued_pending_edits.is_empty());
    assert!(driver.state().views.trailing_studio.buffered.pending_edit.is_none());
    assert!(driver.state().views.trailing_studio.buffered.flushing_pending_edits.is_empty());
    Ok(())
}

/// `CB-1154`: info-notes typing is buffered while the editor keeps focus, so every engine entry
/// point (here the control protocol and the typed path) must commit it before running.
#[test]
fn buffered_info_notes_are_committed_before_control_and_typed_commands_run() -> BoxRes {
    let notes = |app: &UiApp| app.document().info_sheet(&SheetId::new("info-1")).map(|s| s.notes_markdown.clone());
    let seed = || -> Result<UiApp, Box<dyn std::error::Error>> {
        let mut doc = ProjectDocument::new("Notes Flush")?;
        let mut info = InfoSheet::new_preseeded("info-1", "Study Info")?;
        info.notes_markdown = String::from("Initial");
        doc.add_info_sheet(info)?;
        doc.active_sheet_id = Some(SheetId::new("info-1"));
        let mut app = UiApp::from_session(Session::from_document(doc));
        app.sync_views();
        app.focus_widget_id = Some(String::from("info.notes"));
        text_input(&mut app, " Lot 42 thawed 2x")?;
        assert_eq!(notes(&app).as_deref(), Some("Initial"), "typing stays buffered while the notes editor has focus");
        Ok(app)
    };

    // Control protocol: save with the editor still focused, then reopen the saved file.
    let dir = temp_dir("cb-1154-notes")?;
    let path = dir.path().join("notes.curvebook");
    let mut app = seed()?;
    let resp = call_control(&mut app, &json!({ "id": "s1", "method": "project.save", "params": { "path": path.to_string_lossy() } }))?;
    assert_eq!(resp["ok"], json!(true), "control save failed: {resp}");
    assert_eq!(app.focus_widget_id.as_deref(), Some("info.notes"));
    let mut reopened = UiApp::new();
    reopened.execute_command("project.open", json!({ "path": path.to_string_lossy() }))?;
    assert_eq!(notes(&reopened).as_deref(), Some("Initial Lot 42 thawed 2x"), "saved file must hold the typed notes");

    // Typed engine path: any command commits the buffered text first.
    let mut typed = seed()?;
    let cmd = curvebook_engine::EngineCommand::decode_wire("sheet.select", json!({ "sheet_id": "info-1" }))?;
    typed.execute_typed(cmd)?;
    assert_eq!(notes(&typed).as_deref(), Some("Initial Lot 42 thawed 2x"));
    Ok(())
}

#[test]
fn axes_inspector_tick_and_title_font_size_spinners_and_reset() -> BoxRes {
    let app = seed_r10_40_inspector_app()?;
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes(), ViewportMetrics::new(1440.0, 960.0, 1.0), tokens);
    let graph_id = SheetId::new("g-xy-40");

    let font_roles = |d: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<(Option<f64>, Option<f64>), Box<dyn std::error::Error>> {
        let gs = d.state().app.document().graph_sheet(&graph_id).ok_or("missing g-xy-40")?;
        Ok((gs.spec.figure_style.type_roles.tick_pt, gs.spec.figure_style.type_roles.axis_title_pt))
    };
    assert_eq!(font_roles(&driver)?, (None, None));

    driver.click_widget_id("inspector.graph.tab.axes")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.advanced_toggle")?;

    // 1. Reduce Tick Label Size (default 8.5 -> 6.5 pt) via keyboard stepping and pause-commit.
    click_studio_inspector(&mut driver, "inspector.graph.axes.tick_font_size_pt")?;
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    driver.press_egui_key(egui::Key::ArrowDown, egui::Modifiers::NONE);
    driver.press_egui_key(egui::Key::ArrowDown, egui::Modifiers::NONE);
    driver.advance_time(0.6);
    assert_eq!(font_roles(&driver)?, (Some(6.5), None));

    // 2. Increase Axis Title Size (default 10.0 -> 12.0 pt).
    click_studio_inspector(&mut driver, "inspector.graph.axes.title_font_size_pt")?;
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    driver.advance_time(0.6);
    assert_eq!(font_roles(&driver)?, (Some(6.5), Some(12.0)));

    // 3. Reset Sizes restores both overrides to None (profile default).
    click_studio_inspector(&mut driver, "inspector.graph.axes.reset_font_sizes")?;
    assert_eq!(font_roles(&driver)?, (None, None));
    Ok(())
}
