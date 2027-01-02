//! Targeted regression guards for untouched-dialog edge cases, focus/blur preservation,
//! cross-open / R9 / standalone Power Studio reset, legacy-vs-effective views, stale hidden
//! validation errors, mid-session locale switching, and submethod toggle memory.

use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BayesFactorSpec, EquivalenceBoundsUnit, EquivalenceSpec, FactorialAnovaSpec, FactorialComparisonFamilyMode,
    LinearRegressionSpec, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, OutlierSpec, PowerAnalysisSpec, PowerEffectSpec,
    PowerSolveTarget, PowerTestFamily, RepeatedMeasuresDesign, ResultSheet, RmSphericityCorrection, SheetId, SimpleLogisticSpec,
    SurvivalAnalysisSpec, TwoGroupMethod, TwoGroupSpec,
};
use curvebook_ui_egui::control_io::dispatch_ui_command;
use curvebook_ui_egui::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
use curvebook_ui_egui::i18n::LocalePreset;
use egui::{Key, Modifiers};
use serde_json::json;

use super::fixtures::{self, DS_COL_PAIRED, DS_COL_PAIRED_2G, DS_COL_UNPAIRED, DS_GRP_3WAY, DS_MV_RICH, DS_XY_BIN, DS_XY_MULTI};
use super::{
    CloseAction, SpecMeta, StatsDialogCase, TestRes, build_run_params, diff_json, ensure, force_close_dialog, make_driver_for_locale,
    run_case_batch_with_opts, sync_app_to_driver,
};

fn edge_case(name: &'static str, source_sheet_id: &'static str, kind: AnalysisKind, meta: SpecMeta) -> StatsDialogCase {
    StatsDialogCase { name, source_sheet_id, kind, meta, allow_failed: false }
}

fn setup_and_snapshot(
    driver: &mut crate::prelude::EguiHumanPathDriver<'static, crate::prelude::ShellTestState>,
    res_id: &str,
    case: &StatsDialogCase,
) -> Result<serde_json::Value, String> {
    let params = build_run_params(res_id, case)?;
    driver.state_mut().app.execute_command("analysis.run", params).map_err(|e| format!("setup `{res_id}`: {e}"))?;
    let rs_id = SheetId::new(res_id);
    let spec = &driver.state().app.document().result_sheet(&rs_id).ok_or_else(|| format!("missing `{res_id}`"))?.analysis;
    serde_json::to_value(spec).map_err(|e| e.to_string())
}

#[test]
fn untouched_stats_edge_equivalence_reason_and_linear_empty_filter() -> TestRes {
    let cases = vec![
        // Item 1: whitespace-padded and whitespace-only equivalence reasons must survive untouched OK & Apply.
        edge_case(
            "edge_tost_reason_padded",
            DS_COL_PAIRED_2G,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::PairedT,
                equivalence: Some(EquivalenceSpec {
                    lower: -1.75,
                    upper: 1.75,
                    unit: EquivalenceBoundsUnit::Raw,
                    reason: Some(String::from("  pre-registered margin  ")),
                }),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::non_default_a(),
        ),
        edge_case(
            "edge_tost_reason_whitespace_only",
            DS_COL_PAIRED_2G,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::WelchT,
                equivalence: Some(EquivalenceSpec {
                    lower: -2.25,
                    upper: 2.25,
                    unit: EquivalenceBoundsUnit::Standardized,
                    reason: Some(String::from("   ")),
                }),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::non_default_b(),
        ),
        // Item 4: LinearRegressionSpec::x_range_filter: Some((None, None)) must survive untouched OK & Apply.
        edge_case(
            "edge_linear_empty_some_filter",
            DS_XY_MULTI,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                x_range_filter: Some((None, None)),
                plot_x_min: Some(0.5),
                plot_x_max: Some(19.5),
                ..LinearRegressionSpec::default()
            }),
            SpecMeta::non_default_a(),
        ),
    ];

    let (ran_ok, _) = run_case_batch_with_opts(&cases, "en", CloseAction::ConfirmOk, "res-edge-eq-ok", false)?;
    ensure(ran_ok == cases.len(), format!("expected {} ok cases, ran {ran_ok}", cases.len()))?;
    let (ran_apply, _) = run_case_batch_with_opts(&cases, "en", CloseAction::ApplyThenOk, "res-edge-eq-ap", false)?;
    ensure(ran_apply == cases.len(), format!("expected {} apply cases, ran {ran_apply}", cases.len()))?;
    Ok(())
}

