use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistItem, ChecklistStatus, CiBound, MultiplicitySpec, NonlinearFitSpec, PValueFormat, ProjectDocument,
    ResultCell, ResultCellDetail, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SurvivalAnalysisSpec,
};

use super::*;
use crate::UiThemeMode;
use egui::Pos2;

fn make_nl_test_sheet() -> (ProjectDocument, SheetId) {
    let mut doc = ProjectDocument::default();
    let rs_id = SheetId::new("res-nl-test");
    let spec = AnalysisSpec::new(
        rs_id.clone(),
        SheetId::new("ds-1"),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
    )
    .unwrap();
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.status = ResultStatus::UpToDate;
    rs.tabs.push(ResultTab {
        id: String::from("nonlinear_parameters"),
        title: String::from("Best-fit Values & Confidence Intervals"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![
            String::from("Best-fit value"),
            String::from("Std. Error"),
            String::from("95% CI (profile likelihood)"),
            String::from("P value"),
            String::from("Summary Notes"),
        ],
        row_labels: vec![String::from("LogIC50"), String::from("HillSlope"), String::from("Top"), String::from("Bottom")],
        rows: vec![
            vec![
                ResultCell::Number { value: -6.125, prefix: None, units: None },
                ResultCell::Number { value: 0.142, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.1753), upper: CiBound::Open },
                ResultCell::PValue { raw: 0.0002, formatted: String::from("0.0002"), stars: String::from("***") },
                ResultCell::Text(String::from("Very long diagnostic observation summary note for ellipsis metadata check")),
            ],
            vec![
                ResultCell::Text(String::from("Unstable")),
                ResultCell::Number { value: 0.89, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Open },
                ResultCell::PValue { raw: 0.42, formatted: String::from("0.4200"), stars: String::new() },
                ResultCell::Text(String::from("OK")),
            ],
            vec![
                ResultCell::Number { value: 99.5, prefix: None, units: None },
                ResultCell::Number { value: 2.1, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.1753), upper: CiBound::Unavailable },
                ResultCell::PValue { raw: 0.01, formatted: String::from("0.0100"), stars: String::from("*") },
                ResultCell::Text(String::from("Check")),
            ],
            vec![
                ResultCell::Number { value: 1.0, prefix: None, units: None },
                ResultCell::Number { value: 0.5, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable },
                ResultCell::Empty,
                ResultCell::Empty,
            ],
        ],
        footnotes: Vec::new(),
    });
    rs.tabs.push(ResultTab {
        id: String::from("residuals"),
        title: String::from("Residuals Matrix"),
        kind: ResultTabKind::Residuals,
        column_headers: vec![String::from("Residual")],
        row_labels: vec![String::from("Row 1")],
        rows: vec![vec![ResultCell::Number { value: 0.25, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    rs.cell_details.push(ResultCellDetail {
        tab_id: String::from("nonlinear_parameters"),
        row: 1,
        col: 0,
        raw_value: Some(1.234e4),
        detail: String::from("Raw solver iterate: 12340 (masked Unstable)"),
    });
    doc.result_sheets.push(rs);
    doc.active_sheet_id = Some(rs_id.clone());
    (doc, rs_id)
}

fn collect_text_colors(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Vec<Color32> {
    let mut out = Vec::new();
    for cs in shapes {
        if let egui::Shape::Text(ts) = &cs.shape
            && ts.galley.text().contains(needle)
        {
            if let Some(sec) = ts.galley.job.sections.first() {
                out.push(sec.format.color);
            }
        } else if let egui::Shape::Vec(children) = &cs.shape {
            for ch in children {
                if let egui::Shape::Text(ts) = ch
                    && ts.galley.text().contains(needle)
                    && let Some(sec) = ts.galley.job.sections.first()
                {
                    out.push(sec.format.color);
                }
            }
        }
    }
    out
}

#[test]
fn r20_10_explicit_ci_and_unstable_formatting_zero_question_marks() {
    let fit_half = ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.1753), upper: CiBound::Open };
    let fit_both = ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Open };
    let unavail_half = ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.1753), upper: CiBound::Unavailable };
    let unavail_both = ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable };
    let surv_half = ResultCell::ConfidenceInterval { lower: CiBound::Finite(14.0), upper: CiBound::Open };

    let d_half = format_result_cell_semantic(&fit_half, PValueFormat::FourDecimal, false, None);
    assert_eq!(d_half.text, "[0.1753, no finite bound]");
    assert!(d_half.is_ambiguous && !d_half.is_muted);

    let d_both = format_result_cell_semantic(&fit_both, PValueFormat::FourDecimal, false, None);
    assert_eq!(d_both.text, "Unbounded");
    assert!(d_both.is_ambiguous && !d_both.is_muted);

    let d_uh = format_result_cell_semantic(&unavail_half, PValueFormat::FourDecimal, false, None);
    assert_eq!(d_uh.text, "[0.1753, Unavailable]");
    assert!(d_uh.is_muted && !d_uh.is_ambiguous);

    let d_ub = format_result_cell_semantic(&unavail_both, PValueFormat::FourDecimal, false, None);
    assert_eq!(d_ub.text, "Unavailable");
    assert!(d_ub.is_muted && !d_ub.is_ambiguous);

    let d_sh = format_result_cell_semantic(&surv_half, PValueFormat::FourDecimal, true, None);
    assert_eq!(d_sh.text, "[14, Not reached]");
    assert!(!d_sh.is_ambiguous && !d_sh.is_muted);

    let d_sb = format_result_cell_semantic(&fit_both, PValueFormat::FourDecimal, true, None);
    assert_eq!(d_sb.text, "Not reached");
    assert!(!d_sb.is_ambiguous && d_sb.is_muted);

    let unstable = ResultCell::Text(String::from("Unstable"));
    let legacy_q = ResultCell::Text(String::from("??? (ambiguous)"));
    for cell in [&unstable, &legacy_q] {
        let d = format_result_cell_semantic(cell, PValueFormat::FourDecimal, false, None);
        assert_eq!(d.text, "Unstable");
        assert!(!d.text.contains("???"));
        assert!(d.is_ambiguous);
        assert!(result_cell_is_ambiguous(cell, false));
    }
    assert!(result_cell_is_ambiguous(&fit_both, false));
    assert!(!result_cell_is_ambiguous(&fit_both, true));

    let surv_spec = SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: MultiplicitySpec::default(),
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
    };
    let mut s_rs = ResultSheet::new(AnalysisSpec::new("s-1", "ds-s", AnalysisKind::Survival(surv_spec)).unwrap()).unwrap();
    let s_tab = ResultTab {
        id: String::from("main"),
        title: String::from("Survival Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("95% CI")],
        row_labels: vec![String::from("Median")],
        rows: vec![vec![fit_both.clone()]],
        footnotes: Vec::new(),
    };
    s_rs.tabs.push(s_tab.clone());
    assert_eq!(format_result_cell_display_text(&fit_both, &s_rs, &s_tab), "Not reached");
}

