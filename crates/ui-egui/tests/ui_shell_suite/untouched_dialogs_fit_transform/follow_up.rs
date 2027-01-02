#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Step-5 follow-up regression & untouched-dialog guards for `fit_modal` and `transform_modals`:
//! 1. `#33 #1` (`TransformValues`): Standard X/Y edits clear hidden `pharmacology_preset`, while
//!    visiting `Standard Functions` tab without editing preserves `pharmacology_preset`.
//! 2. `#35 #6b` (`fit_modal/compare.rs`): MultipleVariables `NonlinearRegression` parameter
//!    contrasts resolve MV curve entries so `fit.cmp.contrast.enable` is enabled & checked.
//! 3. `#35 #8` (`transform_modals/mod.rs`): Mid-session decimal-separator locale switch reformats
//!    untouched localized drafts (`TransformValues`, `Normalize`, `RemoveBaseline`, `Simulate`)
//!    without breaking validation or mutating saved specs.
//! 4. `#35 #11` (`transform_modals/mod.rs`): Non-MV `SelectAndTransform` saved with extract-only
//!    flags (`roles: None`, no filter/derived) reopens in `ExtractAndRearrange` rather than hiding
//!    extract checkboxes in `MvFilterAndTransform`.
//! 5. `#35 #9e` (`fit_modal/constrain_initial.rs`): Toggling `ParameterScope::Constant(v)` to
//!    `Free` and back to `Constant` preserves the exact earlier `f64` value instead of resetting to `1.0`.

use crate::prelude::*;
use curvebook_doc::{
    AsymmetricCiTransformPolicy, BaselineKind, BaselineOperation, ColumnSimulationSpec, ContingencySimDesign, ContingencySimulationSpec,
    CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, ErrorPropagationMode, FitFlagRules, FitMethod, MathTransformPreset,
    ModelComparisonMethod, ModelComparisonQuestion, NonlinearFitSpec, NormalizeAnchor, ParameterRule, ParameterScope, PharmacologyTransformPreset,
    PotencyRatioDirection, SimulationMode, SimulationNoise, TableKind, TransformAnalysisSpec,
};

use super::{
    DialogExitAction, RoundTripOptions, SHEET_COL_4, SHEET_MV_LONG, SHEET_XY_DOSE_ZERO, SHEET_XY_LOG_4PL, SavedDialogCase, build_fixture_app,
    collect_json_diffs, run_untouched_round_trip_with_options, save_case_via_command,
};

#[test]
fn review_f1_standard_xy_edit_clears_pharmacology_preset_while_tab_visit_preserves_it() {
    let mut app = build_fixture_app("en");
    let lb_case = SavedDialogCase::new(
        "f1_edit_lb_to_log10",
        SHEET_XY_DOSE_ZERO,
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: None,
            y_transform: None,
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk),
            interchange_xy: false,
            zero_x_substitute: Some(1e-6),
            asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
        }),
    )
    .with_min_tabs(2);
    let sid_untouched = save_case_via_command(&mut app, "res-f1-untouched", &lb_case).expect("save untouched");
    let sid_edit_x = save_case_via_command(&mut app, "res-f1-edit-x", &lb_case).expect("save edit_x");
    let sid_edit_y_k = save_case_via_command(&mut app, "res-f1-edit-yk", &lb_case).expect("save edit_yk");

    let mut driver = make_commit_driver(app);

    // 1. Untouched tab visit to Standard Functions + OK from Standard tab preserves LineweaverBurk.
    run_untouched_round_trip_with_options(
        &mut driver,
        &sid_untouched,
        &lb_case,
        "en",
        RoundTripOptions { action: DialogExitAction::ConfirmOk, focus_blur_inputs: true, click_apply_first: true, stay_on_last_visited_tab: true },
    )
    .expect("untouched visit to Standard Functions must preserve LineweaverBurk");

    // 2. Edit mode: switch to Standard Functions tab and pick `log10(X)` -> must clear `pharmacology_preset`.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_edit_x.as_str()).expect("select");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_edit_x.as_str() })).expect("open");
    sync_app_to_driver(&mut driver);
    driver.click_widget_id("edit.transform.mode.standard").expect("click standard tab");
    driver.run_settled();
    driver.click_widget_id("edit.transform.x_transform").expect("open X dropdown");
    driver.run_settled();
    driver.click_widget_id("edit.transform.x_transform.log10").expect("click log10(X)");
    driver.run_settled();
    driver.click_widget_id("modal.ok").expect("click ok");
    driver.run_settled();
    assert!(driver.state().last_intent_error.is_none(), "intent error: {:?}", driver.state().last_intent_error);
    let after_x = &driver.state().app.document().result_sheet(&sid_edit_x).expect("rs x").analysis.kind;
    assert!(
        matches!(
            after_x,
            AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform: Some(MathTransformPreset::Log10), pharmacology_preset: None, .. })
        ),
        "choosing Standard log10(X) after LineweaverBurk must clear pharmacology_preset, got {after_x:?}"
    );

    // 3. Edit mode: switch to Standard Functions tab, pick `Y * K`, type `"2.5"`, OK -> clears `pharmacology_preset`.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_edit_y_k.as_str()).expect("select");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_edit_y_k.as_str() })).expect("open");
    sync_app_to_driver(&mut driver);
    driver.click_widget_id("edit.transform.mode.standard").expect("click standard tab");
    driver.run_settled();
    driver.click_widget_id("edit.transform.y_transform").expect("open Y dropdown");
    driver.run_settled();
    driver.click_widget_id("edit.transform.y_transform.multiply_k").expect("click Y*K");
    driver.run_settled();
    set_textbox(&mut driver, "edit.transform.constant_k", "2.5").expect("set K");
    driver.run_settled();
    driver.click_widget_id("modal.ok").expect("click ok");
    driver.run_settled();
    assert!(driver.state().last_intent_error.is_none(), "intent error: {:?}", driver.state().last_intent_error);
    let after_yk = &driver.state().app.document().result_sheet(&sid_edit_y_k).expect("rs yk").analysis.kind;
    assert!(
        matches!(
            after_yk,
            AnalysisKind::Transform(TransformAnalysisSpec::Math {
                y_transform: Some(MathTransformPreset::LinearScale { slope, intercept }),
                pharmacology_preset: None,
                ..
            }) if (*slope - 2.5).abs() < 1e-12 && *intercept == 0.0
        ),
        "choosing Standard Y*K after LineweaverBurk must clear pharmacology_preset and apply Y*2.5, got {after_yk:?}"
    );

    // 4. Standalone mode: pick Lineweaver-Burk -> switch to Standard Functions -> pick `log10(X)` -> OK -> no hidden stacking.
    let count_before = driver.state().app.document().result_sheets.len();
    driver.state_mut().app.egui_views.transform_modals.open_kind = Some(TransformModalKind::TransformValues);
    driver.state_mut().app.egui_views.transform_modals.target_sheet_id = Some(SheetId::new(SHEET_XY_DOSE_ZERO));
    sync_app_to_driver(&mut driver);
    driver.click_widget_id("edit.transform.mode.pharmacology").expect("click pharm tab");
    driver.run_settled();
    driver.click_widget_id("edit.transform.pharmacology").expect("open pharmacology dropdown");
    driver.run_settled();
    driver.click_widget_id("edit.transform.pharmacology.lineweaver_burk").expect("click LB");
    driver.run_settled();
    driver.click_widget_id("edit.transform.mode.standard").expect("click std tab");
    driver.run_settled();
    driver.click_widget_id("edit.transform.x_transform").expect("open X dropdown");
    driver.run_settled();
    driver.click_widget_id("edit.transform.x_transform.log10").expect("click log10");
    driver.run_settled();
    driver.click_widget_id("modal.ok").expect("click ok");
    driver.run_settled();
    assert!(driver.state().last_intent_error.is_none(), "standalone intent error: {:?}", driver.state().last_intent_error);
    assert_eq!(driver.state().app.document().result_sheets.len(), count_before + 1, "expected new Transform result");
    let created = &driver.state().app.document().result_sheets.last().expect("created rs").analysis.kind;
    assert!(
        matches!(
            created,
            AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform: Some(MathTransformPreset::Log10), pharmacology_preset: None, .. })
        ),
        "standalone Standard log10(X) after LineweaverBurk must clear standalone_pharmacology_preset, got {created:?}"
    );
}

