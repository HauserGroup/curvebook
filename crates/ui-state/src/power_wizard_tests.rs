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
    wizard.sync_survival_proportions();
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
fn returning_to_two_sided_restores_the_original_hazard_ratio_even_after_clamping() {
    // 1 / 0.15 exceeds the wizard's upper limit of 5, so the inversion alone cannot be reversed.
    for hazard_ratio in [0.65, 0.15] {
        let mut wizard = log_rank_wizard(hazard_ratio);
        let before = (wizard.survival_hazard_ratio, wizard.survival_event_prob_group2, wizard.recalculate().expect("before").total_n);
        set_tail(&mut wizard, false, true);
        let inv = wizard.survival_hazard_ratio.expect("inverted hr");
        assert!(inv > 1.0 && inv <= 5.0);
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
    wizard.sync_survival_proportions();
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
