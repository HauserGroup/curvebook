//! Unit tests for `CenterStage` bottom diagnostic/clipping/linked-region banners.

use curvebook_doc::{AnalysisKind, AnalysisSpec, ChecklistStatus, NonlinearFitSpec, ProjectDocument, ResultSheet, ResultStatus};
use egui::{Pos2, Rect, vec2};

use crate::theme::UiThemeMode;

use super::{
    AssumptionDiagnosticBanner, BottomBannerKind, BottomBannerSpec, EguiShellViewState, FrameInspectMeta, GraphBannerNotice, PendingUiIntents,
    ProjectReopenRollup, SheetId, Tokens, UiApp, cached_project_reopen_rollup, is_banner_dismissed, measure_bottom_banner_height_pt,
    quiet_result_note_text, render_bottom_banner, result_diagnostic_banner_key,
};

#[test]
fn quiet_result_note_text_strips_lecturing_exclamations_and_prescriptions() {
    let factual = "The control's own variation isn't in this test. Comparing with the control directly would include it.";
    assert_eq!(quiet_result_note_text(factual, "Control normalisation"), factual);

    let exclaim = "Residuals deviate from normality!";
    let quiet = quiet_result_note_text(exclaim, "Normality");
    assert!(!quiet.contains('!') && quiet.contains("Residuals deviate from normality"));

    for lecturing in [
        "You should switch to another method.",
        "Be careful when interpreting this result!",
        "Use nonparametric testing instead.",
        "Use Spearman correlation here.",
    ] {
        let out = quiet_result_note_text(lecturing, "Assumption check");
        let lower = out.to_ascii_lowercase();
        assert!(
            !out.contains('!')
                && !lower.contains("you should")
                && !lower.contains("be careful")
                && !lower.contains("nonparametric")
                && !lower.contains("spearman"),
            "lecturing/prescriptive text leaked: {out}"
        );
    }
}

#[test]
fn cb_1330_reopen_rollup_cache_reuses_arc_and_invalidates_on_mutation_seq() {
    use std::sync::Arc;

    let mut app = UiApp::new();
    let ctx = egui::Context::default();
    let mut r1 = Arc::new(ProjectReopenRollup::default());
    let mut r2 = Arc::clone(&r1);
    let mut out = ctx.run_ui(egui::RawInput::default(), |_ui| {
        r1 = cached_project_reopen_rollup(&ctx, &app);
        r2 = cached_project_reopen_rollup(&ctx, &app);
    });
    out.textures_delta.clear();
    assert!(Arc::ptr_eq(&r1, &r2), "steady frames must reuse cached Arc<ProjectReopenRollup>");

    let seq_before = app.mutation_seq();
    let res =
        app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "added-1", "title": "Added", "kind": "xy", "rows": 3, "cols": 1 }));
    assert!(res.is_ok(), "sheet.createData failed: {res:?}");
    assert_ne!(seq_before, app.mutation_seq());
    let mut r3 = Arc::clone(&r2);
    let mut out2 = ctx.run_ui(egui::RawInput::default(), |_ui| {
        r3 = cached_project_reopen_rollup(&ctx, &app);
    });
    out2.textures_delta.clear();
    assert!(!Arc::ptr_eq(&r2, &r3), "mutation_seq change must invalidate CachedProjectReopenRollup");
}

#[test]
fn cb_1871_dismissing_one_banner_allows_later_different_warning_on_same_sheet() {
    let mut app = UiApp::new();
    let views = EguiShellViewState::default();
    let sid = SheetId::new("res-1");
    let mild = AssumptionDiagnosticBanner {
        source_result_id: sid.clone(),
        severity: ChecklistStatus::Info,
        summary: String::from("Small sample size (n=4)"),
        diagnostic_metric: None,
        limitation_note: String::from("Normality check has low power."),
        detail_tab_ids: Vec::new(),
    };
    let severe = AssumptionDiagnosticBanner {
        source_result_id: sid.clone(),
        severity: ChecklistStatus::Violated,
        summary: String::from("Ambiguous nonlinear fit"),
        diagnostic_metric: None,
        limitation_note: String::from("Bounds did not close."),
        detail_tab_ids: Vec::new(),
    };
    let mild_key = result_diagnostic_banner_key(&mild);
    let severe_key = result_diagnostic_banner_key(&severe);
    app.egui_views.center_stage.dismissed_banner_keys.push((sid.clone(), mild_key.clone()));
    assert!(is_banner_dismissed(&views, &app, &sid, &mild_key), "dismissed message must stay hidden");
    assert!(!is_banner_dismissed(&views, &app, &sid, &severe_key), "CB-1871: a different warning on the same sheet must appear");
}