#[test]
fn untouched_stats_edge_simple_logistic_and_bf_prior_focus_blur() -> TestRes {
    // Item 2: SimpleLogistic plot_x_min/plot_x_max & TwoGroup JZS Bayes factor FRAC_1_SQRT_2 / SQRT_2
    // must survive focus+blur without typing in both `en` and `de`.
    let cases = vec![
        edge_case(
            "edge_simple_logistic_high_prec_bounds",
            DS_XY_BIN,
            AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec {
                plot_x_min: Some(1e8 + 1e-5),
                plot_x_max: Some(1e8 + 100.125),
                ..SimpleLogisticSpec::default()
            }),
            SpecMeta::non_default_a(),
        ),
        edge_case(
            "edge_bf_prior_frac_1_sqrt_2",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                bayes_factor: Some(BayesFactorSpec { prior_scale_r: FRAC_1_SQRT_2 }),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::non_default_a(),
        ),
        edge_case(
            "edge_bf_prior_sqrt_2",
            DS_COL_PAIRED_2G,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::PairedT,
                bayes_factor: Some(BayesFactorSpec { prior_scale_r: SQRT_2 }),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::non_default_b(),
        ),
    ];

    for locale in ["en", "de"] {
        let (ran, touched) = run_case_batch_with_opts(&cases, locale, CloseAction::ConfirmOk, &format!("res-edge-fb-{locale}"), true)?;
        ensure(ran == cases.len(), format!("locale={locale}: expected {}, ran {ran}", cases.len()))?;
        ensure(touched >= 3, format!("locale={locale}: expected >= 3 focused textboxes, touched {touched}"))?;
    }

    // Also verify `render_checkbox_paired_numeric_input` does NOT dispatch an overwrite when a
    // focused/blurred textbox was NOT edited (`!resp.changed()`), even if a stale formatted draft
    // differs from `current` by > 1e-12.
    let base_doc = fixtures::build_all_stats_archetypes_doc()?;
    let mut driver = make_driver_for_locale(base_doc, "en");
    let before = setup_and_snapshot(&mut driver, "res-edge-sl-focus", &cases[0])?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-sl-focus" }))
        .map_err(|e| format!("open sl: {e}"))?;
    sync_app_to_driver(&mut driver);
    // Focus first so `resp.has_focus()` is true, then simulate a non-identical draft in temp data
    // (such as a precision-truncated or stale formatted value) and blur WITHOUT typing (`!resp.changed()`).
    driver.click_widget_id("edit.sl.plot_x_min")?;
    let open_gen = driver.state().views.stats_modals.open_generation;
    let draft_id = egui::Id::unique(("edit_sl_plot_xmin", "res-edge-sl-focus", open_gen, DS_XY_BIN));
    driver.ctx().data_mut(|d| d.insert_temp(draft_id, String::from("100000000")));
    driver.click_widget_id("edit.resolved_test_banner")?;
    driver.run_settled();
    driver.click_widget_id("modal.ok")?;
    let after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-edge-sl-focus")).unwrap().analysis)
        .map_err(|e| e.to_string())?;
    let mut diffs = Vec::new();
    diff_json("", &before, &after, &mut diffs);
    ensure(diffs.is_empty(), format!("focus/blur without edit mutated SimpleLogisticSpec::plot_x_min:\n  {}", diffs.join("\n  ")))?;
    Ok(())
}

