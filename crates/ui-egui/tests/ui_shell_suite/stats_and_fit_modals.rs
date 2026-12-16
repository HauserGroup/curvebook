//! Domain integration tests for statistical, ANOVA/REML, nonlinear/linear/spline fit,
//! power/sample-size, transform, and Analyze picker modals (including Levene catalog gating).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::common::{
    ShellFixture, ShellTestState, TestRes, assert_clean_parity, assert_modal_parity, cell_number, commit_shell_intents, ensure, make_default_driver,
    make_doc_driver, make_shell_driver, open_transform_modal, png_dimensions, result_scalar, seed_column_doc, seed_xy_doc, set_textbox,
    set_textbox_and_commit, sync_app_to_driver,
};
use crate::helpers::{
    add_init_graph, assert_widget_enabled, assert_widgets, build_mv_sheet, click_all, ensure_inspector_advanced, inspector_click,
    make_human_sync_driver, make_result_sheet, make_sync_driver, new_human_app, new_shell_app, open_edit_params_driver, open_graph_inspector,
    run_sheet_cmd, scroll_inspector_to,
};
use crate::human_wf_common::{EguiWfHarness, assert_input_to_paint_budget, default_viewport};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, ChecklistStatus, ColumnDesignHint, ColumnTable, ConstantValue, ContingencySpec, ContingencyTable,
    DataSheet, DemingErrorSpec, FactorialAnovaSpec, GlmFamily, GlmSpec, GraphKind, GroupedTable, LeveneCenter, LeveneTestSpec, LinearRegressionSpec,
    LowessPreset, MathTransformPreset, MixedModelDfMethod, MultipleVariablesTable, MultiplicityMethod, MultivariateSpec, NestedTable,
    NonlinearFitSpec, NormalizeAnchor, OneWayAnovaSpec, OneWayMethod, PowerAnalysisSpec, PowerEffectSpec, PowerSolveTarget, PowerTailMode,
    PowerTestFamily, ProjectDocument, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId,
    SimpleLogisticSpec, SplineLowessMethod, SplineLowessSpec, SubcolumnMode, SurvivalAnalysisSpec, TableArchetype, TableKind, TransformAnalysisSpec,
    TwoGroupMethod, TwoGroupSpec, VariableRole, XyTable,
};
use curvebook_engine::Session;
use curvebook_fit::list_builtin_equations;
use curvebook_stats::power::PowerTestFamily as StatsPowerTestFamily;
use curvebook_ui_egui::dialogs_canvas::{ANALYSIS_CATALOG, ActiveDialog, default_analysis_kind_for_id};
use curvebook_ui_egui::egui_shell::driver::{BETA_LOCALE_CODES, EguiHumanPathDriver, TextBleedPolicy};
use curvebook_ui_egui::egui_shell::fit_modal::FitModalTab;
use curvebook_ui_egui::egui_shell::inspect_bridge::{
    HybridCoexistenceArbiter, HybridModalSurface, check_accesskit_scrollbar_non_overlap, render_egui_shell_frame,
};
use curvebook_ui_egui::egui_shell::power_studio::PowerResultsSubTab;
use curvebook_ui_egui::egui_shell::stat_anova_modal::{AnovaModalEguiState, AnovaModalTab, render_one_way_anova_modal, resolve_one_way_anova_banner};
use curvebook_ui_egui::egui_shell::stats_modals::render_stat_params_modal;
use curvebook_ui_egui::egui_shell::transform_modals::TransformModalKind;
use curvebook_ui_egui::egui_shell::unit_spinners::{ScrubUnitFieldConfig, ScrubUnitFieldState, ScrubUnitKind, render_scrub_length_pt_field};
use curvebook_ui_egui::egui_shell::{EguiShellViewState, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens, UiIntent};
use curvebook_ui_egui::grid_view::ImportOriginKind;
use curvebook_ui_egui::i18n::{LOCALES, tr, try_tr};
use curvebook_ui_egui::inspect::ScreenshotRegionTarget;
use curvebook_ui_egui::interaction::{KeyModifiers, ViewportMetrics};
use curvebook_ui_egui::modal_predicates::evaluate_dialog_widget;
use curvebook_ui_egui::os_integration::PlatformClipboardAdapter;
use curvebook_ui_egui::{PowerWizardStage, RenderTargetSpec, StubPlatformClipboardAdapter, UiApp, UiThemeMode};
use egui::{Pos2, Vec2, vec2};
use serde_json::{Value, json};
use std::sync::Arc;

// ===========================================================================
// Stats, Nonlinear Fit, Power Studio, and Analyze Picker Modals
// ===========================================================================

type BoxRes = Result<(), Box<dyn std::error::Error>>;

pub(super) fn seed_rich_project_app() -> Result<(UiApp, SheetId, SheetId, SheetId), Box<dyn std::error::Error>> {
    let app = ShellFixture::new("Wave 4 Stats Fit Power Project")
        .with_column(
            "col-main",
            "Column Cohort Study",
            ColumnDesignHint::UnpairedReplicates,
            &[
                ("Control", &[10.1, 10.4, 9.8, 10.2, 10.0]),
                ("Treated A", &[14.2, 14.8, 13.9, 14.5, 14.1]),
                ("Treated B", &[17.0, 17.5, 16.9, 17.3, 17.1]),
            ],
        )
        .with_column(
            "col-alt",
            "Followup Column Cohort",
            ColumnDesignHint::UnpairedReplicates,
            &[("Baseline", &[5.0, 5.4, 5.2, 5.1]), ("Followup", &[7.1, 7.6, 7.3, 7.2])],
        )
        .with_xy(
            "xy-dose",
            "Dose Response Curve",
            "Log[Agonist]",
            &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0],
            &[("Receptor Response", &[12.0, 22.0, 51.0, 82.0, 96.0, 99.0])],
        )
        .with_multiple_variables(
            "mv-clinical",
            "Clinical Survival & Covariates",
            &[
                ("Time_Mo", VariableRole::Continuous),
                ("Event", VariableRole::Continuous),
                ("Age", VariableRole::Continuous),
                ("Arm", VariableRole::Categorical),
                ("Biomarker", VariableRole::Continuous),
            ],
            6,
            |mv| {
                for r in 0..6 {
                    mv.variables[0].cells[r] = Cell::number(6.0 + r as f64 * 2.5);
                    mv.variables[1].cells[r] = Cell::number(if r % 2 == 0 { 1.0 } else { 0.0 });
                    mv.variables[2].cells[r] = Cell::number(40.0 + r as f64 * 4.0);
                    mv.variables[3].cells[r] = Cell::text(if r < 3 { "Placebo" } else { "Drug" });
                    mv.variables[4].cells[r] = Cell::number(1.2 + r as f64 * 0.4);
                }
            },
        )
        .with_contingency("cont-2x2", "2x2 Responder Matrix", &[], &[("Responders", &[14.0, 5.0]), ("NonResponders", &[6.0, 15.0])])
        .with_info(
            "info-assay",
            "Assay Protocol Metadata",
            &[("ControlBaseline", ConstantValue::Number(10.0), Some("%")), ("MaxCap", ConstantValue::Number(100.0), None)],
            "",
        )
        .with_result(
            "res-seed-fit",
            "Seeded Reference Fit",
            "xy-dose",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("michaelis_menten"))),
            |seed_rs| {
                seed_rs.scalars.push(ResultScalarEntry { key: String::from("Km"), data_set_index: Some(0), value: 12.5, units: None });
                seed_rs.tabs.push(ResultTab {
                    id: String::from("tab-summary"),
                    title: String::from("Fit Summary"),
                    kind: ResultTabKind::MainSummary,
                    column_headers: vec![String::from("Parameter"), String::from("Best-fit")],
                    row_labels: vec![String::from("Km")],
                    rows: vec![vec![ResultCell::Text(String::from("Km")), ResultCell::Number { value: 12.5, prefix: None, units: None }]],
                    footnotes: Vec::new(),
                });
            },
        )
        .with_active_sheet("col-main")
        .into_app();
    Ok((app, SheetId::new("col-main"), SheetId::new("xy-dose"), SheetId::new("mv-clinical")))
}

#[test]
fn unit_spinners_single_commit_undo_and_mm_in_pt_conversion() -> BoxRes {
    struct SpinnerHarness {
        app: UiApp,
        col_id: SheetId,
        width_pt: f64,
        spinner: ScrubUnitFieldState,
        commits_observed: usize,
    }
    let (app, col_id, _, _) = seed_rich_project_app()?;
    let undo_before = app.session().undo_depth();
    let mut driver = EguiHumanPathDriver::new(
        SpinnerHarness { app, col_id, width_pt: 72.0, spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points), commits_observed: 0 },
        ViewportMetrics::new(640.0, 420.0, 1.0),
        |ui, meta, st| {
            let tokens = Tokens::default();
            egui::CentralPanel::default().show(ui, |ui| {
                ui.horizontal(|ui| {
                    let out = render_scrub_length_pt_field(
                        ui,
                        st.width_pt,
                        &mut st.spinner,
                        ScrubUnitFieldConfig::new("test.width_spinner", "Column Width", 12.0, 360.0),
                        &tokens,
                        meta,
                    );
                    if let Some(new_pt) = out.committed_value {
                        st.commits_observed += 1;
                        st.width_pt = new_pt;
                        let _ = st
                            .app
                            .execute_command("sheet.rename", json!({ "sheet_id": st.col_id.as_str(), "title": format!("ColWidth_{new_pt:.1}pt") }));
                    }
                });
            });
        },
    );
    driver.run_settled();
    let rect = driver.frame_meta().find_by_widget_id("test.width_spinner").ok_or("missing spinner")?.clipped_rect;
    let start_pos = egui::pos2(rect.left() + 14.0, rect.center().y);
    driver.dispatch_events(vec![
        egui::Event::PointerMoved(start_pos),
        egui::Event::PointerButton { pos: start_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
    ]);
    for step in 1..=4 {
        driver.dispatch_events(vec![egui::Event::PointerMoved(egui::pos2(start_pos.x + (step as f32) * 10.0, start_pos.y))]);
        assert!(driver.state().spinner.dragging && driver.state().commits_observed == 0 && driver.state().app.session().undo_depth() == undo_before);
    }
    driver.dispatch_events(vec![egui::Event::PointerButton {
        pos: egui::pos2(start_pos.x + 40.0, start_pos.y),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    assert!(
        !driver.state().spinner.dragging
            && driver.state().commits_observed == 1
            && driver.state().app.session().undo_depth() == undo_before + 1
            && driver.state().width_pt > 72.0
    );
    assert!(driver.state_mut().app.session_mut().undo()?);
    assert_eq!(driver.state().app.session().undo_depth(), undo_before);

    driver.click_at(rect.center())?;
    assert!(driver.state().spinner.editing);
    driver.state_mut().spinner.draft_text = String::from("1 in");
    driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!((driver.state().width_pt - 72.0).abs() < 1e-6);

    driver.state_mut().spinner.unit = ScrubUnitKind::Millimeters;
    driver.state_mut().spinner.editing = true;
    driver.state_mut().spinner.draft_text = String::from("2 in");
    driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!((driver.state().width_pt - 144.0).abs() < 1e-6);
    Ok(())
}

#[test]
fn analyze_autofocus_instant_launch_duplicate_and_retarget_modals() -> BoxRes {
    let (mut app, col_id, _, _) = seed_rich_project_app()?;
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&doc, &col_id));

    let mut driver = ShellFixture::driver_at(app, 1024.0, 640.0);
    assert_eq!(
        HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false).modal_surface,
        HybridModalSurface::EguiAnalyzeSheet
    );
    assert!(driver.frame_meta().find_by_widget_id("analyze.search").is_some());
    driver.type_text("unpaired")?;
    assert!(driver.frame_meta().find_by_widget_id("analyze.entry.stats.two_group").is_some());
    let rs_before = driver.state().app.document().result_sheets.len();
    driver.click_widget_id("analyze.entry.stats.two_group")?;
    driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_before);
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_before + 1);
    let first_rs_id = driver.state().app.document().active_sheet_id.clone().ok_or("missing ResultSheet")?;
    assert!(driver.state().app.document().result_sheet(&first_rs_id).is_some());

    let doc2 = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc2, &col_id));
    driver.run_settled();
    driver.click_widget_id("analyze.entry.stats.two_group")?;
    driver.click_widget_id("modal.ok")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::DuplicateAnalysisPrompt { .. }));
    driver.click_widget_id("analyze_picker.dup.create_new")?;
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_before + 1);
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_before + 2);

    let doc3 = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_change_data_analyzed(&doc3, &first_rs_id));
    driver.run_settled();
    assert_eq!(
        HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false).modal_surface,
        HybridModalSurface::EguiChangeDataAnalyzed
    );
    let incompat = driver.frame_meta().find_by_widget_id("change_data.candidate.2").ok_or("missing XY candidate")?;
    assert!(!incompat.enabled && incompat.disabled_reason.is_some());
    driver.click_widget_id("change_data.candidate.1")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(
        driver.state().app.document().result_sheet(&first_rs_id).ok_or("missing result")?.analysis.source_sheet_id.as_ref().map(SheetId::as_str),
        Some("col-alt")
    );
    Ok(())
}

#[test]
fn statistical_glm_cox_pca_clustering_survival_and_r9_modals() -> BoxRes {
    let (mut app, col_id, _, mv_id) = seed_rich_project_app()?;

    let mut doc = app.document().clone();
    let glm_id = SheetId::try_new("res-glm")?;
    doc.result_sheets.push(make_result_sheet(
        glm_id.as_str(),
        mv_id.as_str(),
        None,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 1,
            predictor_columns: vec![2],
            reference_levels: Vec::new(),
            compute_vif: true,
            ..Default::default()
        }),
    )?);
    let cox_id = SheetId::try_new("res-cox")?;
    doc.result_sheets.push(make_result_sheet(
        cox_id.as_str(),
        mv_id.as_str(),
        None,
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2, 4],
            reference_levels: Vec::new(),
            tie_method: curvebook_doc::CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
        }),
    )?);
    let surv2_id = SheetId::try_new("surv-2grp")?;
    doc.data_sheets.push(DataSheet::new(surv2_id.clone(), "Survival 2-Cohort", TableArchetype::Survival(curvebook_doc::SurvivalTable::new(2, 4)?))?);
    let km_id = SheetId::try_new("res-km")?;
    doc.result_sheets.push(make_result_sheet(
        km_id.as_str(),
        surv2_id.as_str(),
        None,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: Default::default(),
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
        }),
    )?);
    let pre_id = SheetId::try_new("col-presum")?;
    doc.data_sheets.push(DataSheet::new(
        pre_id.clone(),
        "Pre-Summarized",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::PrecomputedError, 2, 3)?),
    )?);
    let tg_id = SheetId::try_new("res-tg")?;
    doc.result_sheets.push(make_result_sheet(tg_id.as_str(), pre_id.as_str(), None, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))?);
    *app.session_mut() = Session::from_document(doc);
    app.sync_views();

    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc_snap, &glm_id));
    let mut driver = ShellFixture::driver_at(app, 1024.0, 640.0);
    assert_eq!(
        HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false).modal_surface,
        HybridModalSurface::EguiStatParams
    );
    driver.click_widget_id("edit.tab.experimental_design")?;
    driver.click_widget_id("edit.glm.logistic")?;
    assert!(driver.frame_meta().find_by_widget_id("edit.formula_bar").ok_or("formula_bar")?.label.contains("logit("));
    driver.click_widget_id("edit.tab.data")?;
    driver.click_widget_id("edit.glm.pred.4")?;
    assert!(
        matches!(&driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind), Some(AnalysisKind::GeneralizedLinearModel(g)) if g.predictor_columns.contains(&4) && g.family == GlmFamily::Logistic)
    );
    driver.click_widget_id("dialog.button.method_ref")?;
    assert!(driver.frame_meta().find_by_widget_id("dialog.button.save_default").is_none());
    driver.click_widget_id("modal.cancel")?;

    let snap = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&snap, &cox_id));
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("edit.formula_bar").ok_or("cox formula")?.label.contains("h(t | X)"));
    for wid in ["edit.tab.experimental_design", "edit.cox.exact", "modal.cancel"] {
        driver.click_widget_id(wid)?;
    }

    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&snap, &km_id));
    driver.run_settled();
    let km_trend = driver.frame_meta().find_by_widget_id("edit.km.trend").ok_or("km.trend")?;
    assert!(!km_trend.enabled && km_trend.disabled_reason.as_deref().is_some_and(|r| r.contains('3')));
    driver.click_widget_id("modal.cancel")?;

    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&snap, &tg_id));
    driver.run_settled();
    let gauss = driver.frame_meta().find_by_widget_id("edit.assume_gaussian").ok_or("assume_gaussian")?;
    assert!(!gauss.enabled && gauss.disabled_reason.is_some());
    driver.click_widget_id("modal.cancel")?;

    driver.state_mut().app.canvas_dialogs.random_sample_rows.open_for_sheet(&snap, &col_id);
    driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::RandomSampleRows { source_sheet_id: Some(col_id) };
    driver.run_settled();
    assert!(!driver.frame_meta().find_by_widget_id("sample.proportional_allocation").ok_or("proportional_allocation")?.enabled);
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    Ok(())
}

#[test]
fn seven_tab_nonlinear_fit_and_three_branch_hook_browser() -> BoxRes {
    assert!(list_builtin_equations().len() >= 117);
    let (mut app, _, xy_id, _) = seed_rich_project_app()?;
    let fit_id = SheetId::try_new("res-nlf")?;
    let mut doc = app.document().clone();
    doc.result_sheets.push(make_result_sheet(
        fit_id.as_str(),
        xy_id.as_str(),
        None,
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
    )?);
    *app.session_mut() = Session::from_document(doc);
    app.sync_views();
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc_snap, &fit_id));

    let mut driver = ShellFixture::driver_at(app, 1024.0, 640.0);
    assert_eq!(
        HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false).modal_surface,
        HybridModalSurface::EguiFitModal
    );
    for tab in FitModalTab::CORE_SEVEN {
        assert!(driver.frame_meta().find_by_widget_id(&format!("fit.tab.{}", tab.slug())).is_some());
    }
    assert!(driver.frame_meta().find_by_widget_id("fit.eq.tex_preview").is_some());

    driver.click_widget_id("fit.eq.search")?;
    driver.type_text("michaelis")?;
    driver.click_widget_id("fit.eq.item.michaelis_menten")?;
    assert!(
        matches!(driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind), Some(AnalysisKind::NonlinearRegression(f)) if f.equation_id == "michaelis_menten")
    );

    for wid in ["fit.eq.custom_toggle", "fit.eq.dsl.ode", "fit.tab.weight", "fit.method.poisson"] {
        driver.click_widget_id(wid)?;
    }
    let rel_wt = driver.frame_meta().find_by_widget_id("fit.wt.rel_sq").ok_or("fit.wt.rel_sq")?;
    assert!(!rel_wt.enabled && rel_wt.disabled_reason.is_some());

    for wid in [
        "fit.tab.compare",
        "fit.cmp.aicc",
        "fit.tab.constraints",
        "fit.tab.initial_values",
        "fit.tab.weights_range",
        "fit.tab.output",
        "modal.cancel",
    ] {
        driver.click_widget_id(wid)?;
    }

    let doc_hook = driver.state().app.document().clone();
    driver.state_mut().app.canvas_dialogs.open_hook_picker(&doc_hook, &fit_id, Some(String::from("Bottom")));
    driver.run_settled();
    assert_eq!(
        HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false).modal_surface,
        HybridModalSurface::EguiHookPicker
    );
    for br in ["hook.branch.info", "hook.branch.analysis", "hook.branch.document"] {
        assert!(driver.frame_meta().find_by_widget_id(br).is_some());
    }
    driver.click_widget_id("hook.item.0")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    Ok(())
}

#[test]
fn power_and_sample_size_studio_four_stages_65_35_and_sensitivity_sidebar() -> BoxRes {
    let (mut app, _, _, _) = seed_rich_project_app()?;
    let clip = Arc::new(StubPlatformClipboardAdapter::new());
    app.set_clipboard_adapter(Arc::clone(&clip) as Arc<dyn curvebook_ui_egui::PlatformClipboardAdapter>);
    app.canvas_dialogs.open_power_wizard();
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::PowerAndSampleSize);

    let mut driver = ShellFixture::driver_at(app, 1024.0, 640.0);
    assert_eq!(
        HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false).modal_surface,
        HybridModalSurface::EguiPowerStudio
    );
    for st in 1..=4 {
        assert!(driver.frame_meta().find_by_widget_id(&format!("power.stage.{st}")).is_some());
    }
    assert!(driver.frame_meta().find_by_widget_id("power.sidebar.alpha").is_some());
    driver.click_widget_id("power.family.one_way_anova")?;
    driver.click_widget_id("power.stage.3")?;
    let one_sided = driver.frame_meta().find_by_widget_id("power.one_sided").ok_or("power.one_sided")?;
    assert!(!one_sided.enabled && one_sided.disabled_reason.is_some());

    for wid in ["power.stage.1", "power.family.two_sample_t", "power.compute_defaults"] {
        driver.click_widget_id(wid)?;
    }
    assert_eq!(driver.state().app.canvas_dialogs.power_wizard.stage, curvebook_ui_egui::power_wizard::PowerWizardStage::Results);

    driver.click_widget_id("power.copy_narrative")?;
    assert!(driver.state().views.power_studio.narrative_copied);
    assert!(clip.last_text().is_some_and(|t| !t.trim().is_empty()), "clipboard adapter must receive copied narrative");
    driver.click_widget_id("power.tab.curve")?;
    assert_eq!(driver.state().views.power_studio.results_tab, PowerResultsSubTab::PowerCurve);
    driver.hover_at(driver.frame_meta().find_by_widget_id("power.curve_hover").ok_or("power.curve_hover")?.clipped_rect.center())?;
    assert!(driver.state().views.power_studio.hover_n.is_some());

    driver.click_widget_id("power.tab.sensitivity")?;
    assert_eq!(driver.state().views.power_studio.results_tab, PowerResultsSubTab::SensitivityMatrix);
    driver.click_widget_id("power.sensitivity.row.0")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    Ok(())
}

#[test]
fn all_beta_locales_backdrop_capture_and_scrollbar_non_overlap_at_640x420_and_1440x600() -> BoxRes {
    assert_eq!(BETA_LOCALE_CODES.len(), 15);
    let (mut template_app, col_id, xy_id, mv_id) = seed_rich_project_app()?;

    let mut doc = template_app.document().clone();
    let glm_id = SheetId::try_new("res-loc-glm")?;
    doc.result_sheets.push(make_result_sheet(
        glm_id.as_str(),
        mv_id.as_str(),
        None,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Logistic,
            response_column: 1,
            predictor_columns: vec![2, 4],
            reference_levels: Vec::new(),
            compute_vif: true,
            ..Default::default()
        }),
    )?);
    let fit_id = SheetId::try_new("res-loc-fit")?;
    doc.result_sheets.push(make_result_sheet(
        fit_id.as_str(),
        xy_id.as_str(),
        None,
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
    )?);
    *template_app.session_mut() = Session::from_document(doc);
    template_app.sync_views();

    for (loc_idx, &locale) in BETA_LOCALE_CODES.iter().enumerate() {
        let theme = [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast][loc_idx % 3];
        for [w_pt, h_pt] in [[640.0_f64, 420.0], [1440.0, 600.0]] {
            for surface_kind in 0..4 {
                let mut app = template_app.clone();
                assert_eq!(app.set_locale(locale), locale);
                app.set_theme_mode(theme);
                let d_snap = app.document().clone();
                match surface_kind {
                    0 => assert!(app.canvas_dialogs.open_edit_parameters(&d_snap, &glm_id)),
                    1 => assert!(app.canvas_dialogs.open_edit_parameters(&d_snap, &fit_id)),
                    2 => {
                        app.canvas_dialogs.open_power_wizard();
                        app.canvas_dialogs.power_wizard.stage = curvebook_ui_egui::power_wizard::PowerWizardStage::Results;
                    }
                    _ => assert!(app.canvas_dialogs.open_analyze_dialog(&d_snap, &col_id)),
                }
                app.sync_views();

                let mut driver = ShellFixture::driver_at(app, w_pt, h_pt);
                assert_clean_parity(&driver, &format!("locale `{locale}` surf={surface_kind} @ {w_pt}x{h_pt}"))?;
                let outside = egui::pos2(3.0, (h_pt as f32) * 0.5);
                driver.wheel_at(outside, egui::vec2(0.0, -100.0))?;
                driver.click_at(outside)?;
                assert!(driver.state().outside_click_captured && driver.state().outside_wheel_captured);
            }
        }
    }

    let mut ak_app = template_app;
    ak_app.canvas_dialogs.open_power_wizard();
    ak_app.canvas_dialogs.power_wizard.stage = curvebook_ui_egui::power_wizard::PowerWizardStage::Results;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (mut views, mut meta, mut intents) =
        (EguiShellViewState::default(), curvebook_ui_egui::egui_shell::FrameInspectMeta::default(), PendingUiIntents::new());
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 420.0))), ..Default::default() },
        |ui| {
            let _ = render_egui_shell_frame(ui, &ak_app, &mut views, &mut meta, &mut intents);
        },
    );
    out.textures_delta.clear();
    check_accesskit_scrollbar_non_overlap(out.platform_output.accesskit_update.as_ref().ok_or("expected AccessKit TreeUpdate")?)?;
    Ok(())
}

#[test]
fn aud_07_08_09_10_ext01_stats_fit_power_modals_regressions() -> BoxRes {
    use crate::helpers::{click_input, run_egui_pass_with_ctx, seed_column_app};
    use curvebook_doc::{FactorialAnovaSpec, GroupedTable};
    use curvebook_stats::power::{PowerSolveTarget, PowerTestFamily};
    use curvebook_ui_egui::dialogs_canvas::RandomSampleRowsDialogState;
    use curvebook_ui_egui::egui_shell::power_studio::{
        PowerStudioEguiState, build_narrative_paragraph, render_power_studio_modal, sync_anova_group_means,
    };
    use curvebook_ui_egui::egui_shell::{FrameInspectMeta, StatParamsIntent, UiIntent};
    use curvebook_ui_egui::power_wizard::{PowerEffectInputMode, PowerWizardStage, PowerWizardState};

    // 1. AUD-07-24/25 & AUD-08-12/17: PowerWizard RegressionSlope reset, RandomSample stratify reset, ResolveDuplicate err keeps modal, ToggleSchematic MeanSdN guard.
    let mut pw = PowerWizardState::default();
    pw.set_family(PowerTestFamily::SimpleLinearRegression);
    pw.effect_mode = PowerEffectInputMode::RegressionSlope;
    pw.set_family(PowerTestFamily::TwoSamplePairedT);
    assert_eq!(pw.effect_mode, PowerEffectInputMode::Standardized);

    let mut doc_r9 = ProjectDocument::new("R9")?;
    doc_r9.data_sheets.push(DataSheet::new("s-w", "W", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 5)?))?);
    doc_r9.data_sheets.push(DataSheet::new("s-n", "N", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5)?))?);
    let mut rsdlg = RandomSampleRowsDialogState::default();
    assert!(rsdlg.open_for_sheet(&doc_r9, &SheetId::new("s-w")));
    rsdlg.stratify_column = Some(3);
    assert!(rsdlg.open_for_sheet(&doc_r9, &SheetId::new("s-n")) && rsdlg.stratify_column.is_none());

    let (mut dup_app, dup_sid) = seed_column_app(&[("A", &[1.0, 2.0])], ColumnDesignHint::UnpairedReplicates);
    (dup_app.canvas_dialogs.analyze.source_sheet_id, dup_app.canvas_dialogs.analyze.selected_entry_id) =
        (Some(dup_sid.clone()), Some("stats.descriptive".into()));
    dup_app.canvas_dialogs.analyze.duplicate_choice = curvebook_ui_egui::dialogs_canvas::DuplicateChoice::ModifyExisting;
    dup_app.canvas_dialogs.analyze.duplicate_target_id = Some(String::from("nope"));
    dup_app.canvas_dialogs.active_dialog = ActiveDialog::DuplicateAnalysisPrompt {
        source_sheet_id: dup_sid,
        existing_result_ids: vec![SheetId::new("nope")],
        pending_entry_id: "stats.descriptive".into(),
    };
    let mut pdup = PendingUiIntents::new();
    pdup.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    assert!(
        pdup.commit_if_settled(&mut dup_app, false).is_err()
            && matches!(dup_app.canvas_dialogs.active_dialog, ActiveDialog::DuplicateAnalysisPrompt { .. })
    );

    let mut doc_f = ProjectDocument::new("Fact")?;
    doc_f.data_sheets.push(DataSheet::new("g-sum", "S", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::MeanSdN, 2, 2)?))?);
    let mut app_f = UiApp::from_session(Session::from_document(doc_f));
    app_f.canvas_dialogs.edit_params.draft = Some(AnalysisSpec::new("r-f", "g-sum", AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()))?);
    let mut pf = PendingUiIntents::new();
    pf.push(UiIntent::StatParams(StatParamsIntent::ToggleSchematic));
    let _ = pf.commit_if_settled(&mut app_f, false)?;
    assert!(!app_f.canvas_dialogs.edit_params.paired_or_matched);

    // 2. AUD-09-03/09/28: PowerStudio clipboard adapter, narrative_copied reset, unavailable clipboard, sync_anova_group_means, solve_target narrative.
    for avail in [true, false] {
        let mut papp = UiApp::new();
        let clip = Arc::new(if avail { StubPlatformClipboardAdapter::new() } else { StubPlatformClipboardAdapter::unavailable() });
        papp.set_clipboard_adapter(clip.clone());
        papp.canvas_dialogs.active_dialog = ActiveDialog::PowerAndSampleSize;
        papp.canvas_dialogs.power_wizard.stage = PowerWizardStage::Results;
        let _ = papp.canvas_dialogs.power_wizard.recalculate();
        let tok = Tokens::from_theme_spec(&papp.theme, &papp.locale);
        let (ctx, mut pst, mut m) = (
            egui::Context::default(),
            PowerStudioEguiState { results_tab: PowerResultsSubTab::NarrativeReport, ..Default::default() },
            FrameInspectMeta::default(),
        );
        for _ in 0..2 {
            m = FrameInspectMeta::default();
            run_egui_pass_with_ctx(&ctx, egui::vec2(1100.0, 760.0), Default::default(), true, |c, _| {
                render_power_studio_modal(c, &papp, &mut pst, &tok, &mut m, &mut PendingUiIntents::new())
            })?;
        }
        let rect = m.find_by_widget_id("power.copy_narrative").ok_or("copy btn")?.clipped_rect;
        run_egui_pass_with_ctx(&ctx, egui::vec2(1100.0, 760.0), click_input(rect.center()), true, |c, _| {
            render_power_studio_modal(c, &papp, &mut pst, &tok, &mut FrameInspectMeta::default(), &mut PendingUiIntents::new())
        })?;
        assert!(pst.narrative_copied == avail && !clip.captured_texts().is_empty());
        if avail {
            papp.canvas_dialogs.power_wizard.alpha = 0.01;
            let _ = papp.canvas_dialogs.power_wizard.recalculate();
            run_egui_pass_with_ctx(&ctx, egui::vec2(1100.0, 760.0), Default::default(), true, |c, _| {
                render_power_studio_modal(c, &papp, &mut pst, &tok, &mut FrameInspectMeta::default(), &mut PendingUiIntents::new())
            })?;
            assert!(!pst.narrative_copied);
        }
    }
    pw.set_family(PowerTestFamily::OneWayAnova);
    pw.effect_mode = PowerEffectInputMode::MeansAndSd;
    for k in [10, 3] {
        pw.anova_groups = k;
        sync_anova_group_means(&mut pw);
        assert_eq!(pw.group_means.len(), k);
    }
    pw.set_family(PowerTestFamily::TwoSampleUnpairedT);
    for (target, phrase) in [
        (PowerSolveTarget::SampleSize, "required sample size"),
        (PowerSolveTarget::Power, "planned statistical power (Power at n ="),
        (PowerSolveTarget::DetectableEffect, "minimum detectable standardized effect"),
    ] {
        pw.solve_target = target;
        let res = pw.recalculate()?.clone();
        let s = build_narrative_paragraph(&pw, &res);
        assert!(s.contains(phrase) && !s.to_ascii_lowercase().contains("achieved power") && s.contains("For study planning only"));
    }
    Ok(())
}