#[test]
fn cb_1891_fit_range_resets_y2_axis_when_present() {
    let mut app = UiApp::new();
    app.execute_command(
        "sheet.createData",
        serde_json::json!({ "sheet_id": "ds-1", "title": "D", "kind": "xy", "rows": 3, "cols": 2, "auto_graph": true }),
    )
    .expect("create data");
    let gid = app.document().graph_sheets[0].id.clone();
    app.execute_command(
        "graph.setAxes",
        serde_json::json!({
            "sheet_id": gid.as_str(),
            "x_axis": { "min": 0.0, "max": 1.0 },
            "y_axis": { "min": 0.0, "max": 1.0 },
            "y2_axis": { "title": "Right Y", "min": 10.0, "max": 20.0 }
        }),
    )
    .expect("set manual x/y/y2 bounds");

    let mut views = EguiShellViewState::default();
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::default();
    let tokens = Tokens::default();
    let kind = BottomBannerKind::GraphClipping {
        sheet_id: gid.clone(),
        count: 1,
        notices: vec![GraphBannerNotice { code: String::from("data_clipped"), message: String::from("Points outside range") }],
        show_fit_range: true,
    };
    let ctx = egui::Context::default();
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 32.0));
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960.0, 200.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw.clone(), |ui| {
        render_bottom_banner(ui, &app, &mut views, BottomBannerSpec { kind: &kind, rect, tokens: &tokens, enabled: true }, &mut meta, &mut intents);
    });
    out.textures_delta.clear();
    let btn_pos = meta.find_by_widget_id("canvas.clipping_banner.fit_range").expect("fit_range btn").clipped_rect.center();
    let mut intents2 = PendingUiIntents::default();
    for pressed in [true, false] {
        let mut input = raw.clone();
        input.events.push(egui::Event::PointerMoved(btn_pos));
        input.events.push(egui::Event::PointerButton {
            pos: btn_pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        let mut o = ctx.run_ui(input, |ui| {
            render_bottom_banner(
                ui,
                &app,
                &mut views,
                BottomBannerSpec { kind: &kind, rect, tokens: &tokens, enabled: true },
                &mut FrameInspectMeta::default(),
                &mut intents2,
            );
        });
        o.textures_delta.clear();
    }
    intents2.commit_if_settled(&mut app, false).expect("commit fit range");
    let gs = app.document().graph_sheet(&gid).unwrap();
    let y2 = gs.spec.y2_axis.as_ref().expect("y2_axis still present");
    assert!(y2.segments.iter().all(|s| s.min.is_none() && s.max.is_none()), "CB-1891: Fit Range must reset y2_axis bounds: {:?}", y2.segments);
}

#[test]
fn nl_warning_banner_wraps_stacks_on_narrow_widths_and_renders_bordered_24pt_actions_across_themes() {
    let mut doc = ProjectDocument::default();
    let rs_id = SheetId::new("res-nl-banner");
    let spec = AnalysisSpec::new(
        rs_id.clone(),
        SheetId::new("ds-1"),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
    )
    .unwrap();
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.status = ResultStatus::UpToDate;
    doc.result_sheets.push(rs);
    doc.active_sheet_id = Some(rs_id.clone());
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));

    let long_summary = "Hougaard's skewness |g1| > 1.0 on Top and HillSlope indicates noticeable parameter nonlinearity in two datasets; inspect profile-likelihood confidence intervals.";
    let kind = BottomBannerKind::ResultDiagnostic {
        sheet_id: rs_id.clone(),
        banner: AssumptionDiagnosticBanner {
            source_result_id: rs_id,
            severity: ChecklistStatus::Warn,
            summary: long_summary.to_owned(),
            diagnostic_metric: Some(String::from("|g1| = 1.65")),
            limitation_note: String::from("Wald SEs may understate asymmetry."),
            detail_tab_ids: Vec::new(),
        },
    };

    for mode in UiThemeMode::ALL {
        let tokens = Tokens::for_mode(mode);
        for stage_w in [1100.0_f32, 520.0_f32] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
            tokens.apply_to_ctx(&ctx);

            let mut views = EguiShellViewState::default();
            let mut meta = FrameInspectMeta::new();
            let mut intents = PendingUiIntents::new();
            let mut measured_h = 0.0_f32;
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(stage_w, 300.0))), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                meta.begin_pass(ui.ctx());
                measured_h = measure_bottom_banner_height_pt(ui.ctx(), &app, &kind, stage_w, &tokens);
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(stage_w, measured_h));
                render_bottom_banner(
                    ui,
                    &app,
                    &mut views,
                    BottomBannerSpec { kind: &kind, rect, tokens: &tokens, enabled: true },
                    &mut meta,
                    &mut intents,
                );
            });
            out.textures_delta.clear();

            // 1. Prose never truncates and wraps at <= PROSE_MAX_WIDTH_PT (540 pt, V5.9).
            let status_entry = meta.find_by_widget_id("result.diagnostic_banner").expect("banner status entry");
            assert!(!status_entry.ellipsized, "mode={mode:?} w={stage_w}: warning prose must never truncate");
            assert!(
                status_entry.unclipped_rect.width() <= crate::egui_shell::ui_kit::PROSE_MAX_WIDTH_PT + 1.0,
                "mode={mode:?} w={stage_w}: prose width {} exceeds 540 pt",
                status_entry.unclipped_rect.width()
            );

            // 2. All 4 actions meet >= 24 pt target height (V4.6), never overlap each other or prose,
            //    and sit on a second row at narrow 520 pt width.
            let action_wids = [
                ("result.diagnostic_banner.constraints", "Constraints"),
                ("result.diagnostic_banner.compare_horizontal", "Compare vs. Horizontal Line"),
                ("result.diagnostic_banner.why", "Why?"),
                ("result.diagnostic_banner.dismiss", "Dismiss"),
            ];
            let mut action_rects = Vec::new();
            for (wid, expected_lbl) in action_wids {
                let entry = meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("missing {wid} at w={stage_w}"));
                assert_eq!(entry.label, expected_lbl);
                assert!(
                    entry.clipped_rect.height() >= tokens.metrics.min_hit_target_pt - 0.5,
                    "mode={mode:?} w={stage_w} {wid}: height {} < 24 pt",
                    entry.clipped_rect.height()
                );
                assert!(
                    entry.clipped_rect.width() >= tokens.metrics.min_hit_target_pt - 0.5,
                    "mode={mode:?} w={stage_w} {wid}: width {} < 24 pt",
                    entry.clipped_rect.width()
                );
                assert!(
                    entry.clipped_rect.bottom() <= measured_h + 1.0,
                    "mode={mode:?} w={stage_w} {wid}: clipped below banner height {measured_h}: {:?}",
                    entry.clipped_rect
                );
                assert!(
                    !entry.clipped_rect.intersects(status_entry.clipped_rect.shrink(1.0)),
                    "mode={mode:?} w={stage_w} {wid}: action overlaps prose"
                );
                for prev in &action_rects {
                    assert!(
                        !entry.clipped_rect.intersects(Rect::shrink(*prev, 1.0)),
                        "mode={mode:?} w={stage_w} {wid}: action overlaps sibling action"
                    );
                }
                action_rects.push(entry.clipped_rect);
            }

            if stage_w <= 540.0 {
                // Narrow layout must stack actions below the prose row.
                let min_action_top = action_rects.iter().map(|r| r.top()).fold(f32::INFINITY, f32::min);
                assert!(
                    min_action_top >= status_entry.clipped_rect.bottom() - 1.0,
                    "mode={mode:?} narrow w={stage_w}: actions must stack below prose (prose bottom={}, action top={})",
                    status_entry.clipped_rect.bottom(),
                    min_action_top
                );
            }

            // 3. Bordered resting action chrome (`button_bg` fill + `1 pt` hairline stroke) is painted.
            let expected_border = if matches!(mode, UiThemeMode::HighContrast) { tokens.button_border } else { tokens.divider };
            let mut bordered_btn_shapes = 0usize;
            for cs in &out.shapes {
                if let egui::Shape::Rect(r) = &cs.shape
                    && r.fill == tokens.button_bg
                    && r.stroke.width >= tokens.metrics.stroke_thin_pt - 0.1
                    && r.stroke.color == expected_border
                {
                    bordered_btn_shapes += 1;
                }
            }
            assert!(
                bordered_btn_shapes >= 4,
                "mode={mode:?} w={stage_w}: expected >= 4 bordered resting banner buttons (`button_bg` + hairline), saw {bordered_btn_shapes}"
            );

            // 4. AccessKit exposes labeled Button roles for all 4 banner actions.
            let ak = out.platform_output.accesskit_update.as_ref().expect("accesskit update");
            for (wid, expected_lbl) in action_wids {
                let entry = meta.find_by_widget_id(wid).unwrap();
                let (_, node) =
                    ak.nodes.iter().find(|(id, _)| *id == entry.accesskit_id).unwrap_or_else(|| panic!("missing AccessKit node for {wid}"));
                assert_eq!(node.role(), egui::accesskit::Role::Button, "mode={mode:?} {wid} AccessKit role");
                assert_eq!(node.label(), Some(expected_lbl), "mode={mode:?} {wid} AccessKit label");
            }
        }
    }
}

