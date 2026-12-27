use super::*;
use curvebook_doc::ProjectDocument;
use curvebook_engine::Session;

#[test]
fn all_eight_families_solve_and_produce_curve_and_sensitivity() {
    let mut wizard = PowerWizardState::default();
    for family in PowerTestFamily::ALL {
        wizard.set_family(family);
        wizard.alpha = 0.05;
        wizard.target_power = 0.80;
        wizard.two_tailed = true;
        match family {
            PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT => {
                wizard.effect_mode = PowerEffectInputMode::Standardized;
                wizard.standardized_effect = Some(0.65);
            }
            PowerTestFamily::OneWayAnova => {
                wizard.effect_mode = PowerEffectInputMode::Standardized;
                wizard.standardized_effect = Some(0.40);
                wizard.anova_groups = 3;
            }
            PowerTestFamily::TwoProportions => {
                wizard.effect_mode = PowerEffectInputMode::Proportions;
                wizard.p1 = Some(0.25);
                wizard.p2 = Some(0.55);
            }
            PowerTestFamily::Correlation | PowerTestFamily::ChiSquare => {
                wizard.effect_mode = PowerEffectInputMode::Standardized;
                wizard.standardized_effect = Some(0.35);
            }
            PowerTestFamily::SimpleLinearRegression => {
                wizard.effect_mode = PowerEffectInputMode::Standardized;
                wizard.standardized_effect = Some(0.15);
            }
            PowerTestFamily::LogRankSurvival => {
                wizard.effect_mode = PowerEffectInputMode::HazardRatio;
                wizard.survival_hazard_ratio = Some(0.65);
                wizard.survival_event_prob = Some(0.60);
                wizard.survival_event_prob_set = true;
            }
        }
        let res = wizard.recalculate().unwrap_or_else(|e| panic!("{family:?} failed: {e}"));
        assert!(res.total_n >= res.n_per_group);
        assert!(res.achieved_power >= 0.80);
        assert!(!res.power_curve.is_empty());
        assert!(!res.sensitivity_table.is_empty());
    }
}

#[test]
fn paired_correlation_converts_sigma_to_sigma_d() {
    let mut wizard = PowerWizardState::default();
    wizard.set_family(PowerTestFamily::TwoSamplePairedT);
    wizard.effect_mode = PowerEffectInputMode::MeansAndSd;
    wizard.mean_diff = Some(1.0);
    wizard.sd = Some(2.0);
    wizard.within_pair_correlation = Some(0.50);
    // sigma_d = 2 * sqrt(2 * (1 - 0.5)) = 2.0 -> d_z = 1.0 / 2.0 = 0.50
    let sigma_d = wizard.computed_paired_sigma_d().expect("finite sigma_d");
    assert!((sigma_d - 2.0).abs() < 1e-12);
    let dz = wizard.derived_standardized_effect().expect("finite dz");
    assert!((dz - 0.5).abs() < 1e-12);
    let res = wizard.recalculate().expect("paired t solves cleanly");
    assert_eq!(res.n_per_group, 34);
}

#[test]
fn stage4_hover_and_live_recalc_work_consistently() {
    let mut wizard = PowerWizardState { standardized_effect: Some(0.80), ..Default::default() };
    let _ = wizard.advance().expect("stage 1 -> 2");
    let _ = wizard.advance().expect("stage 2 -> 3");
    let _ = wizard.advance().expect("stage 3 -> 4");
    assert_eq!(wizard.stage, PowerWizardStage::Results);

    let n_at_80 = wizard.result.as_ref().expect("result").n_per_group;
    let (hn, hp) = wizard.hover_at_fraction(0.5).expect("hover");
    assert!(hn > 0.0);
    assert!((0.0..=1.0).contains(&hp));

    wizard.alpha = 0.01;
    let res_01 = wizard.recalculate().expect("recalc at alpha=0.01");
    assert!(res_01.n_per_group > n_at_80);
    assert!(wizard.hover_power.is_some());
}

#[test]
fn create_emits_linked_result_and_graph() {
    let mut doc = ProjectDocument::new("Power Plan").expect("doc");
    let ds = curvebook_doc::DataSheet::new(
        SheetId::try_new("data-base").expect("id"),
        "Base",
        curvebook_doc::TableArchetype::Column(
            curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 4).expect("col"),
        ),
    )
    .expect("ds");
    doc.add_data_sheet(ds).expect("add");
    let mut session = Session::from_document(doc);

    let mut wizard = PowerWizardState { standardized_effect: Some(0.80), ..Default::default() };
    let created = wizard.execute_create(&mut session).expect("gui create succeeds");
    assert!(session.document().result_sheet(&created.result_sheet_id).is_some());
    let graph_id = created.graph_sheet_id.expect("linked graph created");
    let graph = session.document().graph_sheet(&graph_id).expect("graph present");
    assert!(graph.initialized);
    assert!(graph.title.contains("Power Curve"));
    let info_id = created.info_sheet_id.expect("info sheet created");
    let info = session.document().info_sheet(&info_id).expect("info sheet present");
    assert!(!info.constants.iter().any(|c| c.name.eq_ignore_ascii_case("achieved power")), "InfoSheet must not use 'Achieved Power' constant name");
    assert!(info.constants.iter().any(|c| c.name.starts_with("Power at n = ")), "InfoSheet must label planned power as 'Power at n = ...'");
    assert!(
        info.notes_markdown.contains("For study planning only") && info.notes_markdown.contains("confidence intervals or equivalence tests"),
        "InfoSheet notes must include planning-only guidance"
    );
}