#[test]
fn blind_6b_mv_nonlinear_fit_parameter_contrasts_enabled_and_checked() {
    let mut app = build_fixture_app("en");

    // Case 1: MV grouped curves (`Group` = Ctrl / Tx) with VsControl contrast on curve 1 ("Tx").
    let mut nl_grp = NonlinearFitSpec::new("michaelis_menten");
    nl_grp.mv_x_columns = vec![2];
    nl_grp.mv_y_column = Some(3);
    nl_grp.mv_group_columns = vec![0];
    nl_grp.parameter_contrasts = Some(CurveParameterContrastSpec {
        family: CurveContrastFamily::VsControl { control_dataset_index: 1 },
        adjustment: CurveContrastAdjustment::BenjaminiHochbergFdr,
        prefer_profile_ci: false,
        ..CurveParameterContrastSpec::default()
    });
    let case_grp =
        SavedDialogCase::new("mv_fit_contrasts_grouped", SHEET_MV_LONG, AnalysisKind::NonlinearRegression(Box::new(nl_grp))).with_min_tabs(8);

    // Case 2: MV multi-Y curves (`mv_y_columns = [3, 4]`, no grouping) with AllPairs contrasts.
    let mut nl_multi_y = NonlinearFitSpec::new("michaelis_menten");
    nl_multi_y.mv_x_columns = vec![2];
    nl_multi_y.mv_y_columns = vec![3, 4];
    nl_multi_y.parameter_contrasts = Some(CurveParameterContrastSpec {
        family: CurveContrastFamily::AllPairs,
        adjustment: CurveContrastAdjustment::Holm,
        prefer_profile_ci: true,
        ..CurveParameterContrastSpec::default()
    });
    let case_multi_y =
        SavedDialogCase::new("mv_fit_contrasts_multi_y", SHEET_MV_LONG, AnalysisKind::NonlinearRegression(Box::new(nl_multi_y))).with_min_tabs(8);

    let sid_grp = save_case_via_command(&mut app, "res-mv-contrast-grp", &case_grp).expect("save mv grp");
    let sid_multi_y = save_case_via_command(&mut app, "res-mv-contrast-multiy", &case_multi_y).expect("save mv multi-y");

    let mut driver = make_commit_driver(app);
    for (sid, case, expected_ctrl_label) in [(&sid_grp, &case_grp, Some("Tx")), (&sid_multi_y, &case_multi_y, None)] {
        select_sheet_app_synced(&mut driver.state_mut().app, sid.as_str()).expect("select");
        ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid.as_str() })).expect("open");
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("fit.tab.compare").expect("click compare tab");
        driver.run_settled();
        scroll_modal_until_visible(&mut driver, "fit.cmp.contrast.enable");

        let enable_node = driver
            .frame_meta()
            .find_by_widget_id("fit.cmp.contrast.enable")
            .cloned()
            .unwrap_or_else(|| panic!("[{}] missing fit.cmp.contrast.enable", case.label));
        assert!(
            enable_node.enabled,
            "[{}] fit.cmp.contrast.enable must be ENABLED on multi-curve MV table (reason={:?})",
            case.label, enable_node.disabled_reason
        );
        assert_eq!(
            enable_node.value,
            Some(json!(true)),
            "[{}] fit.cmp.contrast.enable must show CHECKED when parameter_contrasts is saved",
            case.label
        );
        scroll_modal_until_visible(&mut driver, "fit.cmp.contrast.control_dataset");
        let ctrl_node = driver
            .frame_meta()
            .find_by_widget_id("fit.cmp.contrast.control_dataset")
            .cloned()
            .unwrap_or_else(|| panic!("[{}] missing fit.cmp.contrast.control_dataset", case.label));
        if let Some(expected_lbl) = expected_ctrl_label {
            assert!(ctrl_node.enabled, "[{}] VsControl picker must be enabled", case.label);
            assert_eq!(ctrl_node.label, expected_lbl, "[{}] expected MV curve label `{expected_lbl}`, got `{}`", case.label, ctrl_node.label);
        }

        // Confirm untouched OK preserves saved spec identically.
        driver.click_widget_id("modal.cancel").expect("cancel");
        driver.run_settled();
        run_untouched_round_trip_with_options(&mut driver, sid, case, "en", RoundTripOptions::standard(DialogExitAction::ConfirmOk))
            .expect("untouched OK must preserve MV parameter_contrasts");
    }
}

