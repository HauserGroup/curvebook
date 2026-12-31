//! Cross-family statistical contracts: unified selected_data_sets validation, MultipleVariables
//! role isolation, alpha-aware p-value stars, listwise/finite, and diagnostics-only invariants.

use crate::common::{
    assert_all_sheet_numbers_finite, assert_bad_selections, assert_close, assert_diagnostics_only, assert_p_stars_ns, cell_num, cell_p_stars,
    col_sheet, col_sheet_cells, contingency_sheet, group_input, grouped_sheet_fill, has_ignored_text_warn, has_listwise_info, mv_cells_sheet,
    mv_num_sheet, nested_sheet, parts_sheet, presum_col_sheet, row_cell, run_kind, run_kind_conf, run_kind_conf_stars, run_kind_sel, run_kind_stars,
    scalar, scalar_ds, survival_sheet, tab_by_id, xy_multi_sheet,
};
use crate::prelude::*;
use curvebook_doc::{
    AnalysisKind, BlandAltmanSpec, Cell, ChecklistStatus, ClusterDistance, ClusterLinkage, ColumnDesignHint, ColumnTable, ContingencyMethod,
    ContingencySpec, CoxTieMethod, DataSheet, DescriptiveSpec, FactorialAnovaSpec, GlmFamily, GlmSpec, KappaWeighting, LeveneTestSpec,
    MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, MultivariateSpec, NestedAnalysisSpec, OneWayAnovaSpec, OneWayMethod, OutlierSpec,
    PValueFormat, PValueStackMethod, PValueStackSpec, PassingBablokSpec, ResultCell, RocCiMethod, RocSpec, SubcolumnMode, SurvivalAnalysisSpec,
    TableArchetype, TwoGroupMethod, TwoGroupSpec, VariableRole,
};
use curvebook_stats::common::{p_cell_at_alpha, try_resolve_selected_indices};
use curvebook_stats::multiplicity::{
    MultiplicityProcedure, build_multiplicity_tab, build_multiplicity_tab_with_options, compare_groups_with_procedure,
};
use curvebook_stats::two_group::unpaired_t_test;