#[test]
fn aud_10_ext01_dose_response_and_log_x_warning_banner() -> BoxRes {
    use crate::helpers::{make_commit_driver, seed_xy_app};

    // 3. EXT-01 + R20.20 #4: Raw vs log10 dose-response default & deferred commit until Parameters > OK.
    let (raw_xs, log_xs, ys) = ([0.01, 0.1, 1.0, 10.0, 100.0, 1000.0], [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0], [5.0, 12.0, 48.0, 88.0, 97.0, 99.0]);
    for (xs, expected_eq) in [(raw_xs.as_slice(), "agonist_vs_response_4pl"), (log_xs.as_slice(), "log_agonist_vs_response_4pl")] {
        let (mut a, s) = seed_xy_app(xs, &ys);
        let __doc_snap = a.document().clone();
        assert!(a.canvas_dialogs.open_analyze_dialog(&__doc_snap, &s));
        a.canvas_dialogs.analyze.select_catalog_entry("fit.nonlinear");
        let mut d = make_commit_driver(a);
        d.click_widget_id("modal.ok")?;
        assert!(d.state().app.document().result_sheets.is_empty(), "R20.20 #4: Analyze OK must not pre-commit ResultSheet");
        assert!(d.state().app.canvas_dialogs.edit_params.pending_create);
        if expected_eq == "agonist_vs_response_4pl" {
            assert!(d.frame_meta().find_by_widget_id("fit.warning.log_x_scale").is_none());
        }
        d.click_widget_id("modal.ok")?;
        assert!(
            matches!(&d.state().app.document().result_sheets.last().ok_or("rs")?.analysis.kind, AnalysisKind::NonlinearRegression(nl) if nl.equation_id == expected_eq)
        );
    }
    let (mut aw, sw) = seed_xy_app(&raw_xs, &ys);
    let rsw = SheetId::new(
        aw.execute_command(
            "analysis.run",
            json!({ "source_sheet_id": sw.as_str(), "kind": "nonlinear_regression", "equation_id": "log_agonist_vs_response_4pl" }),
        )?
        .payload["sheet_id"]
            .as_str()
            .ok_or("id")?,
    );
    let __doc_snap = aw.document().clone();
    assert!(aw.canvas_dialogs.open_edit_parameters(&__doc_snap, &rsw));
    let mut dw = make_commit_driver(aw);
    assert!(dw.frame_meta().find_by_widget_id("fit.warning.log_x_scale").is_some());
    dw.click_widget_id("fit.warning.switch_non_log")?;
    assert!(dw.frame_meta().find_by_widget_id("fit.warning.log_x_scale").is_none());
    assert!(
        matches!(&dw.state().app.canvas_dialogs.edit_params.draft.as_ref().ok_or("draft")?.kind, AnalysisKind::NonlinearRegression(nl) if nl.equation_id == "agonist_vs_response_4pl")
    );
    Ok(())
}

#[test]
fn aud_10_02_04_42_and_13_15_25_factor_and_fit_modal_regressions() -> BoxRes {
    use crate::helpers::{make_commit_driver, seed_mv_app, seed_xy_app};
    use curvebook_doc::{FactorialAnovaSpec, ModelComparisonMethod, ModelComparisonQuestion, ModelComparisonSpec, ParameterRule, ParameterScope};

    let (log_xs, ys) = ([-9.0, -8.0, -7.0, -6.0, -5.0, -4.0], [5.0, 12.0, 48.0, 88.0, 97.0, 99.0]);

    // 4. AUD-10-02/04/42 & AUD-13-15: 25-factor formula cap, Fit Compare/Custom DSL/summary_param.
    let (mut a25, s25) = seed_mv_app(26, 6);
    let sp25 = AnalysisSpec::new(
        "res-25",
        s25,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            response_column: Some(25),
            multifactor_columns: (0..25).collect(),
            max_interaction_order: 25,
            ..Default::default()
        }),
    )?;
    (a25.canvas_dialogs.edit_params.result_sheet_id, a25.canvas_dialogs.edit_params.draft, a25.canvas_dialogs.active_dialog) =
        (Some(sp25.id.clone()), Some(sp25.clone()), ActiveDialog::EditAnalysisParameters { result_sheet_id: sp25.id });
    let d25 = make_commit_driver(a25);
    let fb = d25.frame_meta().find_by_widget_id("edit.formula_bar").ok_or("formula_bar")?;
    assert!(fb.value.as_ref().and_then(|v| v.as_str()).unwrap_or(&fb.label).contains("25"));

    let (mut af, sf) = seed_xy_app(&log_xs, &ys);
    let rsf = SheetId::new(
        af.execute_command(
            "analysis.run",
            json!({ "source_sheet_id": sf.as_str(), "kind": "nonlinear_regression", "equation_id": "log_agonist_vs_response_4pl" }),
        )?
        .payload["sheet_id"]
            .as_str()
            .ok_or("id")?,
    );
    let __doc_snap = af.document().clone();
    assert!(af.canvas_dialogs.open_edit_parameters(&__doc_snap, &rsf));
    if let Some(d) = af.canvas_dialogs.edit_params.draft.as_mut()
        && let AnalysisKind::NonlinearRegression(nl) = &mut d.kind
    {
        nl.comparison = Some(ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "straight_line".into() });
        nl.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: "straight_line".into() });
        nl.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
        nl.parameter_rules.push(ParameterRule {
            name: "Bottom".into(),
            scope: ParameterScope::Constant(0.0),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        });
    }
    let mut df = make_commit_driver(af);
    df.click_widget_id("fit.tab.compare")?;
    df.click_widget_id("fit.cmp.aicc")?;
    assert!(
        matches!(&df.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind, AnalysisKind::NonlinearRegression(nl) if nl.comparison_method == Some(ModelComparisonMethod::Aicc))
    );
    df.click_widget_id("fit.cmp.none")?;
    assert!(
        matches!(&df.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind, AnalysisKind::NonlinearRegression(nl) if nl.comparison.is_none() && nl.comparison_question.is_none() && nl.comparison_method.is_none())
    );
    for wid in ["fit.tab.model", "fit.eq.custom_toggle"] {
        df.click_widget_id(wid)?;
    }
    assert!(
        matches!(&df.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind, AnalysisKind::NonlinearRegression(nl) if nl.parameter_rules.is_empty())
    );
    for wid in ["fit.eq.mode.builtin", "fit.tab.output", "fit.output.advanced_toggle"] {
        df.click_widget_id(wid)?;
    }
    let sc = df.state().dialog_rect_pt.ok_or("rect")?.center();
    for target_wid in ["fit.out.create_summary_graph", "fit.out.summary_param.LogEC50"] {
        for _ in 0..4 {
            if df.frame_meta().find_by_widget_id(target_wid).is_some() {
                break;
            }
            df.wheel_at(sc, egui::vec2(0.0, -180.0))?;
        }
        df.click_widget_id(target_wid)?;
    }
    assert!(
        matches!(&df.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind, AnalysisKind::NonlinearRegression(nl) if nl.summary_parameter.as_deref() == Some("LogEC50"))
    );
    Ok(())
}

#[test]
fn fit_modal_compare_tab_enforces_nesting_for_f_and_lrt_while_allowing_aicc_for_non_nested_pairs() -> BoxRes {
    use crate::helpers::{make_commit_driver, seed_xy_app};
    use curvebook_doc::{ModelComparisonMethod, ModelComparisonQuestion, ModelComparisonSpec};

    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
    let ys = [100.0, 74.0, 55.0, 42.0, 33.0, 26.0, 21.0, 15.0];
    let (mut app, sheet_id) = seed_xy_app(&xs, &ys);
    let rs_id = SheetId::new(
        app.execute_command(
            "analysis.run",
            json!({ "source_sheet_id": sheet_id.as_str(), "kind": "nonlinear_regression", "equation_id": "one_phase_decay" }),
        )?
        .payload["sheet_id"]
            .as_str()
            .ok_or("missing result sheet id")?,
    );
    let __doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&__doc_snap, &rs_id));

    // Seed a non-nested F-test comparison (`one_phase_decay` vs `straight_line`) and confirm modal OK is blocked
    // and non-nested alternative equation radios are disabled.
    if let Some(d) = app.canvas_dialogs.edit_params.draft.as_mut()
        && let AnalysisKind::NonlinearRegression(nl) = &mut d.kind
    {
        nl.comparison = Some(ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: String::from("straight_line") });
        nl.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("straight_line") });
        nl.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
    }

    let mut driver = make_commit_driver(app);
    driver.click_widget_id("fit.tab.compare")?;

    let ok_blocked = driver.frame_meta().find_by_widget_id("modal.ok").ok_or("modal.ok")?;
    assert!(!ok_blocked.enabled, "modal.ok must be disabled for non-nested ExtraSumOfSquaresF comparison");

    let sc = driver.state().dialog_rect_pt.ok_or("dialog rect")?.center();
    let scroll_to = |drv: &mut curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'static, ShellTestState>,
                     wid: &str|
     -> Result<bool, Box<dyn std::error::Error>> {
        for _ in 0..48 {
            if let Some(w) = drv.frame_meta().find_by_widget_id(wid) {
                return Ok(w.enabled);
            }
            drv.wheel_at(sc, egui::vec2(0.0, -240.0))?;
        }
        Err(format!("widget `{wid}` not found after scrolling").into())
    };
    let scroll_top =
        |drv: &mut curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'static, ShellTestState>| -> Result<(), Box<dyn std::error::Error>> {
            for _ in 0..48 {
                drv.wheel_at(sc, egui::vec2(0.0, 240.0))?;
            }
            Ok(())
        };

    // Under ExtraSumOfSquaresF, nested `two_phase_decay` is enabled while non-nested `straight_line` is disabled.
    assert!(scroll_to(&mut driver, "fit.cmp.alt.two_phase_decay")?, "nested two_phase_decay must be enabled under F-test");
    assert!(!scroll_to(&mut driver, "fit.cmp.alt.straight_line")?, "non-nested straight_line must be disabled under F-test");

    // Switching to AICc clears the blocking alert and enables `straight_line` for comparison.
    scroll_top(&mut driver)?;
    driver.click_widget_id("fit.cmp.aicc")?;
    let ok_aicc = driver.frame_meta().find_by_widget_id("modal.ok").ok_or("modal.ok")?;
    assert!(ok_aicc.enabled, "modal.ok must be enabled once switched to AICc");
    assert!(scroll_to(&mut driver, "fit.cmp.alt.straight_line")?, "straight_line must be enabled under AICc");
    driver.click_widget_id("fit.cmp.alt.straight_line")?;
    assert!(matches!(
        &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
        AnalysisKind::NonlinearRegression(nl)
            if nl.comparison_method == Some(ModelComparisonMethod::Aicc)
                && matches!(
                    &nl.comparison,
                    Some(ModelComparisonSpec::Aicc { alternative_equation_id }) if alternative_equation_id == "straight_line"
                )
    ));

    // Switching back to LRT auto-selects a verified nested partner (not `straight_line`) and keeps modal.ok enabled.
    scroll_top(&mut driver)?;
    driver.click_widget_id("fit.cmp.lrt")?;
    assert!(matches!(
        &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
        AnalysisKind::NonlinearRegression(nl)
            if nl.comparison_method == Some(ModelComparisonMethod::LikelihoodRatioTest)
                && matches!(
                    &nl.comparison,
                    Some(ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id })
                        if curvebook_fit::builtin_nesting_relation("one_phase_decay", alternative_equation_id).is_some()
                )
    ));
    let ok_lrt = driver.frame_meta().find_by_widget_id("modal.ok").ok_or("modal.ok")?;
    assert!(ok_lrt.enabled, "modal.ok must be enabled after LRT auto-selects a nested partner");
    Ok(())
}

#[test]
fn fit_modal_predicted_y_irls_blocks_comparisons_until_cleared_or_switched() -> Result<(), Box<dyn std::error::Error>> {
    use crate::helpers::{make_commit_driver, seed_xy_app};
    use curvebook_doc::{ModelComparisonMethod, ModelComparisonQuestion, ModelComparisonSpec, WeightingScheme, WeightingSource};

    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let ys = [1.2, 4.8, 3.5, 10.2, 6.4, 15.8, 9.1, 22.0, 12.6, 28.5];
    let (mut app, sheet_id) = seed_xy_app(&xs, &ys);
    let rs_id = SheetId::new(
        app.execute_command(
            "analysis.run",
            json!({ "source_sheet_id": sheet_id.as_str(), "kind": "nonlinear_regression", "equation_id": "straight_line" }),
        )?
        .payload["sheet_id"]
            .as_str()
            .ok_or("missing result sheet id")?,
    );
    let __doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&__doc_snap, &rs_id));

    // Seed RelativeSquare + PredictedY IRLS paired with AICc model comparison (`straight_line` vs `quadratic`).
    if let Some(d) = app.canvas_dialogs.edit_params.draft.as_mut()
        && let AnalysisKind::NonlinearRegression(nl) = &mut d.kind
    {
        nl.weighting = WeightingScheme::RelativeSquare;
        nl.weighting_source = WeightingSource::PredictedY;
        nl.comparison = Some(ModelComparisonSpec::Aicc { alternative_equation_id: String::from("quadratic") });
        nl.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("quadratic") });
        nl.comparison_method = Some(ModelComparisonMethod::Aicc);
    }

    let mut driver = make_commit_driver(app);
    driver.click_widget_id("fit.tab.compare")?;

    // Modal OK and all three comparison method radios must be disabled under Predicted-Y IRLS,
    // while `fit.cmp.none` remains enabled so the user can clear comparison.
    let ok_blocked = driver.frame_meta().find_by_widget_id("modal.ok").ok_or("modal.ok")?;
    assert!(!ok_blocked.enabled, "modal.ok must be disabled when Predicted-Y IRLS is paired with model comparison");
    for wid in ["fit.cmp.extra_f", "fit.cmp.aicc", "fit.cmp.lrt"] {
        let w = driver.frame_meta().find_by_widget_id(wid).ok_or(wid)?;
        assert!(!w.enabled, "{wid} must be disabled under Predicted-Y IRLS");
        assert!(
            w.disabled_reason.as_deref().is_some_and(|r| r.contains("Predicted-Y IRLS")),
            "{wid} disabled_reason must explain Predicted-Y IRLS withholding: {:?}",
            w.disabled_reason
        );
    }
    let none_radio = driver.frame_meta().find_by_widget_id("fit.cmp.none").ok_or("fit.cmp.none")?;
    assert!(none_radio.enabled, "fit.cmp.none must stay enabled to let users clear comparison");

    // Clicking `fit.cmp.none` clears comparison and unblocks modal.ok while keeping Predicted-Y IRLS active.
    driver.click_widget_id("fit.cmp.none")?;
    let ok_cleared = driver.frame_meta().find_by_widget_id("modal.ok").ok_or("modal.ok")?;
    assert!(ok_cleared.enabled, "modal.ok must be enabled once comparison is disabled under Predicted-Y IRLS");

    // Switching WeightingSource to ObservedY on the Weight tab re-enables all comparison method radios.
    driver.click_widget_id("fit.tab.weight")?;
    driver.click_widget_id("fit.wt.src.observed")?;
    driver.click_widget_id("fit.tab.compare")?;
    for wid in ["fit.cmp.extra_f", "fit.cmp.aicc", "fit.cmp.lrt"] {
        let w = driver.frame_meta().find_by_widget_id(wid).ok_or(wid)?;
        assert!(w.enabled, "{wid} must be re-enabled under Observed-Y weighting");
    }
    driver.click_widget_id("fit.cmp.lrt")?;
    let ok_obs_lrt = driver.frame_meta().find_by_widget_id("modal.ok").ok_or("modal.ok")?;
    assert!(ok_obs_lrt.enabled, "modal.ok must stay enabled for Observed-Y nested LRT");

    // Switching back to Predicted-Y on the Weight tab immediately blocks modal.ok again while LRT is active.
    driver.click_widget_id("fit.tab.weight")?;
    driver.click_widget_id("fit.wt.src.predicted")?;
    let ok_reblocked = driver.frame_meta().find_by_widget_id("modal.ok").ok_or("modal.ok")?;
    assert!(!ok_reblocked.enabled, "modal.ok must re-block when switching back to Predicted-Y with active LRT");
    Ok(())
}

#[test]
fn aud_10_analyze_picker_dataset_category_pstack_and_pcr_regressions() -> BoxRes {
    use crate::common::set_textbox;
    use crate::helpers::{make_commit_driver, seed_column_app, seed_mv_app};

    // 5. R20.19 + R10.39 + AUD-10-06/07/23/24: Analyze picker named Column datasets (`analyze.dataset.*`), empty MV guard, curated list + no category pill strip + search + show-all toggle, P-Value Stack dropdown & column cycle, PCR leakage disable.
    let (mut ac, sc_id) = seed_column_app(
        &[("Vehicle", &[0.01, 0.04]), ("Low Dose", &[0.02, 0.05]), ("High Dose", &[0.03, 0.06])],
        ColumnDesignHint::UnpairedReplicates,
    );
    let __doc_snap = ac.document().clone();
    assert!(ac.canvas_dialogs.open_analyze_dialog(&__doc_snap, &sc_id));
    assert!(ac.canvas_dialogs.analyze.variable_candidates.is_empty());
    let mut dc = make_commit_driver(ac);
    assert!(dc.frame_meta().find_by_widget_id("analyze.mv.var.0").is_none());
    assert!(dc.frame_meta().find_by_widget_id("analyze.cat.all").is_none(), "R10.39 removes all-categories pill strip");
    assert!(dc.frame_meta().find_by_widget_id("analyze.cat.column").is_none(), "R10.39 removes category pills");
    assert!(dc.frame_meta().find_by_widget_id("analyze.entry.stats.descriptive").is_some());
    assert!(dc.frame_meta().find_by_widget_id("analyze.entry.stats.two_group").is_some());
    assert!(dc.frame_meta().find_by_widget_id("analyze.entry.stats.one_way_anova").is_some());
    assert!(dc.frame_meta().find_by_widget_id("analyze.show_all_toggle").is_some());
    let ds0 = dc.frame_meta().find_by_widget_id("analyze.dataset.0").ok_or("analyze.dataset.0")?;
    assert_eq!((ds0.label.as_str(), ds0.value.as_ref()), ("Vehicle", Some(&json!(true))));
    dc.click_widget_id("analyze.dataset.0")?;
    assert_eq!(dc.state().app.canvas_dialogs.analyze.selected_data_sets, vec![1, 2]);
    set_textbox(&mut dc, "analyze.search", "t-test")?;
    assert_eq!(dc.frame_meta().find_by_widget_id("analyze.entry.stats.two_group").map(|e| e.label.as_str()), Some("Two-Group and One-Sample Tests"));
    dc.click_widget_id("analyze.search.clear")?;
    assert!(dc.state().app.canvas_dialogs.analyze.search_query.is_empty());
    set_textbox(&mut dc, "analyze.search", "stack")?;
    assert_eq!(
        dc.frame_meta().find_by_widget_id("analyze.entry.stats.pvalue_stack").map(|e| e.label.as_str()),
        Some("Multiple Testing p-Value Adjustment")
    );
    dc.click_widget_id("analyze.entry.stats.pvalue_stack")?;
    let m0 = dc.state().app.canvas_dialogs.analyze.pvalue_stack_method;
    dc.click_widget_id("analyze.pvalue_stack.method")?;
    dc.click_widget_id("analyze.pvalue_stack.method")?;
    assert_eq!(dc.state().app.canvas_dialogs.analyze.pvalue_stack_method, m0);
    for exp in [Some(0), Some(1), Some(2), None] {
        dc.click_widget_id("analyze.pvalue_stack.column")?;
        assert_eq!(dc.state().app.canvas_dialogs.analyze.pvalue_stack_column, exp);
    }

    let (mut amv, smv) = seed_mv_app(4, 6);
    let __doc_snap = amv.document().clone();
    assert!(amv.canvas_dialogs.open_analyze_dialog(&__doc_snap, &smv));
    let mut dmv = make_commit_driver(amv);
    let mv0 = dmv.frame_meta().find_by_widget_id("analyze.mv.var.0").ok_or("analyze.mv.var.0")?;
    assert_eq!((mv0.label.as_str(), mv0.value.as_ref()), ("V1", Some(&json!(true))));
    dmv.click_widget_id("analyze.mv.var.0")?;
    dmv.click_widget_id("analyze.mv.var.1")?;
    dmv.click_widget_id("analyze.mv.var.2")?;
    assert_eq!(dmv.state().app.canvas_dialogs.analyze.selected_data_sets, vec![3]);
    dmv.click_widget_id("analyze.mv.var.3")?;
    assert_eq!(dmv.state().app.canvas_dialogs.analyze.selected_data_sets, vec![3]);
    assert_eq!(dmv.frame_meta().find_by_widget_id("analyze.mv.var.3").and_then(|e| e.value.clone()), Some(json!(true)));
    set_textbox(&mut dmv, "analyze.search", "PCR")?;
    dmv.click_widget_id("analyze.entry.stats.pcr")?;
    dmv.click_widget_id("analyze.pca.pred.1")?;
    assert_eq!(
        (&dmv.state().app.canvas_dialogs.analyze.mv_corr.pca_predictors, &dmv.state().app.canvas_dialogs.analyze.selected_data_sets),
        (&vec![1], &vec![1])
    );
    assert!(
        !dmv.frame_meta().find_by_widget_id("analyze.pcr.outcome.1").unwrap().enabled
            && dmv.frame_meta().find_by_widget_id("analyze.pcr.outcome.2").unwrap().enabled
    );
    Ok(())
}

#[test]
fn pvalue_stack_analyze_handoff_and_edit_params_commits_existing_result() -> TestRes {
    use crate::common::set_textbox;
    use curvebook_doc::{ColumnDesignHint, PValueStackMethod};
    use curvebook_ui_egui::egui_shell::driver::accesskit_accessible_name;

    let (doc, ds_id) = seed_column_doc(
        "P-Value Adjustment",
        "ds-pstack",
        "P-Values",
        ColumnDesignHint::UnpairedReplicates,
        &[("P-Set A", &[0.001, 0.015, 0.200]), ("P-Set B", &[0.001, 0.003, 0.0035, 0.040, 0.500])],
    )?;
    let mut app = new_shell_app(doc);
    app.execute_command("sheet.select", json!({ "sheet_id": ds_id.as_str() })).map_err(|e| e.to_string())?;
    let mut h = EguiWfHarness::from_app(app, default_viewport());

    // 1) Open Analyze -> select P-Value adjustment -> set Col A (Some(0)) & threshold 0.060.
    h.click("toolbar.analyze")?;
    set_textbox(&mut h.driver, "analyze.search", "stack")?;
    h.click("analyze.entry.stats.pvalue_stack")?;
    h.click("analyze.pvalue_stack.column")?;
    ensure(h.app().canvas_dialogs.analyze.pvalue_stack_column == Some(0), "expected source column Some(0)")?;
    h.click("analyze.pvalue_stack.threshold.inc")?;
    ensure((h.app().canvas_dialogs.analyze.pvalue_stack_threshold - 0.06).abs() < 1e-6, "expected threshold 0.06")?;

    // 2) Confirm Analyze -> hands off to Edit Parameters without creating a ResultSheet early.
    h.click("modal.ok")?;
    ensure(
        matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }),
        "expected EditAnalysisParameters after Analyze OK",
    )?;
    ensure(h.app().canvas_dialogs.edit_params.pending_create, "expected pending_create == true on handoff")?;
    ensure(h.app().document().result_sheets.is_empty(), "must not create ResultSheet before Edit Parameters OK")?;
    ensure(
        matches!(
            h.app().canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
            Some(AnalysisKind::PValueStack(ps))
                if ps.method == PValueStackMethod::BenjaminiHochberg
                    && (ps.threshold - 0.06).abs() < 1e-6
                    && ps.column == Some(0)
        ),
        "Edit Parameters draft must preserve handed-off P-value adjustment parameters",
    )?;

    // 3) Commit Edit Parameters -> creates 1 ResultSheet with Col A counts (m = 3, discoveries = 2).
    h.click("modal.ok")?;
    ensure(h.app().canvas_dialogs.active_dialog == ActiveDialog::None, "Edit Parameters OK must close modal")?;
    ensure(h.app().document().result_sheets.len() == 1, "expected 1 ResultSheet after Edit Parameters OK")?;
    let rs_id = h.app().document().result_sheets[0].id.clone();
    {
        let rs = h.app().document().result_sheet(&rs_id).ok_or("missing created ResultSheet")?;
        ensure(rs.status == ResultStatus::UpToDate, format!("expected UpToDate, got {:?}", rs.status))?;
        ensure((result_scalar(rs, "TotalInputCount").map_err(|e| e.to_string())? - 3.0).abs() < 1e-9, "expected initial TotalInputCount == 3")?;
        ensure((result_scalar(rs, "TotalDiscoveries").map_err(|e| e.to_string())? - 2.0).abs() < 1e-9, "expected initial TotalDiscoveries == 2")?;
    }

    // 4) Reopen Edit Parameters on the existing ResultSheet -> change method, threshold, and column.
    h.select_sheet(&rs_id)?;
    h.click("toolbar.edit_params")?;
    ensure(
        matches!(&h.app().canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { result_sheet_id } if *result_sheet_id == rs_id),
        "expected EditAnalysisParameters reopened on existing ResultSheet",
    )?;
    ensure(!h.app().canvas_dialogs.edit_params.pending_create, "expected pending_create == false on reopen")?;

    // Change method to Bonferroni via dropdown.
    h.click("edit.pvalue_stack.method")?;
    let bonf_pt = {
        let ak = h.driver.accesskit_tree().ok_or("missing AccessKit tree for dropdown")?;
        let mut hit = None;
        for (id, node) in &ak.nodes {
            if !node.is_hidden()
                && accesskit_accessible_name(node) == Some("Bonferroni")
                && h.driver.frame_meta().find_by_accesskit_id(*id).is_none()
                && let Some(b) = node.bounds()
            {
                #[allow(clippy::cast_possible_truncation)]
                let r = egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
                hit = Some(r.center());
                break;
            }
        }
        hit.ok_or("missing Bonferroni option in edit.pvalue_stack.method dropdown")?
    };
    h.driver.click_at(bonf_pt)?;

    // Step threshold down from 0.060 to 0.020 (4 steps of -0.01).
    for _ in 0..4 {
        h.click("edit.pvalue_stack.threshold.dec")?;
    }
    // Cycle source column from Some(0) ("P-Set A") to Some(1) ("P-Set B").
    h.click("edit.pvalue_stack.column")?;

    // 5) Accept modal -> verify saved spec and recomputed counts on the SAME ResultSheet.
    h.click("modal.ok")?;
    ensure(h.app().canvas_dialogs.active_dialog == ActiveDialog::None, "modal must close after edit OK")?;
    ensure(h.app().document().result_sheets.len() == 1, "must update existing ResultSheet without duplicating")?;
    let rs_after = h.app().document().result_sheet(&rs_id).ok_or("missing updated ResultSheet")?;
    ensure(rs_after.status == ResultStatus::UpToDate, format!("expected UpToDate after edit, got {:?}", rs_after.status))?;
    ensure(
        matches!(
            &rs_after.analysis.kind,
            AnalysisKind::PValueStack(ps)
                if ps.method == PValueStackMethod::Bonferroni
                    && (ps.threshold - 0.02).abs() < 1e-6
                    && ps.column == Some(1)
        ),
        format!("unexpected updated PValueStackSpec: {:?}", rs_after.analysis.kind),
    )?;
    let input_after = result_scalar(rs_after, "TotalInputCount").map_err(|e| e.to_string())?;
    let disc_after = result_scalar(rs_after, "TotalDiscoveries").map_err(|e| e.to_string())?;
    ensure((input_after - 5.0).abs() < 1e-9, format!("expected recomputed TotalInputCount == 5, got {input_after}"))?;
    ensure((disc_after - 3.0).abs() < 1e-9, format!("expected recomputed TotalDiscoveries == 3, got {disc_after}"))?;
    Ok(())
}

#[test]
fn aud_10_stat_params_locale_cancel_cox_multirow_and_mi_regressions() -> BoxRes {
    use crate::common::{set_textbox, sync_app_to_driver};
    use crate::helpers::{make_commit_driver, seed_column_app, seed_mv_app, seed_xy_app};
    use curvebook_doc::{CoxTieMethod, MultipleRowTestsSpec, MultivariateSpec};

    // 6. AUD-10-09/10/26/27/30/51: German decimal + cancel-reopen, Cox PH swap, MultiRow, MI clamp.
    let (mut al, sl) = seed_xy_app(&[1.0, 2.0, 3.0, 4.0, 5.0], &[2.0, 4.0, 6.0, 8.0, 10.0]);
    al.set_locale("de");
    let rsl = SheetId::new(
        al.execute_command("analysis.run", json!({ "source_sheet_id": sl.as_str(), "kind": "linear_regression" }))?.payload["sheet_id"]
            .as_str()
            .ok_or("id")?,
    );
    let __doc_snap = al.document().clone();
    assert!(al.canvas_dialogs.open_edit_parameters(&__doc_snap, &rsl));
    let mut dl = make_commit_driver(al);
    dl.click_widget_id("edit.lin.fixed_point")?;
    set_textbox(&mut dl, "edit.lin.fixed_point_x0", "1,5")?;
    assert!(dl.frame_meta().find_by_widget_id("modal.ok").unwrap().enabled);
    set_textbox(&mut dl, "edit.lin.fixed_point_x0", "bad")?;
    assert!(!dl.frame_meta().find_by_widget_id("modal.ok").unwrap().enabled);
    set_textbox(&mut dl, "edit.lin.fixed_point_x0", "2,5")?;
    for wid in ["edit.tab.options", "edit.conf.99", "edit.tab.diagnostics"] {
        dl.click_widget_id(wid)?;
    }
    assert!(dl.frame_meta().find_by_widget_id("edit.lin.conf_bands").unwrap().label.contains("99%"));
    for wid in ["edit.tab.experimental_design", "edit.lin.deming", "edit.lin.deming.sds"] {
        dl.click_widget_id(wid)?;
    }
    set_textbox(&mut dl, "edit.lin.deming.sd_x", "-5")?;
    assert!(!dl.frame_meta().find_by_widget_id("modal.ok").unwrap().enabled);
    dl.click_widget_id("modal.cancel")?;
    let doc_r = dl.state().app.document().clone();
    assert!(dl.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_r, &rsl));
    sync_app_to_driver(&mut dl);
    for wid in ["edit.lin.deming", "edit.lin.deming.sds"] {
        dl.click_widget_id(wid)?;
    }
    assert!(dl.state().views.stats_modals.numeric_field_errors.is_empty() && dl.frame_meta().find_by_widget_id("modal.ok").unwrap().enabled);

    let (mut acox, scox) = seed_mv_app(4, 6);
    let sp_cox = AnalysisSpec::new(
        "rcox",
        scox,
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 1,
            status_column: 2,
            predictor_columns: vec![3],
            reference_levels: vec![],
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
        }),
    )?;
    (acox.canvas_dialogs.edit_params.result_sheet_id, acox.canvas_dialogs.edit_params.draft, acox.canvas_dialogs.active_dialog) =
        (Some(sp_cox.id.clone()), Some(sp_cox.clone()), ActiveDialog::EditAnalysisParameters { result_sheet_id: sp_cox.id });
    let mut dcox = make_commit_driver(acox);
    for wid in ["edit.tab.data", "edit.cox.time.3", "edit.cox.time.2"] {
        dcox.click_widget_id(wid)?;
    }
    assert!(
        matches!(&dcox.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind, AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { time_column: 2, status_column, predictor_columns, .. }) if *status_column != 2 && !predictor_columns.contains(&3))
    );

    let (mut art, srt) = seed_column_app(&[("A", &[1.0, 2.0]), ("B", &[3.0, 4.0])], ColumnDesignHint::UnpairedReplicates);
    let sp_rt = AnalysisSpec::new("rrt", srt, AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default()))?;
    (art.canvas_dialogs.edit_params.result_sheet_id, art.canvas_dialogs.edit_params.draft, art.canvas_dialogs.active_dialog) =
        (Some(sp_rt.id.clone()), Some(sp_rt.clone()), ActiveDialog::EditAnalysisParameters { result_sheet_id: sp_rt.id });
    let mut drt = make_commit_driver(art);
    drt.click_widget_id("edit.tab.multiple_comparisons")?;
    assert!(
        !drt.frame_meta().find_by_widget_id("edit.post_hoc.tukey").unwrap().enabled
            && !drt.frame_meta().find_by_widget_id("edit.post_hoc.dunnett").unwrap().enabled
    );

    let (mut ami, smi) = seed_mv_app(3, 6);
    let sp_mi = AnalysisSpec::new(
        "rmi",
        smi,
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 5,
            max_iters: 100,
            seed: 42,
            response_column: None,
            predictor_columns: vec![],
        }),
    )?;
    (ami.canvas_dialogs.edit_params.result_sheet_id, ami.canvas_dialogs.edit_params.draft, ami.canvas_dialogs.active_dialog) =
        (Some(sp_mi.id.clone()), Some(sp_mi.clone()), ActiveDialog::EditAnalysisParameters { result_sheet_id: sp_mi.id });
    let mut dmi = make_commit_driver(ami);
    for wid in ["edit.tab.experimental_design", "edit.mi.iters.inc"] {
        dmi.click_widget_id(wid)?;
    }
    assert!(matches!(
        &dmi.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { max_iters: 100, .. })
    ));
    Ok(())
}