#[test]
fn r20_10_bounded_sampling_and_ci_first_layout_720_and_540_and_ellipsized_meta() {
    let sampled = collect_bounded_sample_rows(10_000, 5_000);
    assert_eq!(sampled.len(), 256);
    assert!(sampled.contains(&0) && sampled.contains(&127) && sampled.contains(&5_000) && sampled.contains(&9_999));

    let (doc, rs_id) = make_nl_test_sheet();
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = Tokens::default();

    for width_pt in [720.0_f32, 540.0_f32] {
        let ctx = egui::Context::default();
        crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
        let mut rv = ResultsViewEguiState::default();
        let mut meta = FrameInspectMeta::new();
        let mut report = ResultsViewFrameReport::default();
        for _ in 0..2 {
            let mut intents = PendingUiIntents::new();
            meta = FrameInspectMeta::new();
            let mut out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width_pt, 420.0))), ..Default::default() },
                |ui| {
                    meta.begin_pass(ui.ctx());
                    report = render_results_view_for_sheet(
                        ui,
                        ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                        &mut rv,
                        &mut meta,
                        &mut intents,
                    );
                },
            );
            out.textures_delta.clear();
        }
        assert!(report.natural_table_width_pt > 400.0);
        assert_eq!(rv.natural_table_width_for_sheet(&rs_id, 0), Some(report.natural_table_width_pt));

        let ci_entry = meta.find_by_widget_id("result.cell.0.2").expect("CI cell must be visible");
        assert!(!ci_entry.ellipsized, "CI cell must not ellipsize at {width_pt}pt: {ci_entry:?}");
        assert!(ci_entry.clipped_rect.width() >= 140.0, "CI col must preserve min 144pt width at {width_pt}pt");
    }

    // Verify narrow viewport (~540pt) with secondary text column visible records true ellipsized + full_label metadata
    // while keeping the CI column wide & un-ellipsized.
    let mut narrow_doc = ProjectDocument::default();
    let narrow_id = SheetId::new("res-nl-narrow");
    let mut narrow_rs = ResultSheet::new(
        AnalysisSpec::new(
            narrow_id.clone(),
            SheetId::new("ds-1"),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )
        .unwrap(),
    )
    .unwrap();
    narrow_rs.status = ResultStatus::UpToDate;
    let long_note = "Very long diagnostic observation summary note for ellipsis metadata check";
    narrow_rs.tabs.push(ResultTab {
        id: String::from("nonlinear_parameters"),
        title: String::from("Best-fit Values"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("Value"), String::from("95% CI (profile likelihood)"), String::from("Summary Notes")],
        row_labels: vec![String::from("LogIC50")],
        rows: vec![vec![
            ResultCell::Number { value: -6.125, prefix: None, units: None },
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.1753), upper: CiBound::Open },
            ResultCell::Text(String::from(long_note)),
        ]],
        footnotes: Vec::new(),
    });
    narrow_doc.result_sheets.push(narrow_rs);
    narrow_doc.active_sheet_id = Some(narrow_id.clone());
    let narrow_app = UiApp::from_session(curvebook_engine::Session::from_document(narrow_doc));
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let mut rv = ResultsViewEguiState::default();
    let mut meta = FrameInspectMeta::new();
    for _ in 0..2 {
        let mut intents = PendingUiIntents::new();
        meta = FrameInspectMeta::new();
        let mut out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(540.0, 420.0))), ..Default::default() }, |ui| {
                meta.begin_pass(ui.ctx());
                let _ = render_results_view_for_sheet(
                    ui,
                    ResultsViewRenderInput { app: &narrow_app, sheet_id: Some(&narrow_id), tokens: &tokens, enabled: true },
                    &mut rv,
                    &mut meta,
                    &mut intents,
                );
            });
        out.textures_delta.clear();
    }
    let ci_narrow = meta.find_by_widget_id("result.cell.0.1").expect("CI cell in narrow 3-col layout");
    assert!(!ci_narrow.ellipsized, "CI cell must not ellipsize in narrow 540pt layout: {ci_narrow:?}");
    let note_entry = meta.find_by_widget_id("result.cell.0.2").expect("note cell must be visible inside 540pt");
    assert!(note_entry.ellipsized, "narrow long secondary text must record ellipsized=true");
    assert_eq!(note_entry.full_label.as_deref(), Some(long_note));
}

#[test]
fn r20_10_r20_13_underline_tabs_ghost_actions_subheader_and_sig_p_across_themes() {
    let (doc, rs_id) = make_nl_test_sheet();
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        app.set_theme_mode(mode);
        let tokens = Tokens::for_mode(mode);
        let ctx = egui::Context::default();
        crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
        let mut rv = ResultsViewEguiState::default();
        let mut meta = FrameInspectMeta::new();
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut intents = PendingUiIntents::new();
            meta = FrameInspectMeta::new();
            let mut out =
                ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840.0, 420.0))), ..Default::default() }, |ui| {
                    meta.begin_pass(ui.ctx());
                    let _ = render_results_view_for_sheet(
                        ui,
                        ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                        &mut rv,
                        &mut meta,
                        &mut intents,
                    );
                });
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        // R27.2 & #35: When the active sheet is this same ResultSheet, the toolbar owns Parameters and Copy (no header duplicates).
        assert!(meta.find_by_widget_id("result.edit_params").is_none(), "R27.2 must omit header result.edit_params when active");
        assert!(meta.find_by_widget_id("result.copy_selection").is_none(), "#35 must omit redundant header result.copy_selection");

        // Long active tab (>120pt) must NOT be crushed to the retired 96/120pt cap.
        let tab0 = meta.find_by_widget_id("result.tab.nonlinear_parameters").expect("tab 0");
        assert!(tab0.clipped_rect.width() > 140.0, "expected un-capped content-first tab width, got {}", tab0.clipped_rect.width());

        // Sub-header collapses on Inferential Report (no [Inferential Report] or NxM badge).
        assert!(meta.find_by_widget_id("result.new_graph_from_tab").is_none());
        assert!(collect_text_colors(&shapes, "Inferential Report").is_empty());

        // Significant P-value paints with tokens.text_strong, NEVER tokens.accent (Locked Decision #7).
        let p_cols = collect_text_colors(&shapes, "0.0002 ***");
        assert!(!p_cols.is_empty());
        assert!(p_cols.iter().all(|&c| c == tokens.text_strong && c != tokens.accent), "sig P-value used wrong color in {mode:?}: {p_cols:?}");

        // PlotReadyMatrix tab displays dot-free "New Graph from Tab".
        let mut intents = PendingUiIntents::new();
        rv.per_sheet_active_tab.insert(rs_id.clone(), 1);
        meta = FrameInspectMeta::new();
        let mut out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840.0, 420.0))), ..Default::default() }, |ui| {
                meta.begin_pass(ui.ctx());
                let _ = render_results_view_for_sheet(
                    ui,
                    ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                    &mut rv,
                    &mut meta,
                    &mut intents,
                );
            });
        out.textures_delta.clear();
        let new_g = meta.find_by_widget_id("result.new_graph_from_tab").expect("PlotReadyMatrix action");
        assert_eq!(new_g.label, "New Graph from Tab");
    }
}

#[test]
fn r20_11_r20_20_pane_focused_gate_dimming_and_right_click_outside_selection() {
    let (doc, rs_id) = make_nl_test_sheet();
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);

    let mut rv = ResultsViewEguiState {
        selection_anchor: Some((rs_id.clone(), 0, 0, 0)),
        selected_cell: Some((rs_id.clone(), 0, 1, 1)),
        ..Default::default()
    };

    // 1. Unfocused pane ignores Ctrl+PageDown and paints selection_unemphasized_bg.
    let mut meta = FrameInspectMeta::new();
    let mut intents = PendingUiIntents::new();
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 420.0))),
            events: vec![egui::Event::Key { key: Key::PageDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL }],
            ..Default::default()
        },
        |ui| {
            meta.begin_pass(ui.ctx());
            let mut rcx = crate::egui_shell::ShellRenderCtx::new(&app, &tokens, &mut meta, &mut intents, ZLayer::Workspace);
            let rep = render_results_view_for_sheet_with_options(
                ui,
                &mut rcx,
                Some(&rs_id),
                &mut rv,
                None,
                ResultsViewOptions { enabled: true, pane_focused: false, suppress_nl_banner: false },
            );
            assert_eq!(rep.active_tab_index, 0, "unfocused pane must ignore Ctrl+PageDown");
        },
    );
    out.textures_delta.clear();
    let has_unemph = out.shapes.iter().any(|cs| match &cs.shape {
        egui::Shape::Rect(r) => r.fill == tokens.selection_unemphasized_bg,
        egui::Shape::Vec(v) => v.iter().any(|ch| matches!(ch, egui::Shape::Rect(r) if r.fill == tokens.selection_unemphasized_bg)),
        _ => false,
    });
    assert!(has_unemph, "unfocused Results selection must paint tokens.selection_unemphasized_bg");

    // 2. Right-click outside (0..=1, 0..=1) at (2, 1) immediately moves selection to (2, 1).
    let cell_2_1 = meta.find_by_widget_id("result.cell.2.1").expect("cell (2,1)").clipped_rect.center();
    let mut intents2 = PendingUiIntents::new();
    let mut out2 = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 420.0))),
            events: vec![
                egui::Event::PointerMoved(cell_2_1),
                egui::Event::PointerButton { pos: cell_2_1, button: egui::PointerButton::Secondary, pressed: true, modifiers: Modifiers::NONE },
                egui::Event::PointerButton { pos: cell_2_1, button: egui::PointerButton::Secondary, pressed: false, modifiers: Modifiers::NONE },
            ],
            ..Default::default()
        },
        |ui| {
            meta = FrameInspectMeta::new();
            meta.begin_pass(ui.ctx());
            let mut rcx = crate::egui_shell::ShellRenderCtx::new(&app, &tokens, &mut meta, &mut intents2, ZLayer::Workspace);
            let _ = render_results_view_for_sheet_with_options(
                ui,
                &mut rcx,
                Some(&rs_id),
                &mut rv,
                None,
                ResultsViewOptions { enabled: true, pane_focused: true, suppress_nl_banner: false },
            );
        },
    );
    out2.textures_delta.clear();
    assert_eq!(rv.selected_range(&rs_id, 0), Some((2, 2, 1, 1)), "right-click outside selection must move selection to clicked cell");
    assert!(intents2.intents().iter().any(|i| matches!(i, UiIntent::SyncResultSelection { anchor: (2, 1), focus: (2, 1), .. })));
}

