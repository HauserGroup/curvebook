#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! UI tests for `DescriptiveSpec::custom_upper_percentile` in the `egui_shell` Descriptive
//! Statistics modal and `AnalyzeDialogState` wiring.

use crate::prelude::*;

use curvebook_ui_egui::dialogs_canvas::AnalyzeDialogState;

fn scroll_modal_to_widget(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str) {
    let is_vis = |drv: &EguiHumanPathDriver<'_, ShellTestState>| {
        drv.frame_meta().find_by_widget_id(wid).is_some_and(|e| e.clipped_rect.is_positive() && e.clipped_rect.height() >= 8.0)
    };
    if is_vis(driver) {
        return;
    }
    let anchor = driver
        .frame_meta()
        .find_by_widget_id("edit.desc.normality_only")
        .or_else(|| driver.frame_meta().find_by_widget_id("edit.desc.more_metrics_toggle"))
        .map_or(egui::pos2(640.0, 380.0), |n| n.clipped_rect.center());
    for dy in [-200.0_f32, 200.0_f32] {
        for _ in 0..14 {
            let _ = driver.wheel_at(anchor, egui::vec2(0.0, dy));
            driver.run_settled();
            if is_vis(driver) {
                return;
            }
        }
    }
}

#[test]
fn descriptive_modal_custom_upper_percentile_round_trip() {
    let (doc, _) = seed_column_doc(
        "Descriptive Custom Percentile UI Test",
        "col-desc",
        "Descriptive Data",
        ColumnDesignHint::UnpairedReplicates,
        &[("Assay", &[2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0])],
    )
    .unwrap();
    let mut session = Session::from_document(doc);
    let kind_val = serde_json::to_value(AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let _ = session.execute("analysis.run", json!({ "sheet_id": "res-desc", "source_sheet_id": "col-desc", "kind": kind_val })).unwrap();
    let res_id = SheetId::try_new("res-desc").unwrap();

    let mut app = UiApp::from_session(session);
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&snap, &res_id));
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::default(), tokens);

    scroll_modal_to_widget(&mut driver, "edit.desc.custom_pct_toggle");
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.custom_pct_toggle").is_some());
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.custom_pct").is_none());

    driver.click_widget_id("edit.desc.custom_pct_toggle").unwrap();
    driver.run_settled();
    scroll_modal_to_widget(&mut driver, "edit.desc.custom_pct");
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.custom_pct").is_some());

    for invalid in ["40", "100"] {
        set_textbox(&mut driver, "edit.desc.custom_pct", invalid).unwrap();
    }
    assert!(matches!(
        &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
        AnalysisKind::DescriptiveStats(d) if d.custom_upper_percentile == Some(90.0)
    ));

    set_textbox(&mut driver, "edit.desc.custom_pct", "95").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    {
        let rs = driver.state().app.document().result_sheet(&res_id).unwrap();
        assert!(matches!(&rs.analysis.kind, AnalysisKind::DescriptiveStats(d) if d.custom_upper_percentile == Some(95.0)));
        let tab = rs.tabs.iter().find(|t| t.id == "desc-summary").expect("desc-summary tab");
        for lbl in [
            "5% Percentile (Type 6)",
            "95% Percentile (Type 6)",
            "95% CI of Geometric mean",
            "95% CI of Harmonic mean",
            "95% CI of Quadratic mean (RMS)",
        ] {
            assert!(tab.row_labels.iter().any(|l| l == lbl), "missing `{lbl}`");
        }
    }

    let doc2 = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc2, &res_id));
    driver.run_settled();
    scroll_modal_to_widget(&mut driver, "edit.desc.custom_pct");
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.custom_pct").is_some());
    scroll_modal_to_widget(&mut driver, "edit.desc.custom_pct_toggle");
    driver.click_widget_id("edit.desc.custom_pct_toggle").unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.custom_pct").is_none());
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();

    let rs = driver.state().app.document().result_sheet(&res_id).unwrap();
    assert!(matches!(&rs.analysis.kind, AnalysisKind::DescriptiveStats(d) if d.custom_upper_percentile.is_none()));
    assert!(!rs.tabs.iter().find(|t| t.id == "desc-summary").unwrap().row_labels.iter().any(|l| l.contains("Type 6")));
}

