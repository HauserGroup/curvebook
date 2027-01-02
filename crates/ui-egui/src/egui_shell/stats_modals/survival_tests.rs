use super::super::test_harness::EguiUnitHarness;
use super::tests::make_mv_doc;
use curvebook_doc::{AnalysisKind, AnalysisSpec, SheetId};

#[test]
fn survival_km_and_cox_expose_status_coding_and_reject_duplicate_codes() {
    use super::super::FrameInspectMeta;
    use super::{StatsModalsEguiState, render_stat_params_modal};
    use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
    use curvebook_doc::{SurvivalAnalysisSpec, SurvivalOtherValuePolicy};

    let (doc, mv_id) = make_mv_doc(&["Time", "Status", "Group", "Age"]);
    let h = EguiUnitHarness::new(1024.0, 900.0);

    // 1. Kaplan-Meier exposes event_code, censored_code, treat_other_as, ratio_median_ci
    let mut app_km = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc.clone()));
    let km_spec = AnalysisSpec::new(
        "res-km",
        mv_id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: Default::default(),
            mv_time_column: Some(0),
            mv_status_column: Some(1),
            mv_group_column: Some(2),
            treat_other_as: SurvivalOtherValuePolicy::Exclude,
            status_codes: Some(curvebook_doc::SurvivalStatusCodes {
                event: Some(curvebook_doc::SurvivalStatusCode::Number(1.0)),
                censored: Some(curvebook_doc::SurvivalStatusCode::Number(1.0)), // duplicate code must trigger validation error
            }),
            ratio_median_ci: true,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    )
    .unwrap();
    app_km.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-km") };
    app_km.canvas_dialogs.edit_params =
        EditAnalysisParametersState { draft: Some(km_spec), active_tab: String::from("experimental_design"), ..Default::default() };

    let mut state = StatsModalsEguiState::default();
    let mut meta = FrameInspectMeta::default();
    for _ in 0..2 {
        meta = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_km, &mut state, tokens, m, intents);
            })
            .meta;
    }
    for wid in [
        "edit.km.ratio_median_ci",
        "edit.surv.event_code",
        "edit.surv.censored_code",
        "edit.surv.other.exclude",
        "edit.surv.other.censor",
        "edit.surv.other.event",
    ] {
        assert!(meta.find_by_widget_id(wid).is_some(), "KM modal must expose `{wid}`");
    }
    assert!(state.numeric_field_errors.contains_key("edit.surv.code_conflict"), "identical event/censored codes must block OK");

    // 2. Cox PH exposes event_code, censored_code, treat_other_as
    let mut app_cox = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let cox_spec = AnalysisSpec::new(
        "res-cox",
        mv_id,
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![3],
            reference_levels: Vec::new(),
            tie_method: Default::default(),
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            treat_other_as: SurvivalOtherValuePolicy::Censor,
            status_codes: Some(curvebook_doc::SurvivalStatusCodes {
                event: Some(curvebook_doc::SurvivalStatusCode::Number(2.0)),
                censored: Some(curvebook_doc::SurvivalStatusCode::Number(0.0)),
            }),
        }),
    )
    .unwrap();
    app_cox.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-cox") };
    app_cox.canvas_dialogs.edit_params =
        EditAnalysisParametersState { draft: Some(cox_spec), active_tab: String::from("experimental_design"), ..Default::default() };
    let mut state_cox = StatsModalsEguiState::default();
    let mut meta_cox = FrameInspectMeta::default();
    for _ in 0..2 {
        meta_cox = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_cox, &mut state_cox, tokens, m, intents);
            })
            .meta;
    }
    for wid in ["edit.surv.event_code", "edit.surv.censored_code", "edit.surv.other.exclude", "edit.surv.other.censor", "edit.surv.other.event"] {
        assert!(meta_cox.find_by_widget_id(wid).is_some(), "Cox modal must expose `{wid}`");
    }
    assert!(!state_cox.numeric_field_errors.contains_key("edit.surv.code_conflict"), "distinct event/censored codes must be valid");

    // 3. Cross-type collision (`1.0` vs `"1"`) must block OK; distinct text codes (`"dead"` vs `"alive"`) must pass.
    let (doc_txt, mv_txt_id) = make_mv_doc(&["Time", "Status", "Group", "Age"]);
    let make_km_typed = |ev: curvebook_doc::SurvivalStatusCode, cen: curvebook_doc::SurvivalStatusCode| {
        AnalysisSpec::new(
            "res-km-typed",
            mv_txt_id.clone(),
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: Default::default(),
                mv_time_column: Some(0),
                mv_status_column: Some(1),
                mv_group_column: Some(2),
                treat_other_as: SurvivalOtherValuePolicy::Exclude,
                status_codes: Some(curvebook_doc::SurvivalStatusCodes { event: Some(ev), censored: Some(cen) }),
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
                display_metric: None,
            }),
        )
        .unwrap()
    };
    let mut app_coll = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc_txt.clone()));
    app_coll.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-km-typed") };
    app_coll.canvas_dialogs.edit_params = EditAnalysisParametersState {
        draft: Some(make_km_typed(curvebook_doc::SurvivalStatusCode::Number(1.0), curvebook_doc::SurvivalStatusCode::Text(String::from("1")))),
        active_tab: String::from("experimental_design"),
        ..Default::default()
    };
    let mut state_coll = StatsModalsEguiState::default();
    for _ in 0..2 {
        let _ = h.run(|ui, tokens, m, intents| {
            let _ = render_stat_params_modal(ui.ctx(), &app_coll, &mut state_coll, tokens, m, intents);
        });
    }
    assert!(state_coll.numeric_field_errors.contains_key("edit.surv.code_conflict"), "cross-type `1.0` vs `\"1\"` collision must block OK");

    app_coll.canvas_dialogs.edit_params.draft = Some(make_km_typed(
        curvebook_doc::SurvivalStatusCode::Text(String::from("dead")),
        curvebook_doc::SurvivalStatusCode::Text(String::from("alive")),
    ));
    let mut state_ok = StatsModalsEguiState::default();
    let mut meta_ok = FrameInspectMeta::default();
    for _ in 0..2 {
        meta_ok = h
            .run(|ui, tokens, m, intents| {
                let _ = render_stat_params_modal(ui.ctx(), &app_coll, &mut state_ok, tokens, m, intents);
            })
            .meta;
    }
    assert!(!state_ok.numeric_field_errors.contains_key("edit.surv.code_conflict"), "distinct text codes must be valid");
    assert_eq!(meta_ok.find_by_widget_id("edit.surv.event_code").and_then(|e| e.value.as_ref()).and_then(|v| v.as_str()), Some("dead"));
    assert_eq!(meta_ok.find_by_widget_id("edit.surv.censored_code").and_then(|e| e.value.as_ref()).and_then(|v| v.as_str()), Some("alive"));
}