#[test]
fn r20_6_ambiguous_nl_banner_renders_once_and_preserves_ext01() {
    let (mut doc, rs_id) = make_nl_test_sheet();
    doc.result_sheets[0].checklist.push(ChecklistItem {
        assumption: String::from("Parameter identifiability (Ambiguous)"),
        status: ChecklistStatus::Violated,
        diagnostic_metric: Some(String::from("2 of 3 datasets (VEHICLE, COMPOUND_A)")),
        explanation: String::from("Ambiguous / unbounded fits in 2 of 3 datasets (VEHICLE, COMPOUND_A). Profile likelihood open."),
        remediation: None,
    });
    doc.result_sheets[0].checklist.push(ChecklistItem {
        assumption: String::from("X-axis scale matches log10(X) equation"),
        status: ChecklistStatus::Warn,
        diagnostic_metric: None,
        explanation: String::from("X values span positive non-log concentration scale."),
        remediation: None,
    });
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let mut rv = ResultsViewEguiState::default();
    let mut meta = FrameInspectMeta::new();
    let mut intents = PendingUiIntents::new();
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960.0, 480.0))), ..Default::default() }, |ui| {
        meta.begin_pass(ui.ctx());
        let _ = render_results_view_for_sheet(
            ui,
            ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
            &mut rv,
            &mut meta,
            &mut intents,
        );
    });
    out.textures_delta.clear();
    assert!(meta.find_by_widget_id("result.ambiguity_callout").is_none(), "NL sheet must not render legacy top ambiguity_callout");
    let banner = meta.find_by_widget_id("result.diagnostic_banner").expect("single unified NL banner");
    assert!(banner.label.contains("VEHICLE") && banner.label.contains("2 of 3 datasets"));
    assert!(banner.label.contains("X-axis scale matches log10(X) equation"));
    assert!(meta.find_by_widget_id("result.diagnostic_banner.constraints").is_some());
    assert!(meta.find_by_widget_id("result.diagnostic_banner.compare_horizontal").is_some());
}

#[test]
fn r20_21_results_diagnostic_headers_precision_and_signed_hougaard_tooltips() {
    let mut tab = ResultTab {
        id: String::from("nonlinear_parameters"),
        title: String::from("Parameters"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("Best-fit value"), String::from("Dependency"), String::from("Hougaard |g1|"), String::from("Value")],
        row_labels: vec![String::from("EC50"), String::from("Sy.x")],
        rows: vec![
            vec![
                ResultCell::Number { value: 1.23456789012, prefix: None, units: None },
                ResultCell::Number { value: 0.9951, prefix: None, units: None },
                ResultCell::Number { value: 1.42, prefix: None, units: None },
                ResultCell::Number { value: 4.0, prefix: None, units: None },
            ],
            vec![ResultCell::Number { value: 0.0456789123, prefix: None, units: None }, ResultCell::Empty, ResultCell::Empty, ResultCell::Empty],
        ],
        footnotes: Vec::new(),
    };
    let mut rs = ResultSheet::new(
        AnalysisSpec::new("res-diag", "ds-1", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))
            .unwrap(),
    )
    .unwrap();
    rs.status = ResultStatus::UpToDate;
    rs.tabs.clear();
    rs.tabs.push(tab.clone());
    rs.cell_details.push(curvebook_doc::ResultCellDetail {
        tab_id: tab.id.clone(),
        row: 0,
        col: 2,
        raw_value: Some(-1.42),
        detail: String::from("Signed g1 = -1.420000 (right/left asymmetric curvature)"),
    });
    let _ = &mut tab;

    let mut doc = ProjectDocument::default();
    doc.result_sheets.push(rs);
    let rs_id = SheetId::new("res-diag");
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| tokens.configure_style(s));
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);

    let mut rv = ResultsViewEguiState::default();

    fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
        for cs in shapes {
            collect_shape_rec(&cs.shape, out);
        }
    }
    fn collect_shape_rec(s: &egui::epaint::Shape, out: &mut Vec<String>) {
        match s {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::epaint::Shape::Vec(v) => {
                for ch in v {
                    collect_shape_rec(ch, out);
                }
            }
            _ => {}
        }
    }

    let mut run_pass = |events: Vec<egui::Event>, time: f64| -> (Vec<String>, Rect, Rect, Rect, Rect, Rect) {
        let mut r_hdr = Rect::NOTHING;
        let mut r_prec = Rect::NOTHING;
        let mut r_g1 = Rect::NOTHING;
        let mut r_exact = Rect::NOTHING;
        let mut r_syx = Rect::NOTHING;
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960.0, 460.0))), time: Some(time), events, ..Default::default() },
            |ui| {
                let mut meta = FrameInspectMeta::new();
                let mut intents = PendingUiIntents::new();
                meta.begin_pass(ui.ctx());
                let _ = render_results_view_for_sheet(
                    ui,
                    ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                    &mut rv,
                    &mut meta,
                    &mut intents,
                );
                if let Some(c0) = meta.find_by_widget_id("result.cell.0.0") {
                    r_prec = c0.clipped_rect;
                }
                if let Some(c2) = meta.find_by_widget_id("result.cell.0.2") {
                    r_g1 = c2.clipped_rect;
                    r_hdr = Rect::from_min_max(
                        pos2(c2.clipped_rect.left() + 4.0, c2.clipped_rect.top() - 20.0),
                        pos2(c2.clipped_rect.right() - 4.0, c2.clipped_rect.top() - 4.0),
                    );
                }
                if let Some(c3) = meta.find_by_widget_id("result.cell.0.3") {
                    r_exact = c3.clipped_rect;
                }
                if let Some(c10) = meta.find_by_widget_id("result.cell.1.0") {
                    r_syx = Rect::from_min_max(
                        pos2(16.0, c10.clipped_rect.top() + 2.0),
                        pos2(c10.clipped_rect.left() - 8.0, c10.clipped_rect.bottom() - 2.0),
                    );
                }
            },
        );
        out.textures_delta.clear();
        let mut texts = Vec::new();
        collect_shape_texts(&out.shapes, &mut texts);
        (texts, r_hdr, r_prec, r_g1, r_exact, r_syx)
    };

    let (_, hdr_hougaard_rect, cell_prec_rect, cell_g1_rect, cell_exact_rect, row_syx_rect) = run_pass(Vec::new(), 0.0);
    // 1. Hover "Hougaard |g1|" header.
    let _ = run_pass(vec![egui::Event::PointerMoved(hdr_hougaard_rect.center())], 1.0);
    let _ = run_pass(Vec::new(), 1.50);
    let (hdr_tips, _, _, _, _, _) = run_pass(Vec::new(), 1.55);
    assert!(hdr_tips.iter().any(|t| t.contains("< 0.1") && t.contains("> 1.0")), "Hougaard header tooltip missing thresholds: {hdr_tips:?}");

    // 2. Hover "Sy.x" GoF row stub.
    let _ = run_pass(vec![egui::Event::PointerMoved(row_syx_rect.center())], 2.0);
    let _ = run_pass(Vec::new(), 2.50);
    let (syx_tips, _, _, _, _, _) = run_pass(Vec::new(), 2.55);
    assert!(syx_tips.iter().any(|t| t.to_ascii_lowercase().contains("residual standard deviation")), "Sy.x tooltip missing: {syx_tips:?}");

    // 3. Hover rounded numeric cell 1.23456789012.
    let _ = run_pass(vec![egui::Event::PointerMoved(cell_prec_rect.center())], 3.0);
    let _ = run_pass(Vec::new(), 3.50);
    let (prec_tips, _, _, _, _, _) = run_pass(Vec::new(), 3.55);
    assert!(prec_tips.iter().any(|t| t.contains("1.23456789012")), "rounded cell tooltip missing full precision: {prec_tips:?}");

    // 4. Hover Hougaard |g1| cell -> signed g1 AND > 1.0 skew band.
    let _ = run_pass(vec![egui::Event::PointerMoved(cell_g1_rect.center())], 4.0);
    let _ = run_pass(Vec::new(), 4.50);
    let (g1_tips, _, _, _, _, _) = run_pass(Vec::new(), 4.55);
    assert!(g1_tips.iter().any(|t| t.contains("-1.42") && t.contains("|g1| > 1.0")), "Hougaard cell missing signed g1 + band: {g1_tips:?}");

    // 5. Hover exact unrounded non-diagnostic integer cell "4" -> no full-precision echo popup.
    let _ = run_pass(vec![egui::Event::PointerMoved(cell_exact_rect.center())], 5.0);
    let _ = run_pass(Vec::new(), 5.50);
    let (exact_tips, _, _, _, _, _) = run_pass(Vec::new(), 5.55);
    assert!(!exact_tips.iter().any(|t| t.contains("Full precision")), "exact integer must not show Full precision: {exact_tips:?}");
}