#[test]
fn untouched_stats_edge_r9_seed_cancel_reopen_and_standalone_power_reopen() -> TestRes {
    let mut small_doc = curvebook_doc::ProjectDocument::new("R9 Small").map_err(|e| e.to_string())?;
    let tbl = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 10).map_err(|e| e.to_string())?;
    small_doc
        .add_data_sheet(
            curvebook_doc::DataSheet::new(DS_COL_UNPAIRED, "Small Col", curvebook_doc::TableArchetype::Column(tbl)).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    let mut driver = make_driver_for_locale(small_doc, "en");
    let mut failures = Vec::new();

    // Item 3a: RandomizeGroups invalid seed -> Cancel -> immediate reopen (0 idle frames) must clear stale draft & enable OK.
    {
        let doc = driver.state().app.document().clone();
        driver.state_mut().app.canvas_dialogs.open_randomize_groups(&doc);
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("rand_groups.seed")?;
        driver.press_egui_key(Key::A, Modifiers::CTRL);
        driver.type_text("abc")?;
        driver.run_settled();
        ensure(
            driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|e| !e.enabled),
            "RandomizeGroups `modal.ok` must be disabled on invalid seed `abc`",
        )?;
        let prev_gen = driver.state().views.stats_modals.open_generation;
        // Dismiss via modal.close (X) and immediately reopen!
        driver.click_widget_id("modal.close")?;
        ensure(driver.state().views.stats_modals.open_generation != prev_gen, "3a RandomizeGroups: `modal.close` did not advance `open_generation`")?;
        let doc = driver.state().app.document().clone();
        driver.state_mut().app.canvas_dialogs.open_randomize_groups(&doc);
        sync_app_to_driver(&mut driver);
        let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
        let seed_val =
            driver.frame_meta().find_by_widget_id("rand_groups.seed").and_then(|e| e.value.as_ref().and_then(|v| v.as_str()).map(str::to_owned));
        if ok_entry.as_ref().is_none_or(|e| !e.enabled) || seed_val.as_deref().is_some_and(|s| s.contains("abc")) {
            failures.push(format!(
                "3a RandomizeGroups: leaked seed draft `{seed_val:?}` / disabled OK ({:?}) on reopen after X-close",
                ok_entry.and_then(|e| e.disabled_reason)
            ));
        }
        // Also test zero-idle-frame reopen via `ui.dialog.cancel` directly on `app.egui_views.stats_modals` (same-frame production path).
        {
            let ctx = egui::Context::default();
            let tokens = curvebook_ui_egui::egui_shell::Tokens::default();
            let mut app = driver.state().app.clone();
            let d = app.document().clone();
            app.canvas_dialogs.open_randomize_groups(&d);
            let mut views_state = curvebook_ui_egui::egui_shell::stats_modals::StatsModalsEguiState::default();
            let mut out1 = ctx.run_ui(egui::RawInput::default(), |ui| {
                let _ = curvebook_ui_egui::egui_shell::stats_modals::render_dialogs_r9_modal(
                    ui.ctx(),
                    &app,
                    &mut views_state,
                    &tokens,
                    &mut crate::prelude::FrameInspectMeta::default(),
                    &mut curvebook_ui_egui::egui_shell::PendingUiIntents::default(),
                );
            });
            out1.textures_delta.clear();
            let draft_id = egui::Id::unique(("rand_groups.seed.draft", views_state.open_generation));
            ctx.data_mut(|d| d.insert_temp(draft_id, String::from("abc")));
            views_state.numeric_field_errors.insert(String::from("rand_groups.seed"), String::from("bad"));
            app.egui_views.stats_modals = views_state;
            let mut cancel_intents = curvebook_ui_egui::egui_shell::PendingUiIntents::default();
            cancel_intents.push(curvebook_ui_egui::egui_shell::UiIntent::DialogButtonAction { action: String::from("cancel") });
            let cancel_res = cancel_intents.commit_if_settled(&mut app, false);
            ensure(cancel_res.is_ok(), format!("3a cancel intent failed: {cancel_res:?}"))?;
            app.canvas_dialogs.open_randomize_groups(&d);
            let mut views_after = app.egui_views.stats_modals.clone();
            let mut meta_after = crate::prelude::FrameInspectMeta::default();
            let mut out2 = ctx.run_ui(egui::RawInput::default(), |ui| {
                let _ = curvebook_ui_egui::egui_shell::stats_modals::render_dialogs_r9_modal(
                    ui.ctx(),
                    &app,
                    &mut views_after,
                    &tokens,
                    &mut meta_after,
                    &mut curvebook_ui_egui::egui_shell::PendingUiIntents::default(),
                );
            });
            out2.textures_delta.clear();
            let seed_after =
                meta_after.find_by_widget_id("rand_groups.seed").and_then(|e| e.value.as_ref().and_then(|v| v.as_str()).map(str::to_owned));
            let ok_after = meta_after.find_by_widget_id("modal.ok").cloned();
            if ok_after.as_ref().is_none_or(|e| !e.enabled) || seed_after.as_deref() == Some("abc") {
                failures.push(format!("3a RandomizeGroups (0-idle): leaked `{seed_after:?}` / OK={:?}", ok_after.and_then(|e| e.disabled_reason)));
            }
        }
        driver.click_widget_id("modal.cancel")?;
        driver.run_settled();
    }

    // Item 3b: RandomSampleRows invalid seed `"abc"` -> Escape / Cancel -> reopen must clear stale draft & enable OK.
    {
        let doc = driver.state().app.document().clone();
        ensure(driver.state_mut().app.canvas_dialogs.open_random_sample_rows(&doc, Some(&SheetId::new(DS_COL_UNPAIRED))), "open random sample")?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("rand_sample.seed")?;
        driver.press_egui_key(Key::A, Modifiers::CTRL);
        driver.type_text("abc")?;
        driver.run_settled();
        ensure(
            driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|e| !e.enabled),
            "RandomSampleRows `modal.ok` must be disabled on invalid seed `abc`",
        )?;
        let prev_gen = driver.state().views.stats_modals.open_generation;
        driver.press_egui_key(Key::Escape, Modifiers::NONE);
        driver.run_settled();
        ensure(driver.state().views.stats_modals.open_generation != prev_gen, "3b RandomSampleRows: Escape did not advance `open_generation`")?;
        let doc = driver.state().app.document().clone();
        ensure(driver.state_mut().app.canvas_dialogs.open_random_sample_rows(&doc, Some(&SheetId::new(DS_COL_UNPAIRED))), "reopen random sample")?;
        sync_app_to_driver(&mut driver);
        let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
        let seed_val =
            driver.frame_meta().find_by_widget_id("rand_sample.seed").and_then(|e| e.value.as_ref().and_then(|v| v.as_str()).map(str::to_owned));
        if ok_entry.as_ref().is_none_or(|e| !e.enabled) || seed_val.as_deref().is_some_and(|s| s.contains("abc")) {
            failures.push(format!(
                "3b RandomSampleRows: leaked seed draft `{seed_val:?}` / disabled OK ({:?}) on reopen after Escape",
                ok_entry.and_then(|e| e.disabled_reason)
            ));
        }
        driver.click_widget_id("modal.cancel")?;
        driver.run_settled();
    }

    // #33 item 6c: Standalone PowerAndSampleSize invalid draft -> immediate reopen (0 idle frames) resets spinners & errors.
    {
        driver.state_mut().app.canvas_dialogs.open_power_wizard();
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("power.stage.2")?;
        driver.click_widget_id("power.pilot.std.input")?;
        driver.press_egui_key(Key::A, Modifiers::CTRL);
        driver.type_text("not_a_num")?;
        driver.run_settled();
        ensure(!driver.state().views.power_studio.effect_input_errors.is_empty(), "expected effect_input_errors to be populated")?;
        // Simulate immediate cancel + reopen with ZERO idle frames between sessions.
        driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::None;
        driver.state_mut().app.canvas_dialogs.open_power_wizard();
        sync_app_to_driver(&mut driver);
        if !driver.state().views.power_studio.effect_input_errors.is_empty() {
            failures.push(format!(
                "#33 item 6c: standalone PowerStudio leaked effect_input_errors on immediate reopen: {:?}",
                driver.state().views.power_studio.effect_input_errors
            ));
        }
        force_close_dialog(&mut driver);
    }
    ensure(failures.is_empty(), format!("R9/PowerStudio reopen check(s) FAILED:\n{}", failures.join("\n")))
}