#[test]
fn aud_10_r9_defaults_spline_viewer_and_contingency_ci_regressions() -> BoxRes {
    use crate::helpers::{make_commit_driver, seed_mv_app, seed_xy_app};
    use curvebook_doc::{ContingencyMethod, ContingencySpec, KappaWeighting, ResultStatus, SplineLowessMethod, SplineLowessSpec};
    use curvebook_ui_egui::egui_shell::UiIntent;

    let mut arg = UiApp::new();
    arg.canvas_dialogs.active_dialog = ActiveDialog::RandomizeGroups;
    let mut drg = make_commit_driver(arg);
    for wid in ["rand_groups.sch.block", "rand_groups.p3", "rand_groups.block.inc", "rand_groups.block.dec", "rand_groups.block.dec"] {
        drg.click_widget_id(wid)?;
    }
    assert_eq!(drg.state().app.canvas_dialogs.randomize_groups.block_sizes, vec![3]);

    let mut doc_rs = ProjectDocument::new("RS")?;
    doc_rs.data_sheets.push(DataSheet::new("s1", "Big", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 20)?))?);
    doc_rs.data_sheets.push(DataSheet::new("s2", "Sm", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3)?))?);
    let mut ars = UiApp::from_session(Session::from_document(doc_rs));
    (
        ars.canvas_dialogs.random_sample_rows.source_sheet_id,
        ars.canvas_dialogs.random_sample_rows.stratify_column,
        ars.canvas_dialogs.random_sample_rows.proportional_allocation,
        ars.canvas_dialogs.random_sample_rows.sample_size,
    ) = (Some(SheetId::new("s1")), Some(3), true, 15);
    ars.canvas_dialogs.active_dialog = ActiveDialog::RandomSampleRows { source_sheet_id: Some(SheetId::new("s1")) };
    let mut drs = make_commit_driver(ars);
    drs.click_widget_id("rand_sample.src.1")?;
    let rst = &drs.state().app.canvas_dialogs.random_sample_rows;
    assert!(rst.source_sheet_id == Some(SheetId::new("s2")) && rst.stratify_column.is_none() && !rst.proportional_allocation && rst.sample_size <= 3);

    let (mut adef, sdef) = seed_mv_app(3, 6);
    adef.execute_command("analysis.run", json!({ "sheet_id": "rpca", "source_sheet_id": sdef.as_str(), "kind": "pca" }))?;
    let __doc_snap = adef.document().clone();
    assert!(adef.canvas_dialogs.open_edit_parameters(&__doc_snap, &SheetId::new("rpca")));
    let mut ddef = make_commit_driver(adef);
    assert!(ddef.frame_meta().find_by_widget_id("dialog.button.save_default").is_none());
    ddef.click_widget_id("modal.cancel")?;

    let (mut asp, ssp) = seed_xy_app(&[0.0, 1.0, 2.0, 3.0, 4.0], &[0.0, 1.0, 4.0, 9.0, 16.0]);
    let spsp = AnalysisSpec::new(
        "rsp",
        ssp,
        AnalysisKind::FitSplineLowess(SplineLowessSpec {
            method: SplineLowessMethod::SmoothingSpline,
            smoothing_df: Some(6.0),
            smoothing_knots: None,
            ..Default::default()
        }),
    )?;
    (asp.canvas_dialogs.edit_params.result_sheet_id, asp.canvas_dialogs.edit_params.draft, asp.canvas_dialogs.active_dialog) =
        (Some(spsp.id.clone()), Some(spsp.clone()), ActiveDialog::EditAnalysisParameters { result_sheet_id: spsp.id });
    let mut dsp = make_commit_driver(asp);
    assert!(dsp.frame_meta().find_by_widget_id("edit.dataset.0").is_some());
    dsp.click_widget_id("edit.spline.knots.inc")?;
    assert!(
        matches!(&dsp.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind, AnalysisKind::FitSplineLowess(s) if s.smoothing_df == Some(7.0))
    );

    let mut doc_rv = ProjectDocument::new("RV")?;
    let mut rrv = ResultSheet::new(AnalysisSpec::new("rv-1", "src", AnalysisKind::LinearRegression(Default::default()))?)?;
    rrv.status = ResultStatus::UpToDate;
    rrv.tabs = vec![
        ResultTab {
            id: "t1".into(),
            title: "T1".into(),
            kind: ResultTabKind::MainSummary,
            column_headers: vec!["V".into()],
            row_labels: vec!["R0".into()],
            rows: vec![vec![ResultCell::Number { value: 1.0, units: None, prefix: None }]],
            footnotes: vec![],
        },
        ResultTab {
            id: "t2".into(),
            title: "T2".into(),
            kind: ResultTabKind::MainSummary,
            column_headers: vec!["V".into()],
            row_labels: vec!["R0".into()],
            rows: vec![vec![ResultCell::Number { value: 99.0, units: None, prefix: None }]],
            footnotes: vec![],
        },
    ]
    .into();
    doc_rv.result_sheets.push(rrv);
    let mut arv = UiApp::from_session(Session::from_document(doc_rv));
    arv.canvas_dialogs.result_view.active_tab_index = 99;
    arv.canvas_dialogs.active_dialog = ActiveDialog::ResultViewer { result_sheet_id: SheetId::new("rv-1") };
    assert_eq!(make_commit_driver(arv).frame_meta().find_by_widget_id("result.tab.1").ok_or("t1")?.value, Some(json!(true)));

    // Contingency variants + Woolf unsupported CI alert + cycle back
    let mut doc_cg = ProjectDocument::new("CG")?;
    let mut ct = ContingencyTable::new(2, 2)?;
    for (r, (a, b)) in [(12.0, 4.0), (5.0, 14.0)].into_iter().enumerate() {
        (ct.data_sets[0].cells[r][0], ct.data_sets[1].cells[r][0]) = (Cell::number(a), Cell::number(b));
    }
    doc_cg.add_data_sheet(DataSheet::new("cont-1", "2x2", TableArchetype::Contingency(ct))?)?;
    doc_cg.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
        "res-cont",
        "cont-1",
        AnalysisKind::Contingency(ContingencySpec { compute_odds_and_risk_ratios: true, ..Default::default() }),
    )?)?)?;
    let mut acg = UiApp::from_session(Session::from_document(doc_cg));
    let __doc_snap = acg.document().clone();
    assert!(acg.canvas_dialogs.open_edit_parameters(&__doc_snap, &SheetId::new("res-cont")));
    let mut dcg = make_commit_driver(acg);
    for wid in ["edit.cont.g2", "edit.cont.barnard", "edit.cont.fleiss_kappa", "edit.cont.exact_binomial"] {
        assert!(dcg.frame_meta().find_by_widget_id(wid).is_some());
    }
    for wid in ["edit.cont.kappa", "edit.cont.kappa.linear"] {
        dcg.click_widget_id(wid)?;
    }
    assert!(
        matches!(&dcg.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind, AnalysisKind::Contingency(c) if c.method == ContingencyMethod::CohenKappa { weighting: KappaWeighting::Linear })
    );
    dcg.click_widget_id("edit.contingency.ci.baptista_pike")?;
    let okn = dcg.frame_meta().find_by_widget_id("modal.ok").ok_or("ok")?;
    assert!(
        !okn.enabled
            && okn.disabled_reason.as_deref().is_some_and(|r| r.contains("Woolf"))
            && dcg.frame_meta().find_by_widget_id("edit.contingency.ci.error").is_some()
    );
    let mut ok_try = PendingUiIntents::new();
    ok_try.push(UiIntent::DialogButtonAction { action: "ok".into() });
    assert!(ok_try.commit_if_settled(&mut dcg.state_mut().app, false).unwrap_err().to_string().contains("Woolf"));
    dcg.click_widget_id("edit.contingency.ci.baptista_pike")?;
    assert!(
        dcg.frame_meta().find_by_widget_id("modal.ok").unwrap().enabled && dcg.frame_meta().find_by_widget_id("edit.contingency.ci.error").is_none()
    );
    Ok(())
}

#[test]
fn r20_20_first_run_nonlinear_fit_cancel_and_ok_commit_gate() -> BoxRes {
    let (mut app, _, xy_id, _) = seed_rich_project_app()?;
    let seq0 = app.mutation_seq();
    let undo0 = app.session().undo_depth();
    let rs0 = app.document().result_sheets.len();

    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&doc_snap, &xy_id));
    let mut driver = ShellFixture::driver_at(app, 1024.0, 640.0);
    driver.click_widget_id("analyze.search")?;
    driver.type_text("Nonlinear")?;
    driver.click_widget_id("analyze.entry.fit.nonlinear")?;
    driver.click_widget_id("modal.ok")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::DuplicateAnalysisPrompt { .. }));
    driver.click_widget_id("analyze_picker.dup.create_new")?;
    driver.click_widget_id("modal.ok")?;

    assert_eq!(
        HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false).modal_surface,
        HybridModalSurface::EguiFitModal
    );
    assert_eq!(driver.state().app.document().result_sheets.len(), rs0);
    assert_eq!(driver.state().app.mutation_seq(), seq0);

    driver.click_widget_id("modal.cancel")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs0);
    assert_eq!(driver.state().app.session().undo_depth(), undo0);

    let doc_snap2 = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc_snap2, &xy_id));
    driver.run_settled();
    driver.click_widget_id("analyze.search")?;
    driver.type_text("Nonlinear")?;
    driver.click_widget_id("analyze.entry.fit.nonlinear")?;
    driver.click_widget_id("modal.ok")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::DuplicateAnalysisPrompt { .. }));
    driver.click_widget_id("analyze_picker.dup.create_new")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.document().result_sheets.len(), rs0);

    driver.click_widget_id("fit.eq.search")?;
    driver.type_text("log_agonist_vs_response_5pl")?;
    driver.click_widget_id("fit.eq.item.log_agonist_vs_response_5pl")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs0 + 1);
    assert_eq!(driver.state().app.session().undo_depth(), undo0 + 1);
    let created = driver.state().app.document().result_sheets.last().ok_or("missing created fit")?;
    assert!(matches!(&created.analysis.kind, AnalysisKind::NonlinearRegression(nl) if nl.equation_id == "log_agonist_vs_response_5pl"));
    Ok(())
}