#[test]
fn derived_standardized_effect_incorporates_sd_group2_and_allocation_ratio() {
    let mut wizard = PowerWizardState::default();
    wizard.set_family(PowerTestFamily::TwoSampleUnpairedT);
    wizard.effect_mode = PowerEffectInputMode::MeansAndSd;
    wizard.mean_diff = Some(3.0);
    wizard.sd = Some(2.0);
    wizard.sd_group2 = Some(4.0);
    wizard.allocation_ratio = 2.0;
    let expected_eff_sd = ((2.0_f64 * 4.0 + 16.0) / 3.0).sqrt();
    let expected_d = 3.0 / expected_eff_sd;
    let got = wizard.derived_standardized_effect().expect("finite standardized effect");
    assert!((got - expected_d).abs() < 1e-12);
}

#[test]
fn regression_slope_rejects_non_finite_and_overflowing_inputs() {
    let mut wizard = PowerWizardState::default();
    wizard.set_family(PowerTestFamily::SimpleLinearRegression);
    wizard.effect_mode = PowerEffectInputMode::RegressionSlope;
    wizard.stage = PowerWizardStage::EffectSize;

    wizard.beta1 = Some(1.0);
    wizard.sigma_x = Some(f64::INFINITY);
    wizard.sigma_eps = Some(1.0);
    assert_eq!(wizard.derived_standardized_effect(), None);
    assert!(wizard.can_advance().is_err());

    wizard.sigma_x = Some(1.0);
    wizard.sigma_eps = Some(f64::INFINITY);
    assert_eq!(wizard.derived_standardized_effect(), None);
    assert!(wizard.can_advance().is_err());

    wizard.beta1 = Some(1e200);
    wizard.sigma_x = Some(1e200);
    wizard.sigma_eps = Some(1.0);
    assert_eq!(wizard.derived_standardized_effect(), None);
    assert!(wizard.can_advance().is_err());

    wizard.beta1 = Some(2.0);
    wizard.sigma_x = Some(3.0);
    wizard.sigma_eps = Some(1.5);
    assert_eq!(wizard.derived_standardized_effect(), Some(16.0));
    assert!(wizard.can_advance().is_ok());
}

#[test]
fn retrodesign_round_trips_through_request_doc_spec_and_result() {
    let mut wizard = PowerWizardState {
        standardized_effect: Some(0.80),
        retrodesign_enabled: true,
        retrodesign_range_mode: false,
        assumed_true_effect: Some(0.25),
        assumed_effect_source: Some(String::from("External meta-analysis")),
        ..Default::default()
    };

    let res = wizard.recalculate().expect("retrodesign solves cleanly");
    let Some(curvebook_stats::power::DesignAnalysisOutcome::Computed(ref summary)) = res.design_analysis else {
        panic!("expected Computed design analysis outcome");
    };
    let single = summary.single.expect("single retrodesign point");
    assert!((single.assumed_true_effect - 0.25).abs() < 1e-12);
    assert!(single.type_s.is_some());
    assert!(single.exaggeration.is_some_and(|e| e >= 1.0));
    assert!(!summary.curve_sweep.is_empty());
    assert_eq!(summary.assumed_effect_source.as_deref(), Some("External meta-analysis"));

    let doc_spec = wizard.to_doc_spec(None);
    assert_eq!(doc_spec.assumed_true_effect, Some(0.25));
    assert_eq!(doc_spec.assumed_true_effect_range, None);
    assert_eq!(doc_spec.assumed_effect_source.as_deref(), Some("External meta-analysis"));

    let mut restored = PowerWizardState::default();
    restored.sync_from_doc_spec(&doc_spec);
    assert!(restored.retrodesign_enabled);
    assert!(!restored.retrodesign_range_mode);
    assert_eq!(restored.assumed_true_effect, Some(0.25));
    assert_eq!(restored.assumed_true_effect_range, None);
    assert_eq!(restored.assumed_effect_source.as_deref(), Some("External meta-analysis"));

    // Range mode
    wizard.retrodesign_range_mode = true;
    wizard.assumed_true_effect_range = Some([0.15, 0.45]);
    let res_range = wizard.recalculate().expect("range retrodesign solves cleanly");
    let Some(curvebook_stats::power::DesignAnalysisOutcome::Computed(ref range_summary)) = res_range.design_analysis else {
        panic!("expected Computed range design analysis");
    };
    assert!(!range_summary.range_points.is_empty());
    assert!(!range_summary.curve_sweep.is_empty());
}