#[test]
fn audit_32_unified_selected_data_sets_validation_matrix() {
    assert_eq!(try_resolve_selected_indices(&[], 3).unwrap(), vec![0, 1, 2]);
    assert_eq!(try_resolve_selected_indices(&[2, 0], 3).unwrap(), vec![2, 0]);
    assert!(matches!(try_resolve_selected_indices(&[3], 3), Err(StatsError::MissingColumn { index: 3 })));
    assert!(matches!(try_resolve_selected_indices(&[1, 1], 3), Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })));

    // 1. OOB & duplicate rejection matrix across Column, Grouped, Nested, Contingency, Survival, MV, XY.
    let col2 = col_sheet("c2", &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("B", &[2.0, 3.0, 4.0, 5.0, 6.0])]);
    assert_bad_selections(
        &col2,
        &[
            AnalysisKind::DescriptiveStats(DescriptiveSpec::default()),
            AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha: 0.05, iterative: false }),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..Default::default() }),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 }, ..Default::default() }),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() }),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::BrownForsytheAndWelch, ..Default::default() }),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::KruskalWallis, ..Default::default() }),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false }, ..Default::default() }),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::Friedman, ..Default::default() }),
        ],
        &[0, 99],
        &[0, 0],
    );

    let grp = grouped_sheet_fill("g2", 2, 2, 2, |c, r, s| Some((c + r + s + 1) as f64));
    assert_bad_selections(&grp, &[AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())], &[0, 4], &[1, 1]);

    let nest = nested_sheet("n2", &[("G0", &[&[1.0, 2.0], &[3.0, 4.0]]), ("G1", &[&[10.0, 11.0], &[12.0, 13.0]])]);
    assert_bad_selections(&nest, &[AnalysisKind::NestedComparison(NestedAnalysisSpec::default())], &[0, 7], &[0, 1, 0]);

    let ct = contingency_sheet("ct2", &[&[10, 2], &[3, 9]]);
    assert_bad_selections(
        &ct,
        &[
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::PearsonChiSquare { yates_continuity: false },
                ..Default::default()
            }),
            AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FisherExact, ..Default::default() }),
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::CohenKappa { weighting: KappaWeighting::Unweighted },
                ..Default::default()
            }),
        ],
        &[0, 1, 99],
        &[0, 0],
    );
    let ct12 = contingency_sheet("ct12", &[&[14, 6]]);
    assert_bad_selections(
        &ct12,
        &[AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::ExactBinomial, null_proportion: Some(0.5), ..Default::default() })],
        &[0, 99],
        &[0, 0],
    );

    let surv = survival_sheet(
        "s2",
        &[("A", &[(1.0, true), (2.0, true), (3.0, true), (4.0, true)]), ("B", &[(1.0, true), (2.0, true), (3.0, true), (4.0, true)])],
    );
    assert_bad_selections(
        &surv,
        &[AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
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
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        })],
        &[9],
        &[0, 0],
    );

    let mv = mv_num_sheet(
        "mv3",
        &[("Y", &[3.0, 5.0, 7.0, 9.0, 11.0, 13.0]), ("X1", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), ("X2", &[0.0, 1.0, 0.0, 1.0, 0.0, 1.0])],
    );
    assert_bad_selections(
        &mv,
        &[
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column: 0,
                status_column: 2,
                predictor_columns: vec![1],
                reference_levels: vec![],
                tie_method: CoxTieMethod::Breslow,
                formula: None,
                covariate_profiles: Vec::new(),
                nested_comparison: None,
                emit_cox_snell_residuals: false,
                ci_method: Default::default(),
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                status_codes: None,
            }),
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![1],
                reference_levels: vec![],
                compute_vif: false,
                ..Default::default()
            }),
            AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 1, y_column: 0 }),
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None }),
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: None,
                pcr_outcome_column: None,
                retention_rule: Default::default(),
                emit_extra_matrices: false,
            }),
            AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                k_means_k: Some(2),
                distance: ClusterDistance::Euclidean,
                linkage: ClusterLinkage::Ward,
                k_sweep_max: None,
                consensus_optimal_k: false,
                kmeans_algorithm: Default::default(),
                cluster_direction: Default::default(),
                cut_height: None,
                emit_anova_tab: false,
            }),
            AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
                imputations_m: 3,
                max_iters: 5,
                seed: 7,
                response_column: None,
                predictor_columns: vec![],
            }),
        ],
        &[12],
        &[0, 1, 0],
    );

    let xy = xy_multi_sheet("xy2", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y0", &[2.0, 4.0, 6.0, 8.0, 10.0]), ("Y1", &[3.0, 6.0, 9.0, 12.0, 15.0])]);
    assert_bad_selections(
        &xy,
        &[AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![0],
            reference_levels: vec![],
            compute_vif: false,
            ..Default::default()
        })],
        &[9],
        &[0, 0],
    );

    // 2. Explicit column arity validation (FA-SEC05-02/03/11): no silent truncation on TwoGroup, OneSample, ExactBinomial, ROC.
    let c3 = col_sheet("c3", &[("A", &[1.0, 2.0, 3.0, 4.0]), ("B", &[5.0, 6.0, 7.0, 8.0]), ("C", &[20.0, 22.0, 24.0, 26.0])]);
    for method in [
        TwoGroupMethod::UnpairedT,
        TwoGroupMethod::WelchT,
        TwoGroupMethod::LognormalUnpairedT,
        TwoGroupMethod::PairedT,
        TwoGroupMethod::RatioPairedT,
        TwoGroupMethod::MannWhitneyU,
        TwoGroupMethod::WilcoxonSignedRank,
        TwoGroupMethod::PairedSignTest,
        TwoGroupMethod::KolmogorovSmirnov,
    ] {
        for bad_sel in [vec![0], vec![0, 1, 2]] {
            assert!(matches!(
                run_kind_sel(&c3, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() }), bad_sel),
                Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })
            ));
        }
    }
    for method in [TwoGroupMethod::OneSampleT { hypothetical: 0.0 }, TwoGroupMethod::OneSampleWilcoxon { hypothetical: 0.0 }] {
        // Multi-column one-sample tests analyze every explicitly selected column (zero silent truncation).
        let multi = run_kind_sel(&c3, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() }), vec![0, 1]).unwrap();
        assert_eq!(multi.tabs[0].column_headers, vec!["A", "B"]);
        assert!(run_kind_sel(&c3, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() }), vec![1]).is_ok());
    }
    let pre3 =
        presum_col_sheet("pre3", SubcolumnMode::MeanSdN, &[("A", &[&[10.0, 1.0, 5.0]]), ("B", &[&[15.0, 1.5, 5.0]]), ("C", &[&[20.0, 2.0, 5.0]])]);
    assert!(matches!(
        run_kind_sel(&pre3, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()), vec![0, 1, 2]),
        Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })
    ));
    let pre_multi = run_kind_sel(
        &pre3,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 }, ..Default::default() }),
        vec![0, 1],
    )
    .unwrap();
    assert_eq!(pre_multi.tabs[0].column_headers, vec!["A", "B"]);

    let col_bin = col_sheet("cbin", &[("C0", &[1.0, 0.0, 1.0, 0.0]), ("C1", &[1.0, 1.0, 1.0, 1.0, 1.0, 0.0])]);
    let bin_k =
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::ExactBinomial, null_proportion: Some(0.5), ..Default::default() });
    assert!(matches!(run_kind_sel(&col_bin, bin_k.clone(), vec![0, 1]), Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })));
    assert_close(scalar_ds(&run_kind_sel(&col_bin, bin_k, vec![1]).unwrap(), "successes", None), 5.0, 1e-12, "ExactBinomial Col[1]");
    for bad_sel in [vec![0], vec![0, 1, 2]] {
        assert!(matches!(
            run_kind_sel(&c3, AnalysisKind::RocCurve(RocSpec::default()), bad_sel),
            Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })
        ));
    }
}
#[test]
fn audit_66_mv_label_and_categorical_role_isolation() {
    // 1. Default MV selections exclude Label & Categorical from Descriptive, Outliers, OneSample, Unpaired, Paired (#66).
    let ids = [101.0, 102.0, 103.0, 104.0, 105.0, 106.0].map(Cell::number);
    let grps = ["Ctrl", "Ctrl", "Ctrl", "Drug", "Drug", "Drug"].map(Cell::text);
    let scores = [10.0, 12.0, 11.0, 20.0, 22.0, 21.0].map(Cell::number);
    let mv = mv_cells_sheet("mv66", &[("SubjectID", Some(VariableRole::Label), &ids), ("Group", None, &grps), ("Score", None, &scores)]);

    assert_eq!(
        tab_by_id(&run_kind(&mv, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap(), "desc-summary").column_headers,
        vec!["Score"]
    );
    assert!(
        run_kind(&mv, AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha: 0.05, iterative: false }))
            .unwrap()
            .scalars
            .iter()
            .all(|s| s.data_set_index == Some(2))
    );
    let r1s = run_kind(
        &mv,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 16.0 }, ..Default::default() }),
    )
    .unwrap();
    assert_close(scalar_ds(&r1s, "t", None), 0.0, 1e-12, "1s targets Score");
    let runp = run_kind(&mv, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    assert_close(
        cell_num(row_cell(tab_by_id(&runp, "two-group"), "Difference between means (A - B)", 0)),
        -10.0,
        1e-12,
        "unpaired groups Score by Group",
    );

    let mv1 = mv_cells_sheet("mv1", &[("ID", Some(VariableRole::Label), &ids[..4]), ("Score", None, &scores[..4])]);
    assert!(matches!(
        run_kind(&mv1, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..Default::default() })),
        Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
    ));

    // 2. Ambiguous >= 2 Categorical factors rejected unless narrowed or explicit (FA-SEC05-03).
    let mv2c = mv_cells_sheet(
        "mv2c",
        &[
            ("Sex", Some(VariableRole::Categorical), &["F", "F", "M", "M"].map(Cell::text)),
            ("Arm", Some(VariableRole::Categorical), &["Ctrl", "Trt", "Ctrl", "Trt"].map(Cell::text)),
            ("Before", None, &[10.0, 11.0, 12.0, 13.0].map(Cell::number)),
            ("After", None, &[20.0, 22.0, 25.0, 27.0].map(Cell::number)),
        ],
    );
    for sel in [vec![], vec![0, 1, 2, 3]] {
        assert!(
            matches!(run_kind_sel(&mv2c, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()), sel), Err(StatsError::InvalidParameter { name: "mv_group_column", value }) if (value - 2.0).abs() < 1e-12)
        );
    }
    let exp_w = unpaired_t_test(&[10.0, 11.0, 12.0, 13.0], &[20.0, 22.0, 25.0, 27.0], true, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_close(
        scalar_ds(&run_kind_sel(&mv2c, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()), vec![2, 3]).unwrap(), "t", None),
        exp_w.t_statistic,
        1e-12,
        "wide [2,3]",
    );
    let exp_sex = unpaired_t_test(&[10.0, 11.0], &[12.0, 13.0], true, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_close(
        scalar_ds(
            &run_kind(
                &mv2c,
                AnalysisKind::TwoGroupComparison(TwoGroupSpec { mv_group_column: Some(0), mv_response_column: Some(2), ..Default::default() }),
            )
            .unwrap(),
            "t",
            None,
        ),
        exp_sex.t_statistic,
        1e-12,
        "explicit group+resp",
    );

    let mv_nr = mv_cells_sheet("mvnr", &[("Arm", Some(VariableRole::Categorical), &grps[..4]), ("ID", Some(VariableRole::Label), &ids[..4])]);
    assert!(matches!(
        run_kind(&mv_nr, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())),
        Err(StatsError::InvalidParameter { name: "mv_response_column", .. })
    ));

    // 3. Explicit selections including Label skip Label in OneSample, TwoGroup, MultipleRow, and ROC (FA-SEC05-03/11).
    let mv_lbl = mv_cells_sheet(
        "mvlbl",
        &[
            ("ID", Some(VariableRole::Label), &[1000.0, 1001.0, 1002.0, 1003.0].map(Cell::number)),
            ("A1", None, &[1.0, 2.0, 3.0, 4.0].map(Cell::number)),
            ("A2", None, &[1.5, 2.5, 3.5, 4.5].map(Cell::number)),
            ("B1", None, &[10.0, 11.0, 12.0, 13.0].map(Cell::number)),
            ("B2", None, &[10.5, 11.5, 12.5, 13.5].map(Cell::number)),
        ],
    );
    let os_k = AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 }, ..Default::default() });
    // Explicit MV selection including Label + two numeric columns skips Label and analyzes both A1 and A2.
    let os_multi_mv = run_kind_sel(&mv_lbl, os_k.clone(), vec![0, 1, 2]).unwrap();
    assert_eq!(tab_by_id(&os_multi_mv, "one-sample-t").column_headers, vec!["A1", "A2"]);
    assert!(matches!(run_kind_sel(&mv_lbl, os_k.clone(), vec![0]), Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })));
    assert_close(
        cell_num(row_cell(tab_by_id(&run_kind_sel(&mv_lbl, os_k, vec![0, 1]).unwrap(), "one-sample-t"), "Sample mean", 0)),
        2.5,
        1e-12,
        "1s skips Label",
    );
    assert_close(
        cell_num(row_cell(
            tab_by_id(
                &run_kind(
                    &mv_lbl,
                    AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                        method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 },
                        mv_response_column: Some(0),
                        ..Default::default()
                    }),
                )
                .unwrap(),
                "one-sample-t",
            ),
            "Sample mean",
            0,
        )),
        1001.5,
        1e-12,
        "explicit mv_response_column=0",
    );
    assert!(matches!(
        run_kind_sel(&mv_lbl, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()), vec![0, 1]),
        Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })
    ));
    assert!(matches!(
        run_kind_sel(&mv_lbl, AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default()), vec![0, 1, 2, 3]),
        Err(StatsError::InsufficientSampleSize { required: 4, actual: 3, .. })
    ));
    let mr5 = run_kind_sel(&mv_lbl, AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default()), vec![0, 1, 2, 3, 4]).unwrap();
    let cmp_tab = tab_by_id(&mr5, "multiple-row-comparisons");
    assert_close(cell_num(&cmp_tab.rows[0][0]), 1.25, 1e-12, "MR skips Label Row 0 Mean(A)");
    assert_close(cell_num(&cmp_tab.rows[0][1]), 10.25, 1e-12, "MR skips Label Row 0 Mean(B)");
    assert_close(
        scalar(&run_kind_sel(&mv_lbl, AnalysisKind::RocCurve(RocSpec::default()), vec![0, 1, 3]).unwrap(), "Area under ROC curve (AUC)"),
        1.0,
        1e-12,
        "ROC skips Label",
    );
    assert!(matches!(
        run_kind_sel(&mv_lbl, AnalysisKind::RocCurve(RocSpec::default()), vec![0, 1]),
        Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })
    ));
}
#[test]
fn audit_82_alpha_aware_pvalue_stars_across_all_families() {
    // 1. Direct p_cell_at_alpha boundary checks.
    for (p, fmt, alpha, want) in [
        (0.0369, PValueFormat::FourDecimal, 0.01, "ns"),
        (0.01, PValueFormat::FourDecimal, 0.01, "*"),
        (0.010_000_1, PValueFormat::FourDecimal, 0.01, "ns"),
        (0.002, PValueFormat::FourDecimal, 0.01, "**"),
        (0.05, PValueFormat::Apa, 0.05, "*"),
        (0.050_000_1, PValueFormat::Apa, 0.05, "ns"),
    ] {
        assert_eq!(cell_p_stars(&p_cell_at_alpha(p, fmt, alpha)).1, want);
    }

    // 2. Two-group, Descriptive one-sample, MultipleRow, PValueStack, Multiplicity tab, Contingency, PartsOfWhole, ROC.
    // Default show_significance_stars = false emits empty stars; opt-in show_significance_stars = true emits alpha-aware stars.
    let (a, b) = ([1.0, 2.0, 3.0, 4.0, 5.0], [3.5, 4.5, 5.5, 6.5, 7.5]);
    let sh_tg = col_sheet("tg82", &[("A", &a), ("B", &b)]);
    assert_eq!(
        cell_p_stars(row_cell(
            tab_by_id(&run_kind_conf(&sh_tg, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()), 95.0).unwrap(), "two-group"),
            "P value",
            0
        ))
        .1,
        ""
    );
    assert_eq!(
        cell_p_stars(row_cell(
            tab_by_id(&run_kind_conf_stars(&sh_tg, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()), 95.0).unwrap(), "two-group"),
            "P value",
            0
        ))
        .1,
        "*"
    );
    assert_p_stars_ns(
        row_cell(
            tab_by_id(&run_kind_conf_stars(&sh_tg, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()), 99.0).unwrap(), "two-group"),
            "P value",
            0,
        ),
        "TwoGroup 99%",
    );

    let sh_1s = col_sheet("1s82", &[("X", &a)]);
    let r_1s = run_kind_conf_stars(
        &sh_1s,
        AnalysisKind::DescriptiveStats(DescriptiveSpec { run_normality_battery: false, hypothetical_value: Some(1.0), ..Default::default() }),
        99.0,
    )
    .unwrap();
    assert_p_stars_ns(row_cell(tab_by_id(&r_1s, "one-sample"), "One-sample t P", 0), "Descriptive 1s 99%");

    let g_mr = grouped_sheet_fill("mr82", 2, 1, 5, |c, _, s| Some(if c == 0 { a[s] } else { b[s] }));
    let r_mr = run_kind_conf_stars(
        &g_mr,
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Bonferroni,
                threshold: 0.01,
                report_confidence_intervals: false,
                control_column: None,
                selected_pairs: None,
            },
            ..Default::default()
        }),
        95.0,
    )
    .unwrap();
    assert_eq!(cell_p_stars(row_cell(tab_by_id(&r_mr, "multiple-row-comparisons"), "Row 1", 5)).1, "*");
    assert_eq!(cell_p_stars(row_cell(tab_by_id(&r_mr, "multiple-row-comparisons"), "Row 1", 6)).1, "ns");

    let r_ps = run_kind_stars(
        &col_sheet("ps82", &[("P", &[0.03, 0.002, 0.50])]),
        AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::Bonferroni, threshold: 0.01, column: None }),
    )
    .unwrap();
    let t_ps = tab_by_id(&r_ps, "pvalue-stack-adjusted");
    assert_eq!((&t_ps.rows[0][5], cell_p_stars(&t_ps.rows[0][3]).1, cell_p_stars(&t_ps.rows[0][4]).1), (&ResultCell::Boolean(false), "ns", "ns"));
    assert_eq!((&t_ps.rows[1][5], cell_p_stars(&t_ps.rows[1][4]).1), (&ResultCell::Boolean(true), "*"));

    let details = compare_groups_with_procedure(
        &[group_input(0, "A", 6.0, 10.0, 1.5), group_input(1, "B", 6.0, 12.1, 1.5)],
        2.25,
        10.0,
        MultiplicityProcedure::None,
        0.01,
        false,
    )
    .unwrap();
    assert_eq!(cell_p_stars(&build_multiplicity_tab(&details, "MC", PValueFormat::FourDecimal, ConfidenceLevel::DEFAULT_95).rows[0][5]).1, "");
    assert_eq!(
        cell_p_stars(&build_multiplicity_tab_with_options(&details, "MC", PValueFormat::FourDecimal, ConfidenceLevel::PERCENT_99, true).rows[0][5]).1,
        "ns"
    );
    assert_eq!(
        cell_p_stars(&build_multiplicity_tab_with_options(&details, "MC", PValueFormat::FourDecimal, ConfidenceLevel::DEFAULT_95, true).rows[0][5]).1,
        "ns"
    );

    let r_ct = run_kind_conf(
        &contingency_sheet("ct82", &[&[11, 4], &[5, 10]]),
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::PearsonChiSquare { yates_continuity: false }, ..Default::default() }),
        99.0,
    )
    .unwrap();
    assert_p_stars_ns(&tab_by_id(&r_ct, "contingency-main").rows[0][2], "Contingency 99%");
    let r_pow = run_kind_conf(
        &parts_sheet("pow82", &[("A", 14.0), ("B", 4.0)]),
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::PearsonChiSquare { yates_continuity: false }, ..Default::default() }),
        99.0,
    )
    .unwrap();
    assert_p_stars_ns(&tab_by_id(&r_pow, "parts-gof").rows[0][2], "PoW 99%");
    let r_roc = run_kind_conf(
        &col_sheet("roc82", &[("C", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("D", &[3.0, 4.0, 5.0, 6.0, 7.5])]),
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() }),
        99.0,
    )
    .unwrap();
    assert_p_stars_ns(&tab_by_id(&r_roc, "roc-summary").rows[0][3], "ROC 99%");

    // 3. Passing-Bablok, Linear GLM, OneWay ANOVA, Correlation Matrix, Nested ANOVA, Survival log-rank at 99% (FA-SEC06-09).
    let xs20: Vec<f64> = (1..=20).map(f64::from).collect();
    let ys20: Vec<f64> = xs20.iter().map(|&x| 0.25 * x * x + 0.5 * x + 1.0).collect();
    let r_pb = run_kind_conf(
        &mv_num_sheet("pb99", &[("A", &xs20), ("B", &ys20)]),
        AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 }),
        99.0,
    )
    .unwrap();
    assert_p_stars_ns(&tab_by_id(&r_pb, "pb-summary").rows[5][0], "PB 99%");

    let sh_glm = mv_num_sheet("g99", &[("Y", &[1.0, 1.0, 3.1, 1.9, 3.8, 4.0]), ("X", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])]);
    let r_glm = run_kind_conf(
        &sh_glm,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![1],
            reference_levels: vec![],
            compute_vif: false,
            ..Default::default()
        }),
        99.0,
    )
    .unwrap();
    assert_p_stars_ns(&tab_by_id(&r_glm, "glm-linear-params").rows[1][3], "GLM param 99%");
    assert_p_stars_ns(&tab_by_id(&r_glm, "glm-linear-anova").rows[0][4], "GLM ANOVA 99%");
    assert_p_stars_ns(&tab_by_id(&r_glm, "glm-linear-type-iii").rows[0][4], "GLM T3 99%");
    let r_corr =
        run_kind_conf(&sh_glm, AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None }), 99.0).unwrap();
    assert_p_stars_ns(&tab_by_id(&r_corr, "corr-matrix-p").rows[0][1], "Corr P 99%");
    assert_p_stars_ns(&tab_by_id(&r_corr, "corr-matrix-fdr").rows[0][1], "Corr q 99%");

    let r_ow = run_kind_conf(
        &col_sheet("ow99", &[("G0", &[1.0, 1.2, 1.5, 1.8, 2.0, 2.1]), ("G1", &[1.7, 1.9, 2.2, 2.5, 2.7, 2.8])]),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() }),
        99.0,
    )
    .unwrap();
    assert_p_stars_ns(&tab_by_id(&r_ow, "anova-table").rows[0][4], "OneWay 99%");
    let r_nt = run_kind_conf(
        &nested_sheet(
            "nt99",
            &[("A", &[&[1.0, 1.1, 1.2], &[2.0, 2.1, 2.2], &[3.0, 3.1, 3.2]]), ("B", &[&[4.0, 4.1, 4.2], &[5.0, 5.1, 5.2], &[6.0, 6.1, 6.2]])],
        ),
        AnalysisKind::NestedComparison(NestedAnalysisSpec::default()),
        99.0,
    )
    .unwrap();
    assert_p_stars_ns(&tab_by_id(&r_nt, "nested-anova").rows[0][4], "Nested 99%");

    let s_sh = survival_sheet(
        "sv99",
        &[
            ("A", &[(2.0, true), (3.0, true), (4.0, true), (5.0, true), (9.0, true)]),
            ("B", &[(6.0, true), (8.0, true), (11.0, true), (12.0, true), (14.0, true)]),
        ],
    );
    let r_sv = run_kind_conf(
        &s_sh,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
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
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
        99.0,
    )
    .unwrap();
    assert_p_stars_ns(&tab_by_id(&r_sv, "curve-comparison").rows[0][2], "Survival 99%");
}
#[test]
fn audit_ignored_text_listwise_finite_and_diagnostics_only_contracts() {
    // 1. Excluded non-numeric text does NOT warn; unexcluded text warns across Column, Grouped, MV, ROC, MultipleRow, GLM, PB.
    let mut excl_txt = Cell::text("<0.5");
    excl_txt.excluded = true;
    let clean = col_sheet_cells(
        "cl",
        ColumnDesignHint::UnpairedReplicates,
        &[
            ("A", &[Cell::number(1.0), Cell::number(1.5), Cell::number(2.0), Cell::number(2.5), excl_txt]),
            ("B", &[Cell::number(2.0), Cell::number(2.5), Cell::number(3.0), Cell::number(3.5), Cell::number(4.0)]),
        ],
    );
    assert!(!has_ignored_text_warn(&run_kind(&clean, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()));

    let dirty = col_sheet_cells(
        "dc",
        ColumnDesignHint::UnpairedReplicates,
        &[
            ("A", &[Cell::number(1.0), Cell::number(1.5), Cell::text("<0.5"), Cell::number(2.5), Cell::number(3.0), Cell::empty()]),
            ("B", &[Cell::number(3.0), Cell::number(4.3), Cell::number(4.8), Cell::number(6.1), Cell::number(6.6), Cell::text("BDL")]),
            ("C", &[Cell::number(6.0), Cell::number(8.0), Cell::number(8.6), Cell::number(10.6), Cell::number(11.2), Cell::empty()]),
        ],
    );
    for kind in [
        AnalysisKind::DescriptiveStats(DescriptiveSpec::default()),
        AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha: 0.05, iterative: false }),
        AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 1.0 }),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..Default::default() }),
        AnalysisKind::BlandAltman(BlandAltmanSpec::default()),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })),
    ] {
        assert!(has_ignored_text_warn(&run_kind(&dirty, kind.clone()).unwrap()), "missing warn for {kind:?}");
    }
    let res_roc = run_kind_sel(&dirty, AnalysisKind::RocCurve(RocSpec::default()), vec![0, 1]).unwrap();
    assert!(has_ignored_text_warn(&res_roc));
    assert_all_sheet_numbers_finite(&res_roc, "ROC with ND");

    let mv_nd = mv_cells_sheet(
        "mvnd",
        &[
            (
                "Y",
                None,
                &[
                    Cell::number(2.0),
                    Cell::number(4.1),
                    Cell::number(6.0),
                    Cell::number(8.1),
                    Cell::number(10.0),
                    Cell::text("ND"),
                    Cell::number(14.0),
                ],
            ),
            (
                "X",
                None,
                &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0), Cell::number(5.0), Cell::number(6.0), Cell::empty()],
            ),
        ],
    );
    for kind in [
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![1],
            reference_levels: vec![],
            compute_vif: false,
            ..Default::default()
        }),
        AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 1, y_column: 0 }),
    ] {
        let r = run_kind(&mv_nd, kind).unwrap();
        assert!(has_ignored_text_warn(&r) && has_listwise_info(&r));
    }

    // 2. Listwise omission tracking on Friedman, Cox PH, MV KM, and REML non-deletion on RM one-way (R1-S02-13).
    let mut rm_tab = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 6).unwrap();
    for (r, vals) in [(0, [10.0, 12.0, 15.0]), (1, [11.0, 14.0, 17.0]), (3, [12.0, 15.0, 19.0])] {
        for c in 0..3 {
            rm_tab.data_sets[c].cells[r][0] = Cell::number(vals[c]);
        }
    }
    (rm_tab.data_sets[0].cells[2][0], rm_tab.data_sets[1].cells[2][0], rm_tab.data_sets[2].cells[2][0]) =
        (Cell::number(20.0), Cell::excluded_number(22.0), Cell::number(25.0));
    (rm_tab.data_sets[0].cells[4][0], rm_tab.data_sets[1].cells[4][0]) = (Cell::number(30.0), Cell::number(31.0));
    let rm_sh = DataSheet::new("rmlw", "RMLW", TableArchetype::Column(rm_tab)).unwrap();
    let rm_r = run_kind(&rm_sh, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })))
        .unwrap();
    assert!(!has_listwise_info(&rm_r) && rm_r.checklist.iter().any(|c| c.assumption == "Mixed-effects REML (repeated measures)"));
    let fr_r = run_kind(&rm_sh, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::Friedman))).unwrap();
    assert!(has_listwise_info(&fr_r) && fr_r.checklist.iter().any(|c| c.diagnostic_metric.as_deref() == Some("2 row(s) omitted; 3 retained")));

    let mv_s = mv_cells_sheet(
        "mvs-lw",
        &[
            (
                "T",
                None,
                &[
                    Cell::number(5.0),
                    Cell::number(8.0),
                    Cell::number(10.0),
                    Cell::number(12.0),
                    Cell::empty(),
                    Cell::number(15.0),
                    Cell::number(20.0),
                ],
            ),
            ("S", None, &[1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0].map(Cell::number)),
            ("G", Some(VariableRole::Categorical), &["A", "A", "B", "B", "A", "B", "A"].map(Cell::text)),
            (
                "X",
                None,
                &[Cell::number(1.2), Cell::number(0.9), Cell::empty(), Cell::number(2.1), Cell::number(1.8), Cell::number(2.5), Cell::number(0.7)],
            ),
        ],
    );
    let r_cox = run_kind(
        &mv_s,
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2, 3],
            reference_levels: vec![(2, "A".into())],
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
        }),
    )
    .unwrap();
    assert!(has_listwise_info(&r_cox) && r_cox.checklist.iter().any(|c| c.diagnostic_metric.as_deref() == Some("2 row(s) omitted; 5 retained")));
    let r_km = run_kind(
        &mv_s,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: Some(0),
            mv_status_column: Some(1),
            mv_group_column: Some(2),
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    )
    .unwrap();
    assert!(has_listwise_info(&r_km) && r_km.checklist.iter().any(|c| c.diagnostic_metric.as_deref() == Some("1 row(s) omitted; 6 retained")));

    // 3. Diagnostics-only checklist policy across all major analysis families (remediation_checklist).
    let skewed =
        col_sheet("sk", &[("Ctrl", &[1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.6, 50.0]), ("Treat", &[10.0, 10.2, 10.5, 10.8, 11.0, 11.2, 11.4, 250.0])]);
    let small = col_sheet("sm", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])]);
    let aov = col_sheet(
        "av",
        &[
            ("G1", &[1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 12.0]),
            ("G2", &[2.0, 5.0, 9.0, 14.0, 22.0, 35.0, 80.0]),
            ("G3", &[3.0, 3.2, 3.3, 3.5, 3.6, 3.9, 4.0]),
        ],
    );
    let ct_sp = contingency_sheet("csp", &[&[1, 2], &[3, 4]]);
    let mv_sep = mv_num_sheet("msep", &[("X", &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]), ("Y", &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0])]);
    let mv_pois = mv_num_sheet("mpoi", &[("X", &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]), ("Y", &[0.0, 1.0, 0.0, 12.0, 1.0, 25.0, 2.0, 40.0])]);
    let mv_cox = mv_num_sheet(
        "mcox",
        &[
            ("T", &[2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0]),
            ("S", &[1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0]),
            ("X", &[0.2, 0.4, 0.3, 0.8, 0.9, 0.5, 1.2, 1.4]),
        ],
    );
    let mv_cl = mv_num_sheet("mcl", &[("X", &[0.0, 1.0, 2.0, 3.0, 4.0]), ("Y", &[0.0, 1.0, 4.0, 9.0, 16.0])]);
    let roc_low = col_sheet("rl", &[("Ctrl", &[10.0, 11.0, 12.0, 13.0]), ("Case", &[1.0, 2.0, 3.0, 4.0])]);

    for (name, sh, kind) in [
        ("UnpairedT", &skewed, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() })),
        ("WelchT", &skewed, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() })),
        ("PairedT", &skewed, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..Default::default() })),
        (
            "OneSampleT",
            &skewed,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 }, ..Default::default() }),
        ),
        ("PairedSign", &skewed, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedSignTest, ..Default::default() })),
        ("SmallT", &small, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())),
        ("Descriptive", &skewed, AnalysisKind::DescriptiveStats(DescriptiveSpec::default())),
        ("Outliers", &skewed, AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 1.0 })),
        ("OneWay", &aov, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova))),
        ("WelchAOV", &aov, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::BrownForsytheAndWelch))),
        ("RMAOV", &aov, AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false }))),
        ("Contingency", &ct_sp, AnalysisKind::Contingency(ContingencySpec::default())),
        (
            "Logistic",
            &mv_sep,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 1,
                predictor_columns: vec![0],
                reference_levels: vec![],
                compute_vif: false,
                ..Default::default()
            }),
        ),
        (
            "Poisson",
            &mv_pois,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 1,
                predictor_columns: vec![0],
                reference_levels: vec![],
                compute_vif: false,
                ..Default::default()
            }),
        ),
        (
            "CoxPH",
            &mv_cox,
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column: 0,
                status_column: 1,
                predictor_columns: vec![2],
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
                status_codes: None,
            }),
        ),
        (
            "Clustering",
            &mv_cl,
            AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                k_means_k: Some(2),
                distance: ClusterDistance::Euclidean,
                linkage: ClusterLinkage::Ward,
                k_sweep_max: Some(3),
                consensus_optimal_k: false,
                kmeans_algorithm: Default::default(),
                cluster_direction: Default::default(),
                cut_height: None,
                emit_anova_tab: false,
            }),
        ),
        ("ROCLow", &roc_low, AnalysisKind::RocCurve(RocSpec::default())),
    ] {
        let res = run_kind(sh, kind).unwrap();
        assert_diagnostics_only(&res, name);
        assert_all_sheet_numbers_finite(&res, name);
    }
}