#[test]
fn results_find_scroll_to_match_navigates_header_row_label_and_cell_accurately() {
    let mut rv = ResultsViewEguiState::default();
    let sid = SheetId::new("res-nav");

    // Header match at col 2: sets scroll target without fabricating data-cell selection.
    rv.scroll_to_match(sid.clone(), 0, ResultFindMatchKind::Header, 0, 2);
    assert_eq!(rv.selected_cell, None);
    assert_eq!(rv.pending_scroll_to_match, Some((sid.clone(), 0, ResultFindMatchKind::Header, 0, 2)));
    assert_eq!(rv.pending_scroll_to_match_col, Some((sid.clone(), 0, ResultFindMatchKind::Header, 2)));

    // RowLabel match at row 3: keeps data-cell selection cleared and targets row stub col=0.
    rv.scroll_to_match(sid.clone(), 0, ResultFindMatchKind::RowLabel, 3, 0);
    assert_eq!(rv.selected_cell, None);
    assert_eq!(rv.pending_scroll_to_match, Some((sid.clone(), 0, ResultFindMatchKind::RowLabel, 3, 0)));
    assert_eq!(rv.pending_scroll_to_match_col, Some((sid.clone(), 0, ResultFindMatchKind::RowLabel, 0)));

    // DataCell match at (2, 1): selects (2, 1) and queues horizontal scroll to data column 1.
    rv.scroll_to_match(sid.clone(), 0, ResultFindMatchKind::DataCell, 2, 1);
    assert_eq!(rv.selected_cell, Some((sid.clone(), 0, 2, 1)));
    assert_eq!(rv.pending_scroll_to_match_col, Some((sid, 0, ResultFindMatchKind::DataCell, 1)));
}

#[test]
fn exact_integer_cells_never_round_to_significant_digits_in_results_view() {
    let dummy_tab = |id: &str| ResultTab {
        id: String::from(id),
        title: String::from(id),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Val")],
        row_labels: Vec::new(),
        rows: Vec::new(),
        footnotes: Vec::new(),
    };

    let desc_spec = curvebook_doc::DescriptiveSpec { significant_digits: Some(2), ..curvebook_doc::DescriptiveSpec::default() };
    let mut rs_desc = ResultSheet::new(AnalysisSpec::new("res-desc-sig2", "ds-1", AnalysisKind::DescriptiveStats(desc_spec)).unwrap()).unwrap();
    rs_desc.status = ResultStatus::UpToDate;
    let desc_tab = dummy_tab("desc-summary");
    assert_eq!(format_result_cell_display_text(&ResultCell::Integer(123), &rs_desc, &desc_tab), "123");
    assert_ne!(format_result_cell_display_text(&ResultCell::Integer(123), &rs_desc, &desc_tab), "120");
    assert_eq!(format_result_cell_display_text(&ResultCell::Number { value: 12.0, prefix: None, units: None }, &rs_desc, &desc_tab), "12");

    let mut nl_spec = NonlinearFitSpec::new("straight_line");
    nl_spec.output_significant_digits = Some(3);
    let mut rs_nl =
        ResultSheet::new(AnalysisSpec::new("res-nl-sig3", "ds-1", AnalysisKind::NonlinearRegression(Box::new(nl_spec))).unwrap()).unwrap();
    rs_nl.status = ResultStatus::UpToDate;
    let nl_tab = dummy_tab("nonlinear_gof");
    assert_eq!(format_result_cell_display_text(&ResultCell::Integer(1234), &rs_nl, &nl_tab), "1234");
    assert_ne!(format_result_cell_display_text(&ResultCell::Integer(1234), &rs_nl, &nl_tab), "1230");
    assert_eq!(format_result_cell_display_text(&ResultCell::Number { value: 12.0, prefix: None, units: None }, &rs_nl, &nl_tab), "12.0");

    let fmt_4 =
        format_result_cell_semantic(&ResultCell::Number { value: 12.0, prefix: None, units: None }, PValueFormat::FourDecimal, false, Some(4));
    assert_eq!(fmt_4.text, "12.00");
    let int_disp = format_result_cell_semantic(&ResultCell::Integer(1234), PValueFormat::FourDecimal, false, Some(3));
    assert_eq!(int_disp.text, "1234");
    assert!(!int_disp.is_ambiguous && !int_disp.is_muted);
}