#[test]
fn analyze_dialog_wires_custom_upper_percentile_into_analysis_run() {
    let (doc, sid) =
        seed_column_doc("Run", "col-run", "Run Data", ColumnDesignHint::UnpairedReplicates, &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0])]).unwrap();
    let mut dlg = AnalyzeDialogState::default();
    dlg.open_for_data_sheet(doc.data_sheet(&sid).unwrap());
    dlg.select_catalog_entry("stats.descriptive");
    dlg.descriptive_custom_upper_percentile = Some(97.5);

    let intent = dlg.build_create_new_intent().expect("analysis.run intent");
    assert_eq!(intent.command_id, "analysis.run");
    assert_eq!(intent.params.pointer("/kind/DescriptiveStats/custom_upper_percentile").and_then(serde_json::Value::as_f64), Some(97.5));
}

#[test]
fn descriptive_modal_visibility_precision_and_save_as_default_round_trip() {
    use curvebook_doc::ResultCell;
    use curvebook_ui_egui::egui_shell::results_view::format_result_cell_display_text;
    use curvebook_ui_egui::{extract_descriptive_default_from_preferences_extra, write_descriptive_default_to_preferences_extra};

    let (doc, sid) = seed_column_doc(
        "Descriptive Parity UI Test",
        "col-desc-vis",
        "Descriptive Data",
        ColumnDesignHint::UnpairedReplicates,
        &[("Assay", &[2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0])],
    )
    .unwrap();
    let mut session = Session::from_document(doc);
    let kind_val = serde_json::to_value(AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let _ = session.execute("analysis.run", json!({ "sheet_id": "res-desc-vis", "source_sheet_id": "col-desc-vis", "kind": kind_val })).unwrap();
    let res_id = SheetId::try_new("res-desc-vis").unwrap();

    let mut app = UiApp::from_session(session);
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&snap, &res_id));
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::default(), tokens);

    // Toggle off Harmonic mean & Sum on Parameters tab, then switch to Options tab for precision & Save as Default.
    driver.click_widget_id("edit.desc.metric.harmonic_mean").unwrap();
    driver.click_widget_id("edit.desc.metric.sum").unwrap();
    driver.click_widget_id("edit.tab.options").unwrap();
    driver.run_settled();
    driver.click_widget_id("edit.desc.sig_figs.inc").unwrap();
    driver.click_widget_id("edit.desc.save_as_default").unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.sig_figs.auto").is_some());

    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();

    {
        let rs = driver.state().app.document().result_sheet(&res_id).unwrap();
        let AnalysisKind::DescriptiveStats(d) = &rs.analysis.kind else {
            panic!("expected DescriptiveStats");
        };
        assert!(!d.visible_metrics.harmonic_mean && !d.visible_metrics.sum && d.visible_metrics.mean_sd_sem);
        assert_eq!(d.significant_digits, Some(5));
        let tab = rs.tabs.iter().find(|t| t.id == "desc-summary").expect("desc-summary tab");
        assert!(!tab.row_labels.iter().any(|l| l == "Harmonic mean" || l == "95% CI of Harmonic mean" || l == "Sum"));
        assert!(tab.row_labels.iter().any(|l| l == "Mean"));
        let formatted = format_result_cell_display_text(&ResultCell::Number { value: 12.34567, prefix: None, units: None }, rs, tab);
        assert_eq!(formatted, "12.346");

        // Saved default is persisted on UiApp (with save_as_default cleared) and seeds the next Analyze dialog.
        let saved = driver.state().app.saved_descriptive_default().expect("saved descriptive default").clone();
        assert!(!saved.save_as_default);
        assert!(!saved.visible_metrics.harmonic_mean && !saved.visible_metrics.sum);
        assert_eq!(saved.significant_digits, Some(5));

        let mut extra = serde_json::Map::new();
        write_descriptive_default_to_preferences_extra(&mut extra, Some(&saved));
        assert_eq!(extract_descriptive_default_from_preferences_extra(&extra), Ok(Some(saved.clone())));

        // Invalid preferences payloads are rejected safely.
        let mut bad_extra = serde_json::Map::new();
        bad_extra.insert(String::from("descriptive_stats_default"), json!({ "significant_digits": 0 }));
        assert!(extract_descriptive_default_from_preferences_extra(&bad_extra).is_err());
    }

    // Re-opening Analyze Data... inherits the saved DescriptiveStats defaults automatically.
    let doc_after = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc_after, &sid));
    driver.state_mut().app.canvas_dialogs.analyze.select_catalog_entry("stats.descriptive");
    let intent = driver.state().app.canvas_dialogs.analyze.build_create_new_intent().expect("seeded intent");
    assert_eq!(intent.params.pointer("/kind/DescriptiveStats/significant_digits").and_then(serde_json::Value::as_u64), Some(5));
    assert_eq!(intent.params.pointer("/kind/DescriptiveStats/visible_metrics/harmonic_mean").and_then(serde_json::Value::as_bool), Some(false));
    assert_eq!(intent.params.pointer("/kind/DescriptiveStats/visible_metrics/sum").and_then(serde_json::Value::as_bool), Some(false));
}