#[test]
fn opt_in_significance_gating_and_non_dichotomous_checklist_prose() {
    // 1. Levene: default omits "Significantly different variances..." row and stars; opt-in includes both.
    let sh_lev = col_sheet("lev-gate", &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("B", &[1.0, 10.0, 20.0, 30.0, 40.0])]);
    let lev_kind = AnalysisKind::LeveneTest(LeveneTestSpec::default());
    let lev_default = run_kind(&sh_lev, lev_kind.clone()).unwrap();
    let lev_tab_def = tab_by_id(&lev_default, "levene-summary");
    assert!(!lev_tab_def.row_labels.iter().any(|l| l.starts_with("Significantly different variances")));
    assert_eq!(cell_p_stars(row_cell(lev_tab_def, "P value", 0)).1, "");
    let lev_stars = run_kind_stars(&sh_lev, lev_kind).unwrap();
    let lev_tab_st = tab_by_id(&lev_stars, "levene-summary");
    assert!(lev_tab_st.row_labels.iter().any(|l| l.starts_with("Significantly different variances")));
    assert!(!cell_p_stars(row_cell(lev_tab_st, "P value", 0)).1.is_empty());

    // 2. One-way ANOVA multiplicity table: default omits "Significant" column and stars; opt-in includes both.
    let sh_ow = col_sheet("ow-gate", &[("A", &[1.0, 2.0, 3.0, 4.0]), ("B", &[6.0, 7.0, 8.0, 9.0]), ("C", &[12.0, 13.0, 14.0, 15.0])]);
    let ow_kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..MultiplicitySpec::default() },
        ..Default::default()
    });
    let ow_default = run_kind(&sh_ow, ow_kind.clone()).unwrap();
    let ow_mc_def = tab_by_id(&ow_default, "multiple-comparisons");
    assert!(!ow_mc_def.column_headers.iter().any(|h| h == "Significant"));
    assert_eq!(ow_mc_def.column_headers.len(), 7);
    assert_eq!(cell_p_stars(&ow_mc_def.rows[0][4]).1, "");
    assert_eq!(cell_p_stars(&ow_mc_def.rows[0][5]).1, "");
    assert_diagnostics_only(&ow_default, "OneWayGate");
    for item in &ow_default.checklist {
        assert!(!item.explanation.to_ascii_lowercase().contains("satisfied"), "dichotomous prose in {:?}", item.explanation);
    }
    let ow_stars = run_kind_stars(&sh_ow, ow_kind).unwrap();
    let ow_mc_st = tab_by_id(&ow_stars, "multiple-comparisons");
    assert_eq!(ow_mc_st.column_headers.last().map(String::as_str), Some("Significant"));
    assert_eq!(ow_mc_st.column_headers.len(), 8);
    assert!(!cell_p_stars(&ow_mc_st.rows[0][5]).1.is_empty());

    // 3. Survival KM pairwise table: default omits "Significant" column; opt-in includes it.
    let sh_km = survival_sheet(
        "km-gate",
        &[
            ("A", &[(1.0, true), (2.0, true), (3.0, true), (4.0, true), (5.0, true)]),
            ("B", &[(6.0, true), (7.0, true), (8.0, true), (9.0, true), (10.0, true)]),
            ("C", &[(11.0, true), (12.0, true), (13.0, true), (14.0, true), (15.0, true)]),
        ],
    );
    let km_kind = AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        ratio_median_ci: false,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..MultiplicitySpec::default() },
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
        mv_time_column: None,
        mv_status_column: None,
        mv_status_columns: Vec::new(),
        mv_group_column: None,
        mv_group_columns: Vec::new(),
        asymmetrical_greenwood_ci: false,
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
        status_codes: None,
    });
    let km_def = run_kind(&sh_km, km_kind.clone()).unwrap();
    let km_pw_def = tab_by_id(&km_def, "survival-pairwise");
    assert!(!km_pw_def.column_headers.iter().any(|h| h == "Significant"));
    assert_eq!(km_pw_def.column_headers.len(), 9);
    assert_eq!(cell_p_stars(&km_pw_def.rows[0][1]).1, "");
    let km_st = run_kind_stars(&sh_km, km_kind).unwrap();
    let km_pw_st = tab_by_id(&km_st, "survival-pairwise");
    assert_eq!(km_pw_st.column_headers.last().map(String::as_str), Some("Significant"));
    assert_eq!(km_pw_st.column_headers.len(), 10);

    // 4. Threshold-screening analyses (PValueStack and MultipleRowTTests) keep their discovery/Significant columns by default.
    let ps_def = run_kind(
        &col_sheet("ps-gate", &[("P", &[0.001, 0.50])]),
        AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::Bonferroni, threshold: 0.05, column: None }),
    )
    .unwrap();
    assert!(tab_by_id(&ps_def, "pvalue-stack-summary").row_labels.iter().any(|l| l.contains("Discoveries")));
    assert_eq!(cell_p_stars(&tab_by_id(&ps_def, "pvalue-stack-adjusted").rows[0][4]).1, "");

    let g_mr = grouped_sheet_fill("mr-gate", 2, 1, 5, |c, _, s| Some(if c == 0 { (s + 1) as f64 } else { (s + 4) as f64 }));
    let mr_def = run_kind(&g_mr, AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())).unwrap();
    assert!(tab_by_id(&mr_def, "multiple-row-comparisons").column_headers.iter().any(|h| h == "Significant"));

    // 5. Cox PH Schoenfeld checklist respects spec.confidence_level.alpha() and uses non-dichotomous diagnostic prose.
    // Crossing-hazard cohort (X=1 has early events + long-term survivors; X=0 has steady mid-range events)
    // produces a Schoenfeld P value between 0.01 and 0.05, so 99% CI (alpha=0.01) => Pass while 95% CI (alpha=0.05) => Warn.
    let cox_sh = mv_num_sheet(
        "cox-ph-alpha",
        &[
            ("Time", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 18.0, 20.0, 22.0, 24.0]),
            ("Status", &[1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            ("X", &[1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]),
        ],
    );
    let cox_kind = AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
        time_column: 0,
        status_column: 1,
        predictor_columns: vec![2],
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
        status_codes: None,
    });
    let cox_95 = run_kind_conf(&cox_sh, cox_kind.clone(), 95.0).unwrap();
    let p_schoen = scalar(&cox_95, "Global Schoenfeld P");
    assert!(p_schoen.is_finite() && p_schoen > 0.01 && p_schoen < 0.05, "expected Schoenfeld P in (0.01, 0.05), got {p_schoen}");
    let cox_99 = run_kind_conf(&cox_sh, cox_kind, 99.0).unwrap();
    let ph_info = cox_99.checklist.iter().find(|c| c.assumption.contains("Schoenfeld")).unwrap();
    let ph_warn = cox_95.checklist.iter().find(|c| c.assumption.contains("Schoenfeld")).unwrap();
    assert_eq!(ph_info.status, ChecklistStatus::Info);
    assert!(ph_info.explanation.starts_with("No violation detected by the global Schoenfeld test"));
    assert!(!ph_info.explanation.contains("satisfied"));
    assert_eq!(ph_warn.status, ChecklistStatus::Warn);
    assert!(ph_warn.explanation.contains("time-varying hazard ratios"));
    assert!(!ph_warn.explanation.contains("P < 0.05"));
}