#[test]
fn r27_5_narrow_split_never_hides_pvalues_statistics_integers_or_long_ci() {
    let mut nl_spec = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_spec.output_significant_digits = Some(15);
    let rs_id = SheetId::new("res-r27-5");
    let mut spec = AnalysisSpec::new(rs_id.clone(), SheetId::new("ds-1"), AnalysisKind::NonlinearRegression(Box::new(nl_spec))).unwrap();
    spec.p_value_format = PValueFormat::FourDecimal;
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.status = ResultStatus::UpToDate;

    // Build 320 rows so row 200 sits outside the initial head (0..128) and tail (256..320) width sample.
    let target_row: usize = 200;
    let mut row_labels = Vec::with_capacity(320);
    let mut rows = Vec::with_capacity(320);
    for r in 0..320 {
        row_labels.push(format!("Row {r}"));
        if r == target_row {
            rows.push(vec![
                ResultCell::PValue { raw: 1e-7, formatted: String::from("< 0.0001"), stars: String::from("****") },
                ResultCell::Number { value: 123_456.789_012_345, prefix: None, units: None },
                ResultCell::Integer(987_654_321),
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.234_567_890_123_45), upper: CiBound::Finite(9.876_543_210_987_65) },
                ResultCell::Text(String::from("Very long diagnostic observation note that should still elide when narrow")),
            ]);
        } else {
            rows.push(vec![
                ResultCell::PValue { raw: 0.25, formatted: String::from("0.2500"), stars: String::from("ns") },
                ResultCell::Number { value: 1.5, prefix: None, units: None },
                ResultCell::Integer(4),
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.0), upper: CiBound::Finite(2.0) },
                ResultCell::Text(String::from("ok")),
            ]);
        }
    }
    rs.tabs = vec![ResultTab {
        id: String::from("main"),
        title: String::from("Main"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![
            String::from("P value"),
            String::from("Test Statistic"),
            String::from("Exact N"),
            String::from("95% CI"),
            String::from("Diagnostic Note"),
        ],
        row_labels,
        rows,
        footnotes: Vec::new(),
    }]
    .into();

    let mut doc = ProjectDocument::default();
    doc.result_sheets.push(rs);
    doc.active_sheet_id = Some(rs_id.clone());

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.locale = String::from("en");
    let mut rv = ResultsViewEguiState::default();
    let ctx = egui::Context::default();

    let render_at =
        |app: &UiApp, rv: &mut ResultsViewEguiState, width_pt: f32, events: Vec<egui::Event>, time: f64| -> (FrameInspectMeta, Vec<String>) {
            let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
            let mut captured_meta = FrameInspectMeta::new();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width_pt, 420.0))),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let mut meta = FrameInspectMeta::new();
                    let mut intents = PendingUiIntents::new();
                    meta.begin_pass(ui.ctx());
                    let _ = render_results_view_for_sheet(
                        ui,
                        ResultsViewRenderInput { app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                        rv,
                        &mut meta,
                        &mut intents,
                    );
                    captured_meta = meta;
                },
            );
            out.textures_delta.clear();
            let mut texts = Vec::new();
            collect_shape_texts(&out.shapes, &mut texts);
            (captured_meta, texts)
        };

    fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
        for cs in shapes {
            match &cs.shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => {
                    for s in v {
                        if let egui::Shape::Text(t) = s {
                            out.push(t.galley.text().to_owned());
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // 1. Scroll to row 200 (outside initial width sample) at narrow split width (540 pt) and verify
    //    all 4 numeric/CI cells paint their exact formatted value without ellipsis.
    let rs_ref = app.document().result_sheet(&rs_id).unwrap();
    let tab_ref = &rs_ref.tabs[0];
    let expected_en: Vec<String> = (0..4)
        .map(|c| format_result_cell_semantic_localized(&tab_ref.rows[target_row][c], PValueFormat::FourDecimal, false, Some(15), "en").text)
        .collect();
    assert!(expected_en[0].contains('<'), "p-value must carry comparison sign: {:?}", expected_en[0]);
    assert_eq!(expected_en[2], "987654321");

    // Scroll to each numeric column at row 200 and settle 2 frames (dynamic width expansion + paint).
    for (c_idx, exp) in expected_en.iter().enumerate() {
        rv.scroll_to_match(rs_id.clone(), 0, ResultFindMatchKind::DataCell, target_row, c_idx);
        let _ = render_at(&app, &mut rv, 540.0, Vec::new(), 0.1 + c_idx as f64 * 0.1);
        let (meta, texts) = render_at(&app, &mut rv, 540.0, Vec::new(), 0.15 + c_idx as f64 * 0.1);
        let wid = format!("result.cell.{target_row}.{c_idx}");
        let entry = meta.find_by_widget_id(&wid).unwrap_or_else(|| {
            let seen: Vec<&str> =
                meta.entries.iter().filter(|e| e.widget_id.starts_with("result.cell.")).map(|e| e.widget_id.as_str()).take(20).collect();
            panic!("missing {wid} at narrow split width (scroll=({}, {}), seen={seen:?})", rv.scroll_offset_x, rv.scroll_offset_y)
        });
        assert!(!entry.ellipsized, "R27.5: numeric/CI cell `{wid}` must never ellipsize: {entry:?}");
        assert_eq!(entry.label, *exp, "R27.5: cell `{wid}` label must match reference formatting");
        assert!(texts.iter().any(|t| t == exp), "R27.5: painted text for `{wid}` must contain full unclipped `{exp}` without `…` (saw {texts:?})");
    }

    // 2. Switch locale to German ("de": decimal comma) and reduce precision -> verify widths & painted values refresh.
    app.locale = String::from("de");
    let expected_de_ci = format_result_cell_semantic_localized(
        &app.document().result_sheet(&rs_id).unwrap().tabs[0].rows[target_row][3],
        PValueFormat::FourDecimal,
        false,
        Some(15),
        "de",
    )
    .text;
    assert!(expected_de_ci.contains(','), "German locale CI must use decimal comma: {expected_de_ci}");
    rv.scroll_to_match(rs_id.clone(), 0, ResultFindMatchKind::DataCell, target_row, 3);
    let _ = render_at(&app, &mut rv, 540.0, Vec::new(), 1.0);
    let (meta_de, texts_de) = render_at(&app, &mut rv, 540.0, Vec::new(), 1.1);
    let ci_de = meta_de.find_by_widget_id(&format!("result.cell.{target_row}.3")).unwrap();
    assert!(!ci_de.ellipsized, "German CI cell must not ellipsize");
    assert_eq!(ci_de.label, expected_de_ci);
    assert!(texts_de.iter().any(|t| t == &expected_de_ci), "German painted CI must match full `{expected_de_ci}`");

    // 3. Smallest supported horizontal-split Results pane width (720 pt breakpoint * 15% = ~106 pt):
    //    verify horizontal panning across the long CI (never elided, total width > 106 pt) AND
    //    keyboard-accessible full-value reveal (`Space` opens readout, `Escape` dismisses).
    app.locale = String::from("en");
    rv.scroll_to_match(rs_id.clone(), 0, ResultFindMatchKind::DataCell, target_row, 3);
    let _ = render_at(&app, &mut rv, 106.0, Vec::new(), 2.0);
    let (meta_106, texts_106) = render_at(&app, &mut rv, 106.0, Vec::new(), 2.1);
    let ci_106 = meta_106.find_by_widget_id(&format!("result.cell.{target_row}.3")).unwrap();
    assert!(!ci_106.ellipsized, "R27.5: long CI at 106pt pane width must never ellipsize with `…`");
    assert_eq!(ci_106.label, expected_en[3]);
    assert!(rv.last_natural_table_width_pt > 106.0, "horizontal scroll extent must not be clamped to 106pt viewport");
    assert!(texts_106.iter().any(|t| t == &expected_en[3]), "unclipped CI galley must paint full text for smooth horizontal panning");

    // Trigger keyboard full-value reveal via Space.
    let space_ev = vec![egui::Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
    let (meta_reveal, _) = render_at(&app, &mut rv, 106.0, space_ev, 2.2);
    assert!(rv.full_value_reveal_open, "Space on focused cell must open keyboard full-value reveal");
    let readout = meta_reveal.find_by_widget_id("results.cell.full_value_readout").expect("missing keyboard full-value readout");
    assert_eq!(readout.label, expected_en[3], "full-value readout must expose complete formatted CI");
    assert!(!readout.ellipsized, "full-value readout must wrap without ellipsizing");

    // Dismiss via Escape.
    let esc_ev = vec![egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
    let (meta_closed, _) = render_at(&app, &mut rv, 106.0, esc_ev, 2.3);
    assert!(!rv.full_value_reveal_open, "Escape must dismiss full-value reveal");
    assert!(meta_closed.find_by_widget_id("results.cell.full_value_readout").is_none());
}

#[test]
fn pvalue_s_value_tooltip_computes_bits_and_skips_fdr_q_values() {
    let p_cell = |raw: f64| ResultCell::PValue { raw, formatted: format!("{raw:.4}"), stars: String::new() };
    assert_eq!(pvalue_s_value_note(&p_cell(0.03125), "P value", "Group A vs B", "en").as_deref(), Some("S = 5.0 bits"));
    assert_eq!(pvalue_s_value_note(&p_cell(0.05), "Adjusted P", "Group A vs B", "en").as_deref(), Some("S = 4.3 bits"));
    assert_eq!(pvalue_s_value_note(&p_cell(0.05), "Adjusted P", "Group A vs B", "de").as_deref(), Some("S = 4,3 bits"));
    assert_eq!(pvalue_s_value_note(&p_cell(1.0), "P value", "", "en").as_deref(), Some("S = 0.0 bits"));
    assert_eq!(pvalue_s_value_note(&p_cell(0.0), "P value", "", "en").as_deref(), Some("S = ∞ bits"));

    // FDR q-values are false discovery rates, not tail probabilities under H0 -> no S-value.
    assert_eq!(pvalue_s_value_note(&p_cell(0.05), "Adjusted q (BH)", "Row 1", "en"), None);
    assert_eq!(pvalue_s_value_note(&p_cell(0.05), "FDR q value", "Row 1", "en"), None);
    assert_eq!(pvalue_s_value_note(&p_cell(0.05), "Value", "q-value", "en"), None);

    // Non-PValue and invalid probabilities return None.
    assert_eq!(pvalue_s_value_note(&ResultCell::Number { value: 0.05, prefix: None, units: None }, "P value", "", "en"), None);
    assert_eq!(pvalue_s_value_note(&p_cell(f64::NAN), "P value", "", "en"), None);
    assert_eq!(pvalue_s_value_note(&p_cell(-0.1), "P value", "", "en"), None);

    // BKY decision values are threshold-dependent decision values, never tail probabilities.
    assert_eq!(pvalue_s_value_note(&p_cell(0.05), "BKY decision value (at Q = 0.05)", "Row 1", "en"), None);
    assert_eq!(pvalue_s_value_note(&p_cell(0.05), "Column A", "Minimum BKY decision value", "en"), None);

    // FDR summary rows ("Minimum adjusted P / q" under an input column header, with empty
    // pairwise_comparisons) must be identified from the analysis method, while raw P rows and
    // FWER summaries still report S-values.
    let make_pstack = |method: curvebook_doc::PValueStackMethod| {
        let spec = curvebook_doc::AnalysisSpec::new(
            "res-pstack",
            "ds-1",
            AnalysisKind::PValueStack(curvebook_doc::PValueStackSpec { method, threshold: 0.05, column: None }),
        )
        .expect("valid p-value stack spec");
        ResultSheet::new(spec).expect("valid result sheet")
    };
    let bh_rs = make_pstack(curvebook_doc::PValueStackMethod::BenjaminiHochberg);
    assert!(is_fdr_or_bky_result_cell(&bh_rs, "Column A", "Minimum adjusted P / q", 9));
    assert!(!is_fdr_or_bky_result_cell(&bh_rs, "Column A", "Minimum raw P", 8));

    let bky_rs = make_pstack(curvebook_doc::PValueStackMethod::TwoStageBky);
    assert!(is_fdr_or_bky_result_cell(&bky_rs, "Column A", "Minimum BKY decision value", 9));
    assert!(is_fdr_or_bky_result_cell(&bky_rs, "BKY decision value (at Q = 0.05)", "Row 1", 0));
    assert!(!is_fdr_or_bky_result_cell(&bky_rs, "Column A", "Minimum raw P", 8));

    let bonf_rs = make_pstack(curvebook_doc::PValueStackMethod::Bonferroni);
    assert!(!is_fdr_or_bky_result_cell(&bonf_rs, "Column A", "Minimum adjusted P / q", 9));

    let mr_fdr_spec = curvebook_doc::AnalysisSpec::new(
        "res-mr",
        "ds-1",
        AnalysisKind::MultipleRowTTests(curvebook_doc::MultipleRowTestsSpec {
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::BenjaminiHochbergFdr,
                ..curvebook_doc::MultiplicitySpec::default()
            },
            ..curvebook_doc::MultipleRowTestsSpec::default()
        }),
    )
    .expect("valid multiple row spec");
    let mr_fdr_rs = ResultSheet::new(mr_fdr_spec).expect("valid result sheet");
    assert!(is_fdr_or_bky_result_cell(&mr_fdr_rs, "A vs. B", "Minimum adjusted P / q", 10));
    assert!(!is_fdr_or_bky_result_cell(&mr_fdr_rs, "A vs. B", "Minimum raw P", 9));
}

#[test]
fn copy_selection_omits_headers_while_copy_table_keeps_them_and_discontiguous_tsv_works() {
    use crate::dialogs_canvas::copy_result_table_to_clipboard;

    let (doc, rs_id) = make_nl_test_sheet();
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));

    // 1. Copy Table (force_full = true) includes "Row" + column headers + row labels.
    let full_tsv = copy_result_table_to_clipboard(&mut app, rs_id.as_str(), true).command_result.unwrap()["copied_text"].as_str().unwrap().to_owned();
    let full_lines: Vec<&str> = full_tsv.lines().collect();
    assert!(full_lines.len() >= 4, "expected header + 3 data rows, got {full_lines:?}");
    assert!(
        full_lines[0].starts_with("Row\tBest-fit value\tStd. Error\t95% CI (profile likelihood)"),
        "Copy Table must include headers: {}",
        full_lines[0]
    );

    // 2. Copy Selection on 2+ rows in 1 column must NOT prepend column header (#27).
    app.canvas_dialogs.result_view.bound_sheet_id = Some(rs_id.as_str().to_owned());
    app.canvas_dialogs.result_view.bound_tab_idx = Some(0);
    app.canvas_dialogs.result_view.selected_anchor = Some((0, 0));
    app.canvas_dialogs.result_view.selected_focus = Some((2, 0));
    let single_col_tsv =
        copy_result_table_to_clipboard(&mut app, rs_id.as_str(), false).command_result.unwrap()["copied_text"].as_str().unwrap().to_owned();
    let single_col_lines: Vec<&str> = single_col_tsv.lines().collect();
    assert_eq!(single_col_lines.len(), 3, "single-column selection must copy strictly 3 data cells: {single_col_lines:?}");
    assert!(!single_col_tsv.contains("Best-fit value"), "Copy Selection must not prepend column header");

    // 3. Copy Selection covering all visible rows across all columns must NOT prepend headers or "Row" (#27).
    app.canvas_dialogs.result_view.selected_anchor = Some((0, 0));
    app.canvas_dialogs.result_view.selected_focus = Some((3, 4));
    let all_cells_sel_tsv =
        copy_result_table_to_clipboard(&mut app, rs_id.as_str(), false).command_result.unwrap()["copied_text"].as_str().unwrap().to_owned();
    let all_cells_lines: Vec<&str> = all_cells_sel_tsv.lines().collect();
    assert_eq!(all_cells_lines.len(), 4, "full-block selection must copy strictly 4 data rows: {all_cells_lines:?}");
    assert!(!all_cells_sel_tsv.contains("Row\t"), "Copy Selection must not prepend synthetic Row column");
    assert!(!all_cells_sel_tsv.contains("Best-fit value"), "Copy Selection must not prepend headers");

    // 4. Discontiguous selection (#29) copies only the selected non-contiguous cells with no headers.
    let mut cells = std::collections::BTreeSet::new();
    cells.insert((0, 0));
    cells.insert((2, 0));
    app.egui_views.results_view.discontiguous_cells = Some((rs_id.clone(), 0, cells));
    let discontig_tsv =
        copy_result_table_to_clipboard(&mut app, rs_id.as_str(), false).command_result.unwrap()["copied_text"].as_str().unwrap().to_owned();
    let discontig_lines: Vec<&str> = discontig_tsv.lines().collect();
    assert_eq!(discontig_lines.len(), 2, "discontiguous 2-cell single-column copy must emit 2 lines: {discontig_lines:?}");
    assert!(!discontig_tsv.contains("Best-fit value"));
}

#[test]
fn header_click_selects_column_cmd_click_toggles_discontiguous_and_manual_col_resize_works() {
    let (doc, rs_id) = make_nl_test_sheet();
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let mut rv = ResultsViewEguiState::default();
    let mut meta = FrameInspectMeta::new();

    // Initial layout pass.
    for _ in 0..2 {
        let mut intents = PendingUiIntents::new();
        meta = FrameInspectMeta::new();
        let mut out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840.0, 420.0))), ..Default::default() }, |ui| {
                meta.begin_pass(ui.ctx());
                let _ = render_results_view_for_sheet(
                    ui,
                    ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                    &mut rv,
                    &mut meta,
                    &mut intents,
                );
            });
        out.textures_delta.clear();
    }

    // #22: Sub-bar omits View source data / View graph.
    assert!(meta.find_by_widget_id("result.view_source_data").is_none());
    assert!(meta.find_by_widget_id("result.view_graph").is_none());

    // #28: Click column 0 header selects all 3 visible data rows in column 0.
    let col0_hdr = meta.find_by_widget_id("result.header.col.0").expect("col 0 header");
    let col0_pt = col0_hdr.clipped_rect.center();
    let initial_col0_w = col0_hdr.unclipped_rect.width();
    let mut intents = PendingUiIntents::new();
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840.0, 420.0))),
            events: vec![
                egui::Event::PointerMoved(col0_pt),
                egui::Event::PointerButton { pos: col0_pt, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
                egui::Event::PointerButton { pos: col0_pt, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
            ],
            ..Default::default()
        },
        |ui| {
            meta = FrameInspectMeta::new();
            meta.begin_pass(ui.ctx());
            let _ = render_results_view_for_sheet(
                ui,
                ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                &mut rv,
                &mut meta,
                &mut intents,
            );
        },
    );
    out.textures_delta.clear();
    assert_eq!(rv.selected_range(&rs_id, 0), Some((0, 3, 0, 0)), "clicking column 0 header must select rows 0..=3 in col 0");

    // #28: Shift+Click column 1 header extends selection to columns 0..=1.
    let col1_pt = meta.find_by_widget_id("result.header.col.1").expect("col 1 header").clipped_rect.center();
    let mut intents2 = PendingUiIntents::new();
    let mut out2 = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840.0, 420.0))),
            events: vec![
                egui::Event::PointerMoved(col1_pt),
                egui::Event::PointerButton { pos: col1_pt, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::SHIFT },
                egui::Event::PointerButton { pos: col1_pt, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT },
            ],
            ..Default::default()
        },
        |ui| {
            meta = FrameInspectMeta::new();
            meta.begin_pass(ui.ctx());
            let _ = render_results_view_for_sheet(
                ui,
                ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                &mut rv,
                &mut meta,
                &mut intents2,
            );
        },
    );
    out2.textures_delta.clear();
    assert_eq!(rv.selected_range(&rs_id, 0), Some((0, 3, 0, 1)), "Shift+Click column 1 header must extend to cols 0..=1");

    // #29: Click cell (0, 0) then Cmd/Ctrl+Click cell (2, 0) creates discontiguous selection {(0,0), (2,0)}.
    let cell_0_0 = meta.find_by_widget_id("result.cell.0.0").expect("cell (0,0)").clipped_rect.center();
    let cell_2_0 = meta.find_by_widget_id("result.cell.2.0").expect("cell (2,0)").clipped_rect.center();
    let mut out3 = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840.0, 420.0))),
            events: vec![
                egui::Event::PointerMoved(cell_0_0),
                egui::Event::PointerButton { pos: cell_0_0, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
                egui::Event::PointerButton { pos: cell_0_0, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
            ],
            ..Default::default()
        },
        |ui| {
            meta = FrameInspectMeta::new();
            meta.begin_pass(ui.ctx());
            let mut intents3 = PendingUiIntents::new();
            let _ = render_results_view_for_sheet(
                ui,
                ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                &mut rv,
                &mut meta,
                &mut intents3,
            );
        },
    );
    out3.textures_delta.clear();
    for (modifiers, selected) in [(Modifiers::COMMAND, true), (Modifiers::CTRL, false)] {
        for pressed in [true, false] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840.0, 420.0))),
                    events: vec![
                        egui::Event::PointerMoved(cell_2_0),
                        egui::Event::PointerButton { pos: cell_2_0, button: egui::PointerButton::Primary, pressed, modifiers },
                    ],
                    ..Default::default()
                },
                |ui| {
                    meta = FrameInspectMeta::new();
                    meta.begin_pass(ui.ctx());
                    let mut intents = PendingUiIntents::new();
                    let _ = render_results_view_for_sheet(
                        ui,
                        ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                        &mut rv,
                        &mut meta,
                        &mut intents,
                    );
                },
            );
            output.textures_delta.clear();
        }
        assert!(rv.is_cell_selected(&rs_id, 0, 0, 0));
        assert!(!rv.is_cell_selected(&rs_id, 0, 1, 0), "the middle row stays outside the selection");
        assert_eq!(rv.is_cell_selected(&rs_id, 0, 2, 0), selected, "one click must toggle the cell exactly once");
    }

    // #7: Manual column width override updates rendered width and clearing restores auto-fit width.
    let target_w = initial_col0_w + 80.0;
    rv.set_manual_col_width(&rs_id, 0, 0, target_w);
    let mut out5 =
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840.0, 420.0))), ..Default::default() }, |ui| {
            meta = FrameInspectMeta::new();
            meta.begin_pass(ui.ctx());
            let mut intents5 = PendingUiIntents::new();
            let _ = render_results_view_for_sheet(
                ui,
                ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                &mut rv,
                &mut meta,
                &mut intents5,
            );
        });
    out5.textures_delta.clear();
    let resized_w = meta.find_by_widget_id("result.header.col.0").expect("col 0 header").unclipped_rect.width();
    assert!((resized_w - target_w).abs() < 1.0, "expected manual width {target_w}, got {resized_w}");

    rv.clear_manual_col_width(&rs_id, 0, 0);
    let mut out6 =
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(840.0, 420.0))), ..Default::default() }, |ui| {
            meta = FrameInspectMeta::new();
            meta.begin_pass(ui.ctx());
            let mut intents6 = PendingUiIntents::new();
            let _ = render_results_view_for_sheet(
                ui,
                ResultsViewRenderInput { app: &app, sheet_id: Some(&rs_id), tokens: &tokens, enabled: true },
                &mut rv,
                &mut meta,
                &mut intents6,
            );
        });
    out6.textures_delta.clear();
    let reset_w = meta.find_by_widget_id("result.header.col.0").expect("col 0 header").unclipped_rect.width();
    assert!((reset_w - initial_col0_w).abs() < 1.0, "expected auto-fit width {initial_col0_w}, got {reset_w}");
}