#[test]
fn analyze_modal_surfaces_log_x_scale_warning_and_very_wide_ci_formatting() {
    use curvebook_doc::{
        AnalysisSpec, Cell, CellCoord, DataSheet, NonlinearFitSpec, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
        SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_ui_egui::AssumptionDiagnosticBanner;
    use curvebook_ui_egui::egui_shell::results_view::format_result_cell_display_text;

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    xy.x_title = String::from("Concentration (M)");
    xy.data_sets[0].title = String::from("Drug");
    let mut sheet = DataSheet::new("xy-molar", "Raw Molar Dose", TableArchetype::Xy(xy)).unwrap();
    for (r, (&x, &y)) in [1e-9, 1e-8, 1e-7, 1e-6, 1e-5].iter().zip([5.0, 18.0, 52.0, 86.0, 96.0].iter()).enumerate() {
        sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(y)).unwrap();
    }
    let sid = sheet.id.clone();
    let mut doc = ProjectDocument::new("Raw Molar UI Test").unwrap();
    doc.data_sheets.push(sheet);
    doc.active_sheet_id = Some(sid.clone());

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &sid));
    // Default equation auto-swaps to non-log on raw molar X.
    assert_eq!(app.canvas_dialogs.analyze.equation_id, "agonist_vs_response_4pl");
    // Explicitly selecting a log_* model triggers the X-scale mismatch banner & one-click switch in Analyze Data...
    app.canvas_dialogs.analyze.select_catalog_entry("fit.nonlinear");
    app.canvas_dialogs.analyze.equation_id = String::from("log_agonist_vs_response_4pl");

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::default(), tokens);
    driver.run_settled();

    assert!(driver.frame_meta().find_by_widget_id("analyze.warning.log_x_scale").is_some(), "expected X-scale mismatch warning banner");
    assert!(driver.frame_meta().find_by_widget_id("analyze.warning.switch_non_log").is_some(), "expected one-click switch button");
    driver.click_widget_id("analyze.warning.switch_non_log").unwrap();
    driver.run_settled();
    assert_eq!(driver.state().app.canvas_dialogs.analyze.equation_id, "agonist_vs_response_4pl");
    assert!(driver.frame_meta().find_by_widget_id("analyze.warning.log_x_scale").is_none());

    // Verify `"Very wide"` CI cells format cleanly and trigger the nonlinear diagnostic banner.
    let mut nl_rs = ResultSheet::new(
        AnalysisSpec::new("res-vw", "xy-molar", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line")))).unwrap(),
    )
    .unwrap();
    nl_rs.status = ResultStatus::UpToDate;
    let tab = ResultTab {
        id: String::from("nonlinear_parameters"),
        title: String::from("Best-Fit Values & Confidence Intervals"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("Best-fit value"), String::from("Confidence Interval")],
        row_labels: vec![String::from("C")],
        rows: vec![vec![
            ResultCell::Number { value: 1.25, prefix: Some(String::from("~")), units: None },
            ResultCell::Text(String::from("Very wide")),
        ]],
        footnotes: Vec::new(),
    };
    nl_rs.tabs.push(tab.clone());
    assert_eq!(format_result_cell_display_text(&ResultCell::Text(String::from("Very wide")), &nl_rs, &tab), "Very wide");
    assert!(AssumptionDiagnosticBanner::from_result(&nl_rs).is_some(), "`Very wide` cell must surface ambiguity banner");
}