#[test]
fn extreme_scale_regimes_two_group_t_tests_are_finite_and_scale_invariant() {
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats::column::mad_unscaled;
    use curvebook_stats::two_group::{mann_whitney_u, unpaired_t_test, welch_t_test};
    use curvebook_testkit::{EXTREME_SCALE_REGIMES, extreme_span_samples, scale_sample};

    let base_a = extreme_span_samples(1.0);
    let base_b = [1.0, 2.0, 3.0, 4.0, 5.0];
    let ref_t = unpaired_t_test(&base_a, &base_b, true, ConfidenceLevel::DEFAULT_95).expect("unit unpaired_t");
    let ref_w = welch_t_test(&base_a, &base_b, true, ConfidenceLevel::DEFAULT_95).expect("unit welch_t");
    let ref_mw = mann_whitney_u(&base_a, &base_b, true, ConfidenceLevel::DEFAULT_95).expect("unit mann_whitney_u");
    let ref_mad = mad_unscaled(&base_b).expect("unit mad_unscaled");

    for &scale in EXTREME_SCALE_REGIMES {
        let a = extreme_span_samples(scale);
        let b = scale_sample(&base_b, scale);

        // Robust scale and rank tests must succeed with finite, scale-consistent outputs
        // across every regime including subnormal (5e-324, 1e-315) and square-overflow (1e160).
        let mad = mad_unscaled(&b).expect("mad_unscaled at extreme scale");
        assert!(mad.is_finite() && mad > 0.0, "scale={scale:e}: mad={mad:e}");
        assert!(((mad / scale) - ref_mad).abs() < 1e-10, "scale={scale:e}: scaled mad={} vs ref {ref_mad}", mad / scale);

        let res_mw = mann_whitney_u(&a, &b, true, ConfidenceLevel::DEFAULT_95).expect("mann_whitney_u at extreme scale");
        assert!(res_mw.p_value.is_finite(), "scale={scale:e}: mw={res_mw:?}");
        assert!((res_mw.p_value - ref_mw.p_value).abs() < 1e-12, "scale={scale:e}: mw p={} vs ref {}", res_mw.p_value, ref_mw.p_value);

        // Parametric t-tests: never panic or emit NaN across any regime; exact scale invariance
        // holds in the non-overflowing variance range (1e-150..=1e150).
        let in_var_range = (1e-150..=1e150).contains(&scale);
        match unpaired_t_test(&a, &b, true, ConfidenceLevel::DEFAULT_95) {
            Ok(res_t) => {
                assert!(res_t.t_statistic.is_finite() && res_t.p_value.is_finite(), "scale={scale:e}: unpaired_t={res_t:?}");
                if in_var_range {
                    assert!(
                        (res_t.t_statistic - ref_t.t_statistic).abs() < 1e-10,
                        "scale={scale:e}: unpaired t={} vs ref {}",
                        res_t.t_statistic,
                        ref_t.t_statistic
                    );
                    assert!((res_t.p_value - ref_t.p_value).abs() < 1e-10, "scale={scale:e}: unpaired p={} vs ref {}", res_t.p_value, ref_t.p_value);
                }
            }
            Err(_) if !in_var_range => {}
            Err(err) => panic!("scale={scale:e}: unexpected unpaired_t error: {err:?}"),
        }

        match welch_t_test(&a, &b, true, ConfidenceLevel::DEFAULT_95) {
            Ok(res_w) => {
                assert!(res_w.t_statistic.is_finite() && res_w.p_value.is_finite(), "scale={scale:e}: welch_t={res_w:?}");
                if in_var_range {
                    assert!(
                        (res_w.t_statistic - ref_w.t_statistic).abs() < 1e-10,
                        "scale={scale:e}: welch t={} vs ref {}",
                        res_w.t_statistic,
                        ref_w.t_statistic
                    );
                }
            }
            Err(_) if !in_var_range => {}
            Err(err) => panic!("scale={scale:e}: unexpected welch_t error: {err:?}"),
        }
    }
}