#[test]
fn cb_1899_1900_1901_1902_power_wizard_family_effect_survival_and_one_sided_less() {
    // CB-1899 & CB-1900 + SP11.1: Switching from t-test (MeansAndSd, d = 0.80) to Correlation resets
    // effect_mode to Standardized and clears standardized_effect across the metric-group boundary.
    let mut pw = PowerWizardState { effect_mode: PowerEffectInputMode::MeansAndSd, standardized_effect: Some(0.80), ..PowerWizardState::default() };
    assert!(!PowerWizardState::supports_pilot_input_mode(PowerTestFamily::Correlation));
    assert!(!PowerWizardState::supports_pilot_input_mode(PowerTestFamily::ChiSquare));
    pw.set_family(PowerTestFamily::Correlation);
    assert_eq!(pw.effect_mode, PowerEffectInputMode::Standardized);
    assert_eq!(pw.standardized_effect, None);
    assert!(pw.is_awaiting_effect_size());
    assert!(pw.validation_error.is_none());
    pw.standardized_effect = Some(0.30);
    assert!(pw.recalculate().is_ok());

    // CB-1901: Events-only LogRankSurvival spec with event_prob_group1 = None preserves None on round-trip.
    let events_only_spec = curvebook_doc::PowerAnalysisSpec {
        family: PowerTestFamily::LogRankSurvival,
        solve_target: PowerSolveTarget::SampleSize,
        tail_mode: TailMode::TwoSided,
        alpha: 0.05,
        target_power: Some(0.80),
        sample_size: None,
        sample_size_group2: None,
        allocation_ratio: 1.0,
        effect: PowerEffectSpec::HazardRatio { hazard_ratio: 0.65, event_prob_group1: None, event_prob_group2: None },
        num_groups: None,
        chi_square_df: 1.0,
        two_proportions_mode: TwoProportionsMethod::PooledNullUnpooledAlt,
        continuity_correction: false,
        correlation_method: CorrelationPowerMethod::FisherZ,
        info_sheet_id: None,
        survival_method: SurvivalPowerMethod::Schoenfeld,
        target_events: None,
        event_prob_group1: None,
        event_prob_group2: None,
        assumed_true_effect: None,
        assumed_true_effect_range: None,
        assumed_effect_source: None,
    };
    pw.sync_from_doc_spec(&events_only_spec);
    assert!(!pw.survival_event_prob_set);
    assert_eq!(pw.assumed_true_effect, None);
    assert_eq!(pw.assumed_true_effect_range, None);
    let rt = pw.to_doc_spec(None);
    assert_eq!(rt.event_prob_group1, None);
    assert!(matches!(rt.effect, PowerEffectSpec::HazardRatio { event_prob_group1: None, .. }));

    // CB-1902: One-sided H1 < 0 (Less) aligns sign so solve succeeds instead of failing with InvalidParameter.
    let mut pw_less =
        PowerWizardState { standardized_effect: Some(0.80), two_tailed: false, one_sided_greater: false, ..PowerWizardState::default() };
    pw_less.align_effect_direction_for_tail();
    assert!(pw_less.standardized_effect.is_some_and(|v| v < 0.0));
    assert!(pw_less.recalculate().is_ok(), "one-sided Less should solve cleanly: {:?}", pw_less.validation_error);
}

fn log_rank_wizard(hazard_ratio: f64) -> PowerWizardState {
    let mut wizard = PowerWizardState::default();
    wizard.set_family(PowerTestFamily::LogRankSurvival);
    wizard.survival_hazard_ratio = Some(hazard_ratio);
    wizard.survival_event_prob = Some(0.60);
    wizard.survival_event_prob_set = true;
    wizard.sync_hazard_ratio_effect();
    wizard
}

fn set_tail(wizard: &mut PowerWizardState, two_tailed: bool, greater: bool) {
    wizard.two_tailed = two_tailed;
    wizard.one_sided_greater = greater;
    wizard.align_effect_direction_for_tail();
}

#[test]
fn inverting_the_hazard_ratio_for_a_one_sided_test_recomputes_the_group_two_event_probability() {
    let mut wizard = log_rank_wizard(0.65);
    set_tail(&mut wizard, false, true);
    assert!((wizard.survival_hazard_ratio.expect("hr") - 1.0 / 0.65).abs() < 1e-12);

    // Same plan entered directly with the inverted ratio.
    let mut direct = log_rank_wizard(1.0 / 0.65);
    direct.two_tailed = false;
    direct.one_sided_greater = true;
    assert_eq!(wizard.survival_event_prob_group2, direct.survival_event_prob_group2);
    let (got, want) = (wizard.recalculate().expect("inverted"), direct.recalculate().expect("direct"));
    assert_eq!(got.total_n, want.total_n);
}

#[test]
fn returning_to_two_sided_restores_the_original_hazard_ratio() {
    // 1 / 0.15 lies outside the step-button range, which must not limit the inversion.
    for hazard_ratio in [0.65, 0.15] {
        let mut wizard = log_rank_wizard(hazard_ratio);
        let before = (wizard.survival_hazard_ratio, wizard.survival_event_prob_group2, wizard.recalculate().expect("before").total_n);
        set_tail(&mut wizard, false, true);
        let inv = wizard.survival_hazard_ratio.expect("inverted hr");
        assert_eq!(inv, 1.0 / hazard_ratio);
        set_tail(&mut wizard, true, true);
        let after = (wizard.survival_hazard_ratio, wizard.survival_event_prob_group2, wizard.recalculate().expect("after").total_n);
        assert_eq!(after, before);
    }
}

#[test]
fn a_hazard_ratio_edited_while_one_sided_is_kept_when_returning_to_two_sided() {
    let mut wizard = log_rank_wizard(0.65);
    set_tail(&mut wizard, false, true);
    wizard.survival_hazard_ratio = Some(2.0);
    wizard.sync_hazard_ratio_effect();
    set_tail(&mut wizard, true, true);
    assert!((wizard.survival_hazard_ratio.expect("hr") - 2.0).abs() < 1e-12);
}