#[test]
fn standalone_normality_lognormality_and_dual_qq_ui_round_trip() {
    use curvebook_doc::{DiagnosticPlotKind, GraphKind, GraphSheet, ResultStatus};
    use curvebook_ui_egui::dialogs_canvas::ActiveDialog;

    let (mut doc, col_id) = seed_column_doc(
        "Standalone Normality & Dual Q-Q",
        "col-norm",
        "Positive Assay",
        ColumnDesignHint::UnpairedReplicates,
        &[("Vehicle", &[1.2, 1.8, 2.5, 3.9, 6.2, 10.5, 18.0, 31.0]), ("Drug", &[2.1, 3.0, 4.4, 6.8, 10.2, 16.5, 25.0, 42.0])],
    )
    .unwrap();
    let gid = SheetId::try_new("graph-norm").unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data(gid.clone(), doc.data_sheet(&col_id).unwrap()).unwrap();
    gs.initialized = true;
    doc.graph_sheets.push(gs);

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &col_id));
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::default(), tokens);

    // Search for standalone Normality & Lognormality Tests and run immediately
    set_textbox(&mut driver, "analyze.search", "lognormality").unwrap();
    assert!(driver.frame_meta().find_by_widget_id("analyze.entry.stats.normality").is_some());
    driver.click_widget_id("analyze.entry.stats.normality").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    assert!(driver.state().app.document().result_sheets.is_empty());
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();

    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let rs_id = {
        let rs = driver.state().app.document().result_sheets.last().expect("created normality result sheet");
        assert_eq!(rs.status, ResultStatus::UpToDate);
        assert!(matches!(&rs.analysis.kind, AnalysisKind::DescriptiveStats(d) if d.normality_only && d.run_normality_battery && d.emit_qq_tabs));
        assert!(rs.tabs.iter().all(|t| t.id != "desc-summary"), "normality_only must omit desc-summary");
        let norm_tab = rs.tabs.iter().find(|t| t.id == "normality").expect("normality tab");
        assert!(
            norm_tab.row_labels.iter().any(|l| l.to_ascii_lowercase().contains("lognormal")),
            "expected lognormal rows in normality tab: {:?}",
            norm_tab.row_labels
        );
        assert!(rs.tabs.iter().any(|t| t.id == "normal-qq"), "missing normal-qq tab");
        assert!(rs.tabs.iter().any(|t| t.id == "lognormal-qq"), "missing lognormal-qq tab");
        rs.id.clone()
    };

    // Reopen Edit Parameters: verify normality_only/emit_qq_tabs controls & banner, then toggle both OFF & commit
    let doc2 = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc2, &rs_id));
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.normality_only").is_some());
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.emit_qq_tabs").is_some());
    assert!(!driver.frame_meta().find_by_widget_id("edit.desc.emit_qq_tabs").unwrap().enabled);
    assert!(!driver.frame_meta().find_by_widget_id("edit.desc.normality").unwrap().enabled);
    assert!(driver.state().views.stats_modals.last_resolved_banner.contains("Normal & Lognormal Q-Q"));

    driver.click_widget_id("edit.desc.normality_only").unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.emit_qq_tabs").unwrap().enabled);
    driver.click_widget_id("edit.desc.emit_qq_tabs").unwrap();
    driver.run_settled();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    {
        let rs = driver.state().app.document().result_sheet(&rs_id).unwrap();
        assert!(matches!(&rs.analysis.kind, AnalysisKind::DescriptiveStats(d) if !d.normality_only && !d.emit_qq_tabs));
        assert!(rs.tabs.iter().any(|t| t.id == "desc-summary"));
        assert!(rs.tabs.iter().all(|t| t.id != "lognormal-qq"));
    }

    // Change Graph Type exposes Lognormal Q-Q Plot alongside Normal Q-Q Plot and commits it
    let _ = curvebook_ui_egui::dispatch_gui_action(
        &mut driver.state_mut().app,
        "ui.invoke_menu",
        json!({ "command_id": "ui.changeGraphType.open", "params": { "sheet_id": gid.as_str() } }),
    )
    .unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("graph_type.card.diag.normal_qq").is_some());
    assert!(driver.frame_meta().find_by_widget_id("graph_type.card.diag.lognormal_qq").is_some());
    driver.click_widget_id("graph_type.card.diag.lognormal_qq").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    assert_eq!(driver.state().app.document().graph_sheet(&gid).unwrap().spec.kind, GraphKind::Diagnostic(DiagnosticPlotKind::LognormalQqPlot));
}