#[test]
fn cb_877_cmh_count_rejects_two_pow_64() {
    use curvebook_doc::CmhSpec;
    let t = |s: &str| Cell::text(s);
    let sheet = mv_cells_sheet(
        "cmh-big",
        &[
            ("exp", Some(VariableRole::Categorical), &[t("a"), t("b")]),
            ("out", Some(VariableRole::Categorical), &[t("y"), t("n")]),
            ("str", Some(VariableRole::Categorical), &[t("s"), t("s")]),
            ("n", None, &[Cell::number((1_u128 << 64) as f64), Cell::number(1.0)]),
        ],
    );
    let spec = CmhSpec { exposure_column: Some(0), outcome_column: Some(1), stratum_column: Some(2), count_column: Some(3), ..CmhSpec::default() };
    let res = run_kind(&sheet, AnalysisKind::CochranMantelHaenszel(spec));
    assert!(matches!(res, Err(StatsError::InvalidParameter { name: "cmh_count", .. })), "{res:?}");
}

/// `CB-1103`: a "Count" column holding a near-integer (`3.0000000000000004`, the next `f64` above 3) is not a valid
/// frequency weight, so CMH must not auto-select it (and then reject it); rows are weighted 1 instead.
#[test]
fn cb_1103_cmh_auto_count_skips_column_the_strict_validator_rejects() {
    use curvebook_doc::CmhSpec;
    let t = |s: &str| Cell::text(s);
    let (exp, out, strata) = (
        [t("a"), t("a"), t("b"), t("b"), t("a"), t("a"), t("b"), t("b"), t("a"), t("b")],
        [t("y"), t("n"), t("y"), t("n"), t("y"), t("n"), t("y"), t("n"), t("y"), t("n")],
        [t("s1"), t("s1"), t("s1"), t("s1"), t("s2"), t("s2"), t("s2"), t("s2"), t("s1"), t("s2")],
    );
    let near_integer = f64::from_bits(3.0_f64.to_bits() + 1);
    assert!(near_integer.fract() != 0.0, "fixture must hold a non-integer count");
    let counts: Vec<Cell> = (0..10).map(|i| Cell::number(if i == 0 { near_integer } else { 2.0 })).collect();
    let with_count = mv_cells_sheet(
        "cmh-near-int",
        &[
            ("exp", Some(VariableRole::Categorical), &exp),
            ("out", Some(VariableRole::Categorical), &out),
            ("str", Some(VariableRole::Categorical), &strata),
            ("Count", None, &counts),
        ],
    );
    let without_count = mv_cells_sheet(
        "cmh-no-count",
        &[
            ("exp", Some(VariableRole::Categorical), &exp),
            ("out", Some(VariableRole::Categorical), &out),
            ("str", Some(VariableRole::Categorical), &strata),
        ],
    );
    let spec = CmhSpec { exposure_column: Some(0), outcome_column: Some(1), stratum_column: Some(2), count_column: None, ..CmhSpec::default() };
    let res = run_kind(&with_count, AnalysisKind::CochranMantelHaenszel(spec.clone())).expect("near-integer Count column must not be auto-selected");
    let unweighted = run_kind(&without_count, AnalysisKind::CochranMantelHaenszel(spec)).expect("unweighted CMH");
    let pairs = |r: &curvebook_doc::ResultSheet| r.scalars.iter().map(|s| (s.key.clone(), s.value.to_bits())).collect::<Vec<_>>();
    assert_eq!(pairs(&res), pairs(&unweighted));
}

