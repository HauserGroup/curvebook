use super::buttons::{classify_post_hoc_widget_method, evaluate_edit_params_button, evaluate_edit_params_widget};
use super::*;
use curvebook_doc::{OneWayAnovaSpec, OneWayMethod, TwoGroupSpec};

#[test]
fn r4f_two_group_bayes_factor_enablement() {
    assert!(r4_two_group_bayes_factor(TwoGroupMethod::UnpairedT).enabled);
    assert!(r4_two_group_bayes_factor(TwoGroupMethod::PairedT).enabled);
    assert!(r4_two_group_bayes_factor(TwoGroupMethod::OneSampleT { hypothetical: 0.0 }).enabled);
    assert!(r4_two_group_bayes_factor(TwoGroupMethod::LognormalUnpairedT).enabled);
    assert!(r4_two_group_bayes_factor(TwoGroupMethod::RatioPairedT).enabled);
    assert!(r4_two_group_bayes_factor(TwoGroupMethod::OneSampleRatioT { hypothetical: 1.0 }).enabled);
    let welch = r4_two_group_bayes_factor(TwoGroupMethod::WelchT);
    assert!(!welch.enabled);
    assert!(welch.disabled_reason.as_deref().is_some_and(|r| r.contains("Welch")));
    assert!(!r4_two_group_bayes_factor(TwoGroupMethod::LognormalWelchT).enabled);
    assert!(!r4_two_group_bayes_factor(TwoGroupMethod::MannWhitneyU).enabled);
}

#[test]
fn rules_r1_to_r5_cover_both_enabled_and_disabled_states() {
    // R1: ANOVA pairing -> Repeated Measures tab + sphericity/REML
    assert!(!r1_repeated_measures_tab(false).enabled);
    assert!(r1_repeated_measures_tab(false).disabled_reason.is_some());
    assert!(r1_repeated_measures_tab(true).enabled);
    assert!(!r1_sphericity_or_reml_control(false).enabled);
    assert!(r1_sphericity_or_reml_control(true).enabled);

    // R2: Gaussian toggle -> Post-hoc family + automatic switch to Dunn's
    assert!(!r2_parametric_post_hoc_method(false, MultiplicityMethod::TukeyHsd).enabled);
    assert!(r2_parametric_post_hoc_method(false, MultiplicityMethod::DunnRankSum).enabled);
    let mut anova = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        method: OneWayMethod::OrdinaryAnova,
        compute_effect_sizes: true,
        multiplicity: curvebook_doc::MultiplicitySpec {
            method: MultiplicityMethod::TukeyHsd,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..OneWayAnovaSpec::default()
    });
    apply_r2_gaussian_toggle(&mut anova, false, false);
    if let AnalysisKind::OneWayAnova(spec) = anova {
        assert_eq!(spec.method, OneWayMethod::KruskalWallis);
        assert_eq!(spec.multiplicity.method, MultiplicityMethod::DunnRankSum);
    } else {
        panic!("expected OneWayAnova");
    }

    // R3: Control-group contrast -> Picker & Dunnett
    assert!(!r3_control_column_picker(false, MultiplicityMethod::TukeyHsd).enabled);
    assert!(r3_control_column_picker(true, MultiplicityMethod::Dunnett { control_column: 0 }).enabled);

    // R4: Two-group test mode -> Output & variance options
    assert!(!r4_two_group_graph_differences(TwoGroupMethod::UnpairedT).enabled);
    assert!(r4_two_group_graph_differences(TwoGroupMethod::PairedT).enabled);
    assert!(!r4_two_group_nonparametric_options(TwoGroupMethod::UnpairedT).enabled);
    assert!(r4_two_group_nonparametric_options(TwoGroupMethod::MannWhitneyU).enabled);
    assert!(!r4_two_group_welch_correction(TwoGroupMethod::PairedT).enabled);
    assert!(!r4_two_group_welch_correction(TwoGroupMethod::MannWhitneyU).enabled);
    assert!(r4_two_group_welch_correction(TwoGroupMethod::UnpairedT).enabled);

    // R5: Contingency dimensions -> 2x2 effects vs Cochran-Armitage trend test
    assert!(r5_contingency_2x2_effect_sizes(2, 2).enabled);
    assert!(!r5_contingency_2x2_effect_sizes(3, 2).enabled);
    assert!(!r5_contingency_cochran_armitage_trend(2, 2).enabled);
    assert!(r5_contingency_cochran_armitage_trend(3, 2).enabled);
    assert!(r5_contingency_cochran_armitage_trend(2, 4).enabled);
}