#[test]
fn gui_descriptive_default_omits_normality_and_km_defaults_holm_for_three_cohorts() {
    use curvebook_doc::{Cell, DataSheet, MultiplicityMethod, ResultStatus, SurvivalAnalysisSpec, SurvivalTable, TableArchetype};

    // 1. GUI Descriptive Statistics defaults run_normality_battery = false (no normality tab).
    let (doc, col_id) = seed_column_doc(
        "GUI Descriptive Default",
        "col-def",
        "Assay",
        ColumnDesignHint::UnpairedReplicates,
        &[("Ctrl", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("Drug", &[2.0, 3.0, 4.0, 5.0, 6.0])],
    )
    .unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &col_id));
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::default(), tokens);
    driver.click_widget_id("analyze.entry.stats.descriptive").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    let rs_desc = driver.state().app.document().result_sheets.last().expect("created descriptive result");
    assert_eq!(rs_desc.status, ResultStatus::UpToDate);
    assert!(matches!(&rs_desc.analysis.kind, AnalysisKind::DescriptiveStats(d) if !d.run_normality_battery));
    assert!(rs_desc.tabs.iter().all(|t| t.id != "normality" && t.id != "normal-qq"));

    // 2. GUI Kaplan-Meier: 3-cohort Survival table defaults to HolmBonferroni; unchecking 1 cohort drops to None.
    let mut s3 = SurvivalTable::new(3, 9).unwrap();
    s3.cohorts[0].title = String::from("Ctrl");
    s3.cohorts[1].title = String::from("Low");
    s3.cohorts[2].title = String::from("High");
    for (r, (t, c, ev)) in
        [(2.0, 0, 1.0), (5.0, 0, 1.0), (8.0, 0, 0.0), (3.0, 1, 1.0), (6.0, 1, 1.0), (9.0, 1, 0.0), (4.0, 2, 1.0), (8.0, 2, 1.0), (12.0, 2, 0.0)]
            .into_iter()
            .enumerate()
    {
        s3.times[r] = Cell::number(t);
        s3.cohorts[c].cells[r][0] = Cell::number(ev);
    }
    let mut s2 = SurvivalTable::new(2, 6).unwrap();
    s2.cohorts[0].title = String::from("Ctrl");
    s2.cohorts[1].title = String::from("Drug");
    for (r, (t, c, ev)) in [(2.0, 0, 1.0), (5.0, 0, 1.0), (8.0, 0, 0.0), (3.0, 1, 1.0), (7.0, 1, 1.0), (10.0, 1, 0.0)].into_iter().enumerate() {
        s2.times[r] = Cell::number(t);
        s2.cohorts[c].cells[r][0] = Cell::number(ev);
    }
    let mut surv_doc = curvebook_doc::ProjectDocument::default();
    let s3_id = SheetId::new("surv-3");
    let s2_id = SheetId::new("surv-2");
    surv_doc.add_data_sheet(DataSheet::new(s3_id.clone(), "Surv3", TableArchetype::Survival(s3)).unwrap()).unwrap();
    surv_doc.add_data_sheet(DataSheet::new(s2_id.clone(), "Surv2", TableArchetype::Survival(s2)).unwrap()).unwrap();

    // 3-cohort KM -> HolmBonferroni by default.
    let mut surv_app = UiApp::from_session(Session::from_document(surv_doc));
    surv_app.sync_views();
    let snap3 = surv_app.document().clone();
    assert!(surv_app.canvas_dialogs.open_analyze_dialog(&snap3, &s3_id));
    let tokens2 = Tokens::from_theme_spec(&surv_app.theme, &surv_app.locale);
    let mut km_driver =
        make_shell_driver_with_state(ShellTestState::new(surv_app).with_commit_all().with_merge_passes(), ViewportMetrics::default(), tokens2);
    km_driver.click_widget_id("analyze.entry.stats.survival_km").unwrap();
    km_driver.click_widget_id("modal.ok").unwrap();
    km_driver.run_settled();
    km_driver.click_widget_id("modal.ok").unwrap();
    km_driver.run_settled();
    let rs_km3 = km_driver.state().app.document().result_sheets.last().expect("km3 result");
    assert!(matches!(
        &rs_km3.analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.method == MultiplicityMethod::HolmBonferroni
    ));

    // 3-cohort KM with 1 cohort unchecked in Analyze dialog -> drops default to None.
    let snap3b = km_driver.state().app.document().clone();
    assert!(km_driver.state_mut().app.canvas_dialogs.open_analyze_dialog(&snap3b, &s3_id));
    km_driver.run_settled();
    km_driver.click_widget_id("analyze.entry.stats.survival_km").unwrap();
    km_driver.click_widget_id("analyze.dataset.2").unwrap();
    km_driver.run_settled();
    assert_eq!(km_driver.state().app.canvas_dialogs.analyze.km_multiplicity_method, MultiplicityMethod::None);
    km_driver.click_widget_id("modal.ok").unwrap();
    km_driver.run_settled();
    // Duplicate prompt -> Create new
    if matches!(km_driver.state().app.canvas_dialogs.active_dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::DuplicateAnalysisPrompt { .. }) {
        km_driver.click_widget_id("modal.ok").unwrap();
        km_driver.run_settled();
    }
    km_driver.click_widget_id("modal.ok").unwrap();
    km_driver.run_settled();
    let rs_km3_sub = km_driver.state().app.document().result_sheets.last().expect("km3 sub2 result");
    assert!(matches!(
        &rs_km3_sub.analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.method == MultiplicityMethod::None
    ));

    // 2-cohort KM -> None by default.
    let snap2 = km_driver.state().app.document().clone();
    assert!(km_driver.state_mut().app.canvas_dialogs.open_analyze_dialog(&snap2, &s2_id));
    km_driver.run_settled();
    km_driver.click_widget_id("analyze.entry.stats.survival_km").unwrap();
    km_driver.click_widget_id("modal.ok").unwrap();
    km_driver.run_settled();
    km_driver.click_widget_id("modal.ok").unwrap();
    km_driver.run_settled();
    let rs_km2 = km_driver.state().app.document().result_sheets.last().expect("km2 result");
    assert!(matches!(
        &rs_km2.analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.method == MultiplicityMethod::None
    ));
}