#[test]
fn cb_879_duplicate_or_missing_selected_data_sets_are_rejected_by_ancova() {
    use curvebook_doc::AncovaSpec;
    let sheet = xy_multi_sheet("anc", &[1.0, 2.0, 3.0, 4.0], &[("a", &[1.0, 2.1, 2.9, 4.2]), ("b", &[2.0, 3.1, 3.9, 5.2])]);
    let dup = run_kind_sel(&sheet, AnalysisKind::Ancova(AncovaSpec::default()), vec![0, 0]);
    assert!(matches!(dup, Err(StatsError::InvalidParameter { name: "selected_data_sets", .. })), "{dup:?}");
    let missing = run_kind_sel(&sheet, AnalysisKind::Ancova(AncovaSpec::default()), vec![0, 999]);
    assert!(matches!(missing, Err(StatsError::MissingColumn { index: 999 })), "{missing:?}");
}

#[test]
fn cb_880_welch_family_is_scale_invariant() {
    use curvebook_stats::anova::unequal_variance_one_way_anova;
    use curvebook_stats::two_group::welch_t_test_with_alternative;
    let base = [group_input(0, "a", 8.0, 1.0, 0.5), group_input(1, "b", 9.0, 2.0, 1.5), group_input(2, "c", 7.0, 4.0, 2.5)];
    let reference = unequal_variance_one_way_anova(&base).unwrap();
    for scale in [1e-150_f64, 1e150] {
        let scaled: Vec<_> = base.iter().map(|g| group_input(g.index, &g.label, g.n, g.mean * scale, g.sd * scale)).collect();
        let r = unequal_variance_one_way_anova(&scaled).unwrap();
        assert_close(r.welch_w, reference.welch_w, 1e-9, "welch W");
        assert_close(r.welch_df2, reference.welch_df2, 1e-9, "welch df2");
        assert_close(r.brown_forsythe_f_star, reference.brown_forsythe_f_star, 1e-9, "BF F*");
        assert_close(r.brown_forsythe_df2, reference.brown_forsythe_df2, 1e-9, "BF df2");
    }

    let a = [1.0, 2.0, 3.5, 4.0, 6.0];
    let b = [2.0, 5.0, 7.5, 9.0, 12.0, 15.0];
    let conf = ConfidenceLevel::DEFAULT_95;
    let r0 = welch_t_test_with_alternative(&a, &b, curvebook_doc::analysis::AlternativeHypothesis::TwoSided, conf).unwrap();
    for scale in [1e-150_f64, 1e150] {
        let (sa, sb): (Vec<f64>, Vec<f64>) = (a.iter().map(|v| v * scale).collect(), b.iter().map(|v| v * scale).collect());
        let r = welch_t_test_with_alternative(&sa, &sb, curvebook_doc::analysis::AlternativeHypothesis::TwoSided, conf).unwrap();
        assert_close(r.t_statistic, r0.t_statistic, 1e-9, "welch t");
        assert_close(r.df, r0.df, 1e-9, "welch df");
    }
}

#[test]
fn cb_881_zero_se_roc_comparison_reports_infinite_z() {
    use curvebook_stats::roc::{compare_roc_delong_paired, compare_roc_unpaired, roc_curve_analysis};
    let conf = ConfidenceLevel::DEFAULT_95;
    let (lo, hi) = ([1.0, 2.0, 3.0], [4.0, 5.0, 6.0]);
    let perfect = roc_curve_analysis(&lo, &hi, RocCiMethod::DeLong, conf).unwrap();
    let inverted = roc_curve_analysis(&hi, &lo, RocCiMethod::DeLong, conf).unwrap();
    for cmp in [compare_roc_unpaired(&perfect, &inverted), compare_roc_delong_paired(&perfect, &inverted).unwrap()] {
        assert_eq!(cmp.se_diff, 0.0);
        assert_eq!(cmp.z_statistic, f64::INFINITY);
        assert_eq!(cmp.p_value, 0.0);
    }
    let same = compare_roc_unpaired(&perfect, &perfect);
    assert_eq!((same.z_statistic, same.p_value), (0.0, 1.0));
}

#[test]
fn cb_889_paired_extraction_rejects_wrong_archetype_and_nan_ci_is_empty() {
    use curvebook_doc::{AnalysisSpec, CiBound, SheetId};
    use curvebook_stats::common::{extract_paired_values_with_report, sanitize_result_sheet_floats};
    let sheet = xy_multi_sheet("xy", &[1.0, 2.0], &[("a", &[1.0, 2.0])]);
    assert!(matches!(extract_paired_values_with_report(&sheet, 0, 1), Err(StatsError::IncompatibleTable { .. })));

    let spec = AnalysisSpec::new(SheetId::new("r"), SheetId::new("xy"), AnalysisKind::DescriptiveStats(Default::default())).unwrap();
    let mut rs = curvebook_doc::ResultSheet::new(spec).unwrap();
    rs.tabs.push(curvebook_doc::ResultTab {
        id: String::from("t"),
        title: String::from("t"),
        kind: curvebook_doc::ResultTabKind::MultipleComparisons,
        column_headers: Vec::new(),
        row_labels: Vec::new(),
        rows: vec![vec![
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(f64::NAN), upper: CiBound::Finite(1.0) },
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(f64::INFINITY), upper: CiBound::Finite(1.0) },
        ]],
        footnotes: Vec::new(),
    });
    sanitize_result_sheet_floats(&mut rs).unwrap();
    assert_eq!(rs.tabs[0].rows[0][0], ResultCell::Empty);
    assert_eq!(rs.tabs[0].rows[0][1], ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(1.0) });
}