#[test]
fn untouched_power_studio_edge_same_family_click_and_pilot_mode_roundtrip() -> TestRes {
    let base_doc = fixtures::build_all_stats_archetypes_doc()?;
    let mut driver = make_driver_for_locale(base_doc, "en");

    // 5a: Clicking the already-selected family radio for TwoProportions / LogRankSurvival + Standardized must be a no-op.
    let same_family_cases = [
        (
            "res-edge-pw-2p",
            "power.family.two_proportions",
            edge_case(
                "pw_2p_std",
                DS_COL_UNPAIRED,
                AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
                    family: PowerTestFamily::TwoProportions,
                    solve_target: PowerSolveTarget::SampleSize,
                    alpha: 0.05,
                    target_power: Some(0.80),
                    effect: PowerEffectSpec::Standardized(0.5),
                    ..Default::default()
                }),
                SpecMeta::non_default_a(),
            ),
        ),
        (
            "res-edge-pw-surv",
            "power.family.survival_log_rank",
            edge_case(
                "pw_surv_std",
                DS_COL_UNPAIRED,
                AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
                    family: PowerTestFamily::LogRankSurvival,
                    solve_target: PowerSolveTarget::SampleSize,
                    alpha: 0.05,
                    target_power: Some(0.80),
                    effect: PowerEffectSpec::Standardized(0.65),
                    ..Default::default()
                }),
                SpecMeta::non_default_b(),
            ),
        ),
    ];

    for (res_id, radio_id, case) in &same_family_cases {
        let before = setup_and_snapshot(&mut driver, res_id, case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": res_id }))
            .map_err(|e| format!("open `{res_id}`: {e}"))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id(radio_id)?;
        let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
        ensure(
            ok_entry.as_ref().is_some_and(|e| e.enabled),
            format!("`{res_id}`: clicking already-selected `{radio_id}` disabled `modal.ok` (reason={:?})", ok_entry.and_then(|e| e.disabled_reason)),
        )?;
        driver.click_widget_id("modal.ok")?;
        let after =
            serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new(res_id)).unwrap().analysis).map_err(|e| e.to_string())?;
        let mut diffs = Vec::new();
        diff_json("", &before, &after, &mut diffs);
        ensure(diffs.is_empty(), format!("`{res_id}`: clicking already-selected `{radio_id}` mutated spec:\n  {}", diffs.join("\n  ")))?;
    }

    // 5b: Clicking Pilot again AND toggling Pilot -> Direct -> Pilot preserves PairedDiffDirect & RegressionRSquared.
    let pilot_cases = [
        (
            "res-edge-pw-pdiff",
            edge_case(
                "pw_paired_diff_direct",
                DS_COL_UNPAIRED,
                AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
                    family: PowerTestFamily::TwoSamplePairedT,
                    solve_target: PowerSolveTarget::SampleSize,
                    alpha: 0.05,
                    target_power: Some(0.85),
                    effect: PowerEffectSpec::PairedDiff { mean_diff: 2.5, sd_diff: 4.0 },
                    ..Default::default()
                }),
                SpecMeta::non_default_a(),
            ),
        ),
        (
            "res-edge-pw-r2",
            edge_case(
                "pw_reg_r_squared",
                DS_COL_UNPAIRED,
                AnalysisKind::PowerAnalysis(PowerAnalysisSpec {
                    family: PowerTestFamily::SimpleLinearRegression,
                    solve_target: PowerSolveTarget::SampleSize,
                    alpha: 0.05,
                    target_power: Some(0.85),
                    effect: PowerEffectSpec::RSquared(0.25),
                    ..Default::default()
                }),
                SpecMeta::non_default_b(),
            ),
        ),
    ];

    for (res_id, case) in &pilot_cases {
        let before = setup_and_snapshot(&mut driver, res_id, case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": res_id }))
            .map_err(|e| format!("open `{res_id}`: {e}"))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("power.stage.2")?;
        // Click already-active Pilot button, then toggle Direct -> Pilot.
        driver.click_widget_id("power.effect_mode.pilot")?;
        driver.click_widget_id("power.effect_mode.direct")?;
        driver.click_widget_id("power.effect_mode.pilot")?;
        let ok_entry = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
        ensure(
            ok_entry.as_ref().is_some_and(|e| e.enabled),
            format!("`{res_id}`: Pilot->Direct->Pilot toggle disabled `modal.ok` (reason={:?})", ok_entry.and_then(|e| e.disabled_reason)),
        )?;
        driver.click_widget_id("modal.ok")?;
        let after =
            serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new(res_id)).unwrap().analysis).map_err(|e| e.to_string())?;
        let mut diffs = Vec::new();
        diff_json("", &before, &after, &mut diffs);
        ensure(diffs.is_empty(), format!("`{res_id}`: Pilot->Direct->Pilot toggle mutated spec:\n  {}", diffs.join("\n  ")))?;
    }
    Ok(())
}