#[test]
fn blind_8_mid_session_locale_decimal_separator_switch_preserves_untouched_transforms() {
    let cases = [
        SavedDialogCase::new(
            "loc_switch_math",
            SHEET_XY_DOSE_ZERO,
            AnalysisKind::Transform(TransformAnalysisSpec::Math {
                x_transform: Some(MathTransformPreset::Log10),
                y_transform: Some(MathTransformPreset::LinearScale { slope: 1.0, intercept: 1.5 }),
                error_propagation: ErrorPropagationMode::ReplicateEndpoints,
                pharmacology_preset: None,
                interchange_xy: false,
                zero_x_substitute: Some(0.125),
                asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
            }),
        )
        .with_min_tabs(2),
        SavedDialogCase::new(
            "loc_switch_normalize",
            SHEET_COL_4,
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::FixedValue(1.5),
                hundred_anchor: NormalizeAnchor::FixedValue(137.125),
                output_percent: true,
                per_data_set: true,
            }),
        ),
        SavedDialogCase::new(
            "loc_switch_remove_baseline",
            SHEET_COL_4,
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                baseline_columns: vec![0],
                operation: BaselineOperation::Difference,
                baseline_kind: Some(BaselineKind::Constant(137.125)),
                retain_unselected_columns: false,
            }),
        ),
        SavedDialogCase::new(
            "loc_switch_simulate",
            SHEET_XY_DOSE_ZERO,
            AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
                seed: 42,
                row_count: 10,
                replicates: 2,
                x_min: 0.5,
                x_max: 137.125,
                equation_id: String::from("michaelis_menten"),
                parameters: vec![(String::from("Vmax"), 137.125), (String::from("Km"), 1.5)],
                noise: SimulationNoise::Gaussian { sd: 0.25 },
                simulation_mode: None,
            }),
        ),
    ];

    for (from_locale, to_locale) in [("de", "en"), ("en", "de")] {
        let mut app = build_fixture_app(from_locale);
        let mut saved = Vec::new();
        for (idx, case) in cases.iter().enumerate() {
            let sid = save_case_via_command(&mut app, &format!("res-loc-{from_locale}-{to_locale}-{idx}"), case).expect("save");
            saved.push((sid, case));
        }
        let mut driver = make_commit_driver(app);
        let mut failures = Vec::new();

        for (sid, case) in &saved {
            // Ensure starting locale matches `from_locale`.
            ui_cmd(&mut driver.state_mut().app, "ui.locale.set", json!({ "locale": from_locale })).expect("set start locale");
            sync_app_to_driver(&mut driver);

            let tag = format!("[{} | {from_locale}->{to_locale}]", case.label);
            let before_spec = driver.state().app.document().result_sheet(sid).expect("before").analysis.clone();
            let before_json = serde_json::to_value(&before_spec).expect("before json");

            select_sheet_app_synced(&mut driver.state_mut().app, sid.as_str()).expect("select");
            ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid.as_str() })).expect("open");
            sync_app_to_driver(&mut driver);

            // Switch locale mid-session while dialog stays open!
            ui_cmd(&mut driver.state_mut().app, "ui.locale.set", json!({ "locale": to_locale })).expect("switch locale");
            sync_app_to_driver(&mut driver);

            let ok_node = driver.frame_meta().find_by_widget_id("modal.ok").cloned();
            if ok_node.as_ref().is_none_or(|e| !e.enabled) {
                let reason = ok_node.and_then(|e| e.disabled_reason).unwrap_or_else(|| String::from("<missing>"));
                let val_err = driver.state().app.egui_views.transform_modals.validation_error.clone();
                failures.push(format!("{tag} `modal.ok` disabled after mid-session locale switch (reason={reason}, validation_error={val_err:?})"));
                let _ = driver.click_widget_id("modal.cancel");
                driver.run_settled();
                continue;
            }
            if let Err(err) = driver.click_widget_id("modal.ok") {
                failures.push(format!("{tag} click ok failed: {err}"));
                continue;
            }
            driver.run_settled();
            if let Some(err) = driver.state().last_intent_error.clone() {
                failures.push(format!("{tag} intent error on ok: {err}"));
                continue;
            }
            let after_spec = driver.state().app.document().result_sheet(sid).expect("after").analysis.clone();
            let after_json = serde_json::to_value(&after_spec).expect("after json");
            let mut diffs = Vec::new();
            collect_json_diffs("$", &before_json, &after_json, &mut diffs);
            if !diffs.is_empty() || before_spec != after_spec {
                failures.push(format!("{tag} spec mutated after mid-session locale switch + OK:\n  {}", diffs.join("\n  ")));
            }
        }

        assert!(
            failures.is_empty(),
            "mid-session locale switch ({from_locale}->{to_locale}): {} failure(s):\n\n{}",
            failures.len(),
            failures.join("\n\n")
        );
    }
}

#[test]
fn blind_11_non_mv_extract_and_rearrange_reopens_in_extract_modal() {
    let mut app = build_fixture_app("en");
    let extract_non_mv = SavedDialogCase::new(
        "non_mv_extract_reopen",
        SHEET_COL_4,
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: TableKind::Xy,
            derived_columns: Vec::new(),
            complete_rows_only: true,
            subject_column: None,
            row_title_column: None,
            contingency_count_column: None,
            include_variable_name_prefixes: true,
            roles: None,
        }),
    )
    .with_min_tabs(2);
    let sid = save_case_via_command(&mut app, "res-non-mv-extract", &extract_non_mv).expect("save non-mv extract");
    let mut driver = make_commit_driver(app);

    // 1. Opening Edit Parameters must route to 2-tab ExtractAndRearrange (showing extract checkboxes), NOT 4-tab MvFilterAndTransform.
    select_sheet_app_synced(&mut driver.state_mut().app, sid.as_str()).expect("select");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid.as_str() })).expect("open");
    sync_app_to_driver(&mut driver);
    assert!(
        driver.frame_meta().find_by_widget_id("edit.transform.extract.include_prefixes").is_some(),
        "non-MV SelectAndTransform with extract flags must expose edit.transform.extract.include_prefixes"
    );
    assert!(
        driver.frame_meta().find_by_widget_id("edit.transform.extract.complete_rows_only").is_some(),
        "non-MV SelectAndTransform with extract flags must expose edit.transform.extract.complete_rows_only"
    );
    assert!(
        driver.frame_meta().find_by_widget_id("edit.tab.data_arrangement").is_some(),
        "non-MV SelectAndTransform with extract flags must open 2-tab ExtractAndRearrange"
    );
    driver.click_widget_id("modal.cancel").expect("cancel");
    driver.run_settled();

    // 2. Untouched round-trip preserves every field identically.
    run_untouched_round_trip_with_options(
        &mut driver,
        &sid,
        &extract_non_mv,
        "en",
        RoundTripOptions { action: DialogExitAction::ConfirmOk, focus_blur_inputs: true, click_apply_first: true, stay_on_last_visited_tab: false },
    )
    .expect("untouched OK must preserve non-MV ExtractAndRearrange spec");

    // 3. Unchecking both extract checkboxes keeps the modal sticky in ExtractAndRearrange until OK and persists the edit.
    select_sheet_app_synced(&mut driver.state_mut().app, sid.as_str()).expect("select");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid.as_str() })).expect("open");
    sync_app_to_driver(&mut driver);
    driver.click_widget_id("edit.transform.extract.include_prefixes").expect("uncheck prefixes");
    driver.run_settled();
    driver.click_widget_id("edit.transform.extract.complete_rows_only").expect("uncheck complete_rows_only");
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("edit.tab.data_arrangement").is_some(),
        "unchecking both extract flags must stay in ExtractAndRearrange (edit_sticky)"
    );
    driver.click_widget_id("modal.ok").expect("ok");
    driver.run_settled();
    let updated = &driver.state().app.document().result_sheet(&sid).expect("updated rs").analysis.kind;
    assert!(
        matches!(
            updated,
            AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                complete_rows_only: false,
                include_variable_name_prefixes: false,
                ..
            })
        ),
        "expected unchecked extract flags persisted, got {updated:?}"
    );
}