#[test]
fn gui_mv_km_cohort_switch_updates_pending_default_and_preserves_explicit_or_saved() {
    use curvebook_doc::{MultipleVariablesTable, MultiplicityMethod, SurvivalAnalysisSpec, VariableRole};

    // MV table with Time, Status, Sex (2 levels -> None), and Arm (4 levels -> HolmBonferroni).
    let mut mv = MultipleVariablesTable::new(4, 12).unwrap();
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[2].title = String::from("Sex");
    mv.variables[3].title = String::from("Arm");
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[3].lock_role(VariableRole::Categorical);
    let sex_levels = ["F", "M"];
    let arm_levels = ["A", "B", "C", "D"];
    for r in 0..12 {
        mv.variables[0].cells[r] = Cell::number((r + 1) as f64 * 2.0);
        mv.variables[1].cells[r] = Cell::number(if r % 4 == 3 { 0.0 } else { 1.0 });
        mv.variables[2].cells[r] = Cell::text(sex_levels[r % 2]);
        mv.variables[3].cells[r] = Cell::text(arm_levels[r % 4]);
    }
    let mut doc = ProjectDocument::default();
    let mv_id = SheetId::try_new("mv-km-cohort-switch").unwrap();
    doc.add_data_sheet(DataSheet::new(mv_id.clone(), "MV Survival", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    let draft_km_mult = |app: &UiApp| -> MultiplicityMethod {
        match &app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").kind {
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => multiplicity.method,
            other => panic!("expected KM draft, got {other:?}"),
        }
    };

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &mv_id));
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::default(), tokens);

    // 1. Open new KM dialog (`pending_create = true`): defaults to `None` for 2-level `Sex`.
    driver.state_mut().app.canvas_dialogs.analyze.search_query = String::from("Kaplan");
    driver.run_settled();
    driver.click_widget_id("analyze.entry.stats.survival_km").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    assert_eq!(draft_km_mult(&driver.state().app), MultiplicityMethod::None);

    // 2. Switch Cohort to `Arm` (col 3, 4 levels) on Data tab -> updates to HolmBonferroni.
    driver.click_widget_id("edit.tab.data").unwrap();
    driver.run_settled();
    driver.click_widget_id("edit.km.group.3").unwrap();
    driver.run_settled();
    assert_eq!(draft_km_mult(&driver.state().app), MultiplicityMethod::HolmBonferroni);

    // 3. Switch Cohort back to `Sex` (col 2, 2 levels) -> drops back to None.
    driver.click_widget_id("edit.km.group.2").unwrap();
    driver.run_settled();
    assert_eq!(draft_km_mult(&driver.state().app), MultiplicityMethod::None);

    // 4. Explicit user choice `None` (even when already `None`) is preserved when switching to `Arm`.
    driver.click_widget_id("edit.tab.multiple_comparisons").unwrap();
    driver.run_settled();
    driver.click_widget_id("edit.post_hoc.none").unwrap();
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.edit_params.km_multiplicity_explicit);
    assert_eq!(draft_km_mult(&driver.state().app), MultiplicityMethod::None);
    driver.click_widget_id("edit.tab.data").unwrap();
    driver.run_settled();
    driver.click_widget_id("edit.km.group.3").unwrap();
    driver.run_settled();
    assert_eq!(draft_km_mult(&driver.state().app), MultiplicityMethod::None, "explicit None must survive Cohort switch to 4-level Arm");

    // 5. Commit saved KM analysis with `Sex` + `None` (explicitly choose Sex then OK).
    driver.click_widget_id("edit.km.group.2").unwrap();
    driver.run_settled();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    let saved_rs_id = driver.state().app.document().result_sheets.last().expect("saved km").id.clone();

    // 6. Re-open existing saved KM analysis (`!pending_create`): switching Cohort to `Arm` MUST NOT shift multiplicity (SP4.3).
    let snap_saved = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&snap_saved, &saved_rs_id));
    driver.run_settled();
    assert!(!driver.state().app.canvas_dialogs.edit_params.pending_create);
    assert_eq!(draft_km_mult(&driver.state().app), MultiplicityMethod::None);
    driver.click_widget_id("edit.tab.data").unwrap();
    driver.run_settled();
    driver.click_widget_id("edit.km.group.3").unwrap();
    driver.run_settled();
    assert_eq!(draft_km_mult(&driver.state().app), MultiplicityMethod::None, "saved KM analysis must not shift multiplicity on Cohort edit (SP4.3)");
}