#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod analyze_picker_and_fit_defer_tests {
    use curvebook_doc::{
        AnalysisKind, Cell, DataSheet, ParameterScope, ProjectDocument, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype,
        WeightingScheme, XyTable,
    };
    use curvebook_engine::Session;
    use curvebook_ui_egui::UiApp;
    use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
    use curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver;
    use egui::{Key, Modifiers};
    use serde_json::json;

    use crate::common::{ShellTestState, set_textbox, sync_app_to_driver};
    use crate::helpers::make_commit_driver;

    fn open_named_xy_nonlinear_analyze_driver() -> EguiHumanPathDriver<'static, ShellTestState> {
        let xs = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0];
        let series: [(&str, [f64; 6]); 3] = [
            ("Vehicle", [4.0, 10.0, 42.0, 84.0, 96.0, 99.0]),
            ("Agonist A", [5.0, 18.0, 58.0, 91.0, 98.0, 100.0]),
            ("Antagonist B", [3.0, 7.0, 22.0, 61.0, 89.0, 97.0]),
        ];
        let mut tbl = XyTable::new(SubcolumnMode::Single, series.len(), xs.len()).unwrap();
        tbl.x_title = String::from("Log[Conc]");
        for (r, &x) in xs.iter().enumerate() {
            tbl.x_cells[r][0] = Cell::number(x);
        }
        for (ci, (name, ys)) in series.iter().enumerate() {
            tbl.data_sets[ci].title = (*name).to_owned();
            for (r, &y) in ys.iter().enumerate() {
                tbl.data_sets[ci].cells[r][0] = Cell::number(y);
            }
        }
        let sid = SheetId::try_new("xy-named").unwrap();
        let mut doc = ProjectDocument::new("Named XY Analyze").unwrap();
        doc.data_sheets.push(DataSheet::new(sid.clone(), "Dose Curve", TableArchetype::Xy(tbl)).unwrap());
        doc.active_sheet_id = Some(sid.clone());
        let mut app = UiApp::from_session(Session::from_document(doc));
        app.sync_views();
        let doc_snap = app.document().clone();
        assert!(app.canvas_dialogs.open_analyze_dialog(&doc_snap, &sid));
        assert!(app.canvas_dialogs.analyze.variable_candidates.is_empty());
        let mut drv = make_commit_driver(app);
        set_textbox(&mut drv, "analyze.search", "Nonlinear").unwrap();
        drv.click_widget_id("analyze.entry.fit.nonlinear").unwrap();
        drv
    }

    fn assert_dataset_checked_states(drv: &EguiHumanPathDriver<'static, ShellTestState>, all_checked: bool, item_checked: [bool; 3]) {
        assert_eq!(drv.frame_meta().find_by_widget_id("analyze.dataset.all").and_then(|e| e.value.clone()), Some(json!(all_checked)));
        for (idx, expected) in item_checked.into_iter().enumerate() {
            assert_eq!(drv.frame_meta().find_by_widget_id(&format!("analyze.dataset.{idx}")).and_then(|e| e.value.clone()), Some(json!(expected)));
        }
    }

    #[test]
    fn r20_19_analyze_picker_named_xy_series_and_selection_semantics() {
        let mut drv_all = open_named_xy_nonlinear_analyze_driver();
        assert!(drv_all.frame_meta().find_by_widget_id("analyze.mv.var.0").is_none());
        assert!(
            !drv_all.frame_meta().entries.iter().any(|e| matches!(e.label.as_str(), "Col A" | "Col B" | "Col C")),
            "named XY Analyze picker must never substitute fake Col A..C labels"
        );
        for (idx, expected_title) in [(0, "Vehicle"), (1, "Agonist A"), (2, "Antagonist B")] {
            let entry = drv_all.frame_meta().find_by_widget_id(&format!("analyze.dataset.{idx}")).expect("dataset checkbox");
            assert_eq!(entry.label, expected_title);
        }
        assert_dataset_checked_states(&drv_all, true, [true, true, true]);
        drv_all.click_widget_id("modal.ok").unwrap();
        drv_all.run_settled();
        assert!(drv_all.state().app.document().result_sheets.is_empty(), "must defer ResultSheet creation until Parameters > OK");
        drv_all.click_widget_id("modal.ok").unwrap();
        drv_all.run_settled();
        let rs_all = drv_all.state().app.document().result_sheets.last().expect("default nonlinear fit sheet");
        assert!(matches!(rs_all.status, ResultStatus::UpToDate));
        assert!(rs_all.analysis.selected_data_sets.is_empty(), "default All commits empty selected_data_sets");

        let mut drv_multi = open_named_xy_nonlinear_analyze_driver();
        drv_multi.click_widget_id("analyze.dataset.1").unwrap();
        assert_eq!(drv_multi.state().app.canvas_dialogs.analyze.selected_data_sets, vec![0, 2]);
        assert_dataset_checked_states(&drv_multi, false, [true, false, true]);
        drv_multi.click_widget_id("modal.ok").unwrap();
        drv_multi.run_settled();
        assert!(drv_multi.state().app.document().result_sheets.is_empty(), "must preserve selected_data_sets through deferred Parameters modal");
        drv_multi.click_widget_id("modal.ok").unwrap();
        drv_multi.run_settled();
        let rs_multi = drv_multi.state().app.document().result_sheets.last().expect("multi-series fit sheet");
        assert!(matches!(rs_multi.status, ResultStatus::UpToDate));
        assert_eq!(rs_multi.analysis.selected_data_sets, vec![0, 2]);

        let mut drv_one = open_named_xy_nonlinear_analyze_driver();
        drv_one.click_widget_id("analyze.dataset.0").unwrap();
        drv_one.click_widget_id("analyze.dataset.2").unwrap();
        assert_eq!(drv_one.state().app.canvas_dialogs.analyze.selected_data_sets, vec![1]);

        drv_one.click_widget_id("analyze.dataset.1").unwrap();
        assert_eq!(drv_one.state().app.canvas_dialogs.analyze.selected_data_sets, vec![1]);
        assert_dataset_checked_states(&drv_one, false, [false, true, false]);

        drv_one.click_widget_id("modal.ok").unwrap();
        drv_one.run_settled();
        assert!(drv_one.state().app.document().result_sheets.is_empty());
        drv_one.click_widget_id("modal.ok").unwrap();
        drv_one.run_settled();
        let rs_one = drv_one.state().app.document().result_sheets.last().expect("single-series fit sheet");
        assert!(matches!(rs_one.status, ResultStatus::UpToDate));
        assert_eq!(rs_one.analysis.selected_data_sets, vec![1]);
    }

    #[test]
    fn r20_20_item4_first_run_nonlinear_cancel_and_esc_discard_draft() {
        let mut drv = open_named_xy_nonlinear_analyze_driver();
        let base_seq = drv.state().app.mutation_seq();
        let base_undo = drv.state().app.session().undo_depth();
        let base_dirty = drv.state().app.session().is_dirty();
        let base_active = drv.state().app.document().active_sheet_id.clone();

        drv.click_widget_id("analyze.dataset.1").unwrap();
        drv.click_widget_id("modal.ok").unwrap();
        drv.run_settled();

        assert!(matches!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
        assert!(drv.state().app.canvas_dialogs.edit_params.pending_create);
        assert_eq!(drv.state().app.document().result_sheets.len(), 0);
        assert_eq!(drv.state().app.document().graph_sheets.len(), 0);
        assert_eq!(drv.state().app.mutation_seq(), base_seq);
        assert_eq!(drv.state().app.session().undo_depth(), base_undo);
        assert_eq!(drv.state().app.session().is_dirty(), base_dirty);
        assert!(drv.frame_meta().find_by_widget_id("modal.apply").is_none(), "create mode must hide Apply");

        set_textbox(&mut drv, "fit.eq.search", "michaelis").unwrap();
        drv.click_widget_id("fit.eq.item.michaelis_menten").unwrap();
        drv.click_widget_id("fit.tab.weight").unwrap();
        drv.click_widget_id("fit.wt.rel_sq").unwrap();
        drv.click_widget_id("modal.cancel").unwrap();
        drv.run_settled();

        assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
        assert!(!drv.state().app.canvas_dialogs.edit_params.pending_create);
        assert!(drv.state().app.canvas_dialogs.edit_params.draft.is_none());
        assert_eq!(drv.state().app.document().result_sheets.len(), 0);
        assert_eq!(drv.state().app.document().graph_sheets.len(), 0);
        assert_eq!(drv.state().app.mutation_seq(), base_seq);
        assert_eq!(drv.state().app.session().undo_depth(), base_undo);
        assert_eq!(drv.state().app.session().is_dirty(), base_dirty);
        assert_eq!(drv.state().app.document().active_sheet_id, base_active);

        let doc_reopen = drv.state().app.document().clone();
        let src_sid = base_active.unwrap();
        assert!(drv.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc_reopen, &src_sid));
        sync_app_to_driver(&mut drv);
        set_textbox(&mut drv, "analyze.search", "Nonlinear").unwrap();
        drv.click_widget_id("analyze.entry.fit.nonlinear").unwrap();
        drv.click_widget_id("modal.ok").unwrap();
        drv.run_settled();
        assert!(matches!(
            &drv.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|s| &s.kind),
            Some(AnalysisKind::NonlinearRegression(nl))
                if nl.equation_id == "log_agonist_vs_response_4pl" && nl.weighting == WeightingScheme::None
        ));
        drv.press_egui_key(Key::Escape, Modifiers::NONE);
        drv.run_settled();
        assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
        assert_eq!(drv.state().app.document().result_sheets.len(), 0);
        assert_eq!(drv.state().app.mutation_seq(), base_seq);
        assert_eq!(drv.state().app.session().undo_depth(), base_undo);
    }

    fn open_mm_enzyme_analyze_driver() -> (EguiHumanPathDriver<'static, ShellTestState>, SheetId) {
        let mut tbl_mm = XyTable::new(SubcolumnMode::Single, 3, 6).unwrap();
        tbl_mm.x_title = String::from("[Substrate] (uM)");
        let mm_xs = [0.5, 1.0, 2.5, 5.0, 10.0, 20.0];
        let mm_series = [("Vehicle", 120.0, 3.0), ("Modulator A", 95.0, 4.0), ("Modulator B", 140.0, 5.0)];
        for (r, &x) in mm_xs.iter().enumerate() {
            tbl_mm.x_cells[r][0] = Cell::number(x);
            for (ci, &(title, vmax, km)) in mm_series.iter().enumerate() {
                tbl_mm.data_sets[ci].title = title.to_owned();
                tbl_mm.data_sets[ci].cells[r][0] = Cell::number(vmax * x / (km + x));
            }
        }
        let mm_sid = SheetId::try_new("xy-mm").unwrap();
        let mut doc_mm = ProjectDocument::new("Enzyme Kinetics").unwrap();
        doc_mm.data_sheets.push(DataSheet::new(mm_sid.clone(), "Enzyme Curve", TableArchetype::Xy(tbl_mm)).unwrap());
        doc_mm.active_sheet_id = Some(mm_sid.clone());
        let mut app_mm = UiApp::from_session(Session::from_document(doc_mm));
        app_mm.sync_views();
        let doc_mm_snap = app_mm.document().clone();
        assert!(app_mm.canvas_dialogs.open_analyze_dialog(&doc_mm_snap, &mm_sid));
        (make_commit_driver(app_mm), mm_sid)
    }

    fn commit_mm_enzyme_fit(drv: &mut EguiHumanPathDriver<'static, ShellTestState>) -> ResultSheet {
        set_textbox(drv, "analyze.search", "Nonlinear").unwrap();
        drv.click_widget_id("analyze.entry.fit.nonlinear").unwrap();
        drv.click_widget_id("analyze.dataset.1").unwrap();
        drv.click_widget_id("modal.ok").unwrap();
        drv.run_settled();
        assert_eq!(drv.state().app.document().result_sheets.len(), 0);

        set_textbox(drv, "fit.eq.search", "michaelis").unwrap();
        drv.click_widget_id("fit.eq.item.michaelis_menten").unwrap();
        drv.click_widget_id("fit.tab.weight").unwrap();
        drv.click_widget_id("fit.wt.rel_sq").unwrap();
        drv.click_widget_id("fit.tab.constraints").unwrap();
        drv.click_widget_id("fit.con.rule.Vmax.fixed").unwrap();
        set_textbox(drv, "fit.con.const.Vmax", "120").unwrap();
        drv.click_widget_id("modal.ok").unwrap();
        drv.run_settled();

        assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None, "last_intent_error={:?}", drv.state().last_intent_error);
        assert!(!drv.state().app.canvas_dialogs.edit_params.pending_create);
        assert_eq!(drv.state().app.document().result_sheets.len(), 1);
        drv.state().app.document().result_sheets.first().unwrap().clone()
    }

    #[test]
    fn r20_20_item4_first_run_nonlinear_ok_commits_once_and_single_undo_reverts() {
        let (mut drv, _) = open_mm_enzyme_analyze_driver();
        let base_undo = drv.state().app.session().undo_depth();
        let created = commit_mm_enzyme_fit(&mut drv);

        assert_eq!(drv.state().app.session().undo_depth(), base_undo + 1);
        assert_eq!(drv.state().app.document().active_sheet_id.as_ref(), Some(&created.id));
        assert!(matches!(created.status, ResultStatus::UpToDate));
        assert_eq!(created.analysis.selected_data_sets, vec![0, 2]);
        let AnalysisKind::NonlinearRegression(created_nl) = &created.analysis.kind else {
            panic!("expected NonlinearRegression");
        };
        assert_eq!(created_nl.equation_id, "michaelis_menten");
        assert_eq!(created_nl.weighting, WeightingScheme::RelativeSquare);
        assert!(
            created_nl.parameter_rules.iter().any(|r| r.name == "Vmax" && matches!(r.scope, ParameterScope::Constant(v) if (v - 120.0).abs() < 1e-9))
        );

        drv.state_mut().app.execute_command("edit.undo", json!({})).unwrap();
        assert_eq!(drv.state().app.document().result_sheets.len(), 0);
        assert_eq!(drv.state().app.session().undo_depth(), base_undo);
    }

    #[test]
    fn r20_20_item4_existing_fit_edit_in_place_and_duplicate_create_new_defer() {
        let (mut drv, mm_sid) = open_mm_enzyme_analyze_driver();
        let created = commit_mm_enzyme_fit(&mut drv);

        let seq_before_edit = drv.state().app.mutation_seq();
        let doc_edit = drv.state().app.document().clone();
        assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_edit, &created.id));
        sync_app_to_driver(&mut drv);
        assert!(drv.frame_meta().find_by_widget_id("modal.apply").is_some());
        drv.click_widget_id("fit.tab.weight").unwrap();
        drv.click_widget_id("fit.wt.none").unwrap();
        drv.click_widget_id("modal.cancel").unwrap();
        drv.run_settled();
        assert_eq!(drv.state().app.mutation_seq(), seq_before_edit);
        assert!(matches!(
            &drv.state().app.document().result_sheet(&created.id).unwrap().analysis.kind,
            AnalysisKind::NonlinearRegression(nl) if nl.equation_id == "michaelis_menten" && nl.weighting == WeightingScheme::RelativeSquare
        ));

        let doc_edit2 = drv.state().app.document().clone();
        assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_edit2, &created.id));
        sync_app_to_driver(&mut drv);
        set_textbox(&mut drv, "fit.eq.search", "agonist_vs_response_4pl").unwrap();
        drv.click_widget_id("fit.eq.item.agonist_vs_response_4pl").unwrap();
        drv.click_widget_id("modal.ok").unwrap();
        drv.run_settled();
        assert_eq!(drv.state().app.document().result_sheets.len(), 1);
        assert!(matches!(
            &drv.state().app.document().result_sheet(&created.id).unwrap().analysis.kind,
            AnalysisKind::NonlinearRegression(nl) if nl.equation_id == "agonist_vs_response_4pl"
        ));

        let doc_dup = drv.state().app.document().clone();
        assert!(drv.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc_dup, &mm_sid));
        sync_app_to_driver(&mut drv);
        set_textbox(&mut drv, "analyze.search", "Nonlinear").unwrap();
        drv.click_widget_id("analyze.entry.fit.nonlinear").unwrap();
        drv.click_widget_id("modal.ok").unwrap();
        drv.run_settled();
        assert!(matches!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::DuplicateAnalysisPrompt { .. }));
        drv.click_widget_id("analyze_picker.dup.create_new").unwrap();
        drv.click_widget_id("modal.ok").unwrap();
        drv.run_settled();
        assert_eq!(drv.state().app.document().result_sheets.len(), 1);
        drv.click_widget_id("modal.cancel").unwrap();
        drv.run_settled();
        assert_eq!(drv.state().app.document().result_sheets.len(), 1);
    }

    fn draft_two_group_method(
        drv: &curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'_, crate::common::ShellTestState>,
    ) -> curvebook_doc::TwoGroupMethod {
        match &drv.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind {
            curvebook_doc::AnalysisKind::TwoGroupComparison(t) => t.method,
            other => panic!("expected TwoGroupComparison, got {other:?}"),
        }
    }

    fn verify_one_sample_ratio_validation_and_commit(
        drv: &mut curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'_, crate::common::ShellTestState>,
        tg_res_id: &curvebook_doc::SheetId,
    ) {
        use crate::common::set_textbox;
        use curvebook_doc::{AnalysisKind, ResultStatus, TwoGroupMethod};

        drv.click_widget_id("edit.tg.one_sample_ratio_t").unwrap();
        drv.run_settled();
        assert_eq!(draft_two_group_method(drv), TwoGroupMethod::OneSampleRatioT { hypothetical: 1.0 });
        for bad in ["0", "-2.5"] {
            set_textbox(drv, "edit.two_group.hypothetical", bad).unwrap();
            assert!(drv.frame_meta().find_by_widget_id("edit.two_group.hypothetical.error").is_some(), "expected error alert for `{bad}`");
            assert!(!drv.frame_meta().find_by_widget_id("modal.ok").unwrap().enabled, "modal.ok must disable for `{bad}`");
        }
        drv.click_widget_id("edit.two_group.hypothetical.step.dec").unwrap();
        drv.run_settled();
        assert!(drv.frame_meta().find_by_widget_id("edit.two_group.hypothetical.error").is_none());
        let TwoGroupMethod::OneSampleRatioT { hypothetical: stepped } = draft_two_group_method(drv) else {
            panic!("expected OneSampleRatioT after step");
        };
        assert!(stepped > 0.0 && stepped < 1.0);
        set_textbox(drv, "edit.two_group.hypothetical", "15").unwrap();
        assert!(drv.frame_meta().find_by_widget_id("modal.ok").unwrap().enabled);
        drv.click_widget_id("modal.ok").unwrap();
        drv.run_settled();
        let rs = drv.state().app.document().result_sheet(tg_res_id).unwrap();
        assert_eq!(rs.status, ResultStatus::UpToDate);
        assert_eq!(
            match &rs.analysis.kind {
                AnalysisKind::TwoGroupComparison(t) => t.method,
                other => panic!("unexpected kind {other:?}"),
            },
            TwoGroupMethod::OneSampleRatioT { hypothetical: 15.0 }
        );
    }

    #[test]
    fn two_group_lognormal_welch_and_one_sample_ratio_ui_round_trip() {
        use crate::common::{ShellTestState, make_shell_driver_with_state, seed_column_doc};
        use curvebook_doc::{AnalysisKind, ColumnDesignHint, ResultStatus, SheetId, TwoGroupMethod, TwoGroupSpec};
        use curvebook_engine::Session;
        use curvebook_ui_egui::UiApp;
        use curvebook_ui_egui::egui_shell::Tokens;
        use curvebook_ui_egui::interaction::ViewportMetrics;
        use serde_json::json;

        let (doc, col_id) = seed_column_doc(
            "Two-Group Lognormal UI",
            "col-ln-tg",
            "Assay",
            ColumnDesignHint::UnpairedReplicates,
            &[("Ctrl", &[10.0, 14.0, 18.0, 25.0, 32.0]), ("Drug", &[22.0, 35.0, 50.0, 75.0, 110.0])],
        )
        .unwrap();
        let mut session = Session::from_document(doc);
        let tg_val = serde_json::to_value(AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
        let _ = session.execute("analysis.run", json!({ "sheet_id": "res-tg-ln", "source_sheet_id": col_id.as_str(), "kind": tg_val })).unwrap();
        let tg_res_id = SheetId::try_new("res-tg-ln").unwrap();

        let mut app = UiApp::from_session(session);
        app.sync_views();
        let snap = app.document().clone();
        assert!(app.canvas_dialogs.open_edit_parameters(&snap, &tg_res_id));
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1280.0, 820.0, 1.0),
            tokens,
        );
        drv.click_widget_id("edit.tg.more_methods_toggle").unwrap();
        drv.click_widget_id("edit.tg.lognormal_welch").unwrap();
        drv.run_settled();
        assert_eq!(draft_two_group_method(&drv), TwoGroupMethod::LognormalWelchT);
        assert!(drv.state().app.canvas_dialogs.edit_params.welch_correction);
        assert!(!drv.frame_meta().find_by_widget_id("edit.tab.diagnostics").unwrap().enabled);

        drv.click_widget_id("edit.two_group.welch").unwrap();
        drv.run_settled();
        assert_eq!(draft_two_group_method(&drv), TwoGroupMethod::LognormalUnpairedT);
        drv.click_widget_id("edit.two_group.welch").unwrap();
        drv.run_settled();
        assert_eq!(draft_two_group_method(&drv), TwoGroupMethod::LognormalWelchT);

        drv.click_widget_id("modal.apply").unwrap();
        drv.run_settled();
        let rs = drv.state().app.document().result_sheet(&tg_res_id).unwrap();
        assert_eq!(rs.status, ResultStatus::UpToDate);
        assert!(matches!(&rs.analysis.kind, AnalysisKind::TwoGroupComparison(t) if t.method == TwoGroupMethod::LognormalWelchT));

        verify_one_sample_ratio_validation_and_commit(&mut drv, &tg_res_id);
    }

    #[test]
    fn brunner_munzel_explicit_alternative_selector_ui_and_commit() -> Result<(), Box<dyn std::error::Error>> {
        use crate::common::{ShellTestState, make_shell_driver_with_state, result_scalar, seed_column_doc};
        use curvebook_doc::analysis::AlternativeHypothesis;
        use curvebook_doc::{AnalysisKind, ColumnDesignHint, ResultStatus, SheetId, TwoGroupMethod, TwoGroupSpec};
        use curvebook_engine::Session;
        use curvebook_ui_egui::UiApp;
        use curvebook_ui_egui::egui_shell::Tokens;
        use curvebook_ui_egui::interaction::ViewportMetrics;
        use serde_json::json;

        let (doc, col_id) = seed_column_doc(
            "Brunner-Munzel Alt UI",
            "col-bm-alt",
            "Assay",
            ColumnDesignHint::UnpairedReplicates,
            &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("B", &[10.0, 11.0, 12.0, 13.0, 14.0])],
        )?;
        let mut session = Session::from_document(doc);
        let tg_val =
            serde_json::to_value(AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::BrunnerMunzel, ..Default::default() }))?;
        let _ = session.execute("analysis.run", json!({ "sheet_id": "res-bm-alt", "source_sheet_id": col_id.as_str(), "kind": tg_val }))?;
        let res_id = SheetId::try_new("res-bm-alt")?;

        let mut app = UiApp::from_session(session);
        app.sync_views();
        let snap = app.document().clone();
        assert!(app.canvas_dialogs.open_edit_parameters(&snap, &res_id));
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1280.0, 820.0, 1.0),
            tokens,
        );

        // Ambiguous generic "Two-tailed P value" checkbox is hidden for Brunner-Munzel; explicit 3-way selector is shown.
        assert!(drv.frame_meta().find_by_widget_id("edit.tg.two_tailed").is_none());
        assert!(drv.frame_meta().find_by_widget_id("edit.tg.bm_alt.two_sided").is_some());
        assert!(drv.frame_meta().find_by_widget_id("edit.tg.bm_alt.greater").is_some());
        assert!(drv.frame_meta().find_by_widget_id("edit.tg.bm_alt.less").is_some());

        drv.click_widget_id("edit.tg.bm_alt.greater")?;
        drv.click_widget_id("modal.apply")?;
        let p_greater = result_scalar(drv.state().app.document().result_sheet(&res_id).ok_or("res-bm-alt")?, "PValue")?;
        assert!(
            matches!(
                &drv.state().app.document().result_sheet(&res_id).ok_or("res-bm-alt")?.analysis.kind,
                AnalysisKind::TwoGroupComparison(tg)
                    if tg.alternative == Some(AlternativeHypothesis::Greater) && !tg.two_tailed
            ),
            "expected Greater + two_tailed=false"
        );
        assert!(p_greater < 0.05, "B > A must give small Greater P value, got {p_greater}");

        drv.click_widget_id("edit.tg.bm_alt.less")?;
        drv.click_widget_id("modal.ok")?;
        let rs_less = drv.state().app.document().result_sheet(&res_id).ok_or("res-bm-alt")?;
        assert_eq!(rs_less.status, ResultStatus::UpToDate);
        let p_less = result_scalar(rs_less, "PValue")?;
        assert!(
            matches!(
                &rs_less.analysis.kind,
                AnalysisKind::TwoGroupComparison(tg)
                    if tg.alternative == Some(AlternativeHypothesis::Less) && !tg.two_tailed
            ),
            "expected Less + two_tailed=false"
        );
        assert!(p_less > 0.95, "B > A must give large Less P value, got {p_less}");
        Ok(())
    }

    #[test]
    fn t_tests_explicit_alternative_selector_ui_and_commit() -> Result<(), Box<dyn std::error::Error>> {
        use crate::common::{ShellTestState, make_shell_driver_with_state, result_scalar, seed_column_doc};
        use curvebook_doc::analysis::AlternativeHypothesis;
        use curvebook_doc::{AnalysisKind, ColumnDesignHint, ResultStatus, SheetId, TwoGroupMethod, TwoGroupSpec};
        use curvebook_engine::Session;
        use curvebook_ui_egui::UiApp;
        use curvebook_ui_egui::egui_shell::Tokens;
        use curvebook_ui_egui::interaction::ViewportMetrics;
        use serde_json::json;

        let (doc, col_id) = seed_column_doc(
            "T-Test Alt UI",
            "col-tt-alt",
            "Assay",
            ColumnDesignHint::UnpairedReplicates,
            &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("B", &[10.0, 11.0, 12.0, 13.0, 14.0])],
        )?;
        let mut session = Session::from_document(doc);
        let tg_val =
            serde_json::to_value(AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }))?;
        let _ = session.execute("analysis.run", json!({ "sheet_id": "res-tt-alt", "source_sheet_id": col_id.as_str(), "kind": tg_val }))?;
        let res_id = SheetId::try_new("res-tt-alt")?;

        let mut app = UiApp::from_session(session);
        app.sync_views();
        let snap = app.document().clone();
        assert!(app.canvas_dialogs.open_edit_parameters(&snap, &res_id));
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1280.0, 820.0, 1.0),
            tokens,
        );

        // Unpaired t hides ambiguous checkbox and shows explicit 3-way A vs B direction selector.
        assert!(drv.frame_meta().find_by_widget_id("edit.tg.two_tailed").is_none());
        assert!(drv.frame_meta().find_by_widget_id("edit.tg.alt.two_sided").is_some());
        assert!(drv.frame_meta().find_by_widget_id("edit.tg.alt.greater").is_some());
        assert!(drv.frame_meta().find_by_widget_id("edit.tg.alt.less").is_some());

        drv.click_widget_id("edit.tg.alt.greater")?;
        drv.click_widget_id("modal.apply")?;
        let p_greater = result_scalar(drv.state().app.document().result_sheet(&res_id).ok_or("res-tt-alt")?, "PValue")?;
        assert!(
            matches!(
                &drv.state().app.document().result_sheet(&res_id).ok_or("res-tt-alt")?.analysis.kind,
                AnalysisKind::TwoGroupComparison(tg)
                    if tg.alternative == Some(AlternativeHypothesis::Greater) && !tg.two_tailed
            ),
            "expected Greater + two_tailed=false"
        );
        assert!(p_greater > 0.99, "A < B under H1: A > B must yield large P value, got {p_greater}");

        drv.click_widget_id("edit.tg.alt.less")?;
        drv.click_widget_id("modal.apply")?;
        let p_less = result_scalar(drv.state().app.document().result_sheet(&res_id).ok_or("res-tt-alt")?, "PValue")?;
        assert!(
            matches!(
                &drv.state().app.document().result_sheet(&res_id).ok_or("res-tt-alt")?.analysis.kind,
                AnalysisKind::TwoGroupComparison(tg)
                    if tg.alternative == Some(AlternativeHypothesis::Less) && !tg.two_tailed
            ),
            "expected Less + two_tailed=false"
        );
        assert!(p_less < 0.001, "A < B under H1: A < B must yield small P value, got {p_less}");

        // One-sample t also exposes explicit Greater/Less against hypothetical mean (A mean=3 > 0).
        drv.click_widget_id("edit.tg.one_sample_t")?;
        assert!(drv.frame_meta().find_by_widget_id("edit.tg.two_tailed").is_none());
        drv.click_widget_id("edit.tg.alt.greater")?;
        drv.click_widget_id("modal.apply")?;
        let p_os_greater = result_scalar(drv.state().app.document().result_sheet(&res_id).ok_or("res-tt-alt")?, "PValue")?;
        assert!(p_os_greater < 0.01, "mean=3 > 0 under H1: mean > 0 must yield small P value, got {p_os_greater}");

        drv.click_widget_id("edit.tg.alt.less")?;
        drv.click_widget_id("modal.ok")?;
        let rs_os_less = drv.state().app.document().result_sheet(&res_id).ok_or("res-tt-alt")?;
        assert_eq!(rs_os_less.status, ResultStatus::UpToDate);
        let p_os_less = result_scalar(rs_os_less, "PValue")?;
        assert!(p_os_less > 0.99, "mean=3 > 0 under H1: mean < 0 must yield large P value, got {p_os_less}");
        Ok(())
    }

    #[test]
    fn multiple_row_lognormal_and_ratio_paired_ui_round_trip() {
        use crate::common::{ShellTestState, make_shell_driver_with_state};
        use curvebook_doc::{
            AnalysisKind, GroupedTable, LognormalRowTestMode, MultipleRowTestsSpec, ResultStatus, SheetId, SubcolumnMode, TableArchetype,
        };
        use curvebook_engine::Session;
        use curvebook_ui_egui::UiApp;
        use curvebook_ui_egui::egui_shell::Tokens;
        use curvebook_ui_egui::interaction::ViewportMetrics;
        use serde_json::json;

        // Part B: Multiple Row t-Tests modal (Lognormal & RatioPaired + nonparametric mutual exclusion)
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 3).unwrap();
        let vals = [([10.0, 12.0, 14.0], [20.0, 25.0, 30.0]), ([5.0, 6.5, 8.0], [15.0, 19.0, 24.0]), ([2.0, 2.5, 3.0], [6.0, 8.0, 10.0])];
        for (r, (g0, g1)) in vals.iter().enumerate() {
            for s in 0..3 {
                grp.data_sets[0].cells[r][s] = curvebook_doc::Cell::number(g0[s]);
                grp.data_sets[1].cells[r][s] = curvebook_doc::Cell::number(g1[s]);
            }
        }
        let mut gdoc = curvebook_doc::ProjectDocument::new("Row T Lognormal").unwrap();
        gdoc.add_data_sheet(curvebook_doc::DataSheet::new("grp-rt", "Grouped", TableArchetype::Grouped(grp)).unwrap()).unwrap();
        let mut gsess = Session::from_document(gdoc);
        let rt_val = serde_json::to_value(AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())).unwrap();
        let _ = gsess.execute("analysis.run", json!({ "sheet_id": "res-rt-ln", "source_sheet_id": "grp-rt", "kind": rt_val })).unwrap();
        let rt_res_id = SheetId::try_new("res-rt-ln").unwrap();

        let mut gapp = UiApp::from_session(gsess);
        gapp.sync_views();
        let gsnap = gapp.document().clone();
        assert!(gapp.canvas_dialogs.open_edit_parameters(&gsnap, &rt_res_id));
        let gtok = Tokens::from_theme_spec(&gapp.theme, &gapp.locale);
        let mut gdrv = make_shell_driver_with_state(
            ShellTestState::new(gapp).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1280.0, 820.0, 1.0),
            gtok,
        );

        gdrv.click_widget_id("edit.row_t.lognormal.lognormal").unwrap();
        gdrv.run_settled();
        assert!(matches!(
            &gdrv.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
            AnalysisKind::MultipleRowTTests(m) if m.lognormal_mode == LognormalRowTestMode::Lognormal
        ));
        assert!(gdrv.state().views.stats_modals.last_resolved_banner.contains("Lognormal"));

        // RatioPaired automatically enables paired
        gdrv.click_widget_id("edit.row_t.lognormal.ratio_paired").unwrap();
        gdrv.run_settled();
        assert!(matches!(
            &gdrv.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
            AnalysisKind::MultipleRowTTests(m) if m.lognormal_mode == LognormalRowTestMode::RatioPaired && m.paired
        ));

        // Checking nonparametric clears lognormal_mode and disables lognormal radios
        gdrv.click_widget_id("edit.row_t.nonparam").unwrap();
        gdrv.run_settled();
        assert!(matches!(
            &gdrv.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
            AnalysisKind::MultipleRowTTests(m) if m.nonparametric && m.lognormal_mode == LognormalRowTestMode::None
        ));
        for wid in ["edit.row_t.lognormal.none", "edit.row_t.lognormal.lognormal", "edit.row_t.lognormal.ratio_paired"] {
            let n = gdrv.frame_meta().find_by_widget_id(wid).unwrap();
            assert!(!n.enabled && n.disabled_reason.is_some(), "{wid} must disable under nonparametric");
        }

        // Uncheck nonparametric, select RatioPaired, and commit
        gdrv.click_widget_id("edit.row_t.nonparam").unwrap();
        gdrv.run_settled();
        gdrv.click_widget_id("edit.row_t.lognormal.ratio_paired").unwrap();
        gdrv.run_settled();
        gdrv.click_widget_id("modal.ok").unwrap();
        gdrv.run_settled();
        let rs = gdrv.state().app.document().result_sheet(&rt_res_id).unwrap();
        assert_eq!(rs.status, ResultStatus::UpToDate);
        assert!(matches!(
            &rs.analysis.kind,
            AnalysisKind::MultipleRowTTests(m) if m.lognormal_mode == LognormalRowTestMode::RatioPaired && m.paired && !m.nonparametric
        ));
    }

    #[test]
    fn r10_39_analyze_picker_curated_lists_labels_and_search() {
        use std::collections::BTreeSet;

        use curvebook_doc::{ColumnDesignHint, DataSheet, GroupedTable, ProjectDocument, SheetId, SubcolumnMode, SurvivalTable, TableArchetype};

        use crate::helpers::{seed_column_app, seed_mv_app};

        // 1. Column table: curated list, zero category pills, t-test & one-sample search + renamed labels + expand/collapse.
        let (mut col_app, col_id) = seed_column_app(
            &[("Vehicle", &[10.0, 11.0, 12.0, 10.5]), ("Drug", &[14.0, 15.0, 14.5, 15.5]), ("High", &[19.0, 20.0, 21.0, 19.5])],
            ColumnDesignHint::UnpairedReplicates,
        );
        let __doc_snap = col_app.document().clone();
        assert!(col_app.canvas_dialogs.open_analyze_dialog(&__doc_snap, &col_id));
        let mut d_col = make_commit_driver(col_app);
        assert!(d_col.frame_meta().find_by_widget_id("analyze.cat.all").is_none());
        assert_eq!(d_col.frame_meta().find_by_widget_id("analyze.entry.stats.descriptive").map(|e| e.label.as_str()), Some("Descriptive Statistics"));
        assert_eq!(
            d_col.frame_meta().find_by_widget_id("analyze.entry.stats.two_group").map(|e| e.label.as_str()),
            Some("Two-Group and One-Sample Tests")
        );
        assert_eq!(
            d_col.frame_meta().find_by_widget_id("analyze.entry.stats.one_way_anova").map(|e| e.label.as_str()),
            Some("One-Way ANOVA and Nonparametric Alternatives")
        );
        assert!(
            d_col.frame_meta().find_by_widget_id("analyze.entry.transform.math").is_none(),
            "additional analyses hidden until search or Show all"
        );

        // Expand Show all -> additional compatible analyses appear with zero duplicate widget IDs, then collapse back.
        d_col.click_widget_id("analyze.show_all_toggle").unwrap();
        assert!(d_col.state().app.canvas_dialogs.analyze.show_all_analyses);
        let entry_ids: Vec<&str> =
            d_col.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("analyze.entry.")).map(|e| e.widget_id.as_str()).collect();
        let unique_ids: BTreeSet<&str> = entry_ids.iter().copied().collect();
        assert_eq!(entry_ids.len(), unique_ids.len(), "expanded picker must never duplicate analyze.entry.<id>");
        assert!(entry_ids.len() > 3, "expanded picker must reveal additional compatible analyses beyond curated 3");
        // Statistical analyses appear ahead of Transform & Clean (#46); verify an expanded stat entry is immediately visible.
        assert!(
            d_col.frame_meta().find_by_widget_id("analyze.entry.stats.normality").is_some()
                || d_col.frame_meta().find_by_widget_id("analyze.entry.stats.outliers").is_some(),
            "expanded picker must reveal statistical analyses ahead of Transform & Clean"
        );
        d_col.click_widget_id("analyze.show_all_toggle").unwrap();
        assert!(!d_col.state().app.canvas_dialogs.analyze.show_all_analyses);
        assert!(d_col.frame_meta().find_by_widget_id("analyze.entry.transform.math").is_none());

        // Exact search queries for t-test, t test, t tests, one-sample, one sample, ANOVA, and p-value adjustment.
        for q in ["t-test", "t test", "t tests", "one-sample", "one sample"] {
            set_textbox(&mut d_col, "analyze.search", q).unwrap();
            assert_eq!(
                d_col.frame_meta().find_by_widget_id("analyze.entry.stats.two_group").map(|e| e.label.as_str()),
                Some("Two-Group and One-Sample Tests"),
                "query `{q}` must find Two-Group and One-Sample Tests"
            );
            assert!(d_col.frame_meta().find_by_widget_id("analyze.entry.stats.normality").is_none(), "`{q}` must not match normality");
        }
        set_textbox(&mut d_col, "analyze.search", "ANOVA").unwrap();
        assert_eq!(
            d_col.frame_meta().find_by_widget_id("analyze.entry.stats.one_way_anova").map(|e| e.label.as_str()),
            Some("One-Way ANOVA and Nonparametric Alternatives")
        );
        set_textbox(&mut d_col, "analyze.search", "p-values").unwrap();
        assert_eq!(
            d_col.frame_meta().find_by_widget_id("analyze.entry.stats.pvalue_stack").map(|e| e.label.as_str()),
            Some("Multiple Testing p-Value Adjustment")
        );

        // 2. Grouped & Survival tables: verify renamed labels for row-by-row comparison & competing risks.
        let mut g_doc = ProjectDocument::new("Grouped & Survival Labels").unwrap();
        let grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3).unwrap();
        let grp_id = SheetId::new("grp-1");
        g_doc.add_data_sheet(DataSheet::new(grp_id.clone(), "Two-Factor", TableArchetype::Grouped(grp)).unwrap()).unwrap();
        let surv = SurvivalTable::new(2, 4).unwrap();
        let surv_id = SheetId::new("surv-1");
        g_doc.add_data_sheet(DataSheet::new(surv_id.clone(), "Survival Cohort", TableArchetype::Survival(surv)).unwrap()).unwrap();
        let mut gs_app = UiApp::from_session(Session::from_document(g_doc));
        gs_app.sync_views();
        let g_snap = gs_app.document().clone();
        assert!(gs_app.canvas_dialogs.open_analyze_dialog(&g_snap, &grp_id));
        let mut d_gs = make_commit_driver(gs_app);
        assert_eq!(
            d_gs.frame_meta().find_by_widget_id("analyze.entry.stats.multiple_row_t_tests").map(|e| e.label.as_str()),
            Some("Multiple Row t-Tests")
        );
        let s_snap = d_gs.state().app.document().clone();
        assert!(d_gs.state_mut().app.canvas_dialogs.open_analyze_dialog(&s_snap, &surv_id));
        sync_app_to_driver(&mut d_gs);
        assert_eq!(
            d_gs.frame_meta().find_by_widget_id("analyze.entry.stats.competing_risks").map(|e| e.label.as_str()),
            Some("Cumulative Incidence (Competing Risks)")
        );

        // 3. MultipleVariables: verify advertised `PCA` search example works on rendered controls.
        let (mut mv_app, mv_id) = seed_mv_app(4, 6);
        let __doc_snap = mv_app.document().clone();
        assert!(mv_app.canvas_dialogs.open_analyze_dialog(&__doc_snap, &mv_id));
        let mut d_mv = make_commit_driver(mv_app);
        set_textbox(&mut d_mv, "analyze.search", "PCA").unwrap();
        assert!(d_mv.frame_meta().find_by_widget_id("analyze.entry.stats.pca").is_some());
    }

    #[test]
    fn r10_39_analyze_picker_dose_scale_normality_and_duplicates() {
        use curvebook_doc::{
            AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, ProjectDocument, ResultSheet, SheetId, SubcolumnMode,
            TableArchetype, XyTable,
        };
        use curvebook_ui_egui::dialogs_canvas::{ADVERTISED_ANALYZE_SEARCH_EXAMPLES, DoseResponseXScale};

        // 1. XY table: curated short list (`Linear regression`, `Fit a dose–response curve`, `Area under the curve`),
        //    advertised `nonlinear` search, explicit Raw vs Log-transformed concentration scale + bidirectional mismatch warnings,
        //    and untouched source cell values.
        let log_xs = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0];
        let mut xy_tbl = XyTable::new(SubcolumnMode::Single, 1, log_xs.len()).unwrap();
        xy_tbl.x_title = String::from("Log[Conc]");
        xy_tbl.data_sets[0].title = String::from("Agonist");
        for (r, (&x, &y)) in log_xs.iter().zip([5.0, 12.0, 40.0, 78.0, 94.0, 98.0].iter()).enumerate() {
            xy_tbl.x_cells[r][0] = Cell::number(x);
            xy_tbl.data_sets[0].cells[r][0] = Cell::number(y);
        }
        let mut xy_doc = ProjectDocument::new("XY Curated & Scale").unwrap();
        let xy_id = SheetId::new("xy-log-1");
        xy_doc.add_data_sheet(DataSheet::new(xy_id.clone(), "Dose Curve", TableArchetype::Xy(xy_tbl)).unwrap()).unwrap();
        let mut xy_app = UiApp::from_session(Session::from_document(xy_doc));
        xy_app.sync_views();
        let __doc_snap = xy_app.document().clone();
        assert!(xy_app.canvas_dialogs.open_analyze_dialog(&__doc_snap, &xy_id));
        let mut d_xy = make_commit_driver(xy_app);
        assert_eq!(d_xy.frame_meta().find_by_widget_id("analyze.entry.fit.linear").map(|e| e.label.as_str()), Some("Linear Regression"));
        assert_eq!(
            d_xy.frame_meta().find_by_widget_id("analyze.entry.fit.nonlinear").map(|e| e.label.as_str()),
            Some("Nonlinear Regression (Curve Fit)")
        );
        assert_eq!(d_xy.frame_meta().find_by_widget_id("analyze.entry.transform.auc").map(|e| e.label.as_str()), Some("Area Under the Curve"));
        assert!(d_xy.frame_meta().find_by_widget_id("analyze.column_roles_summary").is_some());

        set_textbox(&mut d_xy, "analyze.search", "nonlinear").unwrap();
        assert!(d_xy.frame_meta().find_by_widget_id("analyze.entry.fit.nonlinear").is_some());
        assert_eq!(ADVERTISED_ANALYZE_SEARCH_EXAMPLES, &["t-test", "ANOVA", "nonlinear", "PCA"]);

        d_xy.click_widget_id("analyze.entry.fit.nonlinear").unwrap();
        assert!(d_xy.frame_meta().find_by_widget_id("analyze.dose_x_scale.raw").is_some());
        assert!(d_xy.frame_meta().find_by_widget_id("analyze.dose_x_scale.log").is_some());
        assert_eq!(d_xy.state().app.canvas_dialogs.analyze.effective_dose_response_x_scale(), DoseResponseXScale::LogTransformed);
        assert!(d_xy.frame_meta().find_by_widget_id("analyze.warning.log_x_scale").is_none());

        // Explicitly choose Raw on negative log-transformed X -> mismatch warning + switch_log button; source cells untouched.
        d_xy.click_widget_id("analyze.dose_x_scale.raw").unwrap();
        assert_eq!(d_xy.state().app.canvas_dialogs.analyze.equation_id, "agonist_vs_response_4pl");
        assert!(d_xy.frame_meta().find_by_widget_id("analyze.warning.log_x_scale").is_some());
        assert!(d_xy.frame_meta().find_by_widget_id("analyze.warning.switch_log").is_some());
        d_xy.click_widget_id("analyze.warning.switch_log").unwrap();
        assert_eq!(d_xy.state().app.canvas_dialogs.analyze.equation_id, "log_agonist_vs_response_4pl");
        assert!(d_xy.frame_meta().find_by_widget_id("analyze.warning.log_x_scale").is_none());
        if let TableArchetype::Xy(xy_after) = &d_xy.state().app.document().data_sheet(&xy_id).unwrap().archetype {
            let observed: Vec<f64> = xy_after.x_cells.iter().filter_map(|row| row[0].active_number()).collect();
            assert_eq!(observed, log_xs, "Analyze picker must never alter entered source concentration cells");
        }

        // 2. Normality settings: RowMeans labeled "Average replicates within each row".
        let mut n_doc = ProjectDocument::new("Normality RowMeans").unwrap();
        let n_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).unwrap();
        let n_col_id = SheetId::new("col-norm-lbl");
        n_doc.add_data_sheet(DataSheet::new(n_col_id.clone(), "Assay Norm", TableArchetype::Column(n_col)).unwrap()).unwrap();
        let norm_spec = DescriptiveSpec { normality_only: true, ..Default::default() };
        let norm_rs_id = SheetId::new("res-norm-lbl");
        let norm_rs =
            ResultSheet::new(AnalysisSpec::new(norm_rs_id.clone(), n_col_id.clone(), AnalysisKind::DescriptiveStats(norm_spec)).unwrap()).unwrap();
        n_doc.result_sheets.push(norm_rs);
        let mut n_app = UiApp::from_session(Session::from_document(n_doc));
        n_app.sync_views();
        let __doc_snap = n_app.document().clone();
        assert!(n_app.canvas_dialogs.open_edit_parameters(&__doc_snap, &norm_rs_id));
        let d_norm = make_commit_driver(n_app);
        assert_eq!(
            d_norm.frame_meta().find_by_widget_id("edit.desc.row_means").map(|e| e.label.as_str()),
            Some("Average replicates within each row")
        );

        // 3. Duplicate analysis modal: "Choose an existing result sheet" + sheet titles (no bare IDs) with source & order disambiguation.
        let mut dup_doc = ProjectDocument::new("Duplicate Prompt Titles").unwrap();
        let dup_col_id = SheetId::new("col-dup-src");
        let dup_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
        dup_doc.add_data_sheet(DataSheet::new(dup_col_id.clone(), "Serum Panel", TableArchetype::Column(dup_col)).unwrap()).unwrap();
        let mut r_a =
            ResultSheet::new(AnalysisSpec::new("res-internal-a", dup_col_id.clone(), AnalysisKind::OneWayAnova(Default::default())).unwrap())
                .unwrap();
        r_a.analysis.custom_title = Some(String::from("Group ANOVA"));
        let mut r_b =
            ResultSheet::new(AnalysisSpec::new("res-internal-b", dup_col_id.clone(), AnalysisKind::OneWayAnova(Default::default())).unwrap())
                .unwrap();
        r_b.analysis.custom_title = Some(String::from("Group ANOVA"));
        dup_doc.result_sheets.extend([r_a, r_b]);

        let mut dup_app = UiApp::from_session(Session::from_document(dup_doc));
        dup_app.sync_views();
        dup_app.canvas_dialogs.active_dialog = ActiveDialog::DuplicateAnalysisPrompt {
            source_sheet_id: dup_col_id,
            existing_result_ids: vec![SheetId::new("res-internal-a"), SheetId::new("res-internal-b")],
            pending_entry_id: String::from("stats.one_way_anova"),
        };
        let mut d_dup = make_commit_driver(dup_app);
        d_dup.click_widget_id("analyze_picker.dup.modify_existing").unwrap();
        let t0 = d_dup.frame_meta().find_by_widget_id("analyze_picker.dup.target.0").expect("dup target 0");
        let t1 = d_dup.frame_meta().find_by_widget_id("analyze_picker.dup.target.1").expect("dup target 1");
        assert_eq!(t0.label, "Group ANOVA \u{2014} Serum Panel (#1)");
        assert_eq!(t1.label, "Group ANOVA \u{2014} Serum Panel (#2)");
        assert!(!t0.label.contains("res-internal-a") && !t1.label.contains("res-internal-b"));
    }
}

// ===========================================================================
// One-Way ANOVA Coexistence, Predicates (R1-R9), and Lognormal Round-Trip
// ===========================================================================

fn seed_column_anova_app(equal_replicates: bool) -> Result<(UiApp, SheetId), Box<dyn std::error::Error>> {
    let low: &[f64] = if equal_replicates { &[12.8, 13.1, 12.6, 13.0] } else { &[12.8, 13.1, 12.6] };
    let (doc, sid) = seed_column_doc(
        "ANOVA Coexist",
        "col-anova-1",
        "Dose Response Column",
        ColumnDesignHint::UnpairedReplicates,
        &[("Control", &[10.1, 10.4, 9.9, 10.2]), ("Low Dose", low), ("High Dose", &[16.4, 16.9, 16.2, 16.7])],
    )?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    Ok((app, sid))
}

fn verify_anova_unequal_and_reml(metrics: ViewportMetrics) -> Result<(), Box<dyn std::error::Error>> {
    // 2. Create-mode label ("Run Analysis"), R1 unequal-N lock, method_ref/save_default, R3 control_column, R9 pvalue.digits.
    let (mut app_u, col_u) = seed_column_anova_app(false)?;
    let _ = app_u.execute_command(
        "analysis.run",
        json!({ "sheet_id": "res-unequal", "source_sheet_id": col_u.as_str(), "kind": "one_way_anova", "multiplicity": "tukey" }),
    )?;
    let rs_u = SheetId::try_new("res-unequal")?;
    let doc_u = app_u.document().clone();
    assert!(app_u.canvas_dialogs.open_edit_parameters(&doc_u, &rs_u));
    app_u.sync_views();

    let mut create_app = app_u.clone();
    create_app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::try_new("unsaved-draft")? };
    let (mut c_state, c_ctx, mut c_meta, mut c_intents, tokens) =
        (AnovaModalEguiState::default(), egui::Context::default(), FrameInspectMeta::default(), PendingUiIntents::new(), Tokens::default());
    let mut out = c_ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 640.0))), ..Default::default() },
        |ui| {
            c_meta.begin_pass(ui.ctx());
            let _ = render_one_way_anova_modal(ui.ctx(), &create_app, &mut c_state, &tokens, &mut c_meta, &mut c_intents);
        },
    );
    out.textures_delta.clear();
    assert_eq!(c_meta.find_by_widget_id("modal.ok").ok_or("missing create ok")?.label, "Run Analysis");

    let mut u_drv = make_shell_driver(app_u, metrics);
    assert!(!u_drv.frame_meta().find_by_widget_id("edit.paired_or_matched").ok_or("missing paired")?.enabled);
    assert!(!u_drv.frame_meta().find_by_widget_id("edit.tab.repeated_measures").ok_or("missing rm")?.enabled);
    u_drv.hover_widget_id("edit.tab.repeated_measures")?;
    assert!(u_drv.visible_tooltip_texts().iter().any(|t| t.contains("Paired") || t.contains("Repeated")));
    u_drv.click_widget_id("dialog.button.method_ref")?;
    assert!(u_drv.state().views.anova_modal.show_method_reference);
    u_drv.click_widget_id("dialog.button.method_ref")?;
    assert!(!u_drv.state().views.anova_modal.show_method_reference);
    assert!(u_drv.frame_meta().find_by_widget_id("dialog.button.save_default").is_none());

    u_drv.click_widget_id("edit.tab.multiple_comparisons")?;
    assert_eq!(u_drv.state().views.anova_modal.active_tab, AnovaModalTab::MultipleComparisons);
    assert!(!u_drv.frame_meta().find_by_widget_id("edit.control_column").ok_or("missing ctrl")?.enabled);
    u_drv.hover_widget_id("edit.control_column")?;
    assert!(u_drv.visible_tooltip_texts().iter().any(|t| t.contains("control") || t.contains("Dunnett")));
    u_drv.click_widget_id("edit.compare_against_control")?;
    assert!(u_drv.frame_meta().find_by_widget_id("edit.control_column").ok_or("missing ctrl")?.enabled);

    u_drv.click_widget_id("edit.tab.options")?;
    assert!(!u_drv.frame_meta().find_by_widget_id("edit.pvalue.digits.val").ok_or("missing digits")?.enabled);
    u_drv.hover_widget_id("edit.pvalue.digits.inc")?;
    assert!(u_drv.visible_tooltip_texts().iter().any(|t| t.contains("Custom")));
    u_drv.click_widget_id("edit.pval.custom")?;
    assert!(u_drv.frame_meta().find_by_widget_id("edit.pvalue.digits.val").ok_or("missing digits")?.enabled);

    // 3. Equal-N REML disables classical sphericity (R1b).
    let (mut app_eq, col_eq) = seed_column_anova_app(true)?;
    let _ = app_eq.execute_command(
        "analysis.run",
        json!({ "sheet_id": "res-eq", "source_sheet_id": col_eq.as_str(), "kind": "one_way_anova", "multiplicity": "tukey" }),
    )?;
    let rs_eq = SheetId::try_new("res-eq")?;
    let doc_eq = app_eq.document().clone();
    assert!(app_eq.canvas_dialogs.open_edit_parameters(&doc_eq, &rs_eq));
    let mut eq_drv = make_shell_driver(app_eq, metrics);
    eq_drv.click_widget_id("edit.paired_or_matched")?;
    assert!(eq_drv.state().app.canvas_dialogs.edit_params.paired_or_matched);
    assert!(eq_drv.frame_meta().find_by_widget_id("edit.tab.repeated_measures").ok_or("missing unlocked RM tab")?.enabled);
    eq_drv.click_widget_id("edit.tab.repeated_measures")?;
    assert_eq!(eq_drv.state().views.anova_modal.active_tab, AnovaModalTab::AssumptionsAndTest);
    eq_drv.click_widget_id("edit.rm.mixed_effects_reml")?;
    assert!(resolve_one_way_anova_banner(&eq_drv.state().app).contains("Mixed-effects REML"));
    assert!(!eq_drv.frame_meta().find_by_widget_id("edit.sphericity.geisser_greenhouse").ok_or("missing sph")?.enabled);
    Ok(())
}