#[test]
fn concise_tab_labels_shorten_multiple_comparisons_prefix() {
    assert_eq!(concise_result_tab_label("Multiple comparisons: Row 1").as_ref(), "Comparisons: Row 1");
    assert_eq!(concise_result_tab_label("ANOVA table").as_ref(), "ANOVA table");
}

#[test]
fn se_driven_rounding_in_results_view_preserves_full_precision_tooltip_and_clipboard_copy() {
    use super::formatting::{format_result_cell_semantic_with_se, full_precision_detail_for_cell};
    use curvebook_doc::ResultTabSeContext;

    let raw_est = 1.234_567_89_f64;
    let raw_se = 0.034_123_45_f64;
    let raw_lo = 1.167_234_56_f64;
    let raw_hi = 1.301_901_22_f64;

    let tab = ResultTab {
        id: String::from("params"),
        title: String::from("Best-Fit Values"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Best-fit value"), String::from("Std. Error"), String::from("95% CI")],
        row_labels: vec![String::from("Slope")],
        rows: vec![vec![
            ResultCell::Number { value: raw_est, prefix: None, units: None },
            ResultCell::Number { value: raw_se, prefix: None, units: None },
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(raw_lo), upper: CiBound::Finite(raw_hi) },
        ]],
        footnotes: Vec::new(),
    };

    let se_ctx = ResultTabSeContext::from_tab(&tab);
    let est_disp = format_result_cell_semantic_with_se(&tab.rows[0][0], PValueFormat::FourDecimal, false, None, se_ctx.decimals_for_cell(0, 0), "en");
    let se_disp = format_result_cell_semantic_with_se(&tab.rows[0][1], PValueFormat::FourDecimal, false, None, se_ctx.decimals_for_cell(0, 1), "en");
    let ci_disp = format_result_cell_semantic_with_se(&tab.rows[0][2], PValueFormat::FourDecimal, false, None, se_ctx.decimals_for_cell(0, 2), "en");

    assert_eq!(est_disp.text, "1.235");
    assert_eq!(se_disp.text, "0.034");
    assert_eq!(ci_disp.text, "[1.167, 1.302]");

    // Full-precision tooltip surfaces the unrounded stored f64 value.
    let tip = full_precision_detail_for_cell(&tab.rows[0][0], &est_disp.text, "en", &crate::i18n::LocalePreset::for_locale("en"))
        .expect("full-precision tooltip");
    assert!(tip.contains("1.23456789"), "expected full stored value in tooltip, got {tip}");

    // Explicit user sig-fig override takes precedence over SE-driven rounding.
    let override_disp =
        format_result_cell_semantic_with_se(&tab.rows[0][0], PValueFormat::FourDecimal, false, Some(6), se_ctx.decimals_for_cell(0, 0), "en");
    assert_eq!(override_disp.text, "1.23457");
}