#[test]
fn blind_9e_fit_modal_constant_constraint_toggle_away_and_back_preserves_value() {
    let exact_const = 1.234_567_89e-9_f64;
    let mut app = build_fixture_app("en");
    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl.parameter_rules = vec![ParameterRule {
        name: String::from("Bottom"),
        scope: ParameterScope::Constant(exact_const),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    }];
    let case = SavedDialogCase::new("fit_const_toggle_back", SHEET_XY_LOG_4PL, AnalysisKind::NonlinearRegression(Box::new(nl))).with_min_tabs(7);
    let sid = save_case_via_command(&mut app, "res-fit-const-toggle", &case).expect("save fit");
    let mut driver = make_commit_driver(app);

    select_sheet_app_synced(&mut driver.state_mut().app, sid.as_str()).expect("select");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid.as_str() })).expect("open");
    sync_app_to_driver(&mut driver);
    driver.click_widget_id("fit.tab.constraints").expect("constraints tab");
    driver.run_settled();

    // Toggle Fixed Constant -> Free -> back to Fixed Constant without typing a new number.
    driver.click_widget_id("fit.con.rule.Bottom.local").expect("toggle Free");
    driver.run_settled();
    driver.click_widget_id("fit.con.rule.Bottom.fixed").expect("toggle back Fixed");
    driver.run_settled();
    driver.click_widget_id("modal.ok").expect("ok");
    driver.run_settled();
    assert!(driver.state().last_intent_error.is_none(), "intent error: {:?}", driver.state().last_intent_error);

    let AnalysisKind::NonlinearRegression(after_nl) = &driver.state().app.document().result_sheet(&sid).expect("rs").analysis.kind else {
        panic!("expected NonlinearRegression");
    };
    let bottom = after_nl.parameter_rules.iter().find(|r| r.name == "Bottom").expect("Bottom rule");
    assert_eq!(
        bottom.scope,
        ParameterScope::Constant(exact_const),
        "toggling Constant -> Free -> Constant must restore exact earlier f64 value {exact_const}, got {:?}",
        bottom.scope
    );
}