#[test]
fn egui_cmd_t_opens_anova_modal_and_predicates_r1_to_r9_behave_cleanly() -> Result<(), Box<dyn std::error::Error>> {
    let metrics = ViewportMetrics::new(1024.0, 640.0, 1.0);

    // 1. Cmd+Shift+P over ResultSheet: "OK" label (edit mode), backdrop capture, Kruskal-Wallis + R2 disabled Tukey tooltip + commit.
    let (mut app, col_id) = seed_column_anova_app(true)?;
    let _ = app.execute_command(
        "analysis.run",
        json!({ "sheet_id": "res-anova-a", "source_sheet_id": col_id.as_str(), "kind": "one_way_anova", "multiplicity": "tukey" }),
    )?;
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": "res-anova-a" }));
    app.sync_views();
    let mut driver = make_shell_driver(app, metrics);

    driver.press_key("R", KeyModifiers { meta: true, shift: true, ..Default::default() })?;
    let da = HybridCoexistenceArbiter::evaluate(&driver.state().app, false);
    assert_eq!((da.modal_surface, da.modal_backdrop_active), (HybridModalSurface::EguiOneWayAnova, true));
    let dlg = driver.state_mut().app.inspect_egui_shell_snapshot(metrics, Some("dialog"), true).dialog.ok_or("missing dialog")?;
    assert_eq!(dlg.buttons.iter().find(|b| b.widget_id == "modal.ok").ok_or("missing ok")?.label, "OK");

    let outside = egui::pos2(6.0, 120.0);
    driver.state_mut().outside_click_captured = false;
    driver.state_mut().outside_wheel_captured = false;
    driver.wheel_at(outside, egui::vec2(0.0, -180.0))?;
    driver.click_at(outside)?;
    assert!(driver.state().outside_click_captured && driver.state().outside_wheel_captured);

    assert!(resolve_one_way_anova_banner(&driver.state().app).contains("Welch's ANOVA"));
    driver.click_widget_id("edit.assume_gaussian")?;
    assert!(resolve_one_way_anova_banner(&driver.state().app).contains("Kruskal\u{2013}Wallis"));
    assert!(!driver.frame_meta().find_by_widget_id("edit.post_hoc.tukey").ok_or("missing tukey")?.enabled);
    driver.hover_widget_id("edit.post_hoc.tukey")?;
    assert!(driver.visible_tooltip_texts().iter().any(|t| t.to_ascii_lowercase().contains("nonparametric") || t.contains("Dunn")));
    driver.click_widget_id("modal.ok")?;
    let rs = driver.state().app.document().result_sheet(&SheetId::try_new("res-anova-a")?).ok_or("missing rs")?;
    assert!(format!("{:?}", rs.analysis.kind).contains("KruskalWallis"));

    verify_anova_unequal_and_reml(metrics)
}

#[test]
fn all_beta_locales_and_hybrid_screenshots_pass_at_640x420_and_1440x600() -> Result<(), Box<dyn std::error::Error>> {
    let (mut base_app, col_id) = seed_column_anova_app(true)?;
    let _ = base_app.execute_command(
        "analysis.run",
        json!({ "sheet_id": "res-locales", "source_sheet_id": col_id.as_str(), "kind": "one_way_anova", "multiplicity": "tukey" }),
    )?;
    let rs_id = SheetId::try_new("res-locales")?;

    assert_eq!(BETA_LOCALE_CODES.len(), 15);
    for locale in BETA_LOCALE_CODES {
        for [w_pt, h_pt] in [[640.0_f64, 420.0], [1440.0, 600.0]] {
            let mut app = base_app.clone();
            assert_eq!(app.set_locale(locale), locale);
            let doc_loc = app.document().clone();
            assert!(app.canvas_dialogs.open_edit_parameters(&doc_loc, &rs_id));
            app.sync_views();
            let mut driver = make_shell_driver(app, ViewportMetrics::new(w_pt, h_pt, 1.0));
            assert_clean_parity(&driver, &format!("OneWayANOVA `{locale}` @ {w_pt}x{h_pt}"))?;

            let outside = egui::pos2(4.0, (h_pt as f32) * 0.5);
            driver.wheel_at(outside, egui::vec2(0.0, -90.0))?;
            driver.click_at(outside)?;
            assert!(driver.state().outside_click_captured, "locale `{locale}` @ {w_pt}x{h_pt} failed outside click capture");
            assert!(driver.state().outside_wheel_captured, "locale `{locale}` @ {w_pt}x{h_pt} failed outside wheel capture");
        }
    }

    for (w_px, h_px) in [(640_u32, 420_u32), (1440_u32, 600_u32)] {
        let (mut app_b, _) = seed_column_anova_app(true)?;
        let doc_b = app_b.document().clone();
        assert!(app_b.canvas_dialogs.open_analyze_dialog(&doc_b, &col_id));
        app_b.set_theme_mode(UiThemeMode::Dark);
        let (png_b, bw, bh) = app_b
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: w_px, height_px: h_px, dpi: 96 }, ScreenshotRegionTarget::FullWindow)?;
        assert_eq!((bw, bh, png_dimensions(&png_b)), (w_px, h_px, Some((w_px, h_px))));

        let mut app_a = base_app.clone();
        let _ = app_a.execute_command("sheet.select", json!({ "sheet_id": rs_id.as_str() }));
        let doc_a = app_a.document().clone();
        assert!(app_a.canvas_dialogs.open_edit_parameters(&doc_a, &rs_id));
        app_a.set_theme_mode(UiThemeMode::Light);
        let (png_a, aw, ah) = app_a
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: w_px, height_px: h_px, dpi: 96 }, ScreenshotRegionTarget::FullWindow)?;
        assert_eq!((aw, ah, png_dimensions(&png_a)), (w_px, h_px, Some((w_px, h_px))));
        assert_ne!(png_a, png_b);
    }

    let mut app_ak = base_app;
    let doc_ak = app_ak.document().clone();
    assert!(app_ak.canvas_dialogs.open_edit_parameters(&doc_ak, &rs_id));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (mut views, mut meta, mut intents) = (EguiShellViewState::default(), FrameInspectMeta::default(), PendingUiIntents::new());
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 420.0))), ..Default::default() },
        |ui| {
            let _ = render_egui_shell_frame(ui, &app_ak, &mut views, &mut meta, &mut intents);
        },
    );
    out.textures_delta.clear();
    check_accesskit_scrollbar_non_overlap(out.platform_output.accesskit_update.as_ref().ok_or("expected AccessKit TreeUpdate")?)?;
    Ok(())
}

fn draft_one_way_method(
    driver: &curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'_, crate::common::ShellTestState>,
) -> Result<curvebook_doc::OneWayMethod, Box<dyn std::error::Error>> {
    match &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().ok_or("draft")?.kind {
        curvebook_doc::AnalysisKind::OneWayAnova(a) => Ok(a.method),
        other => Err(format!("expected OneWayAnova, got {other:?}").into()),
    }
}

#[test]
fn one_way_anova_lognormal_toggle_ordinary_welch_rm_and_reml_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{AnalysisKind, MultiplicityMethod, OneWayMethod, ResultStatus};

    let (mut app, col_id) = seed_column_anova_app(true)?;
    let _ = app.execute_command(
        "analysis.run",
        json!({ "sheet_id": "res-anova-ln", "source_sheet_id": col_id.as_str(), "kind": "ordinary_one_way_anova", "multiplicity": "tukey" }),
    )?;
    let rs_id = SheetId::try_new("res-anova-ln")?;
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc_snap, &rs_id));
    app.sync_views();

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    assert!(driver.frame_meta().find_by_widget_id("edit.anova.lognormal").ok_or("missing edit.anova.lognormal")?.enabled);

    driver.click_widget_id("edit.anova.lognormal")?;
    assert_eq!(draft_one_way_method(&driver)?, OneWayMethod::LognormalOrdinary);
    assert!(resolve_one_way_anova_banner(&driver.state().app).contains("Lognormal ordinary one-way ANOVA"));

    driver.click_widget_id("edit.anova.welch")?;
    assert_eq!(draft_one_way_method(&driver)?, OneWayMethod::LognormalWelch);
    assert!(resolve_one_way_anova_banner(&driver.state().app).contains("Lognormal Welch's ANOVA"));

    driver.click_widget_id("edit.anova.rm")?;
    assert_eq!(draft_one_way_method(&driver)?, OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: true });

    driver.click_widget_id("edit.tab.repeated_measures")?;
    driver.click_widget_id("edit.sphericity.geisser_greenhouse")?;
    assert_eq!(draft_one_way_method(&driver)?, OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false });
    driver.click_widget_id("edit.rm.mixed_effects_reml")?;
    assert!(resolve_one_way_anova_banner(&driver.state().app).contains("Lognormal mixed-effects REML"));
    if let AnalysisKind::OneWayAnova(a) = &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().ok_or("draft")?.kind {
        assert!(a.mixed_effects_reml && a.multiplicity.method == MultiplicityMethod::Bonferroni);
    }

    driver.click_widget_id("edit.tab.experimental_design")?;
    driver.click_widget_id("edit.assume_gaussian")?;
    assert_eq!(draft_one_way_method(&driver)?, OneWayMethod::Friedman);
    let ln_disabled = driver.frame_meta().find_by_widget_id("edit.anova.lognormal").ok_or("missing edit.anova.lognormal")?;
    assert!(!ln_disabled.enabled && ln_disabled.disabled_reason.is_some());

    driver.click_widget_id("edit.assume_gaussian")?;
    assert_eq!(draft_one_way_method(&driver)?, OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false });

    driver.click_widget_id("edit.anova.ordinary")?;
    driver.click_widget_id("modal.ok")?;
    let rs = driver.state().app.document().result_sheet(&rs_id).ok_or("missing committed result sheet")?;
    assert_eq!(rs.status, ResultStatus::UpToDate);
    assert!(matches!(&rs.analysis.kind, AnalysisKind::OneWayAnova(a) if a.method == OneWayMethod::LognormalOrdinary));
    assert!(!rs.tabs.is_empty());
    Ok(())
}

// ===========================================================================
// Scientific Transform, Factorial Formula Bar, and Fit Bounds Modals
// ===========================================================================

fn build_pharma_xy_driver() -> curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'static, crate::common::ShellTestState> {
    ShellFixture::new("Wave B Pharmacology")
        .with_xy("xy-pharma", "Pharma XY", "Conc (uM)", &[0.01, 0.1, 1.0, 10.0], &[("Response", &[10.0, 35.0, 75.0, 98.0])])
        .with_active_sheet("xy-pharma")
        .into_default_driver()
}

#[test]
fn b1_r15_gui_09_standalone_pharmacology_transform_y_none_does_not_apply_log10() -> Result<(), String> {
    let mut driver = build_pharma_xy_driver();
    open_transform_modal(&mut driver, "xy-pharma", TransformModalKind::TransformValues)?;

    driver.click_widget_id("edit.transform.mode.pharmacology")?;
    driver.click_widget_id("edit.transform.y_transform.none")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("edit.transform.y_transform.none").ok_or("missing none")?.value, Some(json!("true")));
    assert_eq!(driver.frame_meta().find_by_widget_id("edit.transform.y_transform.log10").ok_or("missing log10")?.value, Some(json!("false")));
    assert!(driver.frame_meta().find_by_widget_id("edit.transform.zero_conc_sub").is_none());
    assert!(driver.frame_meta().find_by_widget_id("edit.transform.create_graph").is_none());

    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().last_intent_error.is_none());
    let rs = driver
        .state()
        .app
        .document()
        .result_sheets
        .iter()
        .find(|rs| matches!(rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::Math { .. })))
        .ok_or("missing Transform ResultSheet")?;
    let AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, .. }) = &rs.analysis.kind else {
        return Err(String::from("expected Math transform spec"));
    };
    assert_eq!(*x_transform, Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-6 }));
    assert_eq!(*y_transform, None);
    let transformed = rs.analyzable_data.as_ref().ok_or("missing analyzable_data")?;
    let TableArchetype::Xy(xy) = &transformed.archetype else { return Err(String::from("expected XY")) };
    assert!((xy.raw_x_value_at(2).unwrap() - 6.0).abs() < 1e-9);
    for (r, expected_y) in [10.0, 35.0, 75.0, 98.0].into_iter().enumerate() {
        assert!((transformed.cell(CellCoord::new(r, 0, 0)).unwrap().active_number().unwrap() - expected_y).abs() < 1e-9);
    }
    Ok(())
}

#[test]
fn b1_r15_gui_10_constant_k_validation_and_commit_time_linear_scale_in_both_modes() -> Result<(), String> {
    let mut driver = build_pharma_xy_driver();
    open_transform_modal(&mut driver, "xy-pharma", TransformModalKind::TransformValues)?;

    driver.click_widget_id("edit.transform.y_transform.divide_k")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("edit.transform.y_transform.divide_k").ok_or("missing div")?.value, Some(json!("true")));
    assert_eq!(driver.frame_meta().find_by_widget_id("edit.transform.y_transform.log10").ok_or("missing log10")?.value, Some(json!("false")));

    set_textbox(&mut driver, "edit.transform.constant_k", "0")?;
    assert!(driver.state().views.transform_modals.validation_error.is_some());
    let ok_node = driver.frame_meta().find_by_widget_id("modal.ok").ok_or("missing modal.ok")?.clone();
    assert!(!ok_node.enabled && driver.click_widget_id("modal.ok").is_err());
    driver.click_at(ok_node.clipped_rect.center())?;
    assert_eq!(driver.state().views.transform_modals.open_kind, Some(TransformModalKind::TransformValues));
    assert!(driver.state().app.document().result_sheets.is_empty());

    driver.click_widget_id("edit.transform.y_transform.multiply_k")?;
    set_textbox(&mut driver, "edit.transform.constant_k", "2")?;
    assert!(driver.state().views.transform_modals.validation_error.is_none());
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().last_intent_error.is_none());

    let rs_id = driver
        .state()
        .app
        .document()
        .result_sheets
        .iter()
        .find(|rs| matches!(rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::Math { .. })))
        .map(|rs| rs.id.clone())
        .ok_or("missing Transform ResultSheet")?;
    let assert_slope = |app: &curvebook_ui_egui::UiApp, slope: f64, y0: f64| {
        let rs = app.document().result_sheet(&rs_id).unwrap();
        assert!(
            matches!(&rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::Math { y_transform: Some(MathTransformPreset::LinearScale { slope: s, intercept: 0.0 }), .. }) if (*s - slope).abs() < 1e-12)
        );
        assert!((rs.analyzable_data.as_ref().unwrap().cell(CellCoord::new(0, 0, 0)).unwrap().active_number().unwrap() - y0).abs() < 1e-9);
    };
    assert_slope(&driver.state().app, 2.0, 20.0);

    let _ = driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": rs_id.as_str() })).map_err(|e| e.to_string())?;
    driver.run_settled();
    driver.state_mut().intents.push_ui("ui.editParams.open", json!({}));
    commit_shell_intents(&mut driver)?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));

    driver.click_widget_id("edit.transform.y_transform.multiply_k")?;
    set_textbox(&mut driver, "edit.transform.constant_k", "3")?;
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().last_intent_error.is_none());
    assert_slope(&driver.state().app, 3.0, 30.0);

    driver.state_mut().intents.push_ui("ui.editParams.open", json!({}));
    commit_shell_intents(&mut driver)?;
    driver.click_widget_id("edit.transform.y_transform.divide_k")?;
    set_textbox(&mut driver, "edit.transform.constant_k", "0")?;
    assert!(driver.state().views.transform_modals.validation_error.is_some());
    assert!(driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|n| !n.enabled));
    driver.click_widget_id("modal.cancel")?;
    Ok(())
}

#[test]
fn b2_r15_gui_03_factorial_anova_rendered_formula_bar_includes_all_k_subsets() -> Result<(), String> {
    let mut doc = ProjectDocument::new("Wave B Factorial").unwrap();
    let mut mv = MultipleVariablesTable::new(5, 4).unwrap();
    for (i, (t, r)) in [
        ("Response", VariableRole::Continuous),
        ("FactorA", VariableRole::Categorical),
        ("FactorB", VariableRole::Categorical),
        ("FactorC", VariableRole::Categorical),
        ("FactorD", VariableRole::Categorical),
    ]
    .into_iter()
    .enumerate()
    {
        mv.variables[i].title = t.to_owned();
        mv.variables[i].role = r;
    }
    let mv_id = SheetId::try_new("mv-fac").unwrap();
    doc.data_sheets.push(DataSheet::new(mv_id.clone(), "MV Factorial", TableArchetype::MultipleVariables(mv)).unwrap());
    let fac = FactorialAnovaSpec { response_column: Some(0), multifactor_columns: vec![1, 2, 3], max_interaction_order: 2, ..Default::default() };
    let mut spec = AnalysisSpec::new("Factorial ANOVA", mv_id, AnalysisKind::FactorialAnova(fac)).unwrap();
    spec.id = SheetId::try_new("res-fac").unwrap();
    doc.result_sheets.push(ResultSheet::new(spec).unwrap());
    doc.active_sheet_id = Some(SheetId::from("mv-fac"));

    let mut driver = make_doc_driver(doc, 1280.0, 800.0);
    let snap = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&snap, &SheetId::from("res-fac")));
    driver.run_settled();

    assert_eq!(
        driver.frame_meta().find_by_widget_id("edit.formula_bar").ok_or("missing formula")?.label,
        "Response ~ FactorA + FactorB + FactorC + FactorA:FactorB + FactorA:FactorC + FactorB:FactorC"
    );
    driver.click_widget_id("edit.tab.experimental_design")?;
    driver.click_widget_id("edit.fac.col.4")?;
    assert_eq!(
        driver.frame_meta().find_by_widget_id("edit.formula_bar").ok_or("missing formula")?.label,
        "Response ~ FactorA + FactorB + FactorC + FactorD + FactorA:FactorB + FactorA:FactorC + FactorA:FactorD + FactorB:FactorC + FactorB:FactorD + FactorC:FactorD"
    );
    driver.click_widget_id("edit.fac.order.3")?;
    let f3 = &driver.frame_meta().find_by_widget_id("edit.formula_bar").ok_or("missing formula")?.label;
    for term in ["FactorA:FactorB:FactorC", "FactorA:FactorB:FactorD", "FactorA:FactorC:FactorD", "FactorB:FactorC:FactorD"] {
        assert!(f3.contains(term), "missing `{term}` in `{f3}`");
    }
    driver.click_widget_id("modal.cancel")?;
    Ok(())
}

#[test]
fn b3_r15_gui_16_17_fit_modal_x_domain_seed_initial_scientific_and_bounds_persist() -> Result<(), String> {
    let (mut doc, xy_id) = seed_xy_doc(
        "Wave B Dose Response",
        "xy-dose",
        "Dose Response",
        "Log[Agonist] (M)",
        &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0],
        &[("Receptor", &[12.0, 22.0, 51.0, 82.0, 96.0, 99.0])],
    )?;
    let fit_id = SheetId::try_new("res-nlf").unwrap();
    let mut spec =
        AnalysisSpec::new("4PL Fit", xy_id, AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))
            .unwrap();
    spec.id = fit_id.clone();
    doc.result_sheets.push(ResultSheet::new(spec).unwrap());

    let mut driver = make_doc_driver(doc, 1280.0, 800.0);
    let snap = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&snap, &fit_id));
    driver.run_settled();

    driver.click_widget_id("fit.tab.weights_range")?;
    driver.click_widget_id("fit.wr.x_range_enable")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("fit.wr.x_min").ok_or("missing x_min")?.value, Some(json!("-9")));
    assert_eq!(driver.frame_meta().find_by_widget_id("fit.wr.x_max").ok_or("missing x_max")?.value, Some(json!("-4")));

    set_textbox(&mut driver, "fit.wr.x_min", "-3")?;
    assert!(driver.frame_meta().find_by_widget_id("fit.alert.0").ok_or("missing alert")?.label.contains("X min"));
    assert!(!driver.frame_meta().find_by_widget_id("modal.ok").ok_or("missing ok")?.enabled);
    set_textbox(&mut driver, "fit.wr.x_min", "-8.5")?;
    set_textbox(&mut driver, "fit.wr.x_max", "-4.5")?;
    assert!(driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|n| n.enabled));

    driver.click_widget_id("fit.tab.initial_values")?;
    assert!(driver.frame_meta().find_by_widget_id("fit.init.auto.LogEC50").ok_or("missing auto")?.label.starts_with("Auto (-"));
    set_textbox(&mut driver, "fit.init.input.HillSlope", "1e-7")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("fit.init.input.HillSlope").ok_or("missing init")?.value, Some(json!("1e-7")));
    assert_eq!(driver.frame_meta().find_by_widget_id("fit.init.val.HillSlope.val").ok_or("missing step")?.value, Some(json!("1e-7")));

    driver.click_widget_id("fit.tab.constraints")?;
    set_textbox(&mut driver, "fit.con.lower.Bottom", "0.5")?;
    set_textbox(&mut driver, "fit.con.upper.Bottom", "25")?;
    set_textbox(&mut driver, "fit.con.lower.Bottom", "30")?;
    assert!(driver.frame_meta().find_by_widget_id("fit.alert.0").ok_or("missing con alert")?.label.contains("Constraint conflict"));
    assert!(driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|n| !n.enabled));
    set_textbox(&mut driver, "fit.con.lower.Bottom", "0.5")?;
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().last_intent_error.is_none());

    let rs = driver.state().app.document().result_sheet(&fit_id).ok_or("missing fit rs")?;
    let AnalysisKind::NonlinearRegression(nl) = &rs.analysis.kind else { return Err(String::from("expected NonlinearRegression")) };
    assert_eq!(nl.x_range_filter, Some((Some(-8.5), Some(-4.5))));
    let hill = nl.parameter_rules.iter().find(|r| r.name == "HillSlope").ok_or("missing HillSlope")?;
    let bottom = nl.parameter_rules.iter().find(|r| r.name == "Bottom").ok_or("missing Bottom")?;
    assert!(hill.initial_override.is_some_and(|v| (v - 1e-7).abs() < 1e-18));
    assert_eq!((bottom.lower_bound, bottom.upper_bound), (Some(0.5), Some(25.0)));
    Ok(())
}

// ===========================================================================
// Linear Standard Addition, Deming Model II, and Simple Logistic Modals
// ===========================================================================

fn scalar_val(rs: &curvebook_doc::ResultSheet, key: &str) -> f64 {
    rs.scalars.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("missing scalar `{key}`")).value
}

fn open_edit_modal(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, res_id: &SheetId) {
    let doc = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc, res_id));
    driver.run_settled();
}

fn seed_analysis_edit_modal(doc: ProjectDocument, source_id: &str, res_id: &str, kind: AnalysisKind) -> (UiApp, SheetId) {
    let mut session = Session::from_document(doc);
    let kind_val = serde_json::to_value(kind).unwrap();
    let _ = session.execute("analysis.run", json!({ "sheet_id": res_id, "source_sheet_id": source_id, "kind": kind_val })).unwrap();
    let rsid = SheetId::try_new(res_id).unwrap();
    let mut app = UiApp::from_session(session);
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&snap, &rsid));
    (app, rsid)
}

#[test]
fn r18_1_all_new_fit_modal_keys_localized_across_all_locales() {
    const KEYS: &[&str] = &[
        "fit.conv.default",
        "fit.conv.medium",
        "fit.conv.quick",
        "fit.conv.strict",
        "fit.conv.title",
        "fit.outlier.cleaned_tab",
        "fit.outlier.count_only",
        "fit.outlier.eliminate",
        "fit.outlier.none",
        "fit.outlier.title",
        "fit.rep.individual",
        "fit.rep.row_means",
        "fit.rep.title",
        "fit.wt.src.observed",
        "fit.wt.src.predicted",
        "fit.wt.src.title",
    ];
    assert_eq!(LOCALES.len(), 17);
    for locale in LOCALES {
        for key in KEYS {
            let val = tr(locale, key);
            assert!(!val.is_empty() && val != *key, "missing translation for key `{key}` in locale `{locale}`");
        }
    }
}

#[test]
fn r18_5_standard_addition_fixed_point_and_deming_error_modal_flow() {
    let (doc, _) = seed_xy_doc(
        "R18.5 Linear Test",
        "xy-sa",
        "Standard Addition",
        "X",
        &[0.0, 5.0, 10.0, 15.0, 20.0, 25.0],
        &[("Assay", &[0.182, 0.348, 0.505, 0.678, 0.835, 1.008])],
    )
    .unwrap();
    let (app, res_id) = seed_analysis_edit_modal(doc, "xy-sa", "res-lin", AnalysisKind::LinearRegression(LinearRegressionSpec::default()));
    let mut driver = make_default_driver(app);

    // 1. Standard Addition + Extend Line to X-intercept.
    driver.click_widget_id("edit.lin.standard_addition").unwrap();
    driver.click_widget_id("edit.lin.extend_x_int").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    {
        let rs = driver.state().app.document().result_sheet(&res_id).unwrap();
        let AnalysisKind::LinearRegression(lin) = &rs.analysis.kind else {
            panic!("expected LinearRegression");
        };
        assert!(lin.standard_addition && lin.extend_line_to_x_intercept);
        let conc = scalar_val(rs, "StandardAdditionConcentration");
        assert!((conc - 5.493_869_997_686_791).abs() < 1e-9);
        assert!((rs.fitted_curves[0].points[0].x - (-conc)).abs() < 1e-9);
    }

    // 2. Fixed point (2.0, 0.25).
    open_edit_modal(&mut driver, &res_id);
    driver.click_widget_id("edit.lin.fixed_point").unwrap();
    set_textbox(&mut driver, "edit.lin.fixed_point_x0", "2.0").unwrap();
    set_textbox(&mut driver, "edit.lin.fixed_point_y0", "0.25").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    {
        let rs = driver.state().app.document().result_sheet(&res_id).unwrap();
        let AnalysisKind::LinearRegression(lin) = &rs.analysis.kind else {
            panic!("expected LinearRegression");
        };
        assert_eq!(lin.fixed_point, Some((2.0, 0.25)));
        let slope = scalar_val(rs, "Slope");
        let intercept = scalar_val(rs, "YIntercept");
        assert!((intercept + slope * 2.0 - 0.25).abs() < 1e-12);
    }

    // 3. Deming Model II: OLS-only controls disabled, Known SDs (1.5, 0.75).
    open_edit_modal(&mut driver, &res_id);
    driver.click_widget_id("edit.lin.deming").unwrap();
    for wid in ["edit.lin.origin", "edit.lin.fixed_point", "edit.lin.standard_addition"] {
        assert!(!driver.frame_meta().find_by_widget_id(wid).unwrap().enabled, "{wid} must disable under Deming");
    }
    driver.click_widget_id("edit.lin.deming.sds").unwrap();
    set_textbox(&mut driver, "edit.lin.deming.sd_x", "1.5").unwrap();
    set_textbox(&mut driver, "edit.lin.deming.sd_y", "0.75").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    {
        let rs = driver.state().app.document().result_sheet(&res_id).unwrap();
        assert!(matches!(
            &rs.analysis.kind,
            AnalysisKind::LinearRegression(lin)
                if lin.deming_model_ii && lin.deming_error == DemingErrorSpec::StandardDeviations { sd_x: 1.5, sd_y: 0.75 }
        ));
    }

    // 4. Deming VarianceRatio (lambda = 0.25).
    open_edit_modal(&mut driver, &res_id);
    driver.click_widget_id("edit.lin.deming.ratio").unwrap();
    set_textbox(&mut driver, "edit.lin.deming.lambda", "0.25").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    let rs = driver.state().app.document().result_sheet(&res_id).unwrap();
    assert!(matches!(&rs.analysis.kind, AnalysisKind::LinearRegression(lin) if lin.deming_error == DemingErrorSpec::VarianceRatio { lambda: 0.25 }));
}

#[test]
fn r18_6_simple_logistic_catalog_and_parameter_modal_flow() {
    assert!(ANALYSIS_CATALOG.iter().any(|item| item.id == "stats.simple_logistic"));

    let pts = [
        (0.5, Some(0.0)),
        (1.0, Some(0.0)),
        (1.5, Some(0.0)),
        (2.0, Some(1.0)),
        (2.5, Some(0.0)),
        (3.0, Some(1.0)),
        (3.5, Some(0.0)),
        (4.0, Some(1.0)),
        (4.5, Some(1.0)),
        (5.0, Some(1.0)),
        (5.5, Some(1.0)),
        (6.0, Some(1.0)),
        (3.2, None),
    ];
    let mut table = XyTable::new(SubcolumnMode::Single, 1, pts.len()).unwrap();
    table.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in pts.into_iter().enumerate() {
        table.x_cells[r][0] = Cell::number(x);
        table.data_sets[0].cells[r][0] = y.map_or_else(Cell::empty, Cell::number);
    }
    let xy_id = SheetId::try_new("xy-log").unwrap();
    let mut doc = ProjectDocument::new("R18.6 Simple Logistic Test").unwrap();
    doc.data_sheets.push(DataSheet::new(xy_id.clone(), "Binary Assay", TableArchetype::Xy(table)).unwrap());
    doc.active_sheet_id = Some(xy_id);

    let (app, res_id) = seed_analysis_edit_modal(doc, "xy-log", "res-sl", AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default()));
    let mut driver = make_default_driver(app);

    driver.click_widget_id("edit.sl.row_class").unwrap();
    set_textbox(&mut driver, "edit.sl.cutoff", "0.65").unwrap();
    driver.click_widget_id("edit.sl.plot_x_min_toggle").unwrap();
    set_textbox(&mut driver, "edit.sl.plot_x_min", "0.0").unwrap();
    driver.click_widget_id("edit.sl.plot_x_max_toggle").unwrap();
    set_textbox(&mut driver, "edit.sl.plot_x_max", "7.0").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();

    let rs = driver.state().app.document().result_sheet(&res_id).unwrap();
    let AnalysisKind::SimpleLogisticRegression(sl) = &rs.analysis.kind else {
        panic!("expected SimpleLogisticRegression");
    };
    assert!(!sl.emit_row_classification && (sl.classification_cutoff - 0.65).abs() < 1e-12);
    assert_eq!((sl.plot_x_min, sl.plot_x_max), (Some(0.0), Some(7.0)));
    assert_eq!(rs.tabs.len(), 3);
    assert!(rs.tabs.iter().all(|t| t.title != "Row Classification"));
    assert!((rs.fitted_curves[0].points.first().unwrap().x - 0.0).abs() < 1e-12);
    assert!((rs.fitted_curves[0].points.last().unwrap().x - 7.0).abs() < 1e-12);
}

// ===========================================================================
// Spline and LOWESS Parameter Modal
// ===========================================================================