#[test]
fn inverting_the_hazard_ratio_leaves_an_events_only_plan_without_event_probabilities() {
    let mut wizard = log_rank_wizard(0.65);
    wizard.survival_event_prob_set = false;
    wizard.survival_event_prob_group2 = None;
    set_tail(&mut wizard, false, true);
    assert!(!wizard.survival_event_prob_set);
    assert_eq!(wizard.survival_event_prob_group2, None);
}

#[test]
fn sp11_default_starts_with_unspecified_effect_and_keeps_methodological_defaults() {
    let mut wizard = PowerWizardState::default();
    assert_eq!(wizard.to_request().effect, PowerEffectSpec::Unspecified);
    assert!(wizard.is_awaiting_effect_size());
    assert!(wizard.result.is_none(), "default wizard must not pre-solve from a fabricated effect size");
    assert!(wizard.validation_error.is_none(), "initial empty state must be a calm next step, not an error alert");
    assert!((wizard.alpha - 0.05).abs() < 1e-12);
    assert!((wizard.target_power - 0.80).abs() < 1e-12);
    assert_eq!(wizard.assumed_true_effect, None);
    assert_eq!(wizard.assumed_true_effect_range, None);
    assert_eq!(wizard.survival_hazard_ratio, None);
    assert_eq!(wizard.survival_event_prob, None);
    assert!(!wizard.survival_event_prob_set);
    assert_eq!(wizard.p1, None);
    assert_eq!(wizard.p2, None);
    assert!(wizard.group_means.iter().all(Option::is_none));

    // Stage 1 -> Stage 2 is allowed so the user can enter an effect size, while Stages 3 and 4 wait.
    assert!(wizard.can_step_to(PowerWizardStage::EffectSize).is_ok());
    assert!(wizard.can_step_to(PowerWizardStage::SignificanceAndSolve).is_err());
    assert!(wizard.can_step_to(PowerWizardStage::Results).is_err());
    assert_eq!(wizard.advance().expect("stage 1 -> 2"), PowerWizardStage::EffectSize);
    assert!(wizard.can_advance().is_err());
    assert!(wizard.advance().is_err());

    // Once the user supplies an expected effect size, solving and advancing work cleanly.
    wizard.standardized_effect = Some(0.50);
    assert!(!wizard.is_awaiting_effect_size());
    assert!(wizard.can_advance().is_ok());
    assert!(wizard.recalculate().is_ok());
    assert!(wizard.result.is_some());
    assert!(wizard.validation_error.is_none());
}

#[test]
fn sp11_switching_family_across_effect_metric_groups_clears_effect_and_domain_assumptions() {
    let mut wizard = PowerWizardState { standardized_effect: Some(0.65), ..Default::default() };
    assert!(wizard.recalculate().is_ok());

    // Same metric group (Unpaired t -> Paired t) preserves the user's entered standardized effect.
    wizard.set_family(PowerTestFamily::TwoSamplePairedT);
    assert_eq!(wizard.standardized_effect, Some(0.65));
    assert!(wizard.result.is_some());

    // Switching across effect-measure groups clears the effect and leaves a calm uncalculated state.
    for family in [
        PowerTestFamily::TwoProportions,
        PowerTestFamily::LogRankSurvival,
        PowerTestFamily::OneWayAnova,
        PowerTestFamily::Correlation,
        PowerTestFamily::ChiSquare,
        PowerTestFamily::SimpleLinearRegression,
    ] {
        wizard.standardized_effect = Some(0.45);
        wizard.set_family(family);
        assert_eq!(wizard.to_request().effect, PowerEffectSpec::Unspecified, "family {family:?} must start unspecified");
        assert!(wizard.is_awaiting_effect_size(), "family {family:?} must await effect size");
        assert!(wizard.result.is_none(), "family {family:?} must not pre-solve");
        assert!(wizard.validation_error.is_none(), "family {family:?} must not emit a red error alert");
    }

    // One-Way ANOVA pilot mode also starts with blank group means.
    wizard.set_family(PowerTestFamily::OneWayAnova);
    wizard.effect_mode = PowerEffectInputMode::MeansAndSd;
    assert_eq!(wizard.to_request().effect, PowerEffectSpec::Unspecified);
    assert!(wizard.group_means.iter().all(Option::is_none));
}

#[test]
fn sp11_detectable_effect_solves_without_prefilled_effect_except_proportions_baseline() {
    let mut wizard = PowerWizardState { solve_target: PowerSolveTarget::DetectableEffect, ..Default::default() };
    assert!(!wizard.is_awaiting_effect_size());
    assert!(wizard.recalculate().is_ok());

    // TwoProportions MDE (non-Cohen's h) still awaits baseline proportion p1 calmly.
    wizard.set_family(PowerTestFamily::TwoProportions);
    assert!(wizard.is_awaiting_effect_size());
    assert!(wizard.validation_error.is_none());
    wizard.p1 = Some(0.30);
    assert!(!wizard.is_awaiting_effect_size());
    assert!(wizard.recalculate().is_ok());
}

fn planning_oracles() -> curvebook_testkit::oracle::CaseFile {
    curvebook_testkit::oracle::CaseFile::from_json_str(
        "planning_scenarios.json",
        include_str!("../../stats-power/tests/oracles/planning_scenarios.json"),
    )
    .expect("oracle file")
}