#[test]
fn result_visible_rows_cache_reuses_arc_and_invalidates_on_collapse_or_mutation() {
    use std::sync::Arc;

    use super::table_paint::cached_result_visible_rows;

    let ctx = egui::Context::default();
    let scope = egui::Id::unique("pane_primary");
    let sid = SheetId::new("res-1");
    let tab = ResultTab {
        id: String::from("main"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Value")],
        row_labels: vec![String::from("Section A"), String::from("Row 1"), String::from("Row 2")],
        rows: vec![
            vec![ResultCell::Empty],
            vec![ResultCell::Number { value: 1.0, units: None, prefix: None }],
            vec![ResultCell::Number { value: 2.0, units: None, prefix: None }],
        ],
        footnotes: Vec::new(),
    };
    let mut state = ResultsViewEguiState::default();

    let first = cached_result_visible_rows(&ctx, scope, &sid, 0, 10, &tab, &state);
    let second = cached_result_visible_rows(&ctx, scope, &sid, 0, 10, &tab, &state);
    assert!(Arc::ptr_eq(&first, &second), "steady frames must reuse cached Arc<ResultVisibleRows>");
    assert_eq!(first.len(), 3);

    // Collapsing via UI toggle (rev bump + set insert) invalidates cache immediately.
    let sec_key = ResultVisibleRows::section_key(&sid, &tab, 0);
    state.collapsed_sections.insert(sec_key.clone());
    state.collapsed_sections_rev = state.collapsed_sections_rev.wrapping_add(1);
    let collapsed = cached_result_visible_rows(&ctx, scope, &sid, 0, 10, &tab, &state);
    assert!(!Arc::ptr_eq(&second, &collapsed));
    assert_eq!(collapsed.len(), 1);

    // Direct set mutation without rev bump (e.g. expand_for_raw_row) also invalidates cache.
    state.collapsed_sections.remove(&sec_key);
    let expanded = cached_result_visible_rows(&ctx, scope, &sid, 0, 10, &tab, &state);
    assert!(!Arc::ptr_eq(&collapsed, &expanded));
    assert_eq!(expanded.len(), 3);

    // Mutation sequence bump invalidates cache even when collapsed state is unchanged.
    let mutated = cached_result_visible_rows(&ctx, scope, &sid, 0, 11, &tab, &state);
    assert!(!Arc::ptr_eq(&expanded, &mutated));
}

#[test]
fn interactive_accesskit_gated_frame_populates_viewport_rect_and_paints_results_table() {
    let (doc, _rs_id) = make_nl_test_sheet();
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let mut views = crate::egui_shell::EguiShellViewState::default();
    let mut meta = FrameInspectMeta::default();
    let mut intents = crate::egui_shell::PendingUiIntents::default();

    let ctx = egui::Context::default();
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with("cb.interactive_accesskit_gated"), true));
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };

    let mut output = ctx.run_ui(raw, |ui| {
        crate::egui_shell::inspect_bridge::render_egui_shell_frame_with_host(ui, &app, &mut views, &mut meta, &mut intents, false);
    });
    output.textures_delta.clear();

    assert!(meta.viewport_rect.is_positive(), "meta.viewport_rect must be populated even when interactive AccessKit gating is enabled");
    assert_eq!(meta.viewport_rect, screen);
    assert!(!collect_text_colors(&output.shapes, "Best-fit value").is_empty(), "results table header must paint under interactive AccessKit gating");
    assert!(!collect_text_colors(&output.shapes, "LogIC50").is_empty(), "results table row label must paint under interactive AccessKit gating");
    assert!(!collect_text_colors(&output.shapes, "Unstable").is_empty(), "results table cell text must paint under interactive AccessKit gating");
}