#[test]
fn r18_7_spline_lowess_parameter_modal_human_path_flow() {
    let mut table = XyTable::new(SubcolumnMode::Single, 1, 8).unwrap();
    table.data_sets[0].title = String::from("Signal");
    for (r, &(x, y)) in [(0.0, 0.0), (1.0, 1.0), (2.0, 4.0), (3.0, 9.0), (4.0, 16.0), (5.0, 25.0)].iter().enumerate() {
        table.x_cells[r][0] = Cell::number(x);
        table.data_sets[0].cells[r][0] = Cell::number(y);
    }
    table.x_cells[6][0] = Cell::number(2.5);
    table.data_sets[0].cells[7][0] = Cell::number(9.0);

    let xy_id = SheetId::try_new("xy-sp").unwrap();
    let mut doc = ProjectDocument::new("R18.7 Spline Test").unwrap();
    doc.data_sheets.push(DataSheet::new(xy_id.clone(), "Spline Standard", TableArchetype::Xy(table)).unwrap());
    doc.active_sheet_id = Some(xy_id);

    let mut session = Session::from_document(doc);
    let kind = serde_json::to_value(AnalysisKind::FitSplineLowess(SplineLowessSpec::default())).unwrap();
    let _ = session.execute("analysis.run", json!({ "sheet_id": "res-sp", "source_sheet_id": "xy-sp", "kind": kind })).unwrap();
    let res_id = SheetId::try_new("res-sp").unwrap();

    let mut app = UiApp::from_session(session);
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&snap, &res_id));
    let mut driver = make_default_driver(app);

    let cases: &[(&[&str], SplineLowessMethod, &str)] = &[
        (
            &["edit.spline.method.AkimaSubspline", "edit.spline.emit_coords", "edit.spline.interpolate_unknowns"],
            SplineLowessMethod::AkimaSubspline,
            "akima_subspline",
        ),
        (&["edit.spline.method.SmoothingSpline"], SplineLowessMethod::SmoothingSpline, "smoothing_spline"),
        (&["edit.spline.method.Lowess", "edit.spline.lowess_preset.Fine"], SplineLowessMethod::Lowess, "lowess"),
    ];

    for (idx, &(clicks, method, eq_id)) in cases.iter().enumerate() {
        if idx > 0 {
            let doc_now = driver.state().app.document().clone();
            assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_now, &res_id));
            driver.run_settled();
        }
        for wid in clicks {
            driver.click_widget_id(wid).unwrap();
        }
        driver.click_widget_id("modal.ok").unwrap();
        driver.run_settled();

        let rs = driver.state().app.document().result_sheet(&res_id).unwrap();
        assert_eq!(rs.status, ResultStatus::UpToDate);
        assert_eq!(rs.fitted_curves[0].equation_id, eq_id);
        let AnalysisKind::FitSplineLowess(sp) = &rs.analysis.kind else {
            panic!("expected FitSplineLowess");
        };
        assert_eq!(sp.method, method);
        match method {
            SplineLowessMethod::AkimaSubspline => {
                assert!(sp.emit_curve_coordinates_tab && sp.interpolate_unknowns);
                assert!(rs.tabs.iter().any(|t| t.kind == ResultTabKind::CurveCoordinates));
                assert!(rs.tabs.iter().any(|t| t.kind == ResultTabKind::InterpolatedUnknowns));
            }
            SplineLowessMethod::SmoothingSpline => assert!(rs.scalars.iter().any(|s| s.key == "effective_df")),
            SplineLowessMethod::Lowess => {
                assert_eq!(sp.lowess_preset, LowessPreset::Fine);
                assert!(rs.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.assumption.contains("LOWESS")));
            }
            _ => {}
        }
    }
}

// ===========================================================================
// Levene / Brown-Forsythe Catalog Restriction
// ===========================================================================

#[test]
fn r19_2_levene_catalog_entry_is_column_and_mv_only() {
    let item = ANALYSIS_CATALOG.iter().find(|i| i.id == "stats.levene").expect("stats.levene catalog entry");
    assert!(item.label.contains("Levene"));
    let kind = default_analysis_kind_for_id("stats.levene").expect("default kind");
    assert_eq!(kind, AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Median }));
    assert!(kind.is_compatible_with(TableKind::Column) && kind.is_compatible_with(TableKind::MultipleVariables));
    for incompatible in [TableKind::Xy, TableKind::Grouped, TableKind::Contingency, TableKind::Survival, TableKind::Nested, TableKind::PartsOfWhole] {
        assert!(!kind.is_compatible_with(incompatible), "Levene must not be offered for {incompatible:?}");
    }
}

// ===========================================================================
// Repeated-Measures REML, Welch Diagnostics, and Multifactor Interaction Modals
// ===========================================================================

fn require_widget(h: &EguiWfHarness, wid: &str) -> Result<FrameInspectNodeMeta, String> {
    h.driver.frame_meta().find_by_widget_id(wid).cloned().ok_or_else(|| format!("missing widget `{wid}` in FrameInspectMeta"))
}

fn scroll_into_modal_view(h: &mut EguiWfHarness, wid: &str) -> Result<FrameInspectNodeMeta, String> {
    let is_vis = |h: &EguiWfHarness| -> Option<FrameInspectNodeMeta> {
        h.driver.frame_meta().find_by_widget_id(wid).filter(|e| e.clipped_rect.is_positive() && e.clipped_rect.height() >= 8.0).cloned()
    };
    if let Some(hit) = is_vis(h) {
        return Ok(hit);
    }
    let anchor = h
        .driver
        .frame_meta()
        .find_by_widget_id("modal.ok")
        .or_else(|| h.driver.frame_meta().find_by_widget_id("edit.tab.experimental_design"))
        .map_or(Pos2::new(720.0, 450.0), |e| Pos2::new(e.clipped_rect.center().x, 420.0));
    for dy in [-140.0, 140.0] {
        for _ in 0..8 {
            let _ = h.driver.wheel_at(anchor, vec2(0.0, dy));
            if let Some(hit) = is_vis(h) {
                return Ok(hit);
            }
        }
    }
    require_widget(h, wid)
}

fn click_modal_widget(h: &mut EguiWfHarness, wid: &str) -> TestRes {
    let entry = scroll_into_modal_view(h, wid)?;
    h.driver.click_at(entry.clipped_rect.center())
}

fn assert_disabled_tooltip_and_noop_click(h: &mut EguiWfHarness, wid: &str) -> TestRes {
    let entry = scroll_into_modal_view(h, wid)?;
    ensure(!entry.enabled, format!("expected disabled `{wid}`, got enabled"))?;
    ensure(entry.disabled_reason.as_deref().is_some_and(|t| !t.trim().is_empty()), format!("expected disabled tooltip for `{wid}`"))?;
    let before = h.app().canvas_dialogs.edit_params.draft.clone();
    let _ = h.driver.hover_widget_id(wid);
    let _ = h.driver.click_at(entry.clipped_rect.center());
    ensure(h.app().canvas_dialogs.edit_params.draft == before, format!("clicking disabled `{wid}` must be a no-op"))
}

fn result_sheet<'a>(app: &'a UiApp, id: &SheetId) -> Result<&'a ResultSheet, String> {
    app.document().result_sheet(id).ok_or_else(|| format!("missing result sheet `{}`", id.as_str()))
}

fn make_rm_column_doc(project: &str, id: &str, title: &str, cols: [&str; 4], rows: &[[Option<f64>; 4]]) -> Result<ProjectDocument, String> {
    let mut tab = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 4, rows.len()).map_err(|e| e.to_string())?;
    for (c, lbl) in cols.into_iter().enumerate() {
        tab.data_sets[c].title = lbl.into();
    }
    for (r, row) in rows.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            if let Some(num) = v {
                tab.data_sets[c].cells[r][0] = Cell::number(*num);
            }
        }
    }
    let mut doc = ProjectDocument::new(project).map_err(|e| e.to_string())?;
    doc.add_data_sheet(DataSheet::new(SheetId::new(id), title, TableArchetype::Column(tab)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    doc.select_in_navigator(&SheetId::from(id)).map_err(|e| e.to_string())?;
    Ok(doc)
}

const INCOMPLETE_RM_ROWS: [[Option<f64>; 4]; 8] = [
    [Some(10.2), Some(13.1), Some(17.8), Some(23.3)],
    [Some(12.5), None, Some(20.4), Some(23.4)],
    [Some(9.1), Some(12.5), None, Some(21.4)],
    [Some(14.8), Some(17.6), Some(22.7), None],
    [Some(11.0), Some(15.3), Some(19.3), Some(23.0)],
    [None, Some(16.3), Some(21.1), Some(26.8)],
    [Some(13.1), Some(16.5), Some(19.9), Some(25.1)],
    [Some(10.7), Some(13.7), Some(18.6), Some(22.6)],
];

const COMPLETE_RM_ROWS: [[Option<f64>; 4]; 6] = [
    [Some(10.2), Some(13.1), Some(17.8), Some(23.3)],
    [Some(12.5), Some(15.6), Some(20.4), Some(23.4)],
    [Some(9.1), Some(12.5), Some(16.9), Some(21.4)],
    [Some(14.8), Some(17.6), Some(22.7), Some(26.2)],
    [Some(11.0), Some(15.3), Some(19.3), Some(23.0)],
    [Some(13.1), Some(16.5), Some(19.9), Some(25.1)],
];

fn run_and_open_edit(doc: ProjectDocument, analysis_params: Value) -> Result<(EguiWfHarness, SheetId), String> {
    let mut app = new_shell_app(doc);
    let res_id = run_sheet_cmd(&mut app, "analysis.run", analysis_params)?;
    let mut h = EguiWfHarness::from_app(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
    h.select_sheet(&res_id)?;
    h.click("toolbar.edit_params")?;
    Ok((h, res_id))
}

#[test]
fn w7_r36_r1_incomplete_rm_table_allows_matching_and_switches_kr_vs_satterthwaite() -> TestRes {
    let doc = make_rm_column_doc("R3.6 Incomplete RM UI", "ds-rm-inc", "Incomplete RM Blocks", ["C1", "C2", "C3", "C4"], &INCOMPLETE_RM_ROWS)?;
    let (mut h, res_id) = run_and_open_edit(
        doc,
        json!({ "source_sheet_id": "ds-rm-inc", "kind": "rm_one_way_anova", "residual_covariance": "unstructured", "multiplicity": "bonferroni" }),
    )?;
    let (df_kr, p_kr) = {
        let rs = result_sheet(h.app(), &res_id)?;
        (result_scalar(rs, "Denominator df")?, result_scalar(rs, "P value")?)
    };
    h.assert_parity_and_layout("incomplete_rm_design_tab")?;
    let paired_node = require_widget(&h, "edit.paired_or_matched")?;
    ensure(paired_node.enabled && paired_node.value.as_ref().and_then(|v| v.as_bool()).unwrap_or(false), format!("got {paired_node:?}"))?;

    h.click("edit.tab.repeated_measures")?;
    h.assert_parity_and_layout("incomplete_rm_rm_tab")?;
    ensure(
        scroll_into_modal_view(&mut h, "edit.rm.df_kenward_roger")?.value.as_ref().and_then(|v| v.as_bool()).unwrap_or(false),
        "KR df must be default",
    )?;
    assert_disabled_tooltip_and_noop_click(&mut h, "edit.sphericity.geisser_greenhouse")?;
    assert_disabled_tooltip_and_noop_click(&mut h, "edit.rm.assume_sphericity")?;

    click_modal_widget(&mut h, "edit.rm.df_satterthwaite")?;
    h.click("modal.ok")?;
    let rs_sat = result_sheet(h.app(), &res_id)?;
    let (df_sat, p_sat) = (result_scalar(rs_sat, "Denominator df")?, result_scalar(rs_sat, "P value")?);
    ensure(
        (df_kr - df_sat).abs() >= 1e-3 && (p_kr - p_sat).abs() >= 1e-8,
        format!("expected KR vs Sat to differ: ({df_kr},{p_kr}) vs ({df_sat},{p_sat})"),
    )
}

#[test]
fn w7_r36_r1b_complete_rm_reml_toggle_disables_sphericity_and_restricts_post_hoc() -> TestRes {
    let doc = make_rm_column_doc("R10.3b2 Complete RM REML", "ds-rm-comp", "Complete RM Blocks", ["T0", "T1", "T2", "T3"], &COMPLETE_RM_ROWS)?;
    let (mut h, res_id) = run_and_open_edit(doc, json!({ "source_sheet_id": "ds-rm-comp", "kind": "rm_one_way_anova", "multiplicity": "tukey" }))?;

    h.click("edit.tab.repeated_measures")?;
    ensure(scroll_into_modal_view(&mut h, "edit.sphericity.geisser_greenhouse")?.enabled, "complete RM keeps sphericity enabled")?;
    h.click("edit.tab.multiple_comparisons")?;
    ensure(scroll_into_modal_view(&mut h, "edit.post_hoc.tukey")?.enabled, "complete RM allows Tukey before REML")?;

    h.click("edit.tab.repeated_measures")?;
    click_modal_widget(&mut h, "edit.rm.mixed_effects_reml")?;
    h.assert_parity_and_layout("complete_rm_reml_active")?;
    for wid in ["edit.sphericity.geisser_greenhouse", "edit.rm.assume_sphericity"] {
        assert_disabled_tooltip_and_noop_click(&mut h, wid)?;
    }

    h.click("edit.tab.multiple_comparisons")?;
    h.click("edit.post_hoc.more_toggle")?;
    h.assert_parity_and_layout("reml_mc_tab")?;
    for disallowed in ["edit.post_hoc.tukey", "edit.post_hoc.dunnett", "edit.post_hoc.games_howell", "edit.post_hoc.dunn"] {
        assert_disabled_tooltip_and_noop_click(&mut h, disallowed)?;
    }
    for allowed in [
        "edit.post_hoc.bonferroni",
        "edit.post_hoc.sidak",
        "edit.post_hoc.holm_sidak",
        "edit.post_hoc.fisher_lsd",
        "edit.post_hoc.bh",
        "edit.post_hoc.bky",
        "edit.post_hoc.by",
        "edit.post_hoc.none",
    ] {
        ensure(scroll_into_modal_view(&mut h, allowed)?.enabled, format!("expected `{allowed}` enabled under REML"))?;
    }
    click_modal_widget(&mut h, "edit.post_hoc.sidak")?;
    click_modal_widget(&mut h, "edit.post_hoc.fisher_lsd")?;
    h.click("modal.ok")?;

    let rs = result_sheet(h.app(), &res_id)?;
    let AnalysisKind::OneWayAnova(spec) = &rs.analysis.kind else { return Err(format!("expected OneWayAnova, got {:?}", rs.analysis.kind)) };
    ensure(spec.mixed_effects_reml && spec.multiplicity.method == MultiplicityMethod::FisherLsd, format!("unexpected spec {spec:?}"))?;
    ensure(rs.tabs.iter().any(|t| t.kind == ResultTabKind::MultipleComparisons), "expected MultipleComparisons tab")
}

#[test]
fn w7_r36_r4_welch_t_disables_diagnostics_residuals_with_tooltip_and_noop() -> TestRes {
    let (doc, _) = seed_column_doc(
        "R4 Welch Diagnostics",
        "ds-tg",
        "Two Group",
        ColumnDesignHint::UnpairedReplicates,
        &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.1]), ("Treated", &[15.2, 16.0, 14.9, 17.3, 15.8])],
    )?;
    let (mut h, res_id) = run_and_open_edit(doc, json!({ "source_sheet_id": "ds-tg", "kind": "unpaired_t_test" }))?;

    h.click("edit.tab.diagnostics")?;
    ensure(require_widget(&h, "edit.diag.qq")?.enabled && require_widget(&h, "edit.diag.shapiro")?.enabled, "Student's t enables diagnostics")?;
    h.click("edit.tab.experimental_design")?;
    click_modal_widget(&mut h, "edit.tg.welch_t")?;
    h.assert_parity_and_layout("welch_t_experimental_design")?;
    assert_disabled_tooltip_and_noop_click(&mut h, "edit.tab.diagnostics")?;
    ensure(
        !evaluate_dialog_widget(&h.app().canvas_dialogs, h.app().document(), "edit.diag.residuals_table").enabled,
        "residuals_table disabled under WelchT",
    )?;

    h.click("modal.ok")?;
    let AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, .. }) = result_sheet(h.app(), &res_id)?.analysis.kind else {
        return Err("expected TwoGroupComparison".into());
    };
    ensure(method == TwoGroupMethod::WelchT, format!("expected WelchT, got {method:?}"))
}

#[test]
fn w7_r36_r103b2_multifactor_anova_preserves_interactions_across_factor_add_remove() -> TestRes {
    let ds = build_mv_sheet(
        "ds-mv-fac",
        "Multifactor 4x2",
        &[
            ("Genotype", VariableRole::Categorical),
            ("Drug", VariableRole::Categorical),
            ("Diet", VariableRole::Categorical),
            ("Timepoint", VariableRole::Categorical),
            ("Response", VariableRole::Continuous),
        ],
        32,
        |mv| {
            for row in 0..32usize {
                let (g, d, dt, tp, rep) = ((row / 16) % 2, (row / 8) % 2, (row / 4) % 2, (row / 2) % 2, row % 2);
                mv.variables[0].cells[row] = Cell::text(if g == 0 { "WT" } else { "KO" });
                mv.variables[1].cells[row] = Cell::text(if d == 0 { "Veh" } else { "Tx" });
                mv.variables[2].cells[row] = Cell::text(if dt == 0 { "Chow" } else { "HFD" });
                mv.variables[3].cells[row] = Cell::text(if tp == 0 { "Baseline" } else { "Week4" });
                let y = 10.0
                    + 2.0 * (g as f64)
                    + 3.0 * (d as f64)
                    + 1.5 * (dt as f64)
                    + 4.0 * (tp as f64)
                    + 2.5 * ((g * d * dt) as f64)
                    + if rep == 0 { -0.25 } else { 0.25 };
                mv.variables[4].cells[row] = Cell::number(y);
            }
        },
    )?;
    let mut doc = ProjectDocument::new("Multifactor Interaction Preservation").map_err(|e| e.to_string())?;
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    doc.select_in_navigator(&SheetId::from("ds-mv-fac")).map_err(|e| e.to_string())?;
    let (mut h, res_id) = run_and_open_edit(
        doc,
        json!({ "source_sheet_id": "ds-mv-fac", "kind": "two_way_anova", "response_column": 4, "multifactor_columns": [0, 1, 2] }),
    )?;
    h.click("edit.tab.experimental_design")?;
    h.assert_parity_and_layout("mv_factor_settings_tab")?;

    click_modal_widget(&mut h, "edit.fac.order.3")?;
    ensure(
        matches!(h.app().canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind), Some(AnalysisKind::FactorialAnova(f)) if f.max_interaction_order == 3),
        "expected max_interaction_order=3 after clicking edit.fac.order.3",
    )?;
    for wid in ["edit.fac.col.2", "edit.fac.col.3", "edit.fac.col.1", "edit.fac.col.2"] {
        click_modal_widget(&mut h, wid)?;
    }
    let Some(AnalysisKind::FactorialAnova(f)) = h.app().canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind) else {
        return Err("missing FactorialAnova draft".into());
    };
    ensure(f.multifactor_columns == vec![0, 2, 3] && f.max_interaction_order == 3, format!("got {f:?}"))?;
    ensure(require_widget(&h, "edit.formula_bar")?.label.contains("Genotype:Diet:Timepoint"), "missing preserved 3-way term in formula bar")?;

    h.click("modal.ok")?;
    let AnalysisKind::FactorialAnova(fac) = &result_sheet(h.app(), &res_id)?.analysis.kind else { return Err("expected FactorialAnova".into()) };
    ensure(fac.max_interaction_order == 3 && fac.multifactor_columns == vec![0, 2, 3], format!("got {fac:?}"))
}

#[test]
fn w7_r36_3way_rm_and_nested_df_method_human_path_e2e() -> TestRes {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(4), 4, 2).map_err(|e| e.to_string())?;
    grp.row_factor_title = "C".into();
    grp.column_factor_title = "A_B".into();
    grp.three_way_grouping = Some(curvebook_doc::ThreeWayColumnGrouping {
        factor_1_name: "A".into(),
        factor_1_levels: ["A1".into(), "A2".into()],
        factor_2_name: "B".into(),
        factor_2_levels: ["B1".into(), "B2".into()],
    });
    for c in 0..4 {
        grp.data_sets[c].title = format!("C{c}");
        for r in 0..2 {
            for s in 0..4 {
                if !(c == 3 && r == 1 && s == 3) {
                    let jitter = (((s * 5 + c * 3 + r * 7) % 5) as f64) * 0.17;
                    let inter3 = if c == 3 && r == 1 { 1.4 } else { 0.0 };
                    grp.data_sets[c].cells[r][s] = Cell::number(10.0 + (c as f64) * 2.1 + (r as f64) * 3.4 + (s as f64) * 0.9 + jitter + inter3);
                }
            }
        }
    }
    let mut nt = NestedTable::new(3, 5, 5).map_err(|e| e.to_string())?;
    let nested_vals: [&[&[f64]]; 3] = [
        &[&[10.1], &[12.8, 13.4, 13.1, 13.6], &[8.5, 8.9], &[15.2, 15.8, 15.4, 15.6, 15.1]],
        &[&[14.2, 14.9, 14.4], &[18.1, 18.6], &[11.8, 12.1, 12.0, 12.3], &[16.5], &[17.2, 17.8]],
        &[&[19.2, 19.6, 19.4, 19.9, 19.1], &[22.4, 22.8], &[16.5, 16.9, 17.1]],
    ];
    for (g, cl) in nested_vals.iter().enumerate() {
        nt.groups[g].title = format!("Grp{}", g + 1);
        for (b, reps) in cl.iter().enumerate() {
            for (r, &v) in reps.iter().enumerate() {
                nt.groups[g].cells[r][b] = Cell::number(v);
            }
        }
    }
    let mut doc = ProjectDocument::new("3way RM & Nested E2E").map_err(|e| e.to_string())?;
    doc.add_data_sheet(DataSheet::new("ds-3way-rm", "3way RM", TableArchetype::Grouped(grp)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    doc.add_data_sheet(DataSheet::new("ds-nest", "Nested Unbalanced", TableArchetype::Nested(nt)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    doc.select_in_navigator(&SheetId::from("ds-3way-rm")).map_err(|e| e.to_string())?;

    let mut app = new_shell_app(doc);
    let r3_id =
        run_sheet_cmd(&mut app, "analysis.run", json!({ "source_sheet_id": "ds-3way-rm", "kind": "three_way_anova", "repeated_measures": "both" }))?;
    let rn_id = run_sheet_cmd(&mut app, "analysis.run", json!({ "source_sheet_id": "ds-nest", "kind": "nested_anova" }))?;
    let nest_df_kr = result_scalar(result_sheet(&app, &rn_id)?, "Group denominator df")?;
    let nest_f_kr = result_scalar(result_sheet(&app, &rn_id)?, "F (among groups)")?;
    let r3_kr_df = result_scalar(result_sheet(&app, &r3_id)?, "A × B × C: Kenward-Roger df")?;

    let mut h = EguiWfHarness::from_app(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
    h.select_sheet(&r3_id)?;
    h.click("toolbar.edit_params")?;
    h.click("edit.tab.repeated_measures")?;
    click_modal_widget(&mut h, "edit.rm.df.sat")?;
    h.click("modal.ok")?;
    let AnalysisKind::FactorialAnova(fac_done) = &result_sheet(h.app(), &r3_id)?.analysis.kind else { return Err("expected FactorialAnova".into()) };
    ensure(fac_done.df_method == MixedModelDfMethod::Satterthwaite && r3_kr_df.is_finite(), format!("got {fac_done:?}"))?;

    h.select_sheet(&rn_id)?;
    h.click("toolbar.edit_params")?;
    click_modal_widget(&mut h, "edit.rm.df.sat")?;
    h.click("modal.ok")?;
    let rsn = result_sheet(h.app(), &rn_id)?;
    let AnalysisKind::NestedComparison(nest_done) = &rsn.analysis.kind else { return Err("expected NestedComparison".into()) };
    let (nest_df_sat, nest_f_sat) = (result_scalar(rsn, "Group denominator df")?, result_scalar(rsn, "F (among groups)")?);
    ensure(
        nest_done.df_method == MixedModelDfMethod::Satterthwaite
            && (nest_df_kr - nest_df_sat).abs() > 1e-8
            && nest_f_kr.is_finite()
            && nest_f_sat.is_finite()
            && nest_f_kr < nest_f_sat,
        format!("df=({nest_df_kr}, {nest_df_sat}), F=({nest_f_kr}, {nest_f_sat})"),
    )
}

#[test]
fn w7_r36_staged_i18n_all_locales_and_rtl_hidpi_parity() -> TestRes {
    for &loc in LOCALES {
        for key in [
            "stat_params.rm.mixed_effects_reml",
            "stat_params.rm.df_kenward_roger",
            "stat_params.rm.df_satterthwaite",
            "stat_params.post_hoc.sidak",
            "stat_params.post_hoc.fisher_lsd",
            "stat_params.fac.interactions",
        ] {
            ensure(try_tr(loc, key).is_some_and(|s| !s.is_empty()), format!("missing translation `{loc}` `{key}`"))?;
        }
    }
    let doc = make_rm_column_doc("RTL HiDPI RM REML", "ds-rtl", "Incomplete RM Blocks", ["C1", "C2", "C3", "C4"], &INCOMPLETE_RM_ROWS)?;
    let mut app = new_shell_app(doc);
    let res_id = run_sheet_cmd(&mut app, "analysis.run", json!({ "source_sheet_id": "ds-rtl", "kind": "rm_one_way_anova" }))?;
    app.locale = "ar".into();
    let mut h = EguiWfHarness::from_app(app, ViewportMetrics::new(1440.0, 900.0, 1.5));
    h.select_sheet(&res_id)?;
    h.click("toolbar.edit_params")?;
    for (tab, lbl) in [("edit.tab.repeated_measures", "rtl_hidpi_rm_tab"), ("edit.tab.multiple_comparisons", "rtl_hidpi_mc_tab")] {
        h.click(tab)?;
        h.assert_parity_and_layout(lbl)?;
    }
    Ok(())
}

// ===========================================================================
// Modal Gap Regressions (Import Reshape, Power, Contingency, Fit, Normalize, ANOVA)
// ===========================================================================

fn add_result_sheet(doc: &mut ProjectDocument, id: &str, title: &str, src: SheetId, cols: Vec<usize>, kind: AnalysisKind) -> SheetId {
    let rs_id = SheetId::try_new(id).unwrap();
    let mut spec = AnalysisSpec::new(title, src, kind).unwrap();
    spec.id = rs_id.clone();
    spec.selected_data_sets = cols;
    doc.result_sheets.push(ResultSheet::new(spec).unwrap());
    rs_id
}

fn open_edit_driver(doc: ProjectDocument, rs_id: &SheetId, h: f64) -> EguiHumanPathDriver<'static, ShellTestState> {
    let mut app = UiApp::from_session(Session::from_document(doc.clone()));
    assert!(app.canvas_dialogs.open_edit_parameters(&doc, rs_id));
    ShellFixture::driver_at(app, 1280.0, h)
}

#[test]
fn r10_28_wf04_import_reshape_tidy_long_clipboard_and_empty_doc_import_wizard() -> TestRes {
    // Part A: ImportReshape TidyLongPivot + target_kind + Paste Clipboard + x/rep/excl inputs.
    let (doc, _) = seed_column_doc("WF04 Import", "ds-seed", "Seed", ColumnDesignHint::UnpairedReplicates, &[("A", &[])])?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    let clipboard = Arc::new(StubPlatformClipboardAdapter::new());
    clipboard.write_text("X,Group,Rep,Excl,Val\n1,Ctrl,R1,0,10.5\n1,Ctrl,R2,0,11.5\n2,Drug,R1,0,22.0\n2,Drug,R2,1,99.0\n")?;
    app.set_clipboard_adapter(clipboard);
    app.canvas_dialogs.open_import_reshape();

    let mut driver = ShellFixture::driver_at(app, 1280.0, 820.0);
    click_all(&mut driver, &["import_paste.source.tidy", "import_paste.target.xy"])?;
    assert_eq!(driver.state().app.grid.import_reshape.target_kind, TableKind::Xy);
    click_all(&mut driver, &["import_paste.target.grouped", "import_paste.delim.comma", "import_paste.btn.paste_clipboard"])?;
    assert_eq!(
        (driver.state().app.grid.import_reshape.target_kind, driver.state().app.grid.import_reshape.tidy_delimiter),
        (TableKind::Grouped, ',')
    );
    assert!(driver.state().app.grid.import_reshape.tidy_csv.contains("Ctrl,R1,0,10.5"));
    assert_eq!(driver.state().views.import_wizard.tidy.tidy_csv_draft, driver.state().app.grid.import_reshape.tidy_csv);

    for (wid, val) in [
        ("import_paste.input.x_col", "X"),
        ("import_paste.input.group_col", "Group"),
        ("import_paste.input.replicate_col", "Rep"),
        ("import_paste.input.value_col", "Val"),
        ("import_paste.input.excluded_col", "Excl"),
    ] {
        set_textbox(&mut driver, wid, val)?;
    }
    assert_widgets(&driver, &["import_paste.input.csv"])?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!((driver.state().last_intent_error.as_ref(), &driver.state().app.canvas_dialogs.active_dialog), (None, &ActiveDialog::None));
    assert_eq!(driver.state().app.document().data_sheets.len(), 2);
    assert_eq!(driver.state().app.document().data_sheets[1].archetype.kind(), TableKind::Grouped);

    // Part B: Empty document CommitImportWizard with Clipboard origin.
    let mut app_empty = UiApp::from_session(Session::from_document(ProjectDocument::new("Empty Doc Import").unwrap()));
    let clip2 = Arc::new(StubPlatformClipboardAdapter::new());
    clip2.write_text("10\t20\n30\t40\n")?;
    app_empty.set_clipboard_adapter(clip2);
    app_empty.grid.import.open = true;
    app_empty.grid.import.origin_kind = ImportOriginKind::Clipboard;

    let mut driver2 = ShellFixture::driver_at(app_empty, 1280.0, 820.0);
    driver2.click_widget_id("import_paste.btn.paste_clipboard")?;
    assert!(driver2.state().app.grid.import.raw_text.contains("30\t40"));
    driver2.click_widget_id("modal.ok")?;
    assert!(driver2.state().last_intent_error.is_none() && !driver2.state().app.grid.import.open);
    assert_eq!(driver2.state().app.document().data_sheets.len(), 1);
    let created = &driver2.state().app.document().data_sheets[0];
    assert_eq!((cell_number(created, 0, 0), cell_number(created, 1, 1)), (Some(10.0), Some(40.0)));
    Ok(())
}

#[test]
fn r10_28_wf15_power_studio_family_aliases_and_cmd_t_reentry() -> TestRes {
    let mut app = UiApp::from_session(Session::from_document(ProjectDocument::new("WF15 Power").unwrap()));
    app.canvas_dialogs.open_power_wizard();
    let mut driver = ShellFixture::driver_at(app, 1280.0, 820.0);
    for (wid, fam) in [
        ("power.family.one_way_anova", StatsPowerTestFamily::OneWayAnova),
        ("power.family.simple_linear", StatsPowerTestFamily::SimpleLinearRegression),
        ("power.family.two_sample_t", StatsPowerTestFamily::TwoSampleUnpairedT),
    ] {
        driver.click_widget_id(wid)?;
        assert_eq!(driver.state().app.canvas_dialogs.power_wizard.family, fam);
    }
    click_all(&mut driver, &["modal.next", "power.effect_mode.pilot", "power.effect_mode.direct", "modal.next", "modal.next"])?;
    assert_eq!(driver.state().app.canvas_dialogs.power_wizard.stage, PowerWizardStage::Results);
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);

    let power_rs = driver
        .state()
        .app
        .document()
        .result_sheets
        .iter()
        .find(|rs| matches!(rs.analysis.kind, AnalysisKind::PowerAnalysis(_)))
        .expect("PowerAnalysis ResultSheet")
        .clone();
    let power_rs_id = power_rs.id.clone();

    // Part B: Cmd+T Parameter Re-Entry syncs state, exposes OK on every stage, edits & commits.
    let mut doc2 = driver.state().app.document().clone();
    let custom_spec = PowerAnalysisSpec {
        family: PowerTestFamily::TwoSamplePairedT,
        solve_target: PowerSolveTarget::SampleSize,
        tail_mode: PowerTailMode::TwoSided,
        alpha: 0.01,
        target_power: Some(0.90),
        sample_size: None,
        sample_size_group2: None,
        allocation_ratio: 1.0,
        effect: PowerEffectSpec::Standardized(0.65),
        num_groups: None,
        chi_square_df: 1.0,
        two_proportions_mode: Default::default(),
        continuity_correction: false,
        correlation_method: Default::default(),
        info_sheet_id: None,
        ..Default::default()
    };
    let mut edit_spec =
        AnalysisSpec::new("Power Plan", power_rs.analysis.source_sheet_id.expect("power source"), AnalysisKind::PowerAnalysis(custom_spec)).unwrap();
    edit_spec.id = power_rs_id.clone();
    *doc2.result_sheet_mut(&power_rs_id).unwrap() = ResultSheet::new(edit_spec).unwrap();

    let mut driver2 = open_edit_driver(doc2, &power_rs_id, 820.0);
    let pw = &driver2.state().app.canvas_dialogs.power_wizard;
    assert!(
        pw.family == StatsPowerTestFamily::TwoSamplePairedT
            && (pw.alpha - 0.01).abs() < 1e-12
            && (pw.target_power - 0.90).abs() < 1e-12
            && (pw.standardized_effect - 0.65).abs() < 1e-12
    );
    assert_widgets(&driver2, &["modal.ok"])?;
    click_all(&mut driver2, &["power.solve.power", "modal.next", "modal.next"])?;
    assert_eq!(driver2.state().app.canvas_dialogs.power_wizard.stage, PowerWizardStage::SignificanceAndSolve);
    assert_widget_enabled(&driver2, "power.one_sided", true)?;
    click_all(&mut driver2, &["power.one_sided", "modal.ok"])?;
    assert!(driver2.state().last_intent_error.is_none() && driver2.state().app.canvas_dialogs.active_dialog == ActiveDialog::None);
    let AnalysisKind::PowerAnalysis(ref pa) = driver2.state().app.document().result_sheet(&power_rs_id).unwrap().analysis.kind else {
        panic!("expected PowerAnalysis");
    };
    assert!(pa.solve_target == PowerSolveTarget::Power && matches!(pa.tail_mode, PowerTailMode::OneSided(_)));
    Ok(())
}

#[test]
fn r10_28_wf19_contingency_attributable_risk_and_r6_ci_selectors() -> TestRes {
    let ci_wids = [
        "edit.contingency.ci.baptista_pike",
        "edit.contingency.ci.koopman",
        "edit.contingency.ci.newcombe_wilson",
        "edit.contingency.ci.wilson_brown",
    ];
    let make_cont = |rows: usize, cols: usize, seed: bool| -> EguiHumanPathDriver<'static, ShellTestState> {
        let mut doc = ProjectDocument::new("WF19 Contingency").unwrap();
        let ds_id = SheetId::try_new(format!("cont-{rows}x{cols}")).unwrap();
        let mut ds = DataSheet::new(ds_id.clone(), "Table", TableArchetype::Contingency(ContingencyTable::new(rows, cols).unwrap())).unwrap();
        if seed {
            for (r, (a, b)) in [(12.0, 4.0), (5.0, 14.0)].into_iter().enumerate() {
                ds.set_cell(CellCoord::new(r, 0, 0), Cell::number(a)).unwrap();
                ds.set_cell(CellCoord::new(r, 1, 0), Cell::number(b)).unwrap();
            }
        }
        doc.data_sheets.push(ds);
        let rs_id = add_result_sheet(&mut doc, "res-cont", "Contingency", ds_id, vec![0, 1], AnalysisKind::Contingency(ContingencySpec::default()));
        open_edit_driver(doc, &rs_id, 820.0)
    };

    let mut driver = make_cont(2, 2, true);
    for wid in ci_wids {
        assert_widget_enabled(&driver, wid, false)?;
    }
    click_all(&mut driver, &["edit.cont.or_rr", "edit.cont.sens_spec"])?;
    for wid in ci_wids {
        assert_widget_enabled(&driver, wid, true)?;
        driver.click_widget_id(wid)?;
    }
    assert_eq!(driver.state().last_intent_error, None);
    let ep = &driver.state().app.canvas_dialogs.edit_params;
    assert_eq!(
        (
            ep.contingency_or_ci_method.as_str(),
            ep.contingency_rr_ci_method.as_str(),
            ep.contingency_arr_ci_method.as_str(),
            ep.contingency_diag_ci_method.as_str()
        ),
        ("Woolf", "Katz", "Wald", "Clopper-Pearson")
    );

    // 3x2 disables 2x2 ratio/diag toggles and CI selectors.
    let driver3 = make_cont(3, 2, false);
    for wid in ["edit.cont.or_rr", "edit.contingency.ci.baptista_pike", "edit.contingency.ci.newcombe_wilson"] {
        assert_widget_enabled(&driver3, wid, false)?;
    }
    Ok(())
}

#[test]
fn r10_28_wf61_normalize_defaults_checkboxes_and_create_graph() -> TestRes {
    let mut doc = ProjectDocument::new("WF61 Normalize").unwrap();
    let ds_id = SheetId::try_new("grp-norm").unwrap();
    let mut ds_grp =
        DataSheet::new(ds_id.clone(), "Signals", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 4).unwrap())).unwrap();
    for (r, (a, b)) in [(10.0, 20.0), (20.0, 40.0), (50.0, 80.0), (110.0, 100.0)].into_iter().enumerate() {
        ds_grp.set_cell(CellCoord::new(r, 0, 0), Cell::number(a)).unwrap();
        ds_grp.set_cell(CellCoord::new(r, 1, 0), Cell::number(b)).unwrap();
    }
    doc.data_sheets.push(ds_grp);
    doc.active_sheet_id = Some(ds_id.clone());

    // Part A: Standalone Normalize modal defaults and graph creation.
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.egui_views.transform_modals.open_kind = Some(TransformModalKind::Normalize);
    app.egui_views.transform_modals.target_sheet_id = Some(ds_id.clone());
    assert!(app.egui_views.transform_modals.normalize.percent && app.egui_views.transform_modals.normalize.per_dataset);
    let mut driver = ShellFixture::driver_at(app, 1280.0, 820.0);
    assert_widgets(&driver, &["edit.transform.norm_percent", "edit.transform.norm_per_dataset", "edit.transform.normalize.create_graph"])?;
    click_all(&mut driver, &["edit.transform.normalize.create_graph", "modal.ok"])?;
    assert_eq!(driver.state().last_intent_error, None);
    assert_eq!((driver.state().app.document().result_sheets.len(), driver.state().app.document().graph_sheets.len()), (1, 1));
    let norm_rs_id = driver.state().app.document().result_sheets[0].id.clone();
    assert_eq!(driver.state().app.document().graph_sheets[0].spec.primary_source_sheet_id, norm_rs_id);

    // Part B: Cmd+T edit mode on Normalize ResultSheet persists flags + creates graph.
    let mut doc2 = ProjectDocument::new("WF61 CmdT").unwrap();
    doc2.data_sheets = driver.state().app.document().data_sheets.clone();
    let rs2_id = add_result_sheet(
        &mut doc2,
        "res-norm-edit",
        "Normalize Edit",
        ds_id,
        vec![0, 1],
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::ColumnMin,
            hundred_anchor: NormalizeAnchor::ColumnMax,
            output_percent: true,
            per_data_set: true,
        }),
    );
    let mut driver2 = open_edit_driver(doc2, &rs2_id, 820.0);
    click_all(
        &mut driver2,
        &[
            "edit.transform.norm_zero.2",
            "edit.transform.norm_hundred.1",
            "edit.transform.norm_percent",
            "edit.transform.norm_per_dataset",
            "edit.transform.normalize.create_graph",
            "modal.ok",
        ],
    )?;
    assert_eq!(driver2.state().last_intent_error, None);
    let AnalysisKind::Transform(TransformAnalysisSpec::Normalize { ref zero_anchor, ref hundred_anchor, output_percent, per_data_set }) =
        driver2.state().app.document().result_sheet(&rs2_id).unwrap().analysis.kind
    else {
        panic!("expected Normalize spec");
    };
    assert_eq!(
        (zero_anchor, hundred_anchor, output_percent, per_data_set),
        (&NormalizeAnchor::FixedValue(0.0), &NormalizeAnchor::ColumnSum, false, false)
    );
    assert_eq!(driver2.state().app.document().graph_sheets.len(), 1);
    assert_eq!(driver2.state().app.document().graph_sheets[0].spec.primary_source_sheet_id, rs2_id);
    Ok(())
}