#[test]
fn review2_mid_session_locale_switch_preserves_unsaved_transform_edits() {
    let mut app = build_fixture_app("en");
    let math_case = SavedDialogCase::new(
        "loc_edit_math",
        SHEET_XY_DOSE_ZERO,
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: Some(MathTransformPreset::Log10),
            y_transform: Some(MathTransformPreset::LinearScale { slope: 1.0, intercept: 1.5 }),
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: Some(0.125),
            asymmetric_ci_policy: AsymmetricCiTransformPolicy::Default,
        }),
    )
    .with_min_tabs(2);
    let norm_case = SavedDialogCase::new(
        "loc_edit_norm",
        SHEET_COL_4,
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(1.5),
            hundred_anchor: NormalizeAnchor::FixedValue(137.125),
            output_percent: true,
            per_data_set: true,
        }),
    );
    let base_case = SavedDialogCase::new(
        "loc_edit_base",
        SHEET_COL_4,
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Difference,
            baseline_kind: Some(BaselineKind::Constant(137.125)),
            retain_unselected_columns: false,
        }),
    );
    let sim_case = SavedDialogCase::new(
        "loc_edit_sim",
        SHEET_XY_DOSE_ZERO,
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
            seed: 42,
            row_count: 10,
            replicates: 2,
            x_min: 0.5,
            x_max: 137.125,
            equation_id: String::from("michaelis_menten"),
            parameters: vec![(String::from("Vmax"), 137.125), (String::from("Km"), 1.5)],
            noise: SimulationNoise::Gaussian { sd: 0.25 },
            simulation_mode: None,
        }),
    );

    let sid_math = save_case_via_command(&mut app, "res-r2-loc-math", &math_case).expect("save math");
    let sid_math_rev = save_case_via_command(&mut app, "res-r2-loc-math-rev", &math_case).expect("save math rev");
    let sid_norm = save_case_via_command(&mut app, "res-r2-loc-norm", &norm_case).expect("save norm");
    let sid_base = save_case_via_command(&mut app, "res-r2-loc-base", &base_case).expect("save base");
    let sid_sim = save_case_via_command(&mut app, "res-r2-loc-sim", &sim_case).expect("save sim");
    let mut driver = make_commit_driver(app);

    // 1. TransformValues (Math): edit invalid zero_x_substitute ("-1") + valid constant_k ("2.5") in `en`, switch `en -> de` -> neither wiped!
    select_sheet_app_synced(&mut driver.state_mut().app, sid_math.as_str()).expect("select math");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_math.as_str() })).expect("open math");
    sync_app_to_driver(&mut driver);
    scroll_modal_until_visible(&mut driver, "edit.transform.zero_x_substitute");
    set_textbox(&mut driver, "edit.transform.zero_x_substitute", "-1").expect("set invalid zero_x");
    scroll_modal_until_visible(&mut driver, "edit.transform.constant_k");
    set_textbox(&mut driver, "edit.transform.constant_k", "2.5").expect("set K");
    ui_cmd(&mut driver.state_mut().app, "ui.locale.set", json!({ "locale": "de" })).expect("switch en->de");
    sync_app_to_driver(&mut driver);
    assert_eq!(
        driver.state().app.egui_views.transform_modals.values.zero_x_substitute_draft,
        "-1",
        "Math invalid zero_x_substitute draft must not be wiped on en->de"
    );
    assert_eq!(driver.state().app.egui_views.transform_modals.values.constant_k_draft, "2,5", "Math constant_k edit must survive en->de");
    scroll_modal_until_visible(&mut driver, "edit.transform.zero_x_substitute");
    set_textbox(&mut driver, "edit.transform.zero_x_substitute", "0,25").expect("fix zero_x in de");
    driver.click_widget_id("modal.ok").expect("ok math");
    driver.run_settled();
    assert!(driver.state().last_intent_error.is_none(), "math intent error: {:?}", driver.state().last_intent_error);
    let math_after = &driver.state().app.document().result_sheet(&sid_math).expect("rs math").analysis.kind;
    assert!(
        matches!(
            math_after,
            AnalysisKind::Transform(TransformAnalysisSpec::Math {
                y_transform: Some(MathTransformPreset::LinearScale { slope, intercept }),
                zero_x_substitute: Some(zx),
                ..
            }) if (*slope - 1.0).abs() < 1e-12 && (*intercept - 2.5).abs() < 1e-12 && (*zx - 0.25).abs() < 1e-12
        ),
        "Math edits after en->de must commit (intercept=2.5, zero_x=0.25), got {math_after:?}"
    );

    // 1b. TransformValues: edit in `de`, switch `de -> en`, revert back to saved value -> untouched baseline matches!
    let before_rev = driver.state().app.document().result_sheet(&sid_math_rev).expect("before rev").analysis.clone();
    select_sheet_app_synced(&mut driver.state_mut().app, sid_math_rev.as_str()).expect("select math rev");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_math_rev.as_str() })).expect("open math rev");
    sync_app_to_driver(&mut driver);
    scroll_modal_until_visible(&mut driver, "edit.transform.zero_x_substitute");
    set_textbox(&mut driver, "edit.transform.zero_x_substitute", "0,5").expect("edit zero_x in de");
    ui_cmd(&mut driver.state_mut().app, "ui.locale.set", json!({ "locale": "en" })).expect("switch de->en");
    sync_app_to_driver(&mut driver);
    assert_eq!(driver.state().app.egui_views.transform_modals.values.zero_x_substitute_draft, "0.5", "Math edit must survive de->en");
    set_textbox(&mut driver, "edit.transform.zero_x_substitute", "0.125").expect("revert zero_x in en");
    driver.click_widget_id("modal.ok").expect("ok math rev");
    driver.run_settled();
    assert_eq!(driver.state().app.document().result_sheet(&sid_math_rev).expect("after rev").analysis, before_rev);

    // 2. Normalize: edit zero_custom ("42.5"), set invalid hundred_custom ("bad"), uncheck percent -> switch en->de -> fix hundred -> OK.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_norm.as_str()).expect("select norm");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_norm.as_str() })).expect("open norm");
    sync_app_to_driver(&mut driver);
    scroll_modal_until_visible(&mut driver, "edit.transform.norm_zero.custom_value");
    set_textbox(&mut driver, "edit.transform.norm_zero.custom_value", "42.5").expect("set norm zero");
    scroll_modal_until_visible(&mut driver, "edit.transform.norm_hundred.custom_value");
    set_textbox(&mut driver, "edit.transform.norm_hundred.custom_value", "bad").expect("set invalid norm hundred");
    scroll_modal_until_visible(&mut driver, "edit.transform.norm_percent");
    driver.click_widget_id("edit.transform.norm_percent").expect("uncheck percent");
    driver.run_settled();
    ui_cmd(&mut driver.state_mut().app, "ui.locale.set", json!({ "locale": "de" })).expect("switch norm en->de");
    sync_app_to_driver(&mut driver);
    assert_eq!(driver.state().app.egui_views.transform_modals.normalize.zero_custom_draft, "42,5", "Normalize zero edit must survive en->de");
    assert_eq!(
        driver.state().app.egui_views.transform_modals.normalize.hundred_custom_draft,
        "bad",
        "Normalize invalid hundred draft must not be wiped"
    );
    assert!(!driver.state().app.egui_views.transform_modals.normalize.percent, "Normalize output_percent toggle must survive en->de");
    scroll_modal_until_visible(&mut driver, "edit.transform.norm_hundred.custom_value");
    set_textbox(&mut driver, "edit.transform.norm_hundred.custom_value", "200,5").expect("fix norm hundred in de");
    driver.click_widget_id("modal.ok").expect("ok norm");
    driver.run_settled();
    assert!(driver.state().last_intent_error.is_none(), "norm intent error: {:?}", driver.state().last_intent_error);
    let norm_after = &driver.state().app.document().result_sheet(&sid_norm).expect("rs norm").analysis.kind;
    assert_eq!(
        *norm_after,
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(42.5),
            hundred_anchor: NormalizeAnchor::FixedValue(200.5),
            output_percent: false,
            per_data_set: true,
        }),
        "Normalize edits after en->de must commit cleanly"
    );

    // 3. RemoveBaseline: edit constant to invalid + switch op to Ratio + check retain_unselected -> switch en->de -> fix constant -> OK.
    ui_cmd(&mut driver.state_mut().app, "ui.locale.set", json!({ "locale": "en" })).expect("reset en");
    sync_app_to_driver(&mut driver);
    select_sheet_app_synced(&mut driver.state_mut().app, sid_base.as_str()).expect("select base");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_base.as_str() })).expect("open base");
    sync_app_to_driver(&mut driver);
    scroll_modal_until_visible(&mut driver, "edit.transform.baseline.constant");
    set_textbox(&mut driver, "edit.transform.baseline.constant", "bad").expect("set invalid constant");
    scroll_modal_until_visible(&mut driver, "edit.transform.baseline_operation.ratio");
    driver.click_widget_id("edit.transform.baseline_operation.ratio").expect("click ratio");
    driver.run_settled();
    scroll_modal_until_visible(&mut driver, "edit.transform.baseline.retain_unselected");
    driver.click_widget_id("edit.transform.baseline.retain_unselected").expect("check retain");
    driver.run_settled();
    ui_cmd(&mut driver.state_mut().app, "ui.locale.set", json!({ "locale": "de" })).expect("switch base en->de");
    sync_app_to_driver(&mut driver);
    assert_eq!(driver.state().app.egui_views.transform_modals.baseline.constant_draft, "bad", "RemoveBaseline invalid draft must not be wiped");
    assert_eq!(driver.state().app.egui_views.transform_modals.baseline.op, BaselineOperation::Ratio, "RemoveBaseline op edit must survive en->de");
    assert!(driver.state().app.egui_views.transform_modals.baseline.retain_unselected_columns, "RemoveBaseline retain edit must survive en->de");
    scroll_modal_until_visible(&mut driver, "edit.transform.baseline.constant");
    set_textbox(&mut driver, "edit.transform.baseline.constant", "42,5").expect("fix constant in de");
    driver.click_widget_id("modal.ok").expect("ok base");
    driver.run_settled();
    assert!(driver.state().last_intent_error.is_none(), "base intent error: {:?}", driver.state().last_intent_error);
    let base_after = &driver.state().app.document().result_sheet(&sid_base).expect("rs base").analysis.kind;
    assert_eq!(
        *base_after,
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: Vec::new(),
            operation: BaselineOperation::Ratio,
            baseline_kind: Some(BaselineKind::Constant(42.5)),
            retain_unselected_columns: true,
        }),
        "RemoveBaseline edits after en->de must commit cleanly"
    );

    // 4. Simulate: edit x_min, invalid x_max, params, noise_param in `en` -> switch `en -> de` -> fix x_max -> OK.
    ui_cmd(&mut driver.state_mut().app, "ui.locale.set", json!({ "locale": "en" })).expect("reset en");
    sync_app_to_driver(&mut driver);
    select_sheet_app_synced(&mut driver.state_mut().app, sid_sim.as_str()).expect("select sim");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_sim.as_str() })).expect("open sim");
    sync_app_to_driver(&mut driver);
    scroll_modal_until_visible(&mut driver, "edit.transform.simulate.x_min");
    set_textbox(&mut driver, "edit.transform.simulate.x_min", "1.25").expect("set x_min");
    set_textbox(&mut driver, "edit.transform.simulate.x_max", "bad").expect("set invalid x_max");
    scroll_modal_until_visible(&mut driver, "edit.transform.simulate.params");
    set_textbox(&mut driver, "edit.transform.simulate.params", "Vmax=150.25, Km=2.5").expect("set params");
    scroll_modal_until_visible(&mut driver, "edit.transform.simulate.noise_param");
    set_textbox(&mut driver, "edit.transform.simulate.noise_param", "0.75").expect("set noise sd");
    ui_cmd(&mut driver.state_mut().app, "ui.locale.set", json!({ "locale": "de" })).expect("switch sim en->de");
    sync_app_to_driver(&mut driver);
    assert_eq!(driver.state().app.egui_views.transform_modals.simulate.x_min_draft, "1,25", "Simulate x_min edit must survive en->de");
    assert_eq!(driver.state().app.egui_views.transform_modals.simulate.x_max_draft, "bad", "Simulate invalid x_max draft must not be wiped");
    assert_eq!(
        driver.state().app.egui_views.transform_modals.simulate.params_draft,
        "Vmax=150,25; Km=2,5",
        "Simulate params edit must re-localize cleanly on en->de"
    );
    assert_eq!(driver.state().app.egui_views.transform_modals.simulate.noise_param_draft, "0,75", "Simulate noise_param edit must survive en->de");
    scroll_modal_until_visible(&mut driver, "edit.transform.simulate.x_max");
    set_textbox(&mut driver, "edit.transform.simulate.x_max", "250,5").expect("fix x_max in de");
    driver.click_widget_id("modal.ok").expect("ok sim");
    driver.run_settled();
    assert!(driver.state().last_intent_error.is_none(), "sim intent error: {:?}", driver.state().last_intent_error);
    let sim_after = &driver.state().app.document().result_sheet(&sid_sim).expect("rs sim").analysis.kind;
    assert_eq!(
        *sim_after,
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
            seed: 42,
            row_count: 10,
            replicates: 2,
            x_min: 1.25,
            x_max: 250.5,
            equation_id: String::from("michaelis_menten"),
            parameters: vec![(String::from("Vmax"), 150.25), (String::from("Km"), 2.5)],
            noise: SimulationNoise::Gaussian { sd: 0.75 },
            simulation_mode: None,
        }),
        "Simulate edits after en->de must commit cleanly"
    );
}