#[test]
fn descriptive_gui_and_headless_produce_identical_shorter_default_table() {
    let (doc, sid) = seed_column_doc(
        "Descriptive Parity",
        "col-par",
        "Assay",
        ColumnDesignHint::UnpairedReplicates,
        &[("Control", &[2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0])],
    )
    .unwrap();

    // 1. Headless CLI/MCP path (`Session::execute` with `kind: "descriptive"`).
    let mut headless = Session::from_document(doc.clone());
    let out = headless.execute("stats.run", json!({ "source_sheet_id": "col-par", "kind": "descriptive" })).unwrap();
    let headless_id = SheetId::try_new(out.payload["sheet_id"].as_str().unwrap()).unwrap();
    let headless_tab = headless.document().result_sheet(&headless_id).unwrap().tabs.iter().find(|t| t.id == "desc-summary").unwrap().clone();

    // 2. GUI path via `AnalyzeDialogState` -> `analysis.run`.
    let mut dlg = AnalyzeDialogState::default();
    dlg.open_for_data_sheet(doc.data_sheet(&sid).unwrap());
    dlg.select_catalog_entry("stats.descriptive");
    let intent = dlg.build_create_new_intent().expect("gui analysis.run intent");
    let mut gui_sess = Session::from_document(doc);
    let gui_out = gui_sess.execute(&intent.command_id, intent.params).unwrap();
    let gui_id = SheetId::try_new(gui_out.payload["sheet_id"].as_str().unwrap()).unwrap();
    let gui_tab = gui_sess.document().result_sheet(&gui_id).unwrap().tabs.iter().find(|t| t.id == "desc-summary").unwrap().clone();

    assert_eq!(gui_tab.row_labels, headless_tab.row_labels);
    assert_eq!(gui_tab.rows, headless_tab.rows);
    for expected in ["Minimum", "Median", "Mean", "Coefficient of variation (%)"] {
        assert!(gui_tab.row_labels.iter().any(|l| l == expected), "missing `{expected}`");
    }
    for hidden in ["Geometric mean", "Harmonic mean", "Quadratic mean (RMS)", "Skewness", "Sum"] {
        assert!(!gui_tab.row_labels.iter().any(|l| l == hidden), "unexpected specialist row `{hidden}`");
    }
}