// ===========================================================================
// Format Axes, Transform Modals, and Correlation/Two-Group Diagnostics
// ===========================================================================

fn make_xy_and_graph_doc() -> Result<(ProjectDocument, SheetId, SheetId), String> {
    let (mut doc, xy_id) = seed_xy_doc(
        "GWF Gap Sweep Doc",
        "ds-xy",
        "XY Table",
        "Time (min)",
        &[10.0, 20.0, 30.0, 40.0],
        &[("Y1", &[20.0, 40.0, 60.0, 80.0]), ("Y2", &[5.0, 10.0, 15.0, 20.0])],
    )?;
    let gid = add_init_graph(&mut doc, &xy_id, "gs-xy", GraphKind::Xy)?;
    doc.select_in_navigator(&gid).map_err(|e| e.to_string())?;
    Ok((doc, xy_id, gid))
}

#[test]
fn gwf_18_format_axes_major_tick_interval_and_minor_ticks() -> TestRes {
    let (doc, _xy_id, gid) = make_xy_and_graph_doc()?;
    let app = new_human_app(doc);
    let mut driver = make_sync_driver(app, 1280.0, 800.0);
    open_graph_inspector(&mut driver, &gid, "axes")?;
    inspector_click(&mut driver, "inspector.graph.axes.target.Y")?;
    ensure_inspector_advanced(&mut driver, "axes")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.major_tick_interval")?;
    assert_widgets(&driver, &["inspector.graph.axes.major_tick_interval"])?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.minor_ticks_per_interval")?;
    assert_widgets(&driver, &["inspector.graph.axes.minor_ticks_per_interval"])?;
    assert_modal_parity(&driver, "GraphInspector Axes initial")?;

    // Invalid interval (<= 0) displays error and blocks commit.
    scroll_inspector_to(&mut driver, "inspector.graph.axes.major_tick_interval")?;
    set_textbox_and_commit(&mut driver, "inspector.graph.axes.major_tick_interval", "0")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.ticks_error")?;
    assert_widgets(&driver, &["inspector.graph.axes.ticks_error"])?;
    assert_eq!(driver.state().app.document().graph_sheet(&gid).ok_or("missing graph")?.spec.y_axis.segments[0].major_tick_interval, None);

    // Valid major tick interval = 5 and minor ticks = 9 via text + stepper.
    scroll_inspector_to(&mut driver, "inspector.graph.axes.major_tick_interval")?;
    set_textbox_and_commit(&mut driver, "inspector.graph.axes.major_tick_interval", "5")?;
    assert!(driver.frame_meta().find_by_widget_id("inspector.graph.axes.ticks_error").is_none());
    scroll_inspector_to(&mut driver, "inspector.graph.axes.minor_ticks_per_interval")?;
    set_textbox_and_commit(&mut driver, "inspector.graph.axes.minor_ticks_per_interval", "8")?;
    inspector_click(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    driver.advance_time(0.6);

    let gs = driver.state().app.document().graph_sheet(&gid).ok_or("missing graph after commit")?;
    assert_eq!((gs.spec.y_axis.segments[0].major_tick_interval, gs.spec.y_axis.segments[0].minor_ticks_per_interval), (Some(5.0), 9));
    Ok(())
}

#[test]
fn gwf_19_transform_modals_transpose_prune_and_select_and_transform() -> TestRes {
    let (mut doc, xy_id, _gid) = make_xy_and_graph_doc()?;
    let mv_ds = build_mv_sheet(
        "ds-mv",
        "MV Cohort",
        &[("Dose", VariableRole::Continuous), ("Arm", VariableRole::Categorical), ("Response", VariableRole::Continuous)],
        4,
        |mv| {
            for r in 0..4 {
                mv.variables[0].cells[r] = Cell::number(r as f64 + 1.0);
                mv.variables[1].cells[r] = Cell::text(if r % 2 == 0 { "A" } else { "B" });
                mv.variables[2].cells[r] = Cell::number(10.0 + (r as f64) * 5.0);
            }
        },
    )?;
    let mv_id = mv_ds.id.clone();
    doc.add_data_sheet(mv_ds).map_err(|e| e.to_string())?;
    doc.select_in_navigator(&xy_id).map_err(|e| e.to_string())?;
    let mut driver = make_human_sync_driver(doc, 1280.0, 800.0);

    let open_xform = |drv: &mut EguiHumanPathDriver<'_, ShellTestState>, sid: &SheetId, kind: TransformModalKind, label: &str| -> TestRes {
        drv.state_mut().intents.push(UiIntent::OpenTransformModal { sheet_id: sid.clone(), kind });
        commit_shell_intents(drv)?;
        assert_modal_parity(drv, label)
    };

    // 1. Standalone Transpose (`WF-55`) + Cmd+T re-entry.
    open_xform(&mut driver, &xy_id, TransformModalKind::Transpose, "Transpose modal")?;
    click_all(&mut driver, &["edit.transform.transpose.swap_titles", "modal.ok"])?;
    assert_eq!(driver.state().last_intent_error, None);
    let transpose_rs = driver
        .state()
        .app
        .document()
        .result_sheets
        .iter()
        .find(|rs| matches!(rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::Transpose { .. })))
        .ok_or("missing Transpose result sheet")?
        .clone();
    assert_eq!(transpose_rs.status, ResultStatus::UpToDate);
    assert_eq!(transpose_rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false }));

    open_edit_params_driver(&mut driver, &transpose_rs.id)?;
    click_all(&mut driver, &["edit.transform.transpose.swap_titles", "modal.ok"])?;
    assert_eq!(
        driver.state().app.document().result_sheet(&transpose_rs.id).ok_or("missing updated transpose")?.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: true })
    );

    // 2. Standalone PruneRows (`WF-06`): step K=2 -> K=3, enable average_window, commit.
    open_xform(&mut driver, &xy_id, TransformModalKind::PruneRows, "PruneRows modal")?;
    click_all(&mut driver, &["edit.transform.prune.every_k.plus", "edit.transform.prune.average_window", "modal.ok"])?;
    assert_eq!(driver.state().last_intent_error, None);
    let prune_rs = driver
        .state()
        .app
        .document()
        .result_sheets
        .iter()
        .find(|rs| matches!(rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::PruneRows { .. })))
        .ok_or("missing PruneRows result sheet")?;
    assert_eq!(prune_rs.status, ResultStatus::UpToDate);
    assert_eq!(prune_rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::PruneRows { every_k_rows: 3, average_window: true }));

    // 3. Standalone MV Filter & Transform (`WF-31`).
    open_xform(&mut driver, &mv_id, TransformModalKind::MvFilterAndTransform, "MvFilterAndTransform modal")?;
    set_textbox(&mut driver, "edit.transform.derived_title", "LogDose")?;
    set_textbox(&mut driver, "edit.transform.formula", "ln([Dose] + 1)")?;
    click_all(&mut driver, &["edit.transform.add_derived", "edit.tab.select_rows"])?;
    set_textbox(&mut driver, "edit.transform.filter_formula", "[Dose] > 1")?;
    click_all(&mut driver, &["edit.tab.select_cols", "edit.transform.col.1", "edit.tab.target_format", "edit.transform.target_archetype.grouped"])?;
    let rs_before = driver.state().app.document().result_sheets.len();
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_before + 1);
    let mv_rs = driver.state().app.document().result_sheets.last().ok_or("missing MV SelectAndTransform result")?;
    assert_eq!((mv_rs.status.clone(), mv_rs.analysis.selected_data_sets.clone()), (ResultStatus::UpToDate, vec![0, 2]));
    match &mv_rs.analysis.kind {
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, target_archetype, derived_columns, .. }) => {
            assert_eq!((filter_formula.as_deref(), *target_archetype, derived_columns.len()), (Some("[Dose] > 1"), TableKind::Grouped, 1));
            assert_eq!((derived_columns[0].title.as_str(), derived_columns[0].formula.as_str()), ("LogDose", "ln([Dose] + 1)"));
        }
        other => return Err(format!("expected SelectAndTransform, got {other:?}")),
    }

    // 4. Standalone Extract & Rearrange with typed role dropdowns, preview, validation, and Cmd+T reopen.
    open_xform(&mut driver, &mv_id, TransformModalKind::ExtractAndRearrange, "ExtractAndRearrange modal")?;
    click_all(&mut driver, &["edit.transform.target_archetype.column", "edit.transform.extract.include_prefixes", "edit.tab.data_arrangement"])?;
    assert_widgets(
        &driver,
        &[
            "edit.transform.extract.role.group",
            "edit.transform.extract.role.response",
            "edit.transform.extract.role.subject",
            "edit.transform.extract.preview",
        ],
    )?;
    assert!(driver.state().views.transform_modals.validation_error.is_some());
    assert!(!driver.frame_meta().find_by_widget_id("modal.ok").ok_or("missing modal.ok")?.enabled);
    click_all(
        &mut driver,
        &[
            "edit.transform.extract.role.group",
            "edit.transform.extract.role.group.opt.1",
            "edit.transform.extract.role.response",
            "edit.transform.extract.role.response.opt.1",
        ],
    )?;
    assert!(driver.state().views.transform_modals.validation_error.is_some());
    assert!(!driver.frame_meta().find_by_widget_id("modal.ok").ok_or("missing modal.ok")?.enabled);
    click_all(&mut driver, &["edit.transform.extract.role.response", "edit.transform.extract.role.response.opt.2"])?;
    assert_eq!(driver.state().views.transform_modals.validation_error, None);
    let preview_lbl = driver.frame_meta().find_by_widget_id("edit.transform.extract.preview").ok_or("missing preview")?.label.clone();
    assert!(preview_lbl.contains("Column") && preview_lbl.contains("2 rows"), "unexpected preview label: {preview_lbl}");
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    let ext_rs = driver.state().app.document().result_sheets.last().ok_or("missing ExtractAndRearrange result")?.clone();
    assert_eq!(ext_rs.status, ResultStatus::UpToDate);
    assert!(matches!(
        &ext_rs.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            target_archetype: TableKind::Column,
            include_variable_name_prefixes: true,
            roles: Some(r),
            ..
        }) if r.group == Some(curvebook_doc::ExtractColumnRef::Name(String::from("Arm")))
            && r.response == Some(curvebook_doc::ExtractColumnRef::Name(String::from("Response")))
    ));
    open_edit_params_driver(&mut driver, &ext_rs.id)?;
    assert!(driver.state().views.transform_modals.extract.include_prefixes);
    assert_eq!(driver.state().views.transform_modals.extract.roles.group, Some(curvebook_doc::ExtractColumnRef::Name(String::from("Arm"))));
    assert_eq!(driver.state().views.transform_modals.extract.roles.response, Some(curvebook_doc::ExtractColumnRef::Name(String::from("Response"))));
    click_all(&mut driver, &["edit.tab.data_arrangement", "modal.cancel"])?;

    // 5. Engine string shorthand `select_and_transform` parses `target_archetype` & `derived_columns`.
    let _ = run_sheet_cmd(
        &mut driver.state_mut().app,
        "transform.run",
        json!({
            "source_sheet_id": mv_id.as_str(),
            "kind": "select_and_transform",
            "target_archetype": "Grouped",
            "derived_columns": [{ "title": "Scaled", "formula": "[Response] * 2" }],
        }),
    )?;
    match &driver.state().app.document().result_sheets.last().ok_or("missing shorthand result")?.analysis.kind {
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { target_archetype, derived_columns, .. }) => {
            assert_eq!((*target_archetype, derived_columns.len(), derived_columns[0].title.as_str()), (TableKind::Grouped, 1, "Scaled"));
        }
        other => return Err(format!("expected SelectAndTransform shorthand, got {other:?}")),
    }
    Ok(())
}

#[test]
fn gwf_20_stats_modal_r7_correlation_sphericity_and_two_group_diagnostics() -> TestRes {
    let (doc, col_id) = seed_column_doc(
        "GWF-20 Stats Modals",
        "col-rm",
        "Paired Table",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("Ctrl", &[11.0, 12.0, 13.0, 14.0, 15.0]), ("Mid", &[13.4, 14.8, 16.2, 17.6, 19.0]), ("High", &[16.8, 18.6, 20.4, 22.2, 24.0])],
    )?;
    let mut app = new_human_app(doc);
    let doc_clone = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&doc_clone, &col_id));
    app.sync_views();
    let mut driver = make_sync_driver(app, 1280.0, 800.0);

    // R7 in AnalyzeSheet: heatmap checkbox enabled when all_pairs=true, disabled when unchecked.
    set_textbox(&mut driver, "analyze.search", "Correlation Matrix")?;
    driver.click_widget_id("analyze.entry.stats.corr_matrix")?;
    assert_modal_parity(&driver, "AnalyzeSheet Correlation")?;
    assert_widget_enabled(&driver, "analyze.correlation_all_pairs", true)?;
    assert_widget_enabled(&driver, "analyze.correlation.heatmap", true)?;
    let before_heat = driver.state().app.canvas_dialogs.analyze.mv_corr.correlation_heatmap;
    driver.click_widget_id("analyze.correlation.heatmap")?;
    assert_eq!(driver.state().app.canvas_dialogs.analyze.mv_corr.correlation_heatmap, !before_heat);
    driver.click_widget_id("analyze.correlation_all_pairs")?;
    assert!(!driver.state().app.canvas_dialogs.analyze.mv_corr.correlation_all_pairs);
    assert_widget_enabled(&driver, "analyze.correlation.heatmap", false)?;
    driver.click_widget_id("analyze.correlation_all_pairs")?;
    assert_widget_enabled(&driver, "analyze.correlation.heatmap", true)?;
    driver.click_widget_id("modal.cancel")?;

    // CorrelationMatrix EditAnalysisParameters R7 checkboxes (`edit.corr.*`).
    let corr_rs_id = run_sheet_cmd(
        &mut driver.state_mut().app,
        "stats.run",
        json!({ "source_sheet_id": col_id.as_str(), "kind": AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None }) }),
    )?;
    open_edit_params_driver(&mut driver, &corr_rs_id)?;
    assert_modal_parity(&driver, "EditParams CorrelationMatrix")?;
    assert_widget_enabled(&driver, "edit.corr.all_pairs", true)?;
    assert_widget_enabled(&driver, "edit.corr.heatmap", true)?;
    let ep_heat0 = driver.state().app.canvas_dialogs.edit_params.mv_corr.correlation_heatmap;
    driver.click_widget_id("edit.corr.heatmap")?;
    assert_eq!(driver.state().app.canvas_dialogs.edit_params.mv_corr.correlation_heatmap, !ep_heat0);
    driver.click_widget_id("edit.corr.all_pairs")?;
    assert!(!driver.state().app.canvas_dialogs.edit_params.mv_corr.correlation_all_pairs);
    assert_widget_enabled(&driver, "edit.corr.heatmap", false)?;
    driver.click_widget_id("modal.cancel")?;

    // Two-Group comparison diagnostics (`edit.diag.qq`, `edit.diag.shapiro`) + Welch R4 tab gate.
    let t_rs_id = run_sheet_cmd(
        &mut driver.state_mut().app,
        "stats.run",
        json!({
            "source_sheet_id": col_id.as_str(),
            "selected_data_sets": [0, 1],
            "kind": AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..TwoGroupSpec::default() }),
        }),
    )?;
    open_edit_params_driver(&mut driver, &t_rs_id)?;
    driver.click_widget_id("edit.tab.diagnostics")?;
    assert_modal_parity(&driver, "EditParams TwoGroup Diagnostics")?;
    let (qq0, chk0) =
        (driver.state().app.canvas_dialogs.edit_params.diag_qq_plot, driver.state().app.canvas_dialogs.edit_params.diag_assumption_checklist);
    click_all(&mut driver, &["edit.diag.qq", "edit.diag.shapiro"])?;
    assert_eq!(
        (driver.state().app.canvas_dialogs.edit_params.diag_qq_plot, driver.state().app.canvas_dialogs.edit_params.diag_assumption_checklist),
        (!qq0, !chk0)
    );
    driver.click_widget_id("edit.tab.experimental_design")?;
    if let Some(mut spec) = driver.state().app.canvas_dialogs.edit_params.draft.clone() {
        spec.kind = AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..TwoGroupSpec::default() });
        driver.state_mut().intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(spec) });
        commit_shell_intents(&mut driver)?;
    }
    assert_widget_enabled(&driver, "edit.tab.diagnostics", false)?;
    driver.click_widget_id("modal.cancel")?;

    // RM ANOVA Geisser-Greenhouse via `render_stat_params_modal` directly (stat_params.rs Options tab).
    let anova_rs_id = run_sheet_cmd(
        &mut driver.state_mut().app,
        "stats.run",
        json!({
            "source_sheet_id": col_id.as_str(),
            "kind": AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: true })),
        }),
    )?;
    let mut rm_app = driver.state().app.clone();
    let rm_doc = rm_app.document().clone();
    assert!(rm_app.canvas_dialogs.open_edit_parameters(&rm_doc, &anova_rs_id));
    rm_app.sync_views();
    let mut sp_driver = EguiHumanPathDriver::new(ShellTestState::new(rm_app), ViewportMetrics::new(1280.0, 800.0, 1.0), |ui, meta, st| {
        let tokens = Tokens::get(ui.ctx());
        let _ = render_stat_params_modal(ui.ctx(), &st.app, &mut st.views.stats_modals, &tokens, meta, &mut st.intents);
    });
    sp_driver.set_post_frame_hook(|st, settled| {
        if settled {
            st.app.egui_views = st.views.clone();
            let _ = st.intents.commit_if_settled(&mut st.app, false);
            st.views = st.app.egui_views.clone();
        } else {
            st.intents.clear();
        }
    });
    sp_driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    sp_driver.run_settled();
    sp_driver.click_widget_id("edit.tab.repeated_measures")?;
    assert_widget_enabled(&sp_driver, "edit.sphericity.geisser_greenhouse", true)?;
    sp_driver.click_widget_id("edit.sphericity.geisser_greenhouse")?;
    assert!(sp_driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind).is_some_and(
        |k| matches!(k, AnalysisKind::OneWayAnova(a) if matches!(a.method, OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })),
    ));
    sp_driver.state_mut().app.canvas_dialogs.edit_params.paired_or_matched = false;
    sync_app_to_driver(&mut sp_driver);
    assert_widget_enabled(&sp_driver, "edit.tab.repeated_measures", false)
}

// ===========================================================================
// One-Way ANOVA Human-Path Spike
// ===========================================================================

fn build_three_group_column_app() -> UiApp {
    let (doc, _) = seed_column_doc(
        "Core Spike",
        "col-spike",
        "Drug Dose Assay",
        ColumnDesignHint::UnpairedReplicates,
        &[("Control", &[10.0, 11.2, 9.8, 10.6, 10.4]), ("Treated", &[14.5, 15.1, 13.9, 14.8, 15.3]), ("HighDose", &[20.1, 21.0, 19.6, 20.8, 21.5])],
    )
    .expect("seed col-spike");
    new_shell_app(doc)
}

#[test]
fn r10_1_spike_analyze_and_edit_params_one_way_anova_human_path() {
    let mut h = EguiWfHarness::from_app(build_three_group_column_app(), default_viewport());
    h.assert_parity_and_layout("DataSheet").expect("DataSheet parity");

    h.click("toolbar.analyze").expect("click toolbar.analyze");
    assert!(matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }));
    h.assert_parity_and_layout("AnalyzeSheet").expect("AnalyzeSheet parity");
    if h.driver.frame_meta().find_by_widget_id("analyze.entry.stats.one_way_anova").is_none()
        && let Some(anchor) =
            h.driver.frame_meta().find_by_widget_id("analyze.search").map(|e| Pos2::new(e.clipped_rect.center().x, e.clipped_rect.bottom() + 80.0))
    {
        let _ = h.driver.wheel_at(anchor, Vec2::new(0.0, -180.0));
    }
    h.click("analyze.entry.stats.one_way_anova").expect("click one_way_anova");
    h.click("modal.ok").expect("confirm AnalyzeSheet");
    assert!(h.app().canvas_dialogs.edit_params.pending_create);
    assert_eq!(h.app().document().result_sheets.len(), 0);
    h.click("modal.ok").expect("confirm EditAnalysisParameters");
    assert_eq!((&h.app().canvas_dialogs.active_dialog, h.app().document().result_sheets.len()), (&ActiveDialog::None, 1));
    let rs_id = h.app().document().result_sheets[0].id.clone();
    assert_eq!(h.app().document().active_sheet_id.as_ref(), Some(&rs_id));
    h.assert_parity_and_layout("ResultSheet").expect("ResultSheet parity");

    // Cmd+T on ResultSheet -> EditAnalysisParameters + backdrop capture + focus trap.
    h.open_cmd_t().expect("Cmd+T");
    h.assert_parity_and_layout("EditAnalysisParameters").expect("EditAnalysisParameters parity");
    let res_before = h.app().document().result_sheets.len();
    h.driver.click_at(Pos2::new(8.0, 20.0)).expect("backdrop click");
    assert!(matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    assert_eq!(h.app().document().result_sheets.len(), res_before);
    for mods in [
        KeyModifiers::default(),
        KeyModifiers::default(),
        KeyModifiers::default(),
        KeyModifiers::default(),
        KeyModifiers::default(),
        KeyModifiers { shift: true, ..Default::default() },
    ] {
        h.driver.press_key("Tab", mods).expect("Tab inside modal");
        assert!(matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    }

    // Uncheck Assume Gaussian -> R2 disables Tukey + tooltip on hover -> OK switches to Kruskal-Wallis.
    h.click("edit.assume_gaussian").expect("toggle Assume Gaussian off");
    assert!(!h.app().canvas_dialogs.edit_params.assume_gaussian);
    h.click("edit.tab.multiple_comparisons").expect("Multiple Comparisons tab");
    let tukey = h.driver.frame_meta().find_by_widget_id("edit.post_hoc.tukey").cloned().expect("tukey control");
    assert!(!tukey.enabled, "R2 must disable Tukey when nonparametric");
    let expected_prefix: String = tukey.disabled_reason.expect("disabled reason").chars().take(12).collect();
    h.driver.hover_widget_id("edit.post_hoc.tukey").expect("hover disabled tukey");
    let tooltips = h.driver.visible_tooltip_texts();
    assert!(tooltips.iter().any(|t| t.contains("disabled") || t.contains(&expected_prefix)), "got {tooltips:?}");

    h.click("modal.ok").expect("confirm EditAnalysisParameters");
    assert_eq!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None);
    assert!(h.app().document().result_sheet(&rs_id).is_some_and(|rs| rs.title().contains("Kruskal-Wallis")));
    assert_input_to_paint_budget(&h, 50.0).expect("input-to-paint budget");
}