#[test]
fn blind3_fit_modal_toggle_off_and_back_retains_earlier_values() {
    let mut app = build_fixture_app("en");
    let exact_x_max = (3e-5_f64).log10();
    let custom_flags = FitFlagRules {
        min_r_squared: Some(0.92),
        min_observations: Some(7),
        max_dependency: Some(0.95),
        min_normality_p: Some(0.01),
        min_runs_or_lof_p: Some(0.02),
        max_rout_outliers: Some(1),
        exclude_flagged_from_summary: true,
    };
    let custom_contrasts = CurveParameterContrastSpec {
        family: CurveContrastFamily::VsControl { control_dataset_index: 1 },
        adjustment: CurveContrastAdjustment::BenjaminiHochbergFdr,
        prefer_profile_ci: false,
        potency_ratio_direction: PotencyRatioDirection::FoldChangeBOverA,
        include_parallelism_test: false,
    };

    let mut nl_all = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_all.comparison_method = Some(ModelComparisonMethod::Aicc);
    nl_all.comparison_question =
        Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("HillSlope"), theoretical_value: 2.75 });
    nl_all.parameter_contrasts = Some(custom_contrasts.clone());
    nl_all.x_range_filter = Some((Some(-8.75), Some(exact_x_max)));
    nl_all.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 5.0 };
    nl_all.fit_flag_rules = Some(custom_flags.clone());

    let mut nl_alt = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_alt.comparison_method = Some(ModelComparisonMethod::Aicc);
    nl_alt.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("straight_line") });

    let nl_fresh = NonlinearFitSpec::new("log_agonist_vs_response_4pl");

    let sid_all = save_case_via_command(
        &mut app,
        "res-fit-toggle-all",
        &SavedDialogCase::new("fit_toggle_all", SHEET_XY_LOG_4PL, AnalysisKind::NonlinearRegression(Box::new(nl_all))).with_min_tabs(7),
    )
    .expect("save nl_all");
    let sid_alt = save_case_via_command(
        &mut app,
        "res-fit-toggle-alt",
        &SavedDialogCase::new("fit_toggle_alt", SHEET_XY_LOG_4PL, AnalysisKind::NonlinearRegression(Box::new(nl_alt))).with_min_tabs(7),
    )
    .expect("save nl_alt");
    let sid_fresh = save_case_via_command(
        &mut app,
        "res-fit-toggle-fresh",
        &SavedDialogCase::new("fit_toggle_fresh", SHEET_XY_LOG_4PL, AnalysisKind::NonlinearRegression(Box::new(nl_fresh))).with_min_tabs(7),
    )
    .expect("save nl_fresh");
    let mut driver = make_commit_driver(app);

    // 1. Toggle all 5 settings off and back on inside a single session, then confirm OK.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_all.as_str()).expect("select all");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_all.as_str() })).expect("open all");
    sync_app_to_driver(&mut driver);

    // Compare tab: toggle fit.cmp.none -> back to fit.cmp.aicc, and uncheck/recheck fit.cmp.contrast.enable.
    driver.click_widget_id("fit.tab.compare").expect("compare tab");
    driver.run_settled();
    driver.click_widget_id("fit.cmp.none").expect("click cmp none");
    driver.run_settled();
    driver.click_widget_id("fit.cmp.aicc").expect("click cmp aicc back");
    driver.run_settled();
    let AnalysisKind::NonlinearRegression(after_cmp_toggle) =
        &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft after cmp").kind
    else {
        panic!("expected NonlinearRegression draft");
    };
    assert_eq!(
        after_cmp_toggle.comparison_question,
        Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("HillSlope"), theoretical_value: 2.75 }),
        "fit.cmp.none -> fit.cmp.aicc must restore earlier comparison question immediately"
    );
    scroll_modal_until_visible(&mut driver, "fit.cmp.contrast.enable");
    driver.click_widget_id("fit.cmp.contrast.enable").expect("uncheck contrasts");
    driver.run_settled();
    driver.click_widget_id("fit.cmp.contrast.enable").expect("recheck contrasts");
    driver.run_settled();

    // Range tab: uncheck/recheck fit.wr.x_range_enable.
    driver.click_widget_id("fit.tab.weights_range").expect("range tab");
    driver.run_settled();
    driver.click_widget_id("fit.wr.x_range_enable").expect("uncheck x_range");
    driver.run_settled();
    driver.click_widget_id("fit.wr.x_range_enable").expect("recheck x_range");
    driver.run_settled();

    // Weight tab: switch ROUT (Q=5.0%) -> Least Squares -> back to ROUT.
    driver.click_widget_id("fit.tab.weight").expect("weight tab");
    driver.run_settled();
    driver.click_widget_id("fit.method.ls").expect("switch to ls");
    driver.run_settled();
    driver.click_widget_id("fit.method.rout").expect("switch back to rout");
    driver.run_settled();

    // Output tab: uncheck/recheck fit.flags.enable (Advanced auto-expanded because modified).
    driver.click_widget_id("fit.tab.output").expect("output tab");
    driver.run_settled();
    scroll_modal_until_visible(&mut driver, "fit.flags.enable");
    driver.click_widget_id("fit.flags.enable").expect("uncheck flags");
    driver.run_settled();
    driver.click_widget_id("fit.flags.enable").expect("recheck flags");
    driver.run_settled();

    driver.click_widget_id("modal.ok").expect("ok all");
    driver.run_settled();
    assert!(driver.state().last_intent_error.is_none(), "intent error: {:?}", driver.state().last_intent_error);

    let AnalysisKind::NonlinearRegression(after_all) = &driver.state().app.document().result_sheet(&sid_all).expect("rs all").analysis.kind else {
        panic!("expected NonlinearRegression");
    };
    assert_eq!(
        after_all.comparison_question,
        Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("HillSlope"), theoretical_value: 2.75 }),
        "fit.cmp.none -> fit.cmp.aicc must restore earlier comparison question & theoretical value"
    );
    assert_eq!(
        after_all.parameter_contrasts,
        Some(custom_contrasts),
        "fit.cmp.contrast.enable off -> on must restore earlier CurveParameterContrastSpec"
    );
    assert_eq!(
        after_all.x_range_filter.map(|(lo, hi)| (lo.map(f64::to_bits), hi.map(f64::to_bits))),
        Some((Some((-8.75_f64).to_bits()), Some(exact_x_max.to_bits()))),
        "fit.wr.x_range_enable off -> on must restore exact IEEE-754 x_range_filter bounds"
    );
    assert_eq!(
        after_all.method,
        FitMethod::RoutOutlierElimination { fdr_q_percent: 5.0 },
        "ROUT -> LeastSquares -> ROUT must restore fdr_q_percent=5.0"
    );
    assert_eq!(after_all.fit_flag_rules, Some(custom_flags), "fit.flags.enable off -> on must restore custom FitFlagRules");

    // 2. AlternativeEquation comparison toggle-off-and-back preserves alternative_equation_id.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_alt.as_str()).expect("select alt");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_alt.as_str() })).expect("open alt");
    sync_app_to_driver(&mut driver);
    driver.click_widget_id("fit.tab.compare").expect("compare tab");
    driver.run_settled();
    driver.click_widget_id("fit.cmp.none").expect("click cmp none");
    driver.run_settled();
    driver.click_widget_id("fit.cmp.aicc").expect("click cmp aicc");
    driver.run_settled();
    driver.click_widget_id("modal.ok").expect("ok alt");
    driver.run_settled();
    let AnalysisKind::NonlinearRegression(after_alt) = &driver.state().app.document().result_sheet(&sid_alt).expect("rs alt").analysis.kind else {
        panic!("expected NonlinearRegression");
    };
    assert_eq!(
        after_alt.comparison_question,
        Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("straight_line") }),
        "fit.cmp.none -> fit.cmp.aicc must restore alternative_equation_id"
    );

    // 3. Session isolation: opening a fresh default fit after toggling sid_all must NOT inherit remembered values.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_fresh.as_str()).expect("select fresh");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_fresh.as_str() })).expect("open fresh");
    sync_app_to_driver(&mut driver);
    driver.click_widget_id("fit.tab.weight").expect("weight tab");
    driver.run_settled();
    driver.click_widget_id("fit.method.rout").expect("enable rout on fresh");
    driver.run_settled();
    let AnalysisKind::NonlinearRegression(fresh_draft) = &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("fresh draft").kind
    else {
        panic!("expected NonlinearRegression draft");
    };
    assert_eq!(
        fresh_draft.method,
        FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
        "fresh fit must get default ROUT Q=1.0%, never leak previous session's Q=5.0%"
    );
    driver.click_widget_id("modal.cancel").expect("cancel fresh");
    driver.run_settled();
}