#[test]
fn rules_r6_to_r10_cover_both_enabled_and_disabled_states() {
    // R6: Contingency effect-size checkbox -> CI method selectors
    assert!(!r6_contingency_ci_selector(2, 2, false, "Baptista-Pike").enabled);
    assert!(r6_contingency_ci_selector(2, 2, true, "Baptista-Pike").enabled);
    assert!(!r6_contingency_ci_selector(3, 2, true, "Koopman").enabled);

    // R7: Correlation mode -> Heatmap toggle
    assert!(!r7_correlation_heatmap_toggle(false).enabled);
    assert!(r7_correlation_heatmap_toggle(true).enabled);

    // R8: Single-subcolumn table -> Subcolumn aggregation
    assert!(!r8_subcolumn_aggregation(1).enabled);
    assert!(r8_subcolumn_aggregation(3).enabled);

    // R9: P-value formatting style -> Precision spinner
    assert!(!r9_pvalue_precision_spinner(&PValueFormat::Apa).enabled);
    assert!(!r9_pvalue_precision_spinner(&PValueFormat::FourDecimal).enabled);
    assert!(r9_pvalue_precision_spinner(&PValueFormat::new_custom(5, None)).enabled);

    // R10: PCA input checklist -> Leakage-safe PCR outcome picker
    assert!(!r10_pcr_outcome_column(1, &[0, 1, 2]).enabled);
    assert!(r10_pcr_outcome_column(1, &[0, 1, 2]).disabled_reason.is_some());
    assert!(r10_pcr_outcome_column(3, &[0, 1, 2]).enabled);

    // KM Log-rank trend requires >= 3 cohorts
    assert!(!r_km_trend_test(2).enabled);
    assert!(r_km_trend_test(2).disabled_reason.is_some());
    assert!(r_km_trend_test(3).enabled);

    // Verify TwoGroupSpec constructor compiles cleanly in test scope
    let _tg = TwoGroupSpec::default();
}