/// Log-rank plan entered in the pilot fields: hazard ratio plus the arm 1 event probability.
fn log_rank_plan(hazard_ratio: f64, event_prob: f64) -> PowerWizardState {
    let mut wizard = log_rank_wizard(hazard_ratio);
    wizard.survival_event_prob = Some(event_prob);
    wizard.sync_hazard_ratio_effect();
    wizard
}

fn reopen(spec: &curvebook_doc::PowerAnalysisSpec) -> PowerWizardState {
    let mut wizard = PowerWizardState::default();
    wizard.sync_from_doc_spec(spec);
    wizard
}

fn engine_result(spec: &curvebook_doc::PowerAnalysisSpec) -> PowerAnalysisResult {
    solve_power(&curvebook_stats::power::power_request_from_doc_spec(spec)).expect("engine solves the saved spec")
}

#[test]
fn log_rank_sample_size_uses_the_hazard_ratio_in_use_for_the_second_arm() {
    let oracles = planning_oracles();
    let mut wizard = log_rank_plan(0.5, 0.4);
    oracles.assert_case("logrank_n_hr05_p04", &[("continuous_n", wizard.recalculate().expect("pilot").continuous_n.into())]);

    // A new hazard ratio typed in direct mode must not keep the arm 2 probability of the old one.
    wizard.effect_mode = PowerEffectInputMode::Standardized;
    wizard.standardized_effect = Some(0.8);
    oracles.assert_case("logrank_n_hr08_p04", &[("continuous_n", wizard.recalculate().expect("direct").continuous_n.into())]);
}

#[test]
fn log_rank_detectable_effect_ignores_the_expected_hazard_ratio() {
    let oracles = planning_oracles();
    for expected_hr in [0.5, 0.8] {
        let mut wizard = log_rank_plan(expected_hr, 0.4);
        wizard.solve_target = PowerSolveTarget::DetectableEffect;
        wizard.sample_size = 100.0;
        oracles.assert_case("logrank_detectable_n100_p04", &[("hazard_ratio", wizard.recalculate().expect("mde").effect_size.into())]);
    }
}

#[test]
fn rare_event_probabilities_are_used_as_entered() {
    let mut wizard = log_rank_plan(0.5, 0.02);
    assert_eq!(wizard.survival_event_prob, Some(0.02));
    planning_oracles().assert_case("logrank_n_hr05_p002", &[("continuous_n", wizard.recalculate().expect("rare").continuous_n.into())]);
}

#[test]
fn converting_events_to_subjects_waits_for_an_event_probability() {
    let mut wizard = log_rank_plan(0.5, 0.4);
    wizard.survival_event_prob = None;
    for solve_target in [PowerSolveTarget::SampleSize, PowerSolveTarget::Power, PowerSolveTarget::DetectableEffect] {
        wizard.solve_target = solve_target;
        assert!(wizard.recalculate().is_err(), "{solve_target:?}");
        assert!(wizard.awaiting_effect_prompt().is_some_and(|p| p.contains("event probability")), "{solve_target:?}");
        assert!(wizard.result.is_none() && wizard.validation_error.is_none());
    }
    wizard.survival_event_prob_set = false;
    wizard.solve_target = PowerSolveTarget::SampleSize;
    assert!(wizard.awaiting_effect_prompt().is_none(), "events-only mode needs no probability");
    assert!(wizard.recalculate().is_ok());
}

#[test]
fn a_saved_plan_with_a_number_of_events_can_be_edited() {
    let spec = curvebook_doc::PowerAnalysisSpec {
        family: PowerTestFamily::LogRankSurvival,
        solve_target: PowerSolveTarget::Power,
        target_power: None,
        target_events: Some(66.0),
        effect: PowerEffectSpec::HazardRatio { hazard_ratio: 0.5, event_prob_group1: None, event_prob_group2: None },
        ..Default::default()
    };
    let mut wizard = reopen(&spec);
    assert_eq!(wizard.validation_error, None);
    let power = wizard.result.as_ref().expect("solved").achieved_power;
    planning_oracles().assert_case("logrank_power_66_events_hr05", &[("power", power.into())]);

    wizard.alpha = 0.01;
    let edited = wizard.to_doc_spec(None);
    assert_eq!(edited, curvebook_doc::PowerAnalysisSpec { alpha: 0.01, ..spec });
    assert!(wizard.recalculate().is_ok());

    // Without the event count the plan uses the sample size; another test has no event count.
    wizard.target_events = None;
    assert_eq!(wizard.to_doc_spec(None).sample_size, Some(wizard.sample_size));
    wizard.target_events = Some(66.0);
    wizard.set_family(PowerTestFamily::TwoSampleUnpairedT);
    wizard.standardized_effect = Some(0.5);
    assert_eq!(wizard.to_doc_spec(None).target_events, None);
    assert!(wizard.recalculate().is_ok());
}

#[test]
fn editing_a_detectable_effect_plan_keeps_its_standard_deviations() {
    let spec = curvebook_doc::PowerAnalysisSpec {
        solve_target: PowerSolveTarget::DetectableEffect,
        sample_size: Some(26.0),
        effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 2.0, sd_group2: Some(4.0), within_pair_correlation: None },
        ..Default::default()
    };
    let mut wizard = reopen(&spec);
    let engine = engine_result(&spec);
    let shown = wizard.result.as_deref().expect("solved");
    assert_eq!((shown.effect_size, shown.raw_effect_size), (engine.effect_size, engine.raw_effect_size));
    assert!(shown.raw_effect_size.is_some());

    wizard.sd_group2 = Some(3.0);
    let edited = wizard.to_doc_spec(None);
    assert_eq!(edited.effect, PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 2.0, sd_group2: Some(3.0), within_pair_correlation: None });
}