#[test]
fn external_default_handler_tip_trigger_snooze_and_permanent_dismiss_flow() {
    use super::{bottom_banner_summary_text, detect_bottom_banner};
    use crate::egui_shell::{LayoutMetrics, ShellLayoutInput, UiIntent};

    let mut app = UiApp::new();
    let _ = app.execute_command(
        "sheet.createData",
        serde_json::json!({ "sheet_id": "ds-tip", "title": "Imported", "kind": "column", "cols": 1, "rows": 2 }),
    );
    let sid = SheetId::new("ds-tip");
    let ctx = egui::Context::default();
    let layout = LayoutMetrics::CANONICAL.solve_shell_layout(ShellLayoutInput {
        viewport_w_pt: 1280.0,
        viewport_h_pt: 800.0,
        empty_workspace: false,
        navigator_open: true,
        inspector_open: true,
        leading_user_collapsed: false,
        trailing_user_collapsed: false,
        leading_width_override_pt: None,
        trailing_width_override_pt: None,
        family_open: false,
        host_draws_menu_bar: false,
        is_rtl: false,
    });

    let simulate_open = |app: &mut UiApp| {
        let cs = &mut app.egui_views.center_stage;
        cs.external_scientific_open_count = cs.external_scientific_open_count.saturating_add(1);
        let count = cs.external_scientific_open_count;
        if cs.external_default_handler_tip_at_open.is_some_and(|n| count >= n) {
            cs.external_default_handler_tip_armed = true;
        }
    };

    // 1st open stays silent (default threshold is 2).
    simulate_open(&mut app);
    assert_eq!(app.egui_views.center_stage.external_scientific_open_count, 1);
    assert!(detect_bottom_banner(&ctx, &app, &app.egui_views, layout, Some(&sid)).is_none());

    // 2nd open arms the banner.
    simulate_open(&mut app);
    assert_eq!(app.egui_views.center_stage.external_scientific_open_count, 2);
    let detected = detect_bottom_banner(&ctx, &app, &app.egui_views, layout, Some(&sid));
    assert!(matches!(detected, Some(BottomBannerKind::ExternalDefaultHandlerTip { ref sheet_id }) if sheet_id == &sid));
    let summary = bottom_banner_summary_text(&app, detected.as_ref().expect("banner"));
    assert!(summary.contains(".prism") && summary.contains(".pzfx"), "summary={summary}");

    // "Remind me later" snoozes by +5 opens (2 + 5 = 7): opens 3..=6 stay silent.
    let mut snooze = PendingUiIntents::default();
    snooze.push(UiIntent::SnoozeExternalDefaultHandlerTip);
    let _ = snooze.commit_all_if_settled(&mut app, false);
    assert_eq!(app.egui_views.center_stage.external_default_handler_tip_at_open, Some(7));
    for expected_count in 3..=6 {
        simulate_open(&mut app);
        assert_eq!(app.egui_views.center_stage.external_scientific_open_count, expected_count);
        assert!(detect_bottom_banner(&ctx, &app, &app.egui_views, layout, Some(&sid)).is_none(), "open {expected_count} must stay silent");
    }

    // Open 7 re-arms the banner.
    simulate_open(&mut app);
    assert_eq!(app.egui_views.center_stage.external_scientific_open_count, 7);
    assert!(matches!(
        detect_bottom_banner(&ctx, &app, &app.egui_views, layout, Some(&sid)),
        Some(BottomBannerKind::ExternalDefaultHandlerTip { .. })
    ));

    // "Don't ask again" permanently sets threshold to None and never re-arms.
    let mut dismiss = PendingUiIntents::default();
    dismiss.push(UiIntent::DismissExternalDefaultHandlerTip);
    let _ = dismiss.commit_all_if_settled(&mut app, false);
    assert_eq!(app.egui_views.center_stage.external_default_handler_tip_at_open, None);
    for _ in 0..10 {
        simulate_open(&mut app);
        assert!(detect_bottom_banner(&ctx, &app, &app.egui_views, layout, Some(&sid)).is_none());
    }
}