#[test]
fn cb097_saved_defaults_preserve_columns_and_equations_across_tables() {
    use curvebook_doc::{
        AnalysisSpec, ConfidenceLevel, DataSheet, FitMethod, GlmFamily, GlmSpec, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec,
        NonlinearFitSpec, OneWayAnovaSpec, TableArchetype,
    };

    // 1. GLM: saved default copies family/VIF/confidence while keeping the new table's response & predictor columns.
    let mut doc = ProjectDocument::new("Saved Defaults GLM+NL").unwrap();
    let mut mv = MultipleVariablesTable::new(4, 4).unwrap();
    for (idx, var) in mv.variables.iter_mut().enumerate() {
        var.title = format!("V{idx}");
        for (r, c) in var.cells.iter_mut().enumerate() {
            *c = Cell::number((r + idx + 1) as f64);
        }
    }
    doc.add_data_sheet(DataSheet::new("mv-1", "MV1", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    let mut saved_glm = AnalysisSpec::new(
        "saved-glm",
        "mv-other",
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Poisson,
            response_column: 0,
            predictor_columns: vec![1],
            compute_vif: false,
            ..GlmSpec::default()
        }),
    )
    .unwrap();
    saved_glm.confidence_level = ConfidenceLevel::from_percent(99.0).unwrap();

    let create_glm = AnalysisSpec::new(
        "pending-glm",
        "mv-1",
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 3,
            predictor_columns: vec![2],
            compute_vif: true,
            ..GlmSpec::default()
        }),
    )
    .unwrap();

    let mut app = UiApp::from_session(Session::from_document(doc.clone()));
    app.egui_views.stats_modals.saved_defaults.push(saved_glm);
    let doc_snap = app.document().clone();
    app.canvas_dialogs.open_edit_parameters_for_create(&doc_snap, create_glm, None);
    let mut drv = make_sync_driver(app, 1120.0, 760.0);
    drv.run_settled();
    let glm_draft = drv.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("glm draft");
    assert_eq!(glm_draft.confidence_level, ConfidenceLevel::from_percent(99.0).unwrap());
    let AnalysisKind::GeneralizedLinearModel(ref glm) = glm_draft.kind else {
        panic!("expected GLM");
    };
    assert_eq!(glm.family, GlmFamily::Poisson);
    assert!(!glm.compute_vif);
    assert_eq!(glm.response_column, 3, "response column chosen on new table must be preserved");
    assert_eq!(glm.predictor_columns, vec![2], "predictor columns chosen on new table must be preserved");

    // 2. NonlinearRegression: saved default preserves new equation_id, mv_x_columns, mv_y_column while applying fit method.
    let mut saved_nl_spec = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    saved_nl_spec.method = FitMethod::RobustCauchy;
    saved_nl_spec.mv_x_columns = vec![0];
    saved_nl_spec.mv_y_column = Some(1);
    let saved_nl = AnalysisSpec::new("saved-nl", "mv-other", AnalysisKind::NonlinearRegression(Box::new(saved_nl_spec))).unwrap();

    let mut create_nl_spec = NonlinearFitSpec::new("exponential_one_phase_decay");
    create_nl_spec.mv_x_columns = vec![2];
    create_nl_spec.mv_y_column = Some(3);
    let create_nl = AnalysisSpec::new("pending-nl", "mv-1", AnalysisKind::NonlinearRegression(Box::new(create_nl_spec))).unwrap();

    let mut app_nl = UiApp::from_session(Session::from_document(doc));
    app_nl.egui_views.fit_modal.saved_default_spec = Some(saved_nl);
    let doc_snap = app_nl.document().clone();
    app_nl.canvas_dialogs.open_edit_parameters_for_create(&doc_snap, create_nl, None);
    let mut drv_nl = make_sync_driver(app_nl, 1120.0, 760.0);
    drv_nl.run_settled();
    let AnalysisKind::NonlinearRegression(ref nl) = drv_nl.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("nl draft").kind else {
        panic!("expected NonlinearRegression");
    };
    assert_eq!(nl.method, FitMethod::RobustCauchy);
    assert_eq!(nl.equation_id, "exponential_one_phase_decay", "chosen equation_id must survive saved default");
    assert_eq!(nl.mv_x_columns, vec![2]);
    assert_eq!(nl.mv_y_column, Some(3));

    // 3. OneWayAnova: Dunnett control_column = 0 saved on full table is sanitized onto selected [1, 2].
    let (doc_anova, col_sid) = seed_column_doc(
        "ANOVA Default",
        "col-anova",
        "Cols",
        ColumnDesignHint::UnpairedReplicates,
        &[("Excluded", &[1.0, 2.0, 3.0]), ("Ctrl", &[4.0, 5.0, 6.0]), ("Treated", &[8.0, 9.0, 10.0])],
    )
    .unwrap();
    let mut app_anova = UiApp::from_session(Session::from_document(doc_anova));
    let saved_anova = AnalysisSpec::new(
        "saved-anova",
        "col-other",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                threshold: 0.01,
                ..MultiplicitySpec::default()
            },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let mut create_anova = AnalysisSpec::new("pending-anova", col_sid, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    create_anova.selected_data_sets = vec![1, 2];
    app_anova.egui_views.anova_modal.saved_default_spec = Some(saved_anova);
    let doc_snap = app_anova.document().clone();
    app_anova.canvas_dialogs.open_edit_parameters_for_create(&doc_snap, create_anova, None);
    let mut drv_anova = make_sync_driver(app_anova, 1120.0, 760.0);
    drv_anova.run_settled();
    let AnalysisKind::OneWayAnova(ref an) = drv_anova.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("anova draft").kind else {
        panic!("expected OneWayAnova");
    };
    assert!((an.multiplicity.threshold - 0.01).abs() < 1e-12);
    assert_eq!(an.multiplicity.method, MultiplicityMethod::Dunnett { control_column: 1 });
}

#[test]
fn cb099_dunnett_defaults_and_cycles_within_analyzed_columns_and_blocks_invalid_control() {
    use curvebook_doc::{AnalysisSpec, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec};
    use curvebook_ui_egui::egui_shell::StatParamsIntent;
    use curvebook_ui_egui::modal_predicates::evaluate_dialog_button;

    let (doc, col_sid) = seed_column_doc(
        "Dunnett",
        "col-dunnett",
        "Cols",
        ColumnDesignHint::UnpairedReplicates,
        &[("Excluded", &[1.0, 2.0, 3.0]), ("Ctrl", &[4.0, 5.0, 6.0]), ("Treated", &[8.0, 9.0, 10.0])],
    )
    .unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    let mut spec = AnalysisSpec::new("pending-dunnett", col_sid, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    spec.selected_data_sets = vec![1, 2];

    let doc_snap = app.document().clone();
    app.canvas_dialogs.open_edit_parameters_for_create(&doc_snap, spec, None);
    assert_eq!(app.canvas_dialogs.edit_params.control_column, 1, "must default to first analyzed column");

    let mut intents = PendingUiIntents::new();
    intents.push(UiIntent::StatParams(StatParamsIntent::SetCompareAgainstControl { enabled: true }));
    intents.commit_if_settled(&mut app, false).unwrap();
    assert_eq!(app.canvas_dialogs.edit_params.control_column, 1);

    // Cycle twice: must alternate strictly across [1, 2], never excluded column 0.
    intents.push(UiIntent::StatParams(StatParamsIntent::CycleControlColumn));
    intents.commit_if_settled(&mut app, false).unwrap();
    assert_eq!(app.canvas_dialogs.edit_params.control_column, 2);
    intents.push(UiIntent::StatParams(StatParamsIntent::CycleControlColumn));
    intents.commit_if_settled(&mut app, false).unwrap();
    assert_eq!(app.canvas_dialogs.edit_params.control_column, 1);

    // Force invalid excluded control column 0 -> OK disabled & commit refused rather than saving Failed ResultSheet.
    if let Some(d) = &mut app.canvas_dialogs.edit_params.draft {
        d.update_kind(AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }));
    }
    let ok_en = evaluate_dialog_button(&app.canvas_dialogs, app.document(), "ok").expect("ok button enablement");
    assert!(!ok_en.enabled);
    assert!(ok_en.disabled_reason.as_deref().is_some_and(|r| r.contains("analyzed columns")));

    let err = curvebook_ui_egui::control_io::host_routing::commit_active_modal_dialog(&mut app, |_, _| Err(String::new())).unwrap_err();
    assert!(err.contains("analyzed columns"));
    assert_eq!(app.document().result_sheets.len(), 0);
}

#[test]
fn cb100_cb103_cb064_posthoc_memory_rank_plot_and_rank_alternatives() -> TestRes {
    use crate::helpers::has_widget;
    use curvebook_doc::{CellValue, MultiplicitySpec};
    use curvebook_ui_egui::egui_shell::StatParamsIntent;
    // CB-100 via real StatParamsIntent path: switching ANOVA method to Kruskal-Wallis and back restores Bonferroni / None.
    let (doc_anova, col_a_sid) = seed_column_doc(
        "PostHoc Memory",
        "col-ph",
        "Cols",
        ColumnDesignHint::UnpairedReplicates,
        &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0]), ("C", &[7.0, 8.0, 9.0])],
    )
    .unwrap();
    let mut app_ph = UiApp::from_session(Session::from_document(doc_anova));
    let mut spec_ph = AnalysisSpec::new(
        "pending-ph",
        col_a_sid,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    spec_ph.selected_data_sets = vec![0, 1, 2];
    let snap = app_ph.document().clone();
    app_ph.canvas_dialogs.open_edit_parameters_for_create(&snap, spec_ph, None);
    let mut intents = PendingUiIntents::new();
    intents.push(UiIntent::StatParams(StatParamsIntent::SetOneWayMethod { method: String::from("kruskal_wallis") }));
    intents.commit_if_settled(&mut app_ph, false).unwrap();
    intents.push(UiIntent::StatParams(StatParamsIntent::SetOneWayMethod { method: String::from("ordinary_anova") }));
    intents.commit_if_settled(&mut app_ph, false).unwrap();
    assert!(matches!(
        &app_ph.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
        AnalysisKind::OneWayAnova(a) if a.multiplicity.method == MultiplicityMethod::Bonferroni
    ));

    // CB-103: Graph ranks creates `col-mw_ranks_data` with pooled ranks 1..=N and plots it on `col-mw_ranks`.
    let (mut doc_mw, mw_sid) =
        seed_column_doc("Ranks", "col-mw", "Col", ColumnDesignHint::UnpairedReplicates, &[("Low", &[100.0, 200.0]), ("High", &[900.0, 990.0])])
            .unwrap();
    let rs_mw = ResultSheet::new(
        AnalysisSpec::new(
            "res-mw",
            mw_sid,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..Default::default() }),
        )
        .unwrap(),
    )
    .unwrap();
    doc_mw.add_result_sheet(rs_mw.clone()).unwrap();
    let mut app_mw = UiApp::from_session(Session::from_document(doc_mw));
    app_mw.canvas_dialogs.edit_params.open_for_result(&rs_mw);
    app_mw.canvas_dialogs.edit_params.graph_ranks = true;
    let rank_intents = app_mw.canvas_dialogs.edit_params.commit_intents(Some(app_mw.document()));
    for i in rank_intents {
        app_mw.execute_command(&i.command_id, i.params).map_err(|e| e.to_string())?;
    }
    let rank_ds = app_mw.document().data_sheet(&SheetId::new("col-mw_ranks_data")).ok_or("missing col-mw_ranks_data")?;
    let TableArchetype::Column(rank_col) = &rank_ds.archetype else {
        return Err(String::from("expected Column archetype for ranks data"));
    };
    let vals: Vec<Option<f64>> = (0..2)
        .flat_map(|c| {
            (0..2).map(move |r| match rank_col.data_sets[c].cells[r][0].value {
                CellValue::Number(v) => Some(v),
                _ => None,
            })
        })
        .collect();
    assert_eq!(vals, vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0)]);
    let rank_gs = app_mw.document().graph_sheet(&SheetId::new("col-mw_ranks")).ok_or("missing col-mw_ranks")?;
    assert_eq!(rank_gs.spec.primary_source_sheet_id, SheetId::new("col-mw_ranks_data"));

    // CB-064 UI hook: MannWhitneyU exposes alternative hypothesis radios (`edit.tg.alt.*`) and KS hides legacy two-tailed checkbox.
    for (method, expect_alt, expect_legacy_two_tailed) in [
        (TwoGroupMethod::MannWhitneyU, true, false),
        (TwoGroupMethod::OneSampleWilcoxon { hypothetical: 0.0 }, true, false),
        (TwoGroupMethod::KolmogorovSmirnov, false, false),
    ] {
        let mut doc_tg = app_mw.document().clone();
        let rs_tg = ResultSheet::new(
            AnalysisSpec::new("res-tg", "col-mw", AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() })).unwrap(),
        )
        .unwrap();
        doc_tg.result_sheets.clear();
        doc_tg.add_result_sheet(rs_tg).unwrap();
        let driver = open_edit_driver(doc_tg, &SheetId::new("res-tg"), 820.0);
        let has_alt = has_widget(&driver, "edit.tg.alt.greater");
        let has_legacy = has_widget(&driver, "edit.tg.two_tailed");
        assert_eq!((has_alt, has_legacy), (expect_alt, expect_legacy_two_tailed), "method={method:?}");
    }
    Ok(())
}

#[test]
fn n9_save_as_default_honest_scope_and_reopen_comparison() -> TestRes {
    let (mut doc, col_a) = seed_column_doc(
        "Default Scope",
        "col-a",
        "Cohort A",
        ColumnDesignHint::UnpairedReplicates,
        &[("Ctrl", &[1.0, 2.0, 3.0]), ("DrugX", &[4.0, 5.0, 6.0]), ("DrugY", &[7.0, 8.0, 9.0])],
    )?;
    let (doc_b, col_b) = seed_column_doc(
        "Default Scope B",
        "col-b",
        "Cohort B",
        ColumnDesignHint::UnpairedReplicates,
        &[("Vehicle", &[2.0, 3.0]), ("HighDose", &[9.0, 10.0]), ("Mid", &[5.0, 6.0]), ("Low", &[3.0, 4.0])],
    )?;
    doc.add_data_sheet(doc_b.data_sheet(&col_b).ok_or("missing col-b")?.clone()).map_err(|e| e.to_string())?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.execute_command("analysis.run", json!({ "source_sheet_id": "col-a", "sheet_id": "res-a", "kind": "unpaired_t" }))
        .map_err(|e| e.to_string())?;
    app.sync_views();

    // 1. Open create TwoGroupComparison on col-a, choose WelchT; Save as Default button is retired so
    //    subsequent analyses start from clean built-in defaults without leaking across cohorts.
    let mut tg_a = AnalysisSpec::new("Cohort A Stats", col_a.clone(), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    tg_a.id = SheetId::new("pending-tg-a");
    tg_a.selected_data_sets = vec![0, 1];
    tg_a.custom_title = Some(String::from("Title From A"));
    let snap = app.document().clone();
    app.canvas_dialogs.open_edit_parameters_for_create(&snap, tg_a, None);
    let mut drv = make_sync_driver(app, 1120.0, 760.0);
    drv.run_settled();
    drv.click_widget_id("edit.tg.welch_t")?;
    assert!(drv.frame_meta().find_by_widget_id("dialog.button.save_default").is_none(), "Save as Default footer button must be removed");
    drv.click_widget_id("modal.cancel")?;

    // 2. Saved defaults still apply (persisted descriptive defaults share this path): seed a WelchT default
    //    bound to col-a, then open create on col-b with distinct selected_data_sets and custom_title ->
    //    only the method applies; table bindings and title must not leak.
    let mut saved_tg = AnalysisSpec::new(
        "Saved From A",
        col_a.clone(),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..TwoGroupSpec::default() }),
    )
    .unwrap();
    saved_tg.selected_data_sets = vec![0, 1];
    saved_tg.custom_title = Some(String::from("Title From A"));
    drv.state_mut().app.egui_views.stats_modals.saved_defaults.push(saved_tg);
    let mut tg_b = AnalysisSpec::new("Cohort B Stats", col_b.clone(), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    tg_b.id = SheetId::new("pending-tg-b");
    tg_b.selected_data_sets = vec![1, 3];
    tg_b.custom_title = Some(String::from("Cohort B Custom"));
    let snap_b = drv.state().app.document().clone();
    drv.state_mut().app.canvas_dialogs.open_edit_parameters_for_create(&snap_b, tg_b, None);
    sync_app_to_driver(&mut drv);
    let draft_b = drv.state().app.canvas_dialogs.edit_params.draft.as_ref().ok_or("missing draft_b")?;
    assert_eq!(draft_b.source_sheet_id.as_ref(), Some(&col_b), "source_sheet_id must NOT leak from saved default");
    assert_eq!(draft_b.selected_data_sets, vec![1, 3], "selected_data_sets must NOT leak from saved default");
    assert_eq!(draft_b.custom_title.as_deref(), Some("Cohort B Custom"), "custom_title must NOT leak from saved default");
    assert!(matches!(draft_b.kind, AnalysisKind::TwoGroupComparison(ref t) if t.method == TwoGroupMethod::WelchT));
    drv.click_widget_id("modal.cancel")?;

    // 2b. Replacing the persisted descriptive default keeps one saved default per kind and leaves others alone.
    for _ in 0..2 {
        drv.state_mut().app.set_saved_descriptive_default(Some(curvebook_doc::DescriptiveSpec::default()));
    }
    let saved = &drv.state().app.egui_views.stats_modals.saved_defaults;
    assert_eq!(saved.iter().filter(|d| matches!(d.kind, AnalysisKind::DescriptiveStats(_))).count(), 1, "one descriptive default");
    assert_eq!(saved.iter().filter(|d| matches!(d.kind, AnalysisKind::TwoGroupComparison(_))).count(), 1, "two-group default kept");

    // 3. Edit an existing ResultSheet -> no Save as Default button rendered in edit mode either.
    open_edit_params_driver(&mut drv, &SheetId::new("res-a"))?;
    assert!(drv.frame_meta().find_by_widget_id("dialog.button.save_default").is_none());
    Ok(())
}

#[test]
fn edit_params_show_significance_stars_toggle() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::ResultCell;

    let metrics = ViewportMetrics::new(1120.0, 760.0, 1.0);
    let (mut app, col_id) = seed_column_anova_app(true)?;
    let _ = app.execute_command(
        "analysis.run",
        json!({ "sheet_id": "res-stars", "source_sheet_id": col_id.as_str(), "kind": "one_way_anova", "multiplicity": "tukey" }),
    )?;
    let rs_id = SheetId::try_new("res-stars")?;
    {
        let rs = app.document().result_sheet(&rs_id).ok_or("missing res-stars")?;
        assert!(!rs.analysis.show_significance_stars, "show_significance_stars must default to false");
        let p_cells: Vec<&str> = rs
            .tabs
            .iter()
            .flat_map(|t| t.rows.iter().flatten())
            .filter_map(|c| match c {
                ResultCell::PValue { stars, .. } => Some(stars.as_str()),
                _ => None,
            })
            .collect();
        assert!(!p_cells.is_empty(), "expected at least one PValue cell");
        assert!(p_cells.iter().all(|s| s.is_empty()), "default PValue cells must not carry stars: {p_cells:?}");
    }

    // Open Edit Analysis Parameters -> Options -> toggle edit.pval.show_stars ON -> commit.
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&snap, &rs_id));
    let mut drv = make_shell_driver(app, metrics);
    drv.click_widget_id("edit.tab.options")?;
    let chk = drv.frame_meta().find_by_widget_id("edit.pval.show_stars").ok_or("missing edit.pval.show_stars")?;
    assert!(chk.enabled, "edit.pval.show_stars must be enabled");
    drv.click_widget_id("edit.pval.show_stars")?;
    assert!(
        drv.state().app.canvas_dialogs.edit_params.draft.as_ref().is_some_and(|d| d.show_significance_stars),
        "draft.show_significance_stars must toggle true"
    );
    let commit = drv.state().app.canvas_dialogs.edit_params.commit_intent().ok_or("missing commit_intent")?;
    assert_eq!(commit.command_id, "analysis.updateParams");
    assert_eq!(commit.params.get("show_significance_stars"), Some(&json!(true)));
    drv.click_widget_id("modal.ok")?;
    {
        let rs = drv.state().app.document().result_sheet(&rs_id).ok_or("missing res-stars after commit")?;
        assert!(rs.analysis.show_significance_stars, "committed ResultSheet must enable show_significance_stars");
        let p_cells: Vec<&str> = rs
            .tabs
            .iter()
            .flat_map(|t| t.rows.iter().flatten())
            .filter_map(|c| match c {
                ResultCell::PValue { stars, .. } => Some(stars.as_str()),
                _ => None,
            })
            .collect();
        assert!(p_cells.iter().any(|s| !s.is_empty()), "opt-in show_significance_stars must populate stars: {p_cells:?}");
    }

    // Re-open -> toggle edit.pval.show_stars OFF -> commit -> stars cleared.
    let snap2 = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&snap2, &rs_id));
    drv.run_settled();
    drv.click_widget_id("edit.tab.options")?;
    drv.click_widget_id("edit.pval.show_stars")?;
    drv.click_widget_id("modal.ok")?;
    {
        let rs = drv.state().app.document().result_sheet(&rs_id).ok_or("missing res-stars after disable")?;
        assert!(!rs.analysis.show_significance_stars, "disabling show_significance_stars must persist");
        let p_cells: Vec<&str> = rs
            .tabs
            .iter()
            .flat_map(|t| t.rows.iter().flatten())
            .filter_map(|c| match c {
                ResultCell::PValue { stars, .. } => Some(stars.as_str()),
                _ => None,
            })
            .collect();
        assert!(p_cells.iter().all(|s| s.is_empty()), "disabling show_significance_stars must clear stars: {p_cells:?}");
    }
    Ok(())
}

#[test]
fn modal_progressive_disclosures_collapse_by_default_and_auto_expand_on_non_default_edit() -> TestRes {
    // 1. Fit modal: Advanced disclosures start collapsed on default fit, auto-expand on non-default edit,
    //    and display a modified count when manually collapsed.
    let (xy_doc, xy_id) =
        seed_xy_doc("Fit Disclosure", "xy-disc", "Dose", "X", &[-9.0, -8.0, -7.0, -6.0, -5.0], &[("Y", &[5.0, 12.0, 48.0, 86.0, 96.0])])?;
    let mut fit_app = new_human_app(xy_doc);
    let fit_rs_id = run_sheet_cmd(
        &mut fit_app,
        "analysis.run",
        json!({ "source_sheet_id": xy_id.as_str(), "kind": "nonlinear_regression", "equation_id": "log_agonist_vs_response_4pl" }),
    )?;
    let snap = fit_app.document().clone();
    assert!(fit_app.canvas_dialogs.open_edit_parameters(&snap, &fit_rs_id));
    let mut fit_drv = make_sync_driver(fit_app, 1280.0, 800.0);

    fit_drv.click_widget_id("fit.tab.output")?;
    assert_eq!(fit_drv.frame_meta().find_by_widget_id("fit.conf.95").map(|n| n.role.as_str()), Some("radio"), "CI level must use radio circles");
    assert!(fit_drv.frame_meta().find_by_widget_id("fit.out.unstable").is_none(), "duplicate fit.out.unstable must be removed");
    assert!(fit_drv.frame_meta().find_by_widget_id("fit.out.cov_tab").is_none(), "Output Advanced must start collapsed");
    fit_drv.click_widget_id("fit.output.advanced_toggle")?;
    assert!(fit_drv.frame_meta().find_by_widget_id("fit.out.cov_tab").is_some(), "expanding Output Advanced must reveal cov_tab");
    fit_drv.click_widget_id("fit.out.cov_tab")?;
    // Identifiability can be turned on and back off from the segmented row.
    let ident_of =
        |drv: &EguiHumanPathDriver<'static, ShellTestState>| match drv.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind) {
            Some(AnalysisKind::NonlinearRegression(nl)) => Some((nl.effective_identifiability_mode(), nl.identify_unstable_parameters)),
            _ => None,
        };
    fit_drv.click_widget_id("fit.ident.unstable")?;
    assert_eq!(ident_of(&fit_drv), Some((Some(curvebook_doc::IdentifiabilityMode::IdentifyUnstableParameters), true)));
    fit_drv.click_widget_id("fit.ident.off")?;
    assert_eq!(ident_of(&fit_drv), Some((None, false)), "Off must clear identifiability diagnostics");
    fit_drv.click_widget_id("fit.output.advanced_toggle")?;
    let collapsed_out = fit_drv.frame_meta().find_by_widget_id("fit.output.advanced_toggle").ok_or("missing output toggle")?;
    assert!(collapsed_out.label.contains("1 modified"), "expected modified badge on collapsed Output Advanced, got `{}`", collapsed_out.label);

    fit_drv.click_widget_id("fit.tab.weight")?;
    assert!(fit_drv.frame_meta().find_by_widget_id("fit.conv.strict").is_none(), "Weight Advanced must start collapsed");
    fit_drv.click_widget_id("fit.weight.advanced_toggle")?;
    let wt_sc = fit_drv.state().dialog_rect_pt.ok_or("fit weight rect")?.center();
    for _ in 0..6 {
        if fit_drv.frame_meta().find_by_widget_id("fit.conv.strict").is_some() {
            break;
        }
        fit_drv.wheel_at(wt_sc, egui::vec2(0.0, -180.0))?;
    }
    fit_drv.click_widget_id("fit.conv.strict")?;
    fit_drv.click_widget_id("modal.ok")?;

    // Re-open edited fit: both Output and Weight Advanced must auto-expand because non-default options are active.
    let snap2 = fit_drv.state().app.document().clone();
    assert!(fit_drv.state_mut().app.canvas_dialogs.open_edit_parameters(&snap2, &fit_rs_id));
    fit_drv.run_settled();
    fit_drv.click_widget_id("fit.tab.output")?;
    assert!(fit_drv.frame_meta().find_by_widget_id("fit.out.cov_tab").is_some(), "Output Advanced must auto-expand on non-default edit");
    fit_drv.click_widget_id("fit.tab.weight")?;
    assert!(fit_drv.state().views.fit_modal.weight_advanced_open, "Weight Advanced must auto-expand on non-default edit");
    let wt_sc2 = fit_drv.state().dialog_rect_pt.ok_or("fit weight rect 2")?.center();
    for _ in 0..6 {
        if fit_drv.frame_meta().find_by_widget_id("fit.conv.strict").is_some() {
            break;
        }
        fit_drv.wheel_at(wt_sc2, egui::vec2(0.0, -180.0))?;
    }
    assert!(fit_drv.frame_meta().find_by_widget_id("fit.conv.strict").is_some(), "Weight Advanced controls must render when auto-expanded");
    fit_drv.click_widget_id("modal.cancel")?;

    // 2. One-Way ANOVA modal: secondary post-hoc methods start collapsed, auto-expand when editing Scheffe,
    //    and Options no longer duplicates Greenhouse-Geisser.
    let mut anova_app = build_three_group_column_app();
    let col_id = anova_app.document().data_sheets[0].id.clone();
    let anova_rs_id = run_sheet_cmd(
        &mut anova_app,
        "analysis.run",
        json!({ "source_sheet_id": col_id.as_str(), "kind": "one_way_anova", "multiplicity": "tukey" }),
    )?;
    let snap_a = anova_app.document().clone();
    assert!(anova_app.canvas_dialogs.open_edit_parameters(&snap_a, &anova_rs_id));
    let mut anova_drv = make_sync_driver(anova_app, 1280.0, 800.0);
    anova_drv.click_widget_id("edit.tab.options")?;
    assert!(anova_drv.frame_meta().find_by_widget_id("edit.sphericity.geisser_greenhouse").is_none(), "Options must not duplicate GG");
    anova_drv.click_widget_id("edit.tab.multiple_comparisons")?;
    assert!(anova_drv.frame_meta().find_by_widget_id("edit.post_hoc.tukey").is_some());
    assert!(anova_drv.frame_meta().find_by_widget_id("edit.post_hoc.scheffe").is_none(), "More methods must start collapsed");
    anova_drv.click_widget_id("edit.post_hoc.more_toggle")?;
    anova_drv.click_widget_id("edit.post_hoc.scheffe")?;
    anova_drv.click_widget_id("modal.ok")?;

    let snap_a2 = anova_drv.state().app.document().clone();
    assert!(anova_drv.state_mut().app.canvas_dialogs.open_edit_parameters(&snap_a2, &anova_rs_id));
    anova_drv.run_settled();
    anova_drv.click_widget_id("edit.tab.multiple_comparisons")?;
    assert!(anova_drv.frame_meta().find_by_widget_id("edit.post_hoc.scheffe").is_some(), "More methods must auto-expand for Scheffe");
    anova_drv.click_widget_id("modal.cancel")?;
    Ok(())
}

#[test]
fn export_figure_disclosure_and_tiff_compression_preserve_state() -> TestRes {
    let mut exp_app = build_three_group_column_app();
    let exp_col_id = exp_app.document().data_sheets[0].id.clone();
    let gid = run_sheet_cmd(&mut exp_app, "graph.create", json!({ "data_sheet_id": exp_col_id.as_str(), "kind": "column" }))?;
    exp_app.canvas_dialogs.open_export_figure(&gid);
    exp_app.sync_views();
    let mut exp_drv = make_sync_driver(exp_app, 1280.0, 800.0);
    assert!(
        exp_drv.frame_meta().find_by_widget_id("export.save_as_default").is_none(),
        "Export Figure should be sticky instead of showing Save as default"
    );
    assert!(exp_drv.frame_meta().find_by_widget_id("export.fmt.tiff").is_some());
    assert!(exp_drv.frame_meta().find_by_widget_id("export.fmt.tiff_deflate").is_none(), "TIFF compression must stay hidden until TIFF is selected");
    assert!(exp_drv.frame_meta().find_by_widget_id("export.fmt.emf").is_none(), "More options must start collapsed");
    exp_drv.click_widget_id("export.fmt.tiff")?;
    assert!(exp_drv.frame_meta().find_by_widget_id("export.fmt.tiff_deflate").is_some(), "selecting TIFF must reveal compression options");
    for wid in ["export.fmt.tiff_lzw", "export.fmt.png", "export.fmt.tiff"] {
        exp_drv.click_widget_id(wid)?;
    }
    assert_eq!(
        exp_drv.state().app.canvas_dialogs.export_figure.format,
        curvebook_ui_egui::dialogs_canvas::ExportFigureFormat::Tiff(curvebook_render::TiffCompression::Lzw)
    );
    let disclosure_id = "export.more_options_toggle";
    for open in [false, true] {
        if open {
            exp_drv.click_widget_id(disclosure_id)?;
        }
        let id = exp_drv.frame_meta().find_by_widget_id(disclosure_id).ok_or("missing More options disclosure")?.accesskit_id;
        let tree = exp_drv.accesskit_tree().ok_or("missing AccessKit tree")?;
        let (_, node) = tree.nodes.iter().find(|(node_id, _)| *node_id == id).ok_or("missing AccessKit disclosure node")?;
        assert_eq!(node.is_expanded(), Some(open));
    }
    assert!(exp_drv.frame_meta().find_by_widget_id("export.fmt.emf").is_some(), "expanding More options must reveal EMF");
    assert!(exp_drv.frame_meta().find_by_widget_id("export.cs.srgb").is_some(), "expanding More options must reveal Color Space");
    exp_drv.click_widget_id("export.fmt.svg")?;
    exp_drv.click_widget_id("modal.ok")?;
    assert_eq!(
        exp_drv.state().app.saved_export_figure_default().map(|s| s.format),
        Some(curvebook_ui_egui::dialogs_canvas::ExportFigureFormat::Svg),
        "committing Export Figure must stick the chosen format automatically"
    );
    Ok(())
}

/// `CB-1153`: two pending-create fit sessions share the draft id and `mutation_seq`, so the
/// Initial tab's auto guesses must be keyed on the analysed data selection and dropped on Cancel.
#[test]
fn fit_initial_auto_guesses_follow_the_selected_data_set_across_pending_create_sessions() -> TestRes {
    let (doc, xy_id) = seed_xy_doc(
        "Two Data Sets",
        "xy-two",
        "Two Responses",
        "Log[Agonist] (M)",
        &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0],
        &[("High", &[12.0, 22.0, 51.0, 82.0, 96.0, 99.0]), ("Low", &[0.5, 1.0, 2.0, 3.5, 4.6, 5.0])],
    )?;
    let mut driver = make_doc_driver(doc, 1280.0, 800.0);
    let top_auto = |driver: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<f64, String> {
        let label = driver.frame_meta().find_by_widget_id("fit.init.auto.Top").ok_or("missing Top auto")?.label.clone();
        let inner = label.split_once('(').and_then(|(_, rest)| rest.strip_suffix(')')).ok_or_else(|| format!("unexpected label `{label}`"))?;
        inner.trim().parse::<f64>().map_err(|e| format!("`{label}`: {e}"))
    };
    let mut session_top = Vec::new();
    for data_set in [0usize, 1] {
        let seq_before = driver.state().app.mutation_seq();
        let mut spec = AnalysisSpec::new(
            "pending-analysis",
            xy_id.clone(),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )
        .map_err(|e| e.to_string())?;
        spec.selected_data_sets = vec![data_set];
        let snap = driver.state().app.document().clone();
        let _ = driver.state_mut().app.canvas_dialogs.open_edit_parameters_for_create(&snap, spec, None);
        driver.run_settled();
        driver.click_widget_id("fit.tab.initial_values")?;
        session_top.push(top_auto(&driver)?);
        driver.click_widget_id("modal.cancel")?;
        assert_eq!(driver.state().app.mutation_seq(), seq_before, "staging and cancelling a fit must not mutate the document");
    }
    assert!(session_top[0] > 50.0, "High data set Top guess: {}", session_top[0]);
    assert!(session_top[1] < 10.0, "Low data set Top guess must be recomputed, got {} (stale {})", session_top[1], session_top[0]);
    Ok(())
}