#[test]
fn a_new_detectable_effect_plan_reports_raw_units_when_the_scale_is_known() {
    let cases: [(PowerTestFamily, PowerEffectInputMode); 5] = [
        (PowerTestFamily::TwoSampleUnpairedT, PowerEffectInputMode::MeansAndSd),
        (PowerTestFamily::OneSampleT, PowerEffectInputMode::MeansAndSd),
        (PowerTestFamily::TwoSamplePairedT, PowerEffectInputMode::MeansAndSd),
        (PowerTestFamily::TwoSamplePairedT, PowerEffectInputMode::PairedDiffDirect),
        (PowerTestFamily::SimpleLinearRegression, PowerEffectInputMode::RegressionSlope),
    ];
    for (family, mode) in cases {
        let mut wizard = PowerWizardState { solve_target: PowerSolveTarget::DetectableEffect, ..Default::default() };
        wizard.set_family(family);
        wizard.effect_mode = mode;
        wizard.sd = Some(2.0);
        wizard.within_pair_correlation = Some(0.5);
        wizard.paired_sd_diff = Some(2.0);
        wizard.sigma_x = Some(1.5);
        wizard.sigma_eps = Some(3.0);
        let res = wizard.recalculate().unwrap_or_else(|e| panic!("{family:?} {mode:?}: {e}"));
        let raw = res.raw_effect_size.unwrap_or_else(|| panic!("{family:?} {mode:?} lost its scale"));
        // sigma_d = 2 * sqrt(2 * (1 - 0.5)) = 2; the regression slope is sqrt(f2) * 3 / 1.5.
        let expected = if family == PowerTestFamily::SimpleLinearRegression { res.effect_size.sqrt() * 2.0 } else { res.effect_size * 2.0 };
        assert!((raw - expected).abs() < 1e-12, "{family:?} {mode:?}: {raw} vs {expected}");
    }
}

#[test]
fn a_saved_paired_plan_without_a_correlation_shows_the_zero_the_engine_uses() {
    let spec = curvebook_doc::PowerAnalysisSpec {
        family: PowerTestFamily::TwoSamplePairedT,
        effect: PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 2.0, sd_group2: None, within_pair_correlation: None },
        ..Default::default()
    };
    let wizard = reopen(&spec);
    assert_eq!(wizard.awaiting_effect_prompt(), None);
    assert_eq!(wizard.within_pair_correlation, Some(0.0));
    planning_oracles().assert_case("paired_n_uncorrelated", &[("continuous_n", wizard.result.as_ref().expect("solved").continuous_n.into())]);
    assert_eq!(wizard.to_doc_spec(None), spec);

    // A new plan never assumes a correlation; it names the field that is still blank.
    let mut fresh = PowerWizardState::default();
    fresh.set_family(PowerTestFamily::TwoSamplePairedT);
    fresh.effect_mode = PowerEffectInputMode::MeansAndSd;
    fresh.mean_diff = Some(1.0);
    fresh.sd = Some(2.0);
    assert!(fresh.awaiting_effect_prompt().is_some_and(|p| p.contains("correlation")));
}

#[test]
fn direct_mode_solves_a_detectable_proportion_from_the_baseline() {
    let mut wizard = PowerWizardState::default();
    wizard.set_family(PowerTestFamily::TwoProportions);
    wizard.effect_mode = PowerEffectInputMode::Standardized;
    wizard.solve_target = PowerSolveTarget::DetectableEffect;
    wizard.sample_size = 50.0;
    assert_eq!(wizard.awaiting_effect_prompt(), Some(POWER_ENTER_BASELINE_PROP_PROMPT));
    wizard.p1 = Some(0.5);
    let p2 = wizard.recalculate().expect("solves").implied_p2.expect("p2");
    planning_oracles().assert_case("two_proportions_detectable_n50_p05", &[("p2", p2.into())]);
}