#[test]
fn blind3_fit_and_simulate_ignored_controls_disabled_with_reason() {
    let mut app = build_fixture_app("en");

    let nl_ls = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    let mut nl_robust = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_robust.method = FitMethod::RobustCauchy;

    let sim_col = TransformAnalysisSpec::Simulate {
        seed: 42,
        row_count: 10,
        replicates: 1,
        x_min: 0.0,
        x_max: 1.0,
        equation_id: String::from("linear"),
        parameters: Vec::new(),
        noise: SimulationNoise::None,
        simulation_mode: Some(SimulationMode::Column(ColumnSimulationSpec { column_means: vec![10.0, 20.0], within_sd: 1.5, ..Default::default() })),
    };
    let sim_cont = TransformAnalysisSpec::Simulate {
        seed: 42,
        row_count: 2,
        replicates: 1,
        x_min: 0.0,
        x_max: 0.0,
        equation_id: String::new(),
        parameters: Vec::new(),
        noise: SimulationNoise::None,
        simulation_mode: Some(SimulationMode::Contingency2x2(ContingencySimulationSpec {
            design: ContingencySimDesign::FixedRowTotals,
            cell_params: [0.35, 0.65, 0.70, 0.30],
            fixed_totals: vec![40, 60],
        })),
    };
    let sim_xy = TransformAnalysisSpec::Simulate {
        seed: 42,
        row_count: 10,
        replicates: 2,
        x_min: 0.0,
        x_max: 10.0,
        equation_id: String::from("linear"),
        parameters: vec![(String::from("Slope"), 1.0), (String::from("Intercept"), 0.0)],
        noise: SimulationNoise::Gaussian { sd: 0.5 },
        simulation_mode: None,
    };

    let sid_ls = save_case_via_command(
        &mut app,
        "res-dis-ls",
        &SavedDialogCase::new("dis_ls", SHEET_XY_LOG_4PL, AnalysisKind::NonlinearRegression(Box::new(nl_ls))).with_min_tabs(7),
    )
    .expect("save ls");
    let sid_robust = save_case_via_command(
        &mut app,
        "res-dis-robust",
        &SavedDialogCase::new("dis_robust", SHEET_XY_LOG_4PL, AnalysisKind::NonlinearRegression(Box::new(nl_robust))).with_min_tabs(7),
    )
    .expect("save robust");
    let sid_sim_col = save_case_via_command(
        &mut app,
        "res-dis-sim-col",
        &SavedDialogCase::new("dis_sim_col", SHEET_XY_DOSE_ZERO, AnalysisKind::Transform(sim_col)),
    )
    .expect("save sim col");
    let sid_sim_cont = save_case_via_command(
        &mut app,
        "res-dis-sim-cont",
        &SavedDialogCase::new("dis_sim_cont", SHEET_XY_DOSE_ZERO, AnalysisKind::Transform(sim_cont)),
    )
    .expect("save sim cont");
    let sid_sim_xy =
        save_case_via_command(&mut app, "res-dis-sim-xy", &SavedDialogCase::new("dis_sim_xy", SHEET_XY_DOSE_ZERO, AnalysisKind::Transform(sim_xy)))
            .expect("save sim xy");

    let mut driver = make_commit_driver(app);

    let assert_disabled_with_reason = |d: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, ctx: &str| {
        scroll_modal_until_visible(d, wid);
        let node = d.frame_meta().find_by_widget_id(wid).cloned().unwrap_or_else(|| panic!("[{ctx}] missing widget `{wid}`"));
        assert!(!node.enabled, "[{ctx}] `{wid}` must be disabled when ignored by engine");
        assert!(
            node.disabled_reason.as_deref().is_some_and(|r| !r.trim().is_empty()),
            "[{ctx}] disabled `{wid}` must carry a non-empty disabled_reason"
        );
    };
    let assert_enabled = |d: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, ctx: &str| {
        scroll_modal_until_visible(d, wid);
        let node = d.frame_meta().find_by_widget_id(wid).cloned().unwrap_or_else(|| panic!("[{ctx}] missing widget `{wid}`"));
        assert!(node.enabled, "[{ctx}] `{wid}` must be enabled (reason={:?})", node.disabled_reason);
    };

    // 1. fit.outlier.cleaned_tab disabled under OutlierHandling::None, enabled once Eliminate or ROUT is chosen.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_ls.as_str()).expect("select ls");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_ls.as_str() })).expect("open ls");
    sync_app_to_driver(&mut driver);
    driver.click_widget_id("fit.tab.weight").expect("weight tab");
    driver.run_settled();
    scroll_modal_until_visible(&mut driver, "fit.weight.advanced_toggle");
    driver.click_widget_id("fit.weight.advanced_toggle").expect("open weight advanced");
    driver.run_settled();
    assert_disabled_with_reason(&mut driver, "fit.outlier.cleaned_tab", "ls_outlier_none");
    driver.click_widget_id("fit.outlier.eliminate").expect("enable eliminate");
    driver.run_settled();
    assert_enabled(&mut driver, "fit.outlier.cleaned_tab", "ls_outlier_eliminate");
    driver.click_widget_id("modal.cancel").expect("cancel ls");
    driver.run_settled();

    // 2. RobustCauchy disables CI method radios and confidence/prediction bands on Output tab.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_robust.as_str()).expect("select robust");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_robust.as_str() })).expect("open robust");
    sync_app_to_driver(&mut driver);
    driver.click_widget_id("fit.tab.output").expect("output tab");
    driver.run_settled();
    for wid in ["fit.ci.profile", "fit.ci.wald", "fit.out.conf_bands", "fit.out.pred_bands"] {
        assert_disabled_with_reason(&mut driver, wid, "robust_cauchy");
    }
    driver.click_widget_id("fit.tab.weight").expect("weight tab");
    driver.run_settled();
    driver.click_widget_id("fit.method.ls").expect("switch to ls");
    driver.run_settled();
    driver.click_widget_id("fit.tab.output").expect("output tab");
    driver.run_settled();
    for wid in ["fit.ci.profile", "fit.ci.wald", "fit.out.conf_bands", "fit.out.pred_bands"] {
        assert_enabled(&mut driver, wid, "switched_to_ls");
    }
    driver.click_widget_id("modal.cancel").expect("cancel robust");
    driver.run_settled();

    // 3. Simulate under Column mode: seed + row_count enabled; XY equation/range/replicates/params/noise disabled.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_sim_col.as_str()).expect("select sim col");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_sim_col.as_str() })).expect("open sim col");
    sync_app_to_driver(&mut driver);
    for wid in ["edit.transform.simulate.seed", "edit.transform.simulate.row_count"] {
        assert_enabled(&mut driver, wid, "sim_column");
    }
    for wid in [
        "edit.transform.simulate.equation.log_agonist_vs_response_4pl",
        "edit.transform.simulate.equation_id",
        "edit.transform.simulate.x_min",
        "edit.transform.simulate.x_max",
        "edit.transform.simulate.replicates",
        "edit.transform.simulate.params",
        "edit.transform.simulate.noise.gaussian",
    ] {
        assert_disabled_with_reason(&mut driver, wid, "sim_column");
    }
    driver.click_widget_id("modal.cancel").expect("cancel sim col");
    driver.run_settled();

    // 4. Simulate under Contingency2x2 mode: only seed enabled; row_count + XY fields disabled.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_sim_cont.as_str()).expect("select sim cont");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_sim_cont.as_str() })).expect("open sim cont");
    sync_app_to_driver(&mut driver);
    assert_enabled(&mut driver, "edit.transform.simulate.seed", "sim_contingency");
    for wid in [
        "edit.transform.simulate.row_count",
        "edit.transform.simulate.equation.log_agonist_vs_response_4pl",
        "edit.transform.simulate.equation_id",
        "edit.transform.simulate.x_min",
        "edit.transform.simulate.x_max",
        "edit.transform.simulate.replicates",
        "edit.transform.simulate.params",
        "edit.transform.simulate.noise.none",
    ] {
        assert_disabled_with_reason(&mut driver, wid, "sim_contingency");
    }
    driver.click_widget_id("modal.cancel").expect("cancel sim cont");
    driver.run_settled();

    // 5. Simulate under XY mode: all XY controls stay enabled.
    select_sheet_app_synced(&mut driver.state_mut().app, sid_sim_xy.as_str()).expect("select sim xy");
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": sid_sim_xy.as_str() })).expect("open sim xy");
    sync_app_to_driver(&mut driver);
    for wid in [
        "edit.transform.simulate.seed",
        "edit.transform.simulate.row_count",
        "edit.transform.simulate.equation.log_agonist_vs_response_4pl",
        "edit.transform.simulate.equation_id",
        "edit.transform.simulate.x_min",
        "edit.transform.simulate.x_max",
        "edit.transform.simulate.replicates",
        "edit.transform.simulate.params",
        "edit.transform.simulate.noise.gaussian",
        "edit.transform.simulate.noise_param",
    ] {
        assert_enabled(&mut driver, wid, "sim_xy");
    }
    driver.click_widget_id("modal.cancel").expect("cancel sim xy");
    driver.run_settled();
}