#[test]
fn wave7_r1_incomplete_rm_r1b_reml_and_r4_welch_predicates() {
    use curvebook_doc::{ColumnTable, DataSheet, FactorialAnovaSpec};

    // R1: Incomplete-block PairedRepeatedMeasures Column table remains selectable,
    // while unequal UnpairedReplicates remains disabled.
    let mut rm_tab = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4).unwrap();
    rm_tab.data_sets[0].cells[0][0] = Cell::number(10.0);
    rm_tab.data_sets[1].cells[0][0] = Cell::number(12.0);
    rm_tab.data_sets[0].cells[1][0] = Cell::number(11.0);
    rm_tab.data_sets[2].cells[1][0] = Cell::number(14.0);
    rm_tab.data_sets[1].cells[2][0] = Cell::number(13.0);
    rm_tab.data_sets[2].cells[2][0] = Cell::number(15.0);
    let rm_ds = DataSheet::new("rm-inc", "RM Inc", TableArchetype::Column(rm_tab)).unwrap();

    let mut unp_tab = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    for ds in &mut unp_tab.data_sets {
        ds.cells[0][0] = Cell::number(1.0);
    }
    unp_tab.data_sets[0].cells[1][0] = Cell::number(2.0);
    unp_tab.data_sets[1].cells[1][0] = Cell::number(3.0);
    let unp_ds = DataSheet::new("unp-inc", "Unp Inc", TableArchetype::Column(unp_tab)).unwrap();

    let mut doc = ProjectDocument::new("Pred Test").unwrap();
    doc.add_data_sheet(rm_ds).unwrap();
    doc.add_data_sheet(unp_ds).unwrap();
    assert!(r1_paired_or_matched_allowed(&doc, Some(&SheetId::new("rm-inc"))).enabled);
    assert!(!r1_paired_or_matched_allowed(&doc, Some(&SheetId::new("unp-inc"))).enabled);

    // R1b: Sphericity disabled under KR/Satterthwaite REML, and post-hoc restricted to Bonferroni/Sidak/Holm-Sidak/FDR/Fisher's LSD
    assert!(r1b_sphericity_correction(true, false).enabled);
    assert!(!r1b_sphericity_correction(true, true).enabled);
    assert!(!r1b_post_hoc_option_enabled(true, true, MultiplicityMethod::TukeyHsd).enabled);
    assert!(!r1b_post_hoc_option_enabled(true, true, MultiplicityMethod::Dunnett { control_column: 0 }).enabled);
    assert!(!r1b_post_hoc_option_enabled(true, true, MultiplicityMethod::GamesHowell).enabled);
    for allowed in [
        MultiplicityMethod::Bonferroni,
        MultiplicityMethod::Sidak,
        MultiplicityMethod::HolmSidak,
        MultiplicityMethod::BenjaminiHochbergFdr,
        MultiplicityMethod::TwoStageBkyFdr,
        MultiplicityMethod::BenjaminiYekutieliFdr,
        MultiplicityMethod::FisherLsd,
        MultiplicityMethod::None,
    ] {
        assert!(r1b_post_hoc_option_enabled(true, true, allowed).enabled, "REML post-hoc should allow {allowed:?}");
    }

    // R4: TwoGroupMethod::WelchT disables Diagnostics / Residuals tab & widgets
    assert!(!r4_two_group_diagnostics(TwoGroupMethod::WelchT).enabled);
    assert!(r4_two_group_diagnostics(TwoGroupMethod::UnpairedT).enabled);
    let ep = EditAnalysisParametersState {
        draft: Some(
            curvebook_doc::AnalysisSpec::new(
                "res-w",
                "rm-inc",
                AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..TwoGroupSpec::default() }),
            )
            .unwrap(),
        ),
        ..Default::default()
    };
    assert!(!evaluate_edit_params_tab(&ep, "diagnostics").enabled);
    assert!(!evaluate_edit_params_widget(&ep, &doc, 4, 2, 1, "edit.diag.residuals_table").enabled);
    let _fac = FactorialAnovaSpec { df_method: curvebook_doc::MixedModelDfMethod::Satterthwaite, ..FactorialAnovaSpec::default() };
}