/// Valid saved specs that use fields or combinations the wizard itself never writes.
fn saved_specs() -> Vec<curvebook_doc::PowerAnalysisSpec> {
    use PowerSolveTarget::{DetectableEffect, Power, SampleSize};
    use PowerTestFamily::{LogRankSurvival, OneSampleT, OneWayAnova, SimpleLinearRegression, TwoProportions, TwoSamplePairedT, TwoSampleUnpairedT};
    let base = |family, solve_target, effect| curvebook_doc::PowerAnalysisSpec {
        family,
        solve_target,
        sample_size: (solve_target != SampleSize).then_some(41.5),
        effect,
        ..Default::default()
    };
    let hr = |p1, p2| PowerEffectSpec::HazardRatio { hazard_ratio: 0.5, event_prob_group1: p1, event_prob_group2: p2 };
    let means = |sd_group2, within_pair_correlation| PowerEffectSpec::MeanDiffAndSd { mean_diff: 1.0, sd: 2.0, sd_group2, within_pair_correlation };
    vec![
        base(TwoSampleUnpairedT, Power, means(Some(4.0), None)),
        base(TwoSampleUnpairedT, SampleSize, PowerEffectSpec::GroupMeansAndSd { means: vec![3.0, 1.0], within_sd: 2.0 }),
        curvebook_doc::PowerAnalysisSpec {
            sample_size_group2: Some(80.0),
            ..base(TwoSampleUnpairedT, SampleSize, PowerEffectSpec::Standardized(0.5))
        },
        curvebook_doc::PowerAnalysisSpec { allocation_ratio: 2.0, ..base(TwoSampleUnpairedT, DetectableEffect, PowerEffectSpec::Standardized(0.5)) },
        base(TwoSamplePairedT, Power, means(Some(3.0), Some(0.4))),
        base(TwoSamplePairedT, DetectableEffect, PowerEffectSpec::PairedDiff { mean_diff: 1.0, sd_diff: 2.0 }),
        base(OneSampleT, SampleSize, PowerEffectSpec::GroupMeansAndSd { means: vec![3.0, 1.0], within_sd: 2.0 }),
        base(OneWayAnova, SampleSize, PowerEffectSpec::GroupMeansAndSd { means: vec![1.0, 2.0, 4.0], within_sd: 2.0 }),
        base(OneWayAnova, DetectableEffect, PowerEffectSpec::GroupMeansAndSd { means: vec![1.0, 2.0, 4.0], within_sd: 2.0 }),
        base(TwoProportions, DetectableEffect, PowerEffectSpec::TwoProportions { p1: 0.4, p2: 0.2 }),
        base(TwoProportions, SampleSize, PowerEffectSpec::TwoProportions { p1: 0.003, p2: 0.001 }),
        base(SimpleLinearRegression, SampleSize, PowerEffectSpec::RSquared(0.0004)),
        base(SimpleLinearRegression, DetectableEffect, PowerEffectSpec::RegressionSlope { beta1: 1.0, sigma_x: 2.0, sigma_eps: 3.0 }),
        base(LogRankSurvival, SampleSize, hr(Some(0.02), None)),
        base(LogRankSurvival, SampleSize, hr(None, Some(0.3))),
        base(LogRankSurvival, DetectableEffect, hr(Some(0.4), Some(0.2))),
        curvebook_doc::PowerAnalysisSpec {
            event_prob_group1: Some(0.4),
            event_prob_group2: Some(0.2254),
            ..base(LogRankSurvival, SampleSize, hr(None, None))
        },
        curvebook_doc::PowerAnalysisSpec {
            sample_size: None,
            target_events: Some(66.0),
            ..base(LogRankSurvival, DetectableEffect, PowerEffectSpec::Unspecified)
        },
    ]
}

#[test]
fn reopening_a_saved_plan_shows_the_engine_result_and_leaves_the_spec_identical() {
    for spec in saved_specs() {
        let engine = engine_result(&spec);
        let mut wizard = reopen(&spec);
        assert_eq!(wizard.awaiting_effect_prompt(), None, "{spec:?}");
        assert_eq!(wizard.validation_error, None, "{spec:?}");
        let shown = wizard.result.as_deref().unwrap_or_else(|| panic!("unsolved: {spec:?}"));
        assert_eq!((shown.continuous_n, shown.achieved_power, shown.effect_size), (engine.continuous_n, engine.achieved_power, engine.effect_size));
        wizard.step_to_stage(PowerWizardStage::Results).unwrap_or_else(|e| panic!("{e}: {spec:?}"));
        assert_eq!(wizard.to_doc_spec(None), spec, "visiting every stage must not edit the spec");

        // One edit changes one field.
        wizard.alpha = 0.01;
        assert_eq!(wizard.to_doc_spec(None), curvebook_doc::PowerAnalysisSpec { alpha: 0.01, ..spec });
    }
}

#[test]
fn editing_a_saved_hazard_ratio_drops_the_second_arm_probability_derived_from_the_old_one() {
    // Earlier versions always stored the derived arm 2 probability next to the hazard ratio.
    let derived = 1.0 - (1.0_f64 - 0.4).powf(0.5);
    let spec = |p2| curvebook_doc::PowerAnalysisSpec {
        family: PowerTestFamily::LogRankSurvival,
        event_prob_group1: Some(0.4),
        event_prob_group2: Some(p2),
        effect: PowerEffectSpec::HazardRatio { hazard_ratio: 0.5, event_prob_group1: Some(0.4), event_prob_group2: Some(p2) },
        ..Default::default()
    };
    let edit = |p2: f64| {
        let mut wizard = reopen(&spec(p2));
        assert_eq!(wizard.to_doc_spec(None), spec(p2));
        wizard.survival_hazard_ratio = Some(0.8);
        wizard.sync_hazard_ratio_effect();
        wizard
    };
    planning_oracles().assert_case("logrank_n_hr08_p04", &[("continuous_n", edit(derived).recalculate().expect("solves").continuous_n.into())]);
    // A probability that the hazard ratio does not explain was entered on purpose and stays.
    assert_eq!(edit(0.35).to_doc_spec(None).event_prob_group2, Some(0.35));
}

#[test]
fn a_one_sided_switch_inverts_an_extreme_hazard_ratio_exactly() {
    let mut wizard = log_rank_plan(0.15, 0.4);
    set_tail(&mut wizard, false, true);
    assert_eq!(wizard.survival_hazard_ratio, Some(1.0 / 0.15));
}