#[test]
fn non_rejecting_statistical_checklists_emit_info_not_pass() {
    let col_ds = col_sheet(
        "col-normal",
        &[
            ("A", &[10.1, 10.4, 9.8, 10.2, 9.9, 10.3, 10.0, 10.5]),
            ("B", &[12.0, 12.4, 11.8, 12.1, 11.9, 12.3, 12.2, 12.5]),
            ("C", &[14.1, 14.3, 13.9, 14.0, 14.2, 14.4, 13.8, 14.1]),
        ],
    );
    let xy_ds = xy_multi_sheet(
        "xy-pb",
        &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0],
        &[("MethodB", &[1.02, 1.98, 3.05, 3.96, 5.01, 6.03, 6.97, 8.04, 8.99, 10.02])],
    );
    let cont_ds = contingency_sheet("cont-ok", &[&[20_u64, 25], &[30, 35]]);

    let cases: [(&DataSheet, AnalysisKind); 7] = [
        (&col_ds, AnalysisKind::DescriptiveStats(Default::default())),
        (&col_ds, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() })),
        (&col_ds, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 10.0 }, ..Default::default() })),
        (
            &col_ds,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleRatioT { hypothetical: 10.0 }, ..Default::default() }),
        ),
        (&col_ds, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())),
        (&xy_ds, AnalysisKind::PassingBablok(Default::default())),
        (&cont_ds, AnalysisKind::Contingency(ContingencySpec::default())),
    ];

    for (ds, kind) in cases {
        let res = run_kind(ds, kind.clone()).unwrap();
        assert!(!res.checklist.is_empty(), "expected non-empty checklist for {kind:?}");
        assert!(
            res.checklist.iter().all(|item| item.status != ChecklistStatus::Pass),
            "newly calculated {kind:?} must never emit ChecklistStatus::Pass: {:?}",
            res.checklist
        );
        assert!(
            res.checklist.iter().any(|item| item.status == ChecklistStatus::Info),
            "expected at least one ChecklistStatus::Info item for {kind:?}: {:?}",
            res.checklist
        );
    }
}

#[test]
fn f59d_mv_two_group_honors_pinned_level_numbering_and_rejects_missing_or_extra_levels() {
    use curvebook_doc::{AnalysisSpec, LevelNumbering, LevelOrderKind, LevelOrderSpec, MultipleVariablesTable, SheetId, TableArchetype};

    let mut mv = MultipleVariablesTable::new(2, 6).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[0].level_order = LevelOrderSpec { order: LevelOrderKind::Alphabetical, reversed: false };
    mv.variables[1].title = String::from("Response");
    for (r, (g, y)) in [("Alpha", 10.0), ("Alpha", 11.0), ("Alpha", 12.0), ("Zeta", 20.0), ("Zeta", 21.0), ("Zeta", 22.0)].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(g);
        mv.variables[1].cells[r] = Cell::number(y);
    }
    let sheet = DataSheet::new(SheetId::new("mv-tg-pin"), "MV TG Pin", TableArchetype::MultipleVariables(mv.clone())).unwrap();
    let tg = TwoGroupSpec { method: TwoGroupMethod::UnpairedT, mv_group_column: Some(0), mv_response_column: Some(1), ..Default::default() };

    // Alphabetical order would place Alpha first (A - B = 11 - 21 = -10, t < 0). Pinning [Zeta, Alpha] flips to +10 (t > 0).
    let unpinned_spec = AnalysisSpec::new(SheetId::new("res-tg-u"), sheet.id.clone(), AnalysisKind::TwoGroupComparison(tg.clone())).unwrap();
    let unpinned_t =
        curvebook_stats::run_analysis(&sheet, &unpinned_spec).expect("unpinned MV two-group").lookup_scalar("t", None).expect("t scalar");
    assert!(unpinned_t < 0.0, "expected negative t for Alpha - Zeta, got {unpinned_t}");
    let mut spec = AnalysisSpec::new(SheetId::new("res-tg"), sheet.id.clone(), AnalysisKind::TwoGroupComparison(tg)).unwrap();
    spec.level_numbering = vec![LevelNumbering::single(0, vec![String::from("Zeta"), String::from("Alpha")])];
    let res = curvebook_stats::run_analysis(&sheet, &spec).expect("pinned MV two-group must succeed");
    assert_eq!(res.tabs[0].column_headers, vec![String::from("Zeta vs. Alpha")]);
    let pinned_t = res.lookup_scalar("t", None).expect("t scalar");
    assert_close(pinned_t, -unpinned_t, 1e-12, "pinned [Zeta, Alpha] t statistic");

    // Excluding all rows of pinned level `Zeta` returns `InvalidParameter { name: "mv_group_level", value: 0.0 }`.
    let mut mv_miss = mv.clone();
    for r in 3..6 {
        mv_miss.variables[0].cells[r].excluded = true;
    }
    let sh_miss = DataSheet::new(SheetId::new("mv-tg-miss"), "MV TG Miss", TableArchetype::MultipleVariables(mv_miss)).unwrap();
    let err_miss = curvebook_stats::run_analysis(&sh_miss, &spec).expect_err("missing pinned level must fail");
    assert!(matches!(err_miss, StatsError::InvalidParameter { name: "mv_group_level", value } if value == 0.0), "{err_miss:?}");

    // Excluding all RESPONSE cells for pinned level `Zeta` also fails with `mv_group_level`.
    let mut mv_resp_miss = mv.clone();
    for r in 3..6 {
        mv_resp_miss.variables[1].cells[r].excluded = true;
    }
    let sh_resp_miss = DataSheet::new(SheetId::new("mv-tg-rmiss"), "MV TG RMiss", TableArchetype::MultipleVariables(mv_resp_miss)).unwrap();
    let err_rmiss = curvebook_stats::run_analysis(&sh_resp_miss, &spec).expect_err("0 active response obs for pinned level must fail");
    assert!(matches!(err_rmiss, StatsError::InvalidParameter { name: "mv_group_level", value } if value == 0.0), "{err_rmiss:?}");

    // Adding a 3rd active group level alongside both pinned levels fails with `DimensionMismatch { expected: 2, actual: 3 }`.
    let mut mv_extra = mv;
    mv_extra.variables[0].cells[5] = Cell::text("Gamma");
    let sh_extra = DataSheet::new(SheetId::new("mv-tg-extra"), "MV TG Extra", TableArchetype::MultipleVariables(mv_extra)).unwrap();
    let err_extra = curvebook_stats::run_analysis(&sh_extra, &spec).expect_err("3rd active group must fail");
    assert!(matches!(err_extra, StatsError::DimensionMismatch { expected: 2, actual: 3 }), "{err_extra:?}");
}

#[test]
fn resolved_membership_incomplete_pairs_preserves_precedence_and_honest_identities() {
    use curvebook_doc::{
        AnalysisSpec, CountingUnit, MembershipIdentityState, MembershipResultState, ObservationAccountingKind, ProjectDocument, ResolvedMembership,
    };

    let ds = curvebook_testkit::paired_omission_column_sheet("paired-mem").unwrap();
    let spec = AnalysisSpec::new(
        "res-paired-mem",
        "paired-mem",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..TwoGroupSpec::default() }),
    )
    .unwrap();
    let res = curvebook_stats::run_analysis(&ds, &spec).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_result_sheet(res.clone()).unwrap();

    let mem = ResolvedMembership::resolve_for_result(&res, &doc);
    assert_eq!(mem.counting_unit, CountingUnit::CompletePairs);
    assert_eq!(mem.result_state, MembershipResultState::Current);
    assert_eq!(mem.identities, MembershipIdentityState::Unavailable);
    let acc = mem.accounting.expect("paired accounting");
    assert_eq!(acc.kind, ObservationAccountingKind::Paired);
    assert_eq!(acc.analyzed, 4);
    assert_eq!(acc.omitted_excluded, 1);
    assert_eq!(acc.omitted_non_numeric, 1);
    assert_eq!(acc.omitted_missing, 1);
    assert_eq!(acc.rows_omitted(), 3);
}