#[test]
fn lognormal_hypothesis_and_normality_predicates() {
    use curvebook_doc::{ColumnTable, DataSheet, LognormalRowTestMode, MultipleRowTestsSpec, OneWayAnovaSpec};

    let mut rm_tab = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4).unwrap();
    for (c, ds) in rm_tab.data_sets.iter_mut().enumerate() {
        for r in 0..4 {
            ds.cells[r][0] = Cell::number((c + r + 2) as f64);
        }
    }
    let mut inc_tab = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4).unwrap();
    inc_tab.data_sets[0].cells[0][0] = Cell::number(10.0);
    inc_tab.data_sets[1].cells[0][0] = Cell::number(12.0);
    inc_tab.data_sets[0].cells[1][0] = Cell::number(11.0);
    inc_tab.data_sets[2].cells[1][0] = Cell::number(14.0);
    let sum_tab = ColumnTable::new(ColumnDesignHint::PrecomputedError, 3, 3).unwrap();

    let mut doc = ProjectDocument::new("Lognormal Predicates").unwrap();
    doc.add_data_sheet(DataSheet::new("rm-ok", "RM", TableArchetype::Column(rm_tab)).unwrap()).unwrap();
    doc.add_data_sheet(DataSheet::new("rm-inc", "RM Inc", TableArchetype::Column(inc_tab)).unwrap()).unwrap();
    doc.add_data_sheet(DataSheet::new("col-sum", "Summary", TableArchetype::Column(sum_tab)).unwrap()).unwrap();

    // Two-group lognormal Welch & one-sample ratio predicates
    assert!(r4_two_group_welch_correction(TwoGroupMethod::LognormalUnpairedT).enabled);
    assert!(r4_two_group_welch_correction(TwoGroupMethod::LognormalWelchT).enabled);
    assert!(!r4_two_group_welch_correction(TwoGroupMethod::OneSampleRatioT { hypothetical: 1.0 }).enabled);
    assert!(!r4_two_group_diagnostics(TwoGroupMethod::LognormalWelchT).enabled);
    assert!(r4_two_group_diagnostics(TwoGroupMethod::LognormalUnpairedT).enabled);

    let mut tg_kind = AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::LognormalWelchT, ..Default::default() });
    apply_r2_gaussian_toggle(&mut tg_kind, false, false);
    assert!(matches!(tg_kind, AnalysisKind::TwoGroupComparison(ref t) if t.method == TwoGroupMethod::MannWhitneyU));

    let mut ratio_kind =
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleRatioT { hypothetical: 2.5 }, ..Default::default() });
    apply_r2_gaussian_toggle(&mut ratio_kind, false, false);
    assert!(
        matches!(ratio_kind, AnalysisKind::TwoGroupComparison(ref t) if matches!(t.method, TwoGroupMethod::OneSampleWilcoxon { hypothetical } if (hypothetical - 2.5).abs() < 1e-12))
    );

    let bad_ratio_ep = EditAnalysisParametersState {
        draft: Some(
            curvebook_doc::AnalysisSpec::new(
                "res-r",
                "rm-ok",
                AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                    method: TwoGroupMethod::OneSampleRatioT { hypothetical: 0.0 },
                    ..Default::default()
                }),
            )
            .unwrap(),
        ),
        ..Default::default()
    };
    assert!(!evaluate_edit_params_button(&bad_ratio_ep, &doc, &SheetId::new("res-r"), "ok").enabled);
    let ok_ratio_ep = EditAnalysisParametersState {
        draft: Some(
            curvebook_doc::AnalysisSpec::new(
                "res-r",
                "rm-ok",
                AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                    method: TwoGroupMethod::OneSampleRatioT { hypothetical: 1.5 },
                    ..Default::default()
                }),
            )
            .unwrap(),
        ),
        ..Default::default()
    };
    assert!(evaluate_edit_params_button(&ok_ratio_ep, &doc, &SheetId::new("res-r"), "ok").enabled);

    // One-way lognormal predicates & REML detection
    assert!(r2_one_way_lognormal_allowed(true, &doc, Some(&SheetId::new("rm-ok"))).enabled);
    assert!(!r2_one_way_lognormal_allowed(false, &doc, Some(&SheetId::new("rm-ok"))).enabled);
    assert!(!r2_one_way_lognormal_allowed(true, &doc, Some(&SheetId::new("col-sum"))).enabled);

    let mut ln_anova_ep = EditAnalysisParametersState {
        assume_gaussian: true,
        paired_or_matched: true,
        draft: Some(
            curvebook_doc::AnalysisSpec::new(
                "res-ln-rm",
                "rm-inc",
                AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                    method: OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: true },
                    ..Default::default()
                }),
            )
            .unwrap(),
        ),
        ..Default::default()
    };
    assert!(is_reml_mixed_effects_active(&ln_anova_ep, &doc));
    assert!(evaluate_edit_params_widget(&ln_anova_ep, &doc, 4, 3, 1, "edit.anova.lognormal").enabled);
    ln_anova_ep.assume_gaussian = false;
    assert!(!evaluate_edit_params_widget(&ln_anova_ep, &doc, 4, 3, 1, "edit.anova.lognormal").enabled);

    let mut ln_ow = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        method: OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: true },
        ..Default::default()
    });
    apply_r2_gaussian_toggle(&mut ln_ow, false, true);
    assert!(matches!(ln_ow, AnalysisKind::OneWayAnova(ref a) if a.method == OneWayMethod::Friedman));

    // Multiple-row t-tests lognormal mode gating
    assert!(r4_row_t_lognormal_mode(false).enabled);
    assert!(!r4_row_t_lognormal_mode(true).enabled);
    let row_t_np_ep = EditAnalysisParametersState {
        draft: Some(
            curvebook_doc::AnalysisSpec::new(
                "res-rt",
                "rm-ok",
                AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                    nonparametric: true,
                    lognormal_mode: LognormalRowTestMode::None,
                    ..Default::default()
                }),
            )
            .unwrap(),
        ),
        ..Default::default()
    };
    assert!(!evaluate_edit_params_widget(&row_t_np_ep, &doc, 4, 3, 1, "edit.row_t.lognormal.ratio_paired").enabled);
}