#[test]
fn descriptive_more_statistics_disclosure_staging_badge_and_hidden_error_guard() {
    let (doc, _) = seed_column_doc(
        "Descriptive Staging",
        "col-stg",
        "Staging Data",
        ColumnDesignHint::UnpairedReplicates,
        &[("Assay", &[2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0])],
    )
    .unwrap();
    let mut session = Session::from_document(doc);
    let _ = session.execute("stats.run", json!({ "sheet_id": "res-stg", "source_sheet_id": "col-stg", "kind": "descriptive" })).unwrap();
    let res_id = SheetId::try_new("res-stg").unwrap();

    let mut app = UiApp::from_session(session);
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&snap, &res_id));
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_merge_passes(), ViewportMetrics::default(), tokens);

    // 1. Fresh new analysis opens with the 5 core metrics visible and `More statistics` collapsed.
    for core_wid in [
        "edit.desc.metric.min_max_range",
        "edit.desc.metric.quartiles",
        "edit.desc.metric.mean_sd_sem",
        "edit.desc.metric.ci_of_mean",
        "edit.desc.metric.cv_percent",
    ] {
        assert!(driver.frame_meta().find_by_widget_id(core_wid).is_some(), "missing core widget `{core_wid}`");
    }
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.more_metrics_toggle").is_some());
    assert!(!driver.state().views.stats_modals.desc_more_metrics_open);
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.metric.harmonic_mean").is_none());
    assert!(driver.frame_meta().find_by_widget_id("edit.desc.custom_pct_toggle").is_none());

    // 2. Toggling `More statistics` open and closed never mutates the analysis draft (Pitfall 36).
    let draft_before = driver.state().app.canvas_dialogs.edit_params.draft.clone();
    driver.click_widget_id("edit.desc.more_metrics_toggle").unwrap();
    driver.run_settled();
    assert!(driver.state().views.stats_modals.desc_more_metrics_open);
    assert_eq!(driver.state().app.canvas_dialogs.edit_params.draft, draft_before);
    driver.click_widget_id("edit.desc.more_metrics_toggle").unwrap();
    driver.run_settled();
    assert!(!driver.state().views.stats_modals.desc_more_metrics_open);
    assert_eq!(driver.state().app.canvas_dialogs.edit_params.draft, draft_before);

    // 3. Enabling a specialist metric and collapsing shows `(1 modified)` badge.
    scroll_modal_to_widget(&mut driver, "edit.desc.more_metrics_toggle");
    driver.click_widget_id("edit.desc.more_metrics_toggle").unwrap();
    driver.run_settled();
    scroll_modal_to_widget(&mut driver, "edit.desc.metric.sum");
    driver.click_widget_id("edit.desc.metric.sum").unwrap();
    driver.run_settled();
    scroll_modal_to_widget(&mut driver, "edit.desc.more_metrics_toggle");
    driver.click_widget_id("edit.desc.more_metrics_toggle").unwrap();
    driver.run_settled();
    assert!(!driver.state().views.stats_modals.desc_more_metrics_open);
    let badge_lbl = driver.frame_meta().find_by_widget_id("edit.desc.more_metrics_toggle").unwrap().label.clone();
    assert!(badge_lbl.contains("(1 modified)"), "expected modified badge, got `{badge_lbl}`");

    // 4. Hidden-error guard: invalid trim % forces `More statistics` open and blocks collapsing until fixed.
    driver.click_widget_id("edit.desc.more_metrics_toggle").unwrap();
    driver.run_settled();
    scroll_modal_to_widget(&mut driver, "edit.desc.metric.trimmed_mean");
    driver.click_widget_id("edit.desc.metric.trimmed_mean").unwrap();
    driver.run_settled();
    scroll_modal_to_widget(&mut driver, "edit.desc.trim_percent");
    set_textbox(&mut driver, "edit.desc.trim_percent", "75").unwrap();
    assert!(driver.state().views.stats_modals.numeric_field_errors.contains_key("edit.desc.trim_percent"));
    scroll_modal_to_widget(&mut driver, "edit.desc.more_metrics_toggle");
    driver.click_widget_id("edit.desc.more_metrics_toggle").unwrap();
    driver.run_settled();
    assert!(driver.state().views.stats_modals.desc_more_metrics_open, "invalid trim % must keep More statistics open");
    // Even if forced closed programmatically, next frame re-opens it immediately.
    driver.state_mut().views.stats_modals.desc_more_metrics_open = false;
    driver.run_settled();
    assert!(driver.state().views.stats_modals.desc_more_metrics_open, "hidden trim % error must force More statistics open");

    // Fixing trim % allows collapsing again.
    scroll_modal_to_widget(&mut driver, "edit.desc.trim_percent");
    set_textbox(&mut driver, "edit.desc.trim_percent", "10").unwrap();
    assert!(!driver.state().views.stats_modals.numeric_field_errors.contains_key("edit.desc.trim_percent"));
    scroll_modal_to_widget(&mut driver, "edit.desc.more_metrics_toggle");
    driver.click_widget_id("edit.desc.more_metrics_toggle").unwrap();
    driver.run_settled();
    assert!(!driver.state().views.stats_modals.desc_more_metrics_open, "fixed error should allow collapsing");

    // 5. Same hidden-error guard for custom upper percentile.
    driver.click_widget_id("edit.desc.more_metrics_toggle").unwrap();
    driver.run_settled();
    scroll_modal_to_widget(&mut driver, "edit.desc.custom_pct_toggle");
    driver.click_widget_id("edit.desc.custom_pct_toggle").unwrap();
    driver.run_settled();
    scroll_modal_to_widget(&mut driver, "edit.desc.custom_pct");
    set_textbox(&mut driver, "edit.desc.custom_pct", "100").unwrap();
    assert!(driver.state().views.stats_modals.numeric_field_errors.contains_key("edit.desc.custom_pct"));
    driver.state_mut().views.stats_modals.desc_more_metrics_open = false;
    driver.run_settled();
    assert!(driver.state().views.stats_modals.desc_more_metrics_open, "hidden custom percentile error must force More statistics open");
}