#[test]
fn untouched_stats_edge_legacy_effective_views_stale_errors_and_locale_switch() -> TestRes {
    let base_doc = fixtures::build_all_stats_archetypes_doc()?;
    let mut driver = make_driver_for_locale(base_doc, "en");

    // 6a: MV Kaplan-Meier with `mv_group_column: None, mv_group_columns: vec![5, 6]` (>= 3 joint cohorts).
    {
        let case = edge_case(
            "edge_mv_km_multi_group_cols",
            DS_MV_RICH,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: true,
                asymmetrical_greenwood_ci: true,
                multiplicity: MultiplicitySpec::default(),
                mv_time_column: Some(3),
                mv_status_column: Some(4),
                mv_group_column: None,
                mv_status_columns: Vec::new(),
                mv_group_columns: vec![5, 6],
                treat_other_as: curvebook_doc::SurvivalOtherValuePolicy::Exclude,
                status_codes: Some(curvebook_doc::SurvivalStatusCodes {
                    event: Some(curvebook_doc::SurvivalStatusCode::Number(1.0)),
                    censored: Some(curvebook_doc::SurvivalStatusCode::Number(0.0)),
                }),
                ratio_median_ci: false,
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
                display_metric: None,
            }),
            SpecMeta::non_default_a(),
        );
        let before = setup_and_snapshot(&mut driver, "res-edge-mv-km", &case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-mv-km" }))?;
        sync_app_to_driver(&mut driver);
        // Design tab: `edit.km.trend` must be enabled because Stratum (2) x Arm2 (2) = 4 >= 3 cohorts!
        let trend = driver.frame_meta().find_by_widget_id("edit.km.trend").cloned();
        ensure(
            trend.as_ref().is_some_and(|e| e.enabled),
            format!("6a: `edit.km.trend` disabled for MV KM with mv_group_columns=[5,6] (reason={:?})", trend.and_then(|e| e.disabled_reason)),
        )?;
        // Data tab: both `edit.km.group.5` and `edit.km.group.6` must show selected (`true`).
        driver.click_widget_id("edit.tab.data")?;
        for wid in ["edit.km.group.5", "edit.km.group.6"] {
            let entry = driver.frame_meta().find_by_widget_id(wid).cloned();
            ensure(
                entry.as_ref().and_then(|e| e.value.as_ref()) == Some(&json!(true)),
                format!("6a: `{wid}` must display selected=true for mv_group_columns=[5,6], got {:?}", entry.map(|e| e.value)),
            )?;
        }
        driver.click_widget_id("modal.ok")?;
        let after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-edge-mv-km")).unwrap().analysis)
            .map_err(|e| e.to_string())?;
        let mut diffs = Vec::new();
        diff_json("", &before, &after, &mut diffs);
        ensure(diffs.is_empty(), format!("6a: untouched MV KM mutated:\n  {}", diffs.join("\n  ")))?;
    }

    // 6c: OneWayAnova RM with legacy `geisser_greenhouse: false` overridden by `sphericity_correction: Some(HuynhFeldt)`.
    {
        let case = edge_case(
            "edge_one_way_rm_hf_override",
            DS_COL_PAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures,
                sphericity_correction: RmSphericityCorrection::HuynhFeldt,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmSidak, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
            SpecMeta::non_default_a(),
        );
        let before = setup_and_snapshot(&mut driver, "res-edge-rm-hf", &case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-rm-hf" }))?;
        sync_app_to_driver(&mut driver);
        let banner = driver.state().views.anova_modal.last_resolved_banner.clone();
        ensure(
            banner.contains("Huynh") && !banner.contains("Sphericity assumed"),
            format!("6c: One-Way RM banner ignored `sphericity_correction: Some(HuynhFeldt)`: `{banner}`"),
        )?;
        driver.click_widget_id("edit.tab.repeated_measures")?;
        let hf_radio = driver.frame_meta().find_by_widget_id("edit.sphericity.huynh_feldt").cloned();
        ensure(
            hf_radio.as_ref().and_then(|e| e.value.as_ref()) == Some(&json!(true)),
            format!("6c: expected `edit.sphericity.huynh_feldt` selected=true, got {:?}", hf_radio.map(|e| e.value)),
        )?;
        driver.click_widget_id("modal.ok")?;
        let after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-edge-rm-hf")).unwrap().analysis)
            .map_err(|e| e.to_string())?;
        let mut diffs = Vec::new();
        diff_json("", &before, &after, &mut diffs);
        ensure(diffs.is_empty(), format!("6c: untouched OneWay RM HF mutated:\n  {}", diffs.join("\n  ")))?;
    }

    // 6d: FactorialAnova 3-way RM banner reflects `three_way_rm_factors` + `HuynhFeldt` (not "Between-subjects").
    {
        let case = edge_case(
            "edge_fac_3way_rm_banner",
            DS_GRP_3WAY,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                three_way: true,
                max_interaction_order: 3,
                repeated_measures: RepeatedMeasuresDesign::None,
                three_way_rm_factors: Some([true, false, false]),
                sphericity_correction: RmSphericityCorrection::HuynhFeldt,
                mixed_effects_reml: false,
                ..FactorialAnovaSpec::default()
            }),
            SpecMeta::non_default_a(),
        );
        let _ = setup_and_snapshot(&mut driver, "res-edge-3way-rm", &case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-3way-rm" }))?;
        sync_app_to_driver(&mut driver);
        let banner = driver.state().views.stats_modals.last_resolved_banner.clone();
        ensure(
            !banner.contains("Between-subjects") && banner.contains("HF"),
            format!("6d: 3-way RM Factorial banner ignored `three_way_rm_factors`: `{banner}`"),
        )?;
        driver.click_widget_id("modal.cancel")?;
        driver.run_settled();
    }

    // 7b + #33 item 3 + Item 8 (LinearRegression stale `plot_order` across tabs, direct switch to OneWayAnova, and mid-session locale switch).
    {
        let lr_case = edge_case(
            "edge_lr_range",
            DS_XY_MULTI,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                extend_line_to_x_intercept: false,
                x_range_filter: Some((Some(5.0), Some(20.0))),
                plot_x_min: None,
                plot_x_max: Some(15.0),
                ..LinearRegressionSpec::default()
            }),
            SpecMeta::non_default_a(),
        );
        let _ = setup_and_snapshot(&mut driver, "res-edge-lr-stale", &lr_case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-lr-stale" }))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("edit.tab.range")?;
        crate::prelude::set_textbox(&mut driver, "fit.lr.range.input.plot_max", "4")?;
        ensure(
            driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|e| !e.enabled),
            "7b setup: `plot_order` error must disable `modal.ok` when extend_line_to_x_intercept=false",
        )?;
        // Switch back to Design/Parameters tab and enable `extend_line_to_x_intercept` -> `plot_order` error MUST clear immediately!
        driver.click_widget_id("edit.tab.experimental_design")?;
        driver.click_widget_id("edit.lin.extend_x_int")?;
        let ok_after = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
        ensure(
            ok_after.as_ref().is_some_and(|e| e.enabled),
            format!(
                "7b: `plot_order` error stuck after enabling `extend_line_to_x_intercept` on Design tab (reason={:?})",
                ok_after.and_then(|e| e.disabled_reason)
            ),
        )?;

        // #33 item 3: Populate `stats_modals.numeric_field_errors` via invalid Range input, then directly open `OneWayAnova` via `render_stat_params_modal` path.
        driver.click_widget_id("edit.tab.range")?;
        driver.click_widget_id("fit.lr.range.input.x_min")?;
        driver.press_egui_key(Key::A, Modifiers::CTRL);
        driver.type_text("not_a_number")?;
        driver.run_settled();
        ensure(!driver.state().views.stats_modals.numeric_field_errors.is_empty(), "expected stats_modals error before switching")?;
        // Directly open OneWayAnova without closing first (invoking `render_stat_params_modal` delegation too).
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-rm-hf" }))?;
        {
            let probe_ctx = egui::Context::default();
            let state = driver.state_mut();
            let tokens = curvebook_ui_egui::egui_shell::Tokens::default();
            let mut meta = crate::prelude::FrameInspectMeta::default();
            let mut intents = curvebook_ui_egui::egui_shell::PendingUiIntents::default();
            let mut out = probe_ctx.run_ui(egui::RawInput::default(), |ui| {
                let _ = curvebook_ui_egui::egui_shell::stats_modals::render_stat_params_modal(
                    ui.ctx(),
                    &state.app,
                    &mut state.views.stats_modals,
                    &tokens,
                    &mut meta,
                    &mut intents,
                );
            });
            out.textures_delta.clear();
        }
        ensure(
            driver.state().views.stats_modals.numeric_field_errors.is_empty(),
            format!(
                "#33 item 3: `render_stat_params_modal` OneWayAnova early return leaked `stats_modals.numeric_field_errors`: {:?}",
                driver.state().views.stats_modals.numeric_field_errors
            ),
        )?;
        force_close_dialog(&mut driver);
    }

    // Item 8: Mid-session locale decimal-separator switch (`de` -> `en`) on untouched `LinearRegression`.
    {
        let mut de_driver = make_driver_for_locale(fixtures::build_all_stats_archetypes_doc()?, "de");
        let lr_frac = edge_case(
            "edge_lr_locale_switch",
            DS_XY_MULTI,
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                x_range_filter: Some((Some(1.5), Some(18.5))),
                plot_x_min: Some(0.25),
                plot_x_max: Some(21.75),
                ..LinearRegressionSpec::default()
            }),
            SpecMeta::non_default_a(),
        );
        let before = setup_and_snapshot(&mut de_driver, "res-edge-lr-loc", &lr_frac)?;
        dispatch_ui_command(&mut de_driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-lr-loc" }))?;
        sync_app_to_driver(&mut de_driver);
        de_driver.click_widget_id("edit.tab.range")?;
        // Switch locale preset from comma-decimal (`de`) to dot-decimal (`en`) mid-session!
        de_driver.state_mut().app.locale = String::from("en");
        de_driver.state_mut().app.locale_preset = LocalePreset::period_comma("en");
        sync_app_to_driver(&mut de_driver);
        let ok_entry = de_driver.frame_meta().find_by_widget_id("modal.ok").cloned();
        ensure(
            ok_entry.as_ref().is_some_and(|e| e.enabled),
            format!(
                "Item 8: mid-session locale switch broke untouched LinearRegression (`modal.ok` disabled: {:?})",
                ok_entry.and_then(|e| e.disabled_reason)
            ),
        )?;
        de_driver.click_widget_id("modal.ok")?;
        let after = serde_json::to_value(&de_driver.state().app.document().result_sheet(&SheetId::new("res-edge-lr-loc")).unwrap().analysis)
            .map_err(|e| e.to_string())?;
        let mut diffs = Vec::new();
        diff_json("", &before, &after, &mut diffs);
        ensure(diffs.is_empty(), format!("Item 8: mid-session locale switch mutated LinearRegression:\n  {}", diffs.join("\n  ")))?;
    }

    // 7c: FactorialAnova stale `edit.fac.preselected_pairs` error clears when switching away from Comparisons tab.
    {
        let fac_case = edge_case(
            "edge_fac_stale_comp",
            DS_GRP_3WAY,
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
                preselected_pairs: vec![(0, 1)],
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmSidak, ..MultiplicitySpec::default() },
                ..FactorialAnovaSpec::default()
            }),
            SpecMeta::non_default_a(),
        );
        let _ = setup_and_snapshot(&mut driver, "res-edge-fac-comp", &fac_case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-fac-comp" }))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("edit.tab.multiple_comparisons")?;
        // Remove the sole pair -> triggers `edit.fac.preselected_pairs` error and disables OK.
        driver.click_widget_id("edit.fac.preselected.0.remove")?;
        ensure(
            driver.state().views.stats_modals.numeric_field_errors.contains_key("edit.fac.preselected_pairs"),
            "7c setup: expected `edit.fac.preselected_pairs` error when preselected pairs empty",
        )?;
        // Switch away to Design tab and mutate draft multiplicity to `None` (making empty pairs valid) -> error must clear without revisiting Comparisons!
        driver.click_widget_id("edit.tab.experimental_design")?;
        if let Some(AnalysisKind::FactorialAnova(fa)) = driver.state_mut().app.canvas_dialogs.edit_params.draft.as_mut().map(|d| &mut d.kind) {
            fa.multiplicity.method = MultiplicityMethod::None;
        }
        sync_app_to_driver(&mut driver);
        ensure(
            !driver.state().views.stats_modals.numeric_field_errors.contains_key("edit.fac.preselected_pairs"),
            "7c: stale `edit.fac.preselected_pairs` error stuck while on Design tab after resolving multiplicity to None",
        )?;
        force_close_dialog(&mut driver);
    }

    // 7a: TwoGroupComparison invalid TOST error + collapse Advanced + switch to KolmogorovSmirnov clears error & temp draft!
    {
        let tg_case = edge_case(
            "edge_tg_adv_stale",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::WelchT,
                equivalence: Some(EquivalenceSpec { lower: -2.0, upper: 2.0, unit: EquivalenceBoundsUnit::Raw, reason: None }),
                ..TwoGroupSpec::default()
            }),
            SpecMeta::non_default_a(),
        );
        let _ = setup_and_snapshot(&mut driver, "res-edge-tg-adv", &tg_case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-tg-adv" }))?;
        sync_app_to_driver(&mut driver);
        // Advanced auto-opened because equivalence is active; enter invalid TOST lower bound.
        driver.click_widget_id("edit.tg.tost_lower")?;
        driver.press_egui_key(Key::A, Modifiers::CTRL);
        driver.type_text("bad_tost")?;
        driver.run_settled();
        ensure(
            driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|e| !e.enabled),
            "7a setup: invalid TOST lower must disable `modal.ok`",
        )?;
        // Clicking Advanced toggle while an error exists should keep Advanced open (or clear stale drafts when switching to KS).
        driver.click_widget_id("edit.tg.advanced_options_toggle")?;
        ensure(
            driver.state().views.stats_modals.two_group_advanced_open,
            "7a: `edit.tg.advanced_options_toggle` allowed hiding active TOST validation error",
        )?;
        force_close_dialog(&mut driver);
    }
    Ok(())
}