#[test]
fn tost_bounds_and_bootstrap_resample_predicates_disable_commit_buttons() {
    let mut doc = ProjectDocument::new("TOST & Bootstrap Predicates").unwrap();
    let col = curvebook_doc::ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    doc.add_data_sheet(curvebook_doc::DataSheet::new("col-raw", "Raw", TableArchetype::Column(col)).unwrap()).unwrap();

    let bad_tost_ep = EditAnalysisParametersState {
        draft: Some(
            curvebook_doc::AnalysisSpec::new(
                "res-bad-tost",
                "col-raw",
                AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                    method: TwoGroupMethod::UnpairedT,
                    equivalence: Some(curvebook_doc::EquivalenceSpec::new(1.5, 1.5, curvebook_doc::EquivalenceBoundsUnit::Raw)),
                    ..Default::default()
                }),
            )
            .unwrap(),
        ),
        ..Default::default()
    };
    assert!(!evaluate_edit_params_button(&bad_tost_ep, &doc, &SheetId::new("res-bad-tost"), "ok").enabled);
    assert!(!evaluate_edit_params_button(&bad_tost_ep, &doc, &SheetId::new("res-bad-tost"), "apply").enabled);

    let bad_tg_boot_ep = EditAnalysisParametersState {
        draft: Some(
            curvebook_doc::AnalysisSpec::new(
                "res-bad-tg-boot",
                "col-raw",
                AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                    method: TwoGroupMethod::UnpairedT,
                    bootstrap_ci: Some(curvebook_doc::BootstrapCiSpec { resamples: 10, ..Default::default() }),
                    ..Default::default()
                }),
            )
            .unwrap(),
        ),
        ..Default::default()
    };
    assert!(!evaluate_edit_params_button(&bad_tg_boot_ep, &doc, &SheetId::new("res-bad-tg-boot"), "ok").enabled);

    let bad_desc_boot_ep = EditAnalysisParametersState {
        draft: Some(
            curvebook_doc::AnalysisSpec::new(
                "res-bad-desc-boot",
                "col-raw",
                AnalysisKind::DescriptiveStats(curvebook_doc::DescriptiveSpec {
                    bootstrap_ci: Some(curvebook_doc::BootstrapCiSpec {
                        resamples: curvebook_doc::BootstrapCiSpec::MAX_RESAMPLES + 1,
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
            )
            .unwrap(),
        ),
        ..Default::default()
    };
    assert!(!evaluate_edit_params_button(&bad_desc_boot_ep, &doc, &SheetId::new("res-bad-desc-boot"), "ok").enabled);

    // Unset TOST bounds (EquivalenceSpec::unset()) must disable OK/Apply (no ±0.5 prefill).
    let mut unset_spec = curvebook_doc::AnalysisSpec::new(
        "res-unset-tost",
        "col-raw",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }),
    )
    .unwrap();
    if let AnalysisKind::TwoGroupComparison(t) = &mut unset_spec.kind {
        t.equivalence = Some(curvebook_doc::EquivalenceSpec::unset());
    }
    let unset_tost_ep = EditAnalysisParametersState { draft: Some(unset_spec), ..Default::default() };
    assert!(!evaluate_edit_params_button(&unset_tost_ep, &doc, &SheetId::new("res-unset-tost"), "ok").enabled);

    // New RMST analysis requires explicit positive rmst_horizon; saved RMST with None horizon stays enabled.
    let km_kind = |rmst_horizon: Option<f64>| {
        AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier {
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
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: true,
            rmst_horizon,
            reference_group: None,
            display_metric: Default::default(),
        })
    };
    let new_rmst_missing_ep = EditAnalysisParametersState {
        draft: Some(curvebook_doc::AnalysisSpec::new("res-new-rmst", "col-raw", km_kind(None)).unwrap()),
        ..Default::default()
    };
    assert!(!evaluate_edit_params_button(&new_rmst_missing_ep, &doc, &SheetId::new("res-new-rmst"), "ok").enabled);

    let new_rmst_explicit_ep = EditAnalysisParametersState {
        draft: Some(curvebook_doc::AnalysisSpec::new("res-new-rmst", "col-raw", km_kind(Some(12.0))).unwrap()),
        ..Default::default()
    };
    assert!(evaluate_edit_params_button(&new_rmst_explicit_ep, &doc, &SheetId::new("res-new-rmst"), "ok").enabled);

    let mut doc_with_saved = doc.clone();
    let saved_spec = curvebook_doc::AnalysisSpec::new("res-saved-rmst", "col-raw", km_kind(None)).unwrap();
    doc_with_saved.add_result_sheet(curvebook_doc::ResultSheet::new(saved_spec.clone()).unwrap()).unwrap();
    let saved_rmst_ep = EditAnalysisParametersState { draft: Some(saved_spec), ..Default::default() };
    assert!(evaluate_edit_params_button(&saved_rmst_ep, &doc_with_saved, &SheetId::new("res-saved-rmst"), "ok").enabled);
}