#[test]
fn cb_1286_and_cb_1332_se_context_reuses_cached_arc_and_gc_evicts_when_omitted() -> Result<(), &'static str> {
    use std::sync::Arc;

    let (doc, sid) = make_nl_test_sheet();
    let rs = doc.result_sheet(&sid).ok_or("missing NL result sheet")?;
    let tab = &rs.tabs[0];
    let ctx = egui::Context::default();

    let mut first = Arc::new(curvebook_doc::ResultTabSeContext::from_tab(tab));
    let mut second = Arc::clone(&first);
    let mut out = ctx.run_ui(egui::RawInput::default(), |_ui| {
        first = super::table_layout::cached_result_se_context(&ctx, &sid, 0, 10, tab);
        second = super::table_layout::cached_result_se_context(&ctx, &sid, 0, 10, tab);
    });
    out.textures_delta.clear();
    assert!(Arc::ptr_eq(&first, &second), "same mutation_seq must reuse cached Arc<ResultTabSeContext>");

    let mut mutated = Arc::clone(&first);
    let mut out2 = ctx.run_ui(egui::RawInput::default(), |_ui| {
        mutated = super::table_layout::cached_result_se_context(&ctx, &sid, 0, 11, tab);
    });
    out2.textures_delta.clear();
    assert!(!Arc::ptr_eq(&first, &mutated), "mutation_seq bump must rebuild CachedResultSeContext");

    // Frame N+1 omits cached_result_se_context -> EguiMemoryGc sweeps the cached entry on pass end.
    let mut out3 = ctx.run_ui(egui::RawInput::default(), |_ui| {});
    out3.textures_delta.clear();
    let mut rebuilt = Arc::clone(&mutated);
    let mut out4 = ctx.run_ui(egui::RawInput::default(), |_ui| {
        rebuilt = super::table_layout::cached_result_se_context(&ctx, &sid, 0, 11, tab);
    });
    out4.textures_delta.clear();
    assert!(!Arc::ptr_eq(&mutated, &rebuilt), "EguiMemoryGc must evict CachedResultSeContext after an omitted frame");
    Ok(())
}

#[test]
fn results_view_resize_handles_expose_labeled_splitter_accesskit_nodes() {
    let (doc, _rs_id) = make_nl_test_sheet();
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let mut views = crate::egui_shell::EguiShellViewState::default();
    let mut meta = FrameInspectMeta::default();
    let mut intents = crate::egui_shell::PendingUiIntents::default();

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        crate::egui_shell::inspect_bridge::render_egui_shell_frame_with_host(ui, &app, &mut views, &mut meta, &mut intents, false);
    });
    out.textures_delta.clear();

    let update = out.platform_output.accesskit_update.as_ref().expect("accesskit update");
    let splitter_labels: Vec<&str> =
        update.nodes.iter().filter(|(_, n)| n.role() == egui::accesskit::Role::Splitter).filter_map(|(_, n)| n.label()).collect();
    assert!(splitter_labels.contains(&"Resize Row Stub Column"), "missing row-stub splitter label: {splitter_labels:?}");
    assert!(splitter_labels.iter().any(|l| l.starts_with("Resize Best-fit value Column")), "missing column splitter label: {splitter_labels:?}");
}

#[test]
fn results_find_matches_localized_status_text_and_se_aligned_decimals() {
    use crate::egui_shell::sheet_find_bar::find_matches_in_result_sheet_with_locale;

    let (doc, sid) = make_nl_test_sheet();
    let rs = doc.result_sheet(&sid).expect("nl result sheet");
    // In German locale, "Unstable" renders as "Instabil" and must be found by Cmd+F.
    let de_hits = find_matches_in_result_sheet_with_locale(rs, 0, false, "Instabil", false, true, "de");
    assert!(!de_hits.is_empty(), "German Cmd+F must match localized 'Instabil'");

    // SE-aligned decimals: Estimate = 1.23456789 with Std. Error = 0.03412345 renders as "1.235".
    let mut se_rs = rs.clone();
    se_rs.tabs = vec![ResultTab {
        id: String::from("t-se"),
        title: String::from("Best-Fit Values"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Best-fit value"), String::from("Std. Error")],
        row_labels: vec![String::from("Slope")],
        rows: vec![vec![
            ResultCell::Number { value: 1.234_567_89, prefix: None, units: None },
            ResultCell::Number { value: 0.034_123_45, prefix: None, units: None },
        ]],
        footnotes: Vec::new(),
    }]
    .into();
    let se_hits = find_matches_in_result_sheet_with_locale(&se_rs, 0, false, "1.235", false, true, "en");
    assert_eq!(se_hits.len(), 1, "Cmd+F must match SE-aligned formatted decimal '1.235'");
}

#[test]
fn diagnostic_columns_dependency_and_hougaard_format_uniformly_and_preserve_raw_values() {
    use super::formatting::{format_result_cell_semantic_with_se, full_precision_detail_for_cell};
    use crate::dialogs_canvas::copy_result_table_to_clipboard;
    use curvebook_doc::ResultTabSeContext;

    let tab = ResultTab {
        id: String::from("params"),
        title: String::from("Best-fit values"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Best-fit value"), String::from("Std. Error"), String::from("Dependency"), String::from("Hougaard |g1|")],
        row_labels: vec![String::from("Top"), String::from("Bottom"), String::from("LogIC50"), String::from("HillSlope")],
        rows: vec![
            vec![
                ResultCell::Number { value: 98.5432, prefix: None, units: None },
                ResultCell::Number { value: 1.23, prefix: None, units: None },
                ResultCell::Number { value: 0.0, prefix: None, units: None },
                ResultCell::Number { value: 1.649, prefix: None, units: None },
            ],
            vec![
                ResultCell::Number { value: 4.1234, prefix: None, units: None },
                ResultCell::Number { value: 0.45, prefix: None, units: None },
                ResultCell::Number { value: 4.441e-16, prefix: None, units: None },
                ResultCell::Number { value: 1.6019, prefix: None, units: None },
            ],
            vec![
                ResultCell::Number { value: -6.4321, prefix: None, units: None },
                ResultCell::Number { value: 0.082, prefix: None, units: None },
                ResultCell::Number { value: 0.851_234_56, prefix: None, units: None },
                ResultCell::Number { value: -4.441e-16, prefix: None, units: None },
            ],
            vec![
                ResultCell::Number { value: 1.0, prefix: None, units: None },
                ResultCell::Number { value: 0.25, prefix: None, units: None },
                ResultCell::Number { value: 1.0, prefix: None, units: None },
                ResultCell::Number { value: 1.5e6, prefix: None, units: None },
            ],
        ],
        footnotes: Vec::new(),
    };

    let se_ctx = ResultTabSeContext::from_tab(&tab);
    let fmt = |r: usize, c: usize, sig: Option<u8>| {
        format_result_cell_semantic_with_se(&tab.rows[r][c], PValueFormat::FourDecimal, false, sig, se_ctx.decimals_for_cell(r, c), "en").text
    };

    // Dependency: uniform 4 decimal places (`0.0000`–`1.0000`), near-zero IEEE-754 noise snaps to `0.0000`.
    assert_eq!(fmt(0, 2, None), "0.0000");
    assert_eq!(fmt(1, 2, None), "0.0000");
    assert_eq!(fmt(2, 2, None), "0.8512");
    assert_eq!(fmt(3, 2, None), "1.0000");

    // Hougaard |g1|: uniform 4 decimal places for `< 1e6`, near-zero snaps to `0.0000`, scientific for `>= 1e6`.
    assert_eq!(fmt(0, 3, None), "1.6490");
    assert_eq!(fmt(1, 3, None), "1.6019");
    assert_eq!(fmt(2, 3, None), "0.0000");
    assert_eq!(fmt(3, 3, None), "1.500e6");

    // Explicit sig_figs override takes precedence over diagnostic fixed-decimal formatting.
    assert_eq!(fmt(0, 3, Some(3)), "1.65");
    assert_eq!(fmt(2, 2, Some(6)), "0.851235");

    // Hover full-precision tooltip still exposes unrounded stored f64 values.
    let tip = full_precision_detail_for_cell(&tab.rows[2][2], &fmt(2, 2, None), "en", &crate::i18n::LocalePreset::for_locale("en"))
        .expect("full-precision tooltip for rounded Dependency");
    assert!(tip.contains("0.85123456"), "expected full stored Dependency in tooltip, got {tip}");

    // Stored f64 values and clipboard export remain untouched by display-only diagnostic formatting.
    assert_eq!(tab.rows[1][2], ResultCell::Number { value: 4.441e-16, prefix: None, units: None });
    assert_eq!(tab.rows[2][2], ResultCell::Number { value: 0.851_234_56, prefix: None, units: None });
    let (mut doc, rs_id) = make_nl_test_sheet();
    if let Some(rs) = doc.result_sheet_mut(&rs_id) {
        rs.tabs = vec![tab].into();
    }
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let copied = copy_result_table_to_clipboard(&mut app, rs_id.as_str(), true).command_result.expect("copied_text")["copied_text"]
        .as_str()
        .expect("string")
        .to_owned();
    assert!(copied.contains("4.441e-16"), "clipboard copy must remain untouched by display-only near-zero snapping: {copied}");
    assert!(copied.contains("1.649\n"), "clipboard copy must remain untouched by display-only zero-padding: {copied}");
}