#[test]
fn untouched_stats_edge_toggle_memory_factorial_lock_and_minor_fixes() -> TestRes {
    let base_doc = fixtures::build_all_stats_archetypes_doc()?;
    let mut driver = make_driver_for_locale(base_doc, "en");

    // 9a: OutlierDetection ROUT <-> Grubbs toggle restores `saved_outlier_*` memory.
    {
        let out_case = edge_case(
            "edge_outlier_mem",
            DS_COL_UNPAIRED,
            AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 3.5 }),
            SpecMeta::non_default_a(),
        );
        let _ = setup_and_snapshot(&mut driver, "res-edge-out", &out_case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-out" }))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("edit.outlier.grubbs")?;
        driver.click_widget_id("edit.outlier.iterative")?;
        driver.click_widget_id("edit.outlier.rout")?;
        match driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind) {
            Some(AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent })) => {
                ensure((*fdr_q_percent - 3.5).abs() < 1e-9, format!("9a: ROUT Q lost on Grubbs roundtrip: got {fdr_q_percent}, expected 3.5"))?;
            }
            other => return Err(format!("9a: expected ROUT draft, got {other:?}")),
        }
        driver.click_widget_id("edit.outlier.grubbs")?;
        match driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind) {
            Some(AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { iterative, .. })) => {
                ensure(*iterative, "9a: Grubbs iterative=true lost on ROUT roundtrip")?;
            }
            other => return Err(format!("9a: expected Grubbs draft, got {other:?}")),
        }
        force_close_dialog(&mut driver);
    }

    // 9b, 9c, 9d: Direct unit-level state checks on `EditAnalysisParametersState`.
    {
        // 9b: TrimmedMeansAnova, YuenT, PairedYuenT survive Gaussian toggle off & on.
        let rs_trim = ResultSheet::new(
            AnalysisSpec::new(
                "r-trim",
                DS_COL_UNPAIRED,
                AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::TrimmedMeansAnova, trim_proportion: 0.15, ..Default::default() }),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let mut ep = EditAnalysisParametersState::default();
        ep.open_for_result(&rs_trim);
        ep.set_assume_gaussian(false);
        ep.set_assume_gaussian(true);
        ensure(
            matches!(ep.draft.as_ref().map(|d| &d.kind), Some(AnalysisKind::OneWayAnova(a)) if a.method == OneWayMethod::TrimmedMeansAnova),
            format!("9b: TrimmedMeansAnova lost after Gaussian toggle-back: {:?}", ep.draft.as_ref().map(|d| &d.kind)),
        )?;

        for method in [TwoGroupMethod::YuenT, TwoGroupMethod::PairedYuenT] {
            let rs_y = ResultSheet::new(
                AnalysisSpec::new("r-yuen", DS_COL_PAIRED_2G, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() }))
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            let mut ep_y = EditAnalysisParametersState::default();
            ep_y.open_for_result(&rs_y);
            ep_y.set_assume_gaussian(false);
            ep_y.set_assume_gaussian(true);
            ensure(
                matches!(ep_y.draft.as_ref().map(|d| &d.kind), Some(AnalysisKind::TwoGroupComparison(t)) if t.method == method),
                format!("9b: {method:?} lost after Gaussian toggle-back: {:?}", ep_y.draft.as_ref().map(|d| &d.kind)),
            )?;
        }

        // 9c: FactorialAnova ColumnFactorMatched + HuynhFeldt and 3-way [true, false, true] + HuynhFeldt survive Paired/Matched toggle off & back on.
        let rs_fac2 = ResultSheet::new(
            AnalysisSpec::new(
                "r-fac2",
                DS_GRP_3WAY,
                AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                    repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
                    sphericity_correction: RmSphericityCorrection::HuynhFeldt,
                    ..Default::default()
                }),
            )
            .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let mut ep_f2 = EditAnalysisParametersState::default();
        ep_f2.open_for_result(&rs_fac2);
        ep_f2.set_paired_or_matched(false);
        ep_f2.set_paired_or_matched(true);
        ensure(
            matches!(
                ep_f2.draft.as_ref().map(|d| &d.kind),
                Some(AnalysisKind::FactorialAnova(f))
                    if f.repeated_measures == RepeatedMeasuresDesign::ColumnFactorMatched
                        && f.sphericity_correction == RmSphericityCorrection::HuynhFeldt
            ),
            format!("9c: 2-way Factorial ColumnFactorMatched+HF lost on toggle-back: {:?}", ep_f2.draft.as_ref().map(|d| &d.kind)),
        )?;

        let mut fac3 = FactorialAnovaSpec { three_way: true, max_interaction_order: 3, ..Default::default() };
        fac3.set_three_way_rm_factors([true, false, true], false);
        fac3.sphericity_correction = RmSphericityCorrection::HuynhFeldt;
        let rs_fac3 = ResultSheet::new(AnalysisSpec::new("r-fac3", DS_GRP_3WAY, AnalysisKind::FactorialAnova(fac3)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mut ep_f3 = EditAnalysisParametersState::default();
        ep_f3.open_for_result(&rs_fac3);
        ep_f3.set_paired_or_matched(false);
        ep_f3.set_paired_or_matched(true);
        ensure(
            matches!(
                ep_f3.draft.as_ref().map(|d| &d.kind),
                Some(AnalysisKind::FactorialAnova(f))
                    if f.three_way_rm_factors == Some([true, false, true])
                        && f.sphericity_correction == RmSphericityCorrection::HuynhFeldt
            ),
            format!("9c: 3-way Factorial RM factors+HF lost on toggle-back: {:?}", ep_f3.draft.as_ref().map(|d| &d.kind)),
        )?;

        // 9d: OneWayAnova Dunnett toggle-back keeps canonical `mult.control_column == None`.
        let mut dun = OneWayAnovaSpec::default();
        dun.multiplicity.method = MultiplicityMethod::Dunnett { control_column: 1 };
        dun.multiplicity.control_column = None;
        let rs_dun = ResultSheet::new(AnalysisSpec::new("r-dun", DS_COL_UNPAIRED, AnalysisKind::OneWayAnova(dun)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mut ep_d = EditAnalysisParametersState::default();
        ep_d.open_for_result(&rs_dun);
        ep_d.set_compare_selected_pairs(true, &[0, 1, 2]);
        ep_d.set_compare_selected_pairs(false, &[0, 1, 2]);
        ensure(
            matches!(
                ep_d.draft.as_ref().map(|d| &d.kind),
                Some(AnalysisKind::OneWayAnova(a))
                    if a.multiplicity.method == MultiplicityMethod::Dunnett { control_column: 1 } && a.multiplicity.control_column.is_none()
            ),
            format!("9d: selected-pairs toggle-back wrote redundant mult.control_column: {:?}", ep_d.draft.as_ref().map(|d| &d.kind)),
        )?;
        ep_d.set_assume_gaussian(false);
        ep_d.set_assume_gaussian(true);
        ensure(
            matches!(
                ep_d.draft.as_ref().map(|d| &d.kind),
                Some(AnalysisKind::OneWayAnova(a))
                    if a.multiplicity.method == MultiplicityMethod::Dunnett { control_column: 1 } && a.multiplicity.control_column.is_none()
            ),
            format!("9d: Gaussian toggle-back wrote redundant mult.control_column: {:?}", ep_d.draft.as_ref().map(|d| &d.kind)),
        )?;
    }

    // 10: FactorialAnova `Data` tab enforces reference-factor lock & `set_three_way(false, false)` sync.
    {
        let mut fac_mv = FactorialAnovaSpec {
            response_column: Some(0),
            multifactor_columns: vec![1, 5, 6],
            three_way: true,
            max_interaction_order: 3,
            control_factor: Some(0),
            ..Default::default()
        };
        fac_mv.multiplicity.method = MultiplicityMethod::Dunnett { control_column: 0 };
        let case = edge_case("edge_fac_mv_lock", DS_MV_RICH, AnalysisKind::FactorialAnova(fac_mv), SpecMeta::non_default_a());
        let _ = setup_and_snapshot(&mut driver, "res-edge-fac-mv-lock", &case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-fac-mv-lock" }))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("edit.tab.data")?;
        // Factor 0 (`col 1`, referenced by Dunnett) MUST be disabled on the Data tab!
        let locked_btn = driver.frame_meta().find_by_widget_id("edit.fac.col.1").cloned();
        ensure(
            locked_btn.as_ref().is_some_and(|e| !e.enabled),
            format!("10: locked reference factor `edit.fac.col.1` was enabled on Factorial Data tab: {locked_btn:?}"),
        )?;
        // Deselecting an unlocked factor (`col 6`) must clear `three_way = false`.
        driver.click_widget_id("edit.fac.col.6")?;
        ensure(
            matches!(driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind), Some(AnalysisKind::FactorialAnova(f)) if !f.three_way),
            "10: deselecting factor on Factorial Data tab did not clear `three_way`",
        )?;
        force_close_dialog(&mut driver);
    }

    // 12a & 12b: Localized `edit.two_group.hypothetical.step` in `de` locale + KM `Dunnett` sets `km_multiplicity_explicit`.
    {
        let mut de_driver = make_driver_for_locale(fixtures::build_all_stats_archetypes_doc()?, "de");
        let one_sample = edge_case(
            "edge_one_sample_de_step",
            DS_COL_UNPAIRED,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 12.5 }, ..TwoGroupSpec::default() }),
            SpecMeta::non_default_a(),
        );
        let _ = setup_and_snapshot(&mut de_driver, "res-edge-1s-de", &one_sample)?;
        dispatch_ui_command(&mut de_driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-edge-1s-de" }))?;
        sync_app_to_driver(&mut de_driver);
        let step_val = de_driver
            .frame_meta()
            .find_by_widget_id("edit.two_group.hypothetical.step.val")
            .and_then(|e| e.value.as_ref().and_then(|v| v.as_str()).map(str::to_owned));
        ensure(
            step_val.as_deref().is_some_and(|s| s.contains("12,5")),
            format!("12b: `edit.two_group.hypothetical.step` displayed unlocalized value in `de`: {step_val:?}"),
        )?;
        force_close_dialog(&mut de_driver);

        // 12a: KM pending-create selecting Dunnett sets `km_multiplicity_explicit = true`.
        let doc_km = fixtures::build_all_stats_archetypes_doc()?;
        let mut km_driver = make_driver_for_locale(doc_km, "en");
        let spec_km = AnalysisSpec::new(
            "res-edge-km-pending",
            fixtures::DS_SURV_3,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: MultiplicitySpec::default(),
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                treat_other_as: curvebook_doc::SurvivalOtherValuePolicy::Exclude,
                status_codes: Some(curvebook_doc::SurvivalStatusCodes {
                    event: Some(curvebook_doc::SurvivalStatusCode::Number(1.0)),
                    censored: Some(curvebook_doc::SurvivalStatusCode::Number(0.0)),
                }),
                ratio_median_ci: false,
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
                display_metric: None,
            }),
        )
        .map_err(|e| e.to_string())?;
        km_driver.state_mut().app.canvas_dialogs.edit_params.open_for_pending_create(spec_km, None);
        km_driver.state_mut().app.canvas_dialogs.active_dialog =
            ActiveDialog::EditAnalysisParameters { result_sheet_id: SheetId::new("res-edge-km-pending") };
        sync_app_to_driver(&mut km_driver);
        km_driver.click_widget_id("edit.tab.multiple_comparisons")?;
        km_driver.click_widget_id("edit.post_hoc.dunnett")?;
        ensure(
            km_driver.state().app.canvas_dialogs.edit_params.km_multiplicity_explicit,
            "12a: selecting `edit.post_hoc.dunnett` on pending-create KM did not set `km_multiplicity_explicit = true`",
        )?;
        force_close_dialog(&mut km_driver);
    }

    Ok(())
}