#[test]
fn cb823_post_hoc_classifier_recognizes_dunnett_t3_distinct_from_dunnett() {
    assert_eq!(classify_post_hoc_widget_method("edit.post_hoc.dunnett_t3", "editposthocdunnettt3"), Some(MultiplicityMethod::DunnettT3));
    assert_eq!(classify_post_hoc_widget_method("custom.dunnett_t3", "customdunnettt3"), Some(MultiplicityMethod::DunnettT3));
    assert_eq!(
        classify_post_hoc_widget_method("edit.post_hoc.dunnett", "editposthocdunnett"),
        Some(MultiplicityMethod::Dunnett { control_column: 0 })
    );
}

#[test]
fn cb_1937_paired_or_matched_ignores_unselected_mismatched_columns() {
    let mut doc = ProjectDocument::new("CB-1937").unwrap();
    let mut col = curvebook_doc::ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        col.data_sets[1].cells[r][0] = Cell::number((r + 2) as f64);
    }
    // Third column has only 2 values (unselected), making full-table counts unequal.
    col.data_sets[2].cells[0][0] = Cell::number(10.0);
    col.data_sets[2].cells[1][0] = Cell::number(11.0);
    doc.add_data_sheet(curvebook_doc::DataSheet::new("col-3", "Three Cols", TableArchetype::Column(col)).unwrap()).unwrap();

    assert!(!r1_paired_or_matched_allowed(&doc, Some(&SheetId::new("col-3"))).enabled);
    assert!(r1_paired_or_matched_allowed_for_selection(&doc, Some(&SheetId::new("col-3")), &[0, 1]).enabled);
}