#[test]
fn model_specific_residuals_definitions_edge_cases_and_calibration_caveats() {
    use curvebook_doc::{ResidualKind, ResidualNormalityCalibration, ResidualScale};
    use curvebook_stats_core::residuals::{
        SUMMARY_ONLY_RESIDUALS_REASON, ZERO_RESIDUAL_VARIANCE_REASON, build_residual_normality_checklist, conditional_residuals, glm_residuals,
        marginal_residuals, paired_difference_residuals, pooled_group_residuals, rm_block_conditional_residuals, welch_group_standardized_residuals,
    };

    // 1. Pooled raw vs log-scale group residuals.
    let g1 = [2.0, 4.0, 6.0];
    let g2 = [10.0, 20.0, 30.0];
    let raw = pooled_group_residuals(&[&g1, &g2], false, "Student t");
    assert_eq!((raw.definition.kind, raw.definition.scale), (ResidualKind::PooledRaw, ResidualScale::Response));
    assert_close(raw.values.iter().sum::<f64>(), 0.0, 1e-12, "pooled raw sum == 0");
    let log_r = pooled_group_residuals(&[&g1, &g2], true, "Lognormal t");
    assert_eq!((log_r.definition.kind, log_r.definition.scale), (ResidualKind::PooledLog, ResidualScale::LogResponse));
    assert_close(log_r.values.iter().sum::<f64>(), 0.0, 1e-12, "pooled log sum == 0");

    // 2. Welch group-standardized residuals: unit variance per group & zero-SD omission.
    let w = welch_group_standardized_residuals(&[&g1, &g2], false, "Welch t");
    assert_eq!((w.definition.kind, w.definition.scale), (ResidualKind::GroupStandardized, ResidualScale::Standardized));
    assert_eq!(w.definition.calibration, ResidualNormalityCalibration::HeteroscedasticCaveat);
    let ss1: f64 = w.values[..3].iter().map(|v| v * v).sum();
    let ss2: f64 = w.values[3..].iter().map(|v| v * v).sum();
    assert_close(ss1 / 2.0, 1.0, 1e-12, "group 1 standardized var == 1");
    assert_close(ss2 / 2.0, 1.0, 1e-12, "group 2 standardized var == 1");
    let w_chk = build_residual_normality_checklist(&w, 0.05);
    assert_eq!(w_chk.status, ChecklistStatus::Info);
    assert!(w_chk.explanation.contains("distorts the null distribution of W"));

    let w_zero = welch_group_standardized_residuals(&[&[5.0, 5.0, 5.0], &g2], false, "Welch t");
    assert_eq!(w_zero.omitted_reason, Some(ZERO_RESIDUAL_VARIANCE_REASON));
    assert_eq!(build_residual_normality_checklist(&w_zero, 0.05).status, ChecklistStatus::Info);

    // 3. Paired centered differences & ratio paired log differences.
    let pd = paired_difference_residuals(&[1.0, 3.0, 5.0], false, "Paired t");
    assert_eq!(pd.definition.kind, ResidualKind::PairedCenteredDifference);
    assert_close(pd.values[0], -2.0, 1e-12, "paired centered diff");
    let pld = paired_difference_residuals(&[0.0, 1.0, 2.0], true, "Ratio paired t");
    assert_eq!(pld.definition.kind, ResidualKind::PairedCenteredLogDifference);
    assert_close(pld.values[1], 0.0, 1e-12, "paired log centered diff");

    // 4. Conditional vs marginal RM residuals.
    let blocks = vec![vec![1.0, 3.0, 5.0], vec![10.0, 12.0, 15.0], vec![20.0, 22.0, 26.0]];
    let rm_c = rm_block_conditional_residuals(&blocks, 3, "RM one-way ANOVA");
    assert_eq!(rm_c.definition.kind, ResidualKind::Conditional);
    assert_eq!(rm_c.definition.calibration, ResidualNormalityCalibration::DependentCaveat);
    assert_close(rm_c.values.iter().sum::<f64>(), 0.0, 1e-12, "RM conditional sum == 0");
    let rm_chk = build_residual_normality_checklist(&rm_c, 0.05);
    assert_eq!(rm_chk.status, ChecklistStatus::Info);
    assert!(rm_chk.explanation.contains("within-subject correlation"));
    let marg = marginal_residuals(vec![-9.0, 0.0, 11.0], "REML marginal");
    assert_eq!(marg.definition.kind, ResidualKind::Marginal);
    assert_ne!(conditional_residuals(vec![0.0], "RM").definition.kind, marg.definition.kind);

    // 5. GLM non-Gaussian residuals never run Shapiro-Wilk.
    let glm_r = glm_residuals(ResidualKind::GlmDeviance, vec![-0.5, 0.2, 1.1], "Logistic GLM");
    assert_eq!(glm_r.definition.calibration, ResidualNormalityCalibration::InapplicableNonGaussian);
    let g_chk = build_residual_normality_checklist(&glm_r, 0.05);
    assert_eq!((g_chk.status, g_chk.diagnostic_metric.as_deref()), (ChecklistStatus::Info, Some("Not applicable")));

    // 6. End-to-end ResultSheet residual_definition across two-group, ANOVA, ANCOVA, and GLM.
    let col2 = col_sheet("c2-r", &[("A", &[1.0, 2.0, 3.0, 4.0]), ("B", &[3.0, 5.0, 7.0, 9.0])]);
    let welch_rs = run_kind(&col2, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() })).unwrap();
    assert_eq!(welch_rs.residual_definition.unwrap().kind, ResidualKind::GroupStandardized);
    assert!(welch_rs.checklist.iter().any(|c| c.assumption == "Residual normality (Shapiro-Wilk)"
        && c.status == ChecklistStatus::Info
        && c.explanation.contains("distorts the null distribution of W")));
    let log_welch_rs =
        run_kind(&col2, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::LognormalWelchT, ..Default::default() })).unwrap();
    assert_eq!(log_welch_rs.residual_definition.unwrap().kind, ResidualKind::LogGroupStandardized);
    assert!(log_welch_rs.checklist.iter().any(|c| c.assumption == "Residual normality (Shapiro-Wilk)"
        && c.status == ChecklistStatus::Info
        && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("Log-scale group-standardized"))));
    let paired_rs =
        run_kind(&col2, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..Default::default() })).unwrap();
    assert_eq!(paired_rs.residual_definition.unwrap().kind, ResidualKind::PairedCenteredDifference);
    let paired_sw_count = paired_rs.checklist.iter().filter(|c| c.assumption.contains("Normality") || c.assumption.contains("Shapiro-Wilk")).count();
    assert_eq!(paired_sw_count, 1, "paired t-test must emit exactly one Shapiro-Wilk normality check: {:?}", paired_rs.checklist);
    assert!(paired_rs.checklist.iter().any(|c| c.assumption == "Residual normality (Shapiro-Wilk)" && c.status == ChecklistStatus::Info));
    let col3 = col_sheet("c3-r", &[("A", &[1.0, 2.0, 3.0, 4.0]), ("B", &[2.0, 3.0, 5.0, 6.0]), ("C", &[5.0, 6.0, 8.0, 9.0])]);
    let bf_rs =
        run_kind(&col3, AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::BrownForsytheAndWelch, ..Default::default() })).unwrap();
    assert_eq!(bf_rs.residual_definition.unwrap().kind, ResidualKind::GroupStandardized);
    assert!(bf_rs.checklist.iter().any(|c| c.assumption == "Residual normality (Shapiro-Wilk)"
        && c.status == ChecklistStatus::Info
        && c.explanation.contains("distorts the null distribution of W")));
    let sum_col = presum_col_sheet("sum-r", SubcolumnMode::MeanSdN, &[("A", &[&[10.0, 2.0, 5.0]]), ("B", &[&[12.0, 2.5, 5.0]])]);
    let sum_rs =
        run_kind(&sum_col, AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() })).unwrap();
    assert!(sum_rs.checklist.iter().any(|c| c.explanation == SUMMARY_ONLY_RESIDUALS_REASON && c.status == ChecklistStatus::Info));
    let mv_bin = mv_num_sheet("mv-b", &[("Y", &[0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]), ("X", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0])]);
    let log_rs = run_kind(
        &mv_bin,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Logistic,
            response_column: 0,
            predictor_columns: vec![1],
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(log_rs.residual_definition.as_ref().unwrap().kind, ResidualKind::GlmDeviance);
    assert!(log_rs.checklist.iter().any(|c| c.assumption == "Residual normality (Shapiro-Wilk)"
        && c.status == ChecklistStatus::Info
        && c.explanation.contains("not applicable")));

    // 7. Result-bound diagnostic coordinates across ANOVA & GLM (SC-A5.4, SC-A5.5).
    let ord_rs = run_kind(&col3, AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() })).unwrap();
    let ord_cc = ord_rs.diagnostic_coordinates().expect("one-way diagnostic coords");
    assert_eq!(ord_cc.result_sheet_id, ord_rs.id);
    assert_eq!(ord_cc.source_sheet_id.as_ref(), Some(&col3.id));
    assert_eq!(ord_cc.actual_vs_predicted_points().len(), 12);
    assert_eq!(ord_cc.homoscedasticity_points().len(), 12);
    assert_eq!(ord_cc.omitted_row_count, 0);
    let mv_lin = mv_num_sheet("mv-l", &[("Y", &[2.1, 3.9, 6.2, 7.8, 10.1, 12.0]), ("X", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])]);
    let lin_rs = run_kind(
        &mv_lin,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![1],
            ..Default::default()
        }),
    )
    .unwrap();
    let lin_cc = lin_rs.diagnostic_coordinates().expect("linear GLM diagnostic coords");
    assert_eq!(lin_cc.tab_id, "glm-linear-residuals");
    assert!(lin_cc.actual_vs_predicted_identity_line);
    assert_eq!(lin_cc.actual_vs_predicted_points().len(), 6);
    assert_eq!(lin_cc.homoscedasticity_points().len(), 6);
    let log_cc = log_rs.diagnostic_coordinates().expect("logistic GLM diagnostic coords");
    assert_eq!(log_cc.tab_id, "glm-logistic-predictions");
    assert_eq!(log_cc.actual_vs_predicted_points().len(), 8);
    assert!(log_cc.homoscedasticity_points().is_empty());
}