#[test]
fn every_field_accepts_exactly_the_values_the_engine_accepts() {
    use PowerEffectInputMode::{HazardRatio, MeansAndSd, PairedDiffDirect, Proportions, RegressionRSquared, RegressionSlope, Standardized};
    use PowerField as F;
    use PowerSolveTarget::{DetectableEffect, Power};
    use PowerTestFamily as T;
    let mut rows: Vec<(T, PowerEffectInputMode, PowerSolveTarget, Vec<F>)> = vec![
        (T::TwoSampleUnpairedT, MeansAndSd, Power, vec![F::MeanDiff, F::Sd, F::SdGroup2]),
        (T::TwoSamplePairedT, MeansAndSd, Power, vec![F::MeanDiff, F::Sd, F::Correlation]),
        (T::TwoSamplePairedT, PairedDiffDirect, Power, vec![F::PairedSdDiff]),
        (T::OneWayAnova, MeansAndSd, Power, vec![F::GroupMean(1), F::Sd]),
        (T::TwoProportions, Proportions, Power, vec![F::P1, F::P2]),
        (T::TwoProportions, Standardized, DetectableEffect, vec![F::P1]),
        (T::SimpleLinearRegression, RegressionRSquared, Power, vec![F::RSquared]),
        (T::SimpleLinearRegression, RegressionSlope, Power, vec![F::Slope, F::SigmaX, F::SigmaEps]),
        (T::LogRankSurvival, HazardRatio, Power, vec![F::HazardRatio, F::EventProb, F::EventProbGroup2, F::TargetEvents]),
    ];
    for family in [
        T::TwoSampleUnpairedT,
        T::TwoSamplePairedT,
        T::OneSampleT,
        T::OneWayAnova,
        T::TwoProportions,
        T::Correlation,
        T::ChiSquare,
        T::SimpleLinearRegression,
        T::LogRankSurvival,
    ] {
        rows.push((family, Standardized, Power, vec![F::StandardizedEffect]));
    }
    for (family, mode, solve_target, fields) in rows {
        for field in fields {
            for value in [-4.0, -1.0, -0.5, 0.0, 0.3, 1.0, 4.0] {
                let mut wizard = PowerWizardState { solve_target, ..Default::default() };
                wizard.set_family(family);
                wizard.effect_mode = mode;
                wizard.group_means = vec![Some(1.0), Some(2.0), Some(4.0)];
                wizard.anova_groups = 3;
                (wizard.mean_diff, wizard.sd, wizard.paired_sd_diff, wizard.within_pair_correlation) = (Some(1.0), Some(2.0), Some(2.0), Some(0.5));
                (wizard.p1, wizard.p2) = (Some(0.4), Some(0.2));
                (wizard.beta1, wizard.sigma_x, wizard.sigma_eps) = (Some(1.0), Some(2.0), Some(3.0));
                wizard.survival_hazard_ratio = Some(0.5);
                (wizard.survival_event_prob, wizard.survival_event_prob_set) = (Some(0.4), true);
                // Bypass the field rule, so that the engine alone decides.
                match field {
                    F::StandardizedEffect => wizard.standardized_effect = Some(value),
                    F::MeanDiff => wizard.mean_diff = Some(value),
                    F::Sd => wizard.sd = Some(value),
                    F::SdGroup2 => wizard.sd_group2 = Some(value),
                    F::PairedSdDiff => wizard.paired_sd_diff = Some(value),
                    F::Correlation => wizard.within_pair_correlation = Some(value),
                    F::GroupMean(idx) => wizard.group_means[idx] = Some(value),
                    F::P1 => wizard.p1 = Some(value),
                    F::P2 => wizard.p2 = Some(value),
                    F::RSquared => wizard.r_squared = Some(value),
                    F::Slope => wizard.beta1 = Some(value),
                    F::SigmaX => wizard.sigma_x = Some(value),
                    F::SigmaEps => wizard.sigma_eps = Some(value),
                    F::HazardRatio => wizard.survival_hazard_ratio = Some(value),
                    F::EventProb => wizard.survival_event_prob = Some(value),
                    F::EventProbGroup2 => wizard.survival_event_prob_group2 = Some(value),
                    F::TargetEvents => wizard.target_events = Some(value),
                }
                let engine = solve_power(&wizard.to_request());
                assert_eq!(field.domain(&wizard).contains(value), engine.is_ok(), "{family:?} {mode:?} {field:?} = {value}: {:?}", engine.err());
            }
        }
    }
}

#[test]
fn a_created_plan_with_a_number_of_events_stays_solved_when_recalculated() {
    let mut session = Session::from_document(ProjectDocument::new("Events Plan").expect("doc"));
    let mut wizard = log_rank_plan(0.5, 0.4);
    wizard.solve_target = PowerSolveTarget::Power;
    wizard.target_events = Some(66.0);
    let created = wizard.execute_create(&mut session).expect("create");
    let info_id = created.info_sheet_id.expect("info");
    let recalculate = |session: &mut Session, events: f64| {
        let args = serde_json::json!({ "sheet_id": info_id.as_str(), "name": "Target Events", "value": events, "kind": "number" });
        session.execute("info.setConstant", args).expect("edit");
        let sheet = session.document().result_sheet(&created.result_sheet_id).expect("result").clone();
        assert_eq!(sheet.status, curvebook_doc::ResultStatus::UpToDate);
        sheet.scalars.iter().find(|s| s.key == "PowerAtContinuousN").map(|s| s.value).expect("power")
    };
    let more = recalculate(&mut session, 90.0);
    planning_oracles().assert_case("logrank_power_66_events_hr05", &[("power", recalculate(&mut session, 66.0).into())]);
    assert!(more > 0.85);
}
