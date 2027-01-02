use super::*;
use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, GraphSheet, SheetId};

#[test]
fn caption_filters_plotted_columns_omits_unit_unknown_with_axis_unit_and_handles_fisher_lsd() {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 5, 3).expect("col");
    for (i, name) in ["G1", "G2", "G3", "G4", "G5"].into_iter().enumerate() {
        col.data_sets[i].title = String::from(name);
        for r in 0..3 {
            col.data_sets[i].cells[r][0] = Cell::number((i + r + 1) as f64);
        }
    }
    let ds = DataSheet::new(SheetId::new("c5"), "FiveGroups", TableArchetype::Column(col)).expect("ds");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-c5"), &ds).expect("gs");
    gs.spec.y_axis.title = String::from("Concentration (nM)");
    gs.spec.series.retain(|s| s.data_set_index == 1 || s.data_set_index == 3);
    let scene = ChartScene::new("g-c5", "FiveGroups", 300.0, 200.0, None);
    let spec = FigureCaptionFacts::resolve(&gs, &scene, &doc);
    let text = spec.render_english();
    assert!(!text.contains("Y-axis units are not recorded"), "unit in axis title must suppress UnitUnknown: {text}");
    assert!(text.contains("G2 (n = 3)") && text.contains("G4 (n = 3)"), "must include plotted columns: {text}");
    assert!(!text.contains("G1") && !text.contains("G3") && !text.contains("G5"), "must omit unplotted columns: {text}");

    // CB-2122: summary rows report their recorded N, or say that it is not recorded.
    let counted = |mode: SubcolumnMode, rows: &[&[f64]]| {
        let cells: Vec<Vec<Cell>> = rows.iter().map(|r| r.iter().copied().map(Cell::number).collect()).collect();
        GroupSampleCount::from_rows(String::from("Ctrl"), mode, CountingUnit::Observations, cells.iter().map(|r| &r[..])).render_english()
    };
    assert_eq!(counted(SubcolumnMode::MeanSdN, &[&[10.0, 2.0, 12.0]]), "Ctrl (n = 12)");
    assert_eq!(counted(SubcolumnMode::MeanSemN, &[&[10.0, 2.0, 12.0], &[9.0, 2.0, 5.0]]), "Ctrl (n = 17)");
    assert_eq!(counted(SubcolumnMode::MeanSdN, &[&[10.0, 2.0, 12.0], &[9.0, 2.0]]), "Ctrl (2 summary entries, n not recorded)");
    assert_eq!(counted(SubcolumnMode::MeanSd, &[&[10.0, 2.0]]), "Ctrl (1 summary entry, n not recorded)");
    assert_eq!(counted(SubcolumnMode::RawReplicates(3), &[&[10.0, 2.0, 12.0]]), "Ctrl (n = 3)");

    // Excluded 0 omitted on log axis must not say "shown as separate marks".
    let rec_text = render_clause_english(&CaptionClause::OmissionReconciliation {
        total_recorded: 5,
        analyzed: 4,
        visible_active: 4,
        visible_excluded: 0,
        excluded_total: 1,
        excluded_hidden: 0,
        non_positive_on_log: 0,
        zero_on_log: 0,
        other_display_omitted: 0,
    });
    assert!(!rec_text.contains("shown as separate marks"), "must not falsely claim excluded point drawn: {rec_text}");
    assert!(rec_text.contains("1 omitted from display"), "{rec_text}");

    // Fisher LSD must not claim a multiplicity adjustment was executed.
    let lsd_text = render_clause_english(&CaptionClause::ExecutedAdjustment {
        method: multiplicity_method_label(MultiplicityMethod::FisherLsd).unwrap(),
        is_fdr: false,
        threshold: 0.05,
    });
    assert!(lsd_text.contains("no multiplicity correction applied"), "{lsd_text}");
    assert!(!lsd_text.contains("Multiplicity adjustment executed"), "{lsd_text}");
}

#[test]
fn survival_caption_reports_executed_multiplicity_and_effective_alpha() {
    use curvebook_doc::{AnalysisSpec, GraphKind, MultiplicitySpec, ResultStatus, SurvivalAnalysisSpec, SurvivalOtherValuePolicy, SurvivalTable};
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats::survival::run_survival_analysis;

    // F8 reproducer: 3 cohorts of 3 subjects each, requesting Tukey HSD on Kaplan-Meier.
    // The estimator executes Bonferroni and discloses the fallback; the caption must report Bonferroni.
    let mut surv = SurvivalTable::new(3, 3).expect("surv");
    for (c, name) in ["Cohort A", "Cohort B", "Cohort C"].into_iter().enumerate() {
        surv.cohorts[c].title = String::from(name);
    }
    for (r, t) in [2.0, 5.0, 8.0].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(1.0);
        surv.cohorts[1].cells[r][0] = Cell::number(if r == 2 { 0.0 } else { 1.0 });
        surv.cohorts[2].cells[r][0] = Cell::number(if r == 0 { 1.0 } else { 0.0 });
    }
    let ds = DataSheet::new(SheetId::new("surv-f8"), "SurvF8", TableArchetype::Survival(surv)).expect("ds");

    let make_km_spec = |mult: MultiplicitySpec| SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: mult,
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        treat_other_as: SurvivalOtherValuePolicy::Exclude,
        status_codes: None,
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    };

    // 1. Requested Tukey HSD -> executed Bonferroni (alpha = 0.05).
    let km_tukey = make_km_spec(MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, threshold: 0.05, ..MultiplicitySpec::default() });
    let an_tukey = AnalysisSpec::new("km-tukey", ds.id.clone(), AnalysisKind::Survival(km_tukey.clone())).expect("an");
    let res_tukey = run_survival_analysis(&ds, &an_tukey, &km_tukey).expect("km tukey");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add ds");
    doc.add_result_sheet(res_tukey).expect("add res");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f8"), &ds).expect("gs");
    gs.spec.kind = GraphKind::Survival;
    gs.spec.primary_source_sheet_id = SheetId::new("km-tukey");
    let scene = crate::compile_graph(&gs, &doc).expect("compile f8");
    let text = FigureCaptionFacts::resolve(&gs, &scene, &doc).render_english();
    assert!(text.contains("Multiplicity adjustment executed: Bonferroni (alpha = 0.05)."), "{text}");
    assert!(!text.contains("Tukey HSD"), "caption must never name unexecuted requested method: {text}");

    // 2. Targeted Tamhane T2 with 99% confidence -> executed Šídák (alpha = 0.01, not stale threshold 0.05).
    let km_t2 = make_km_spec(MultiplicitySpec {
        method: MultiplicityMethod::TamhaneT2,
        control_column: Some(0),
        threshold: 0.05,
        ..MultiplicitySpec::default()
    });
    let mut an_t2 = AnalysisSpec::new("km-t2", ds.id.clone(), AnalysisKind::Survival(km_t2.clone())).expect("an t2");
    an_t2.confidence_level = ConfidenceLevel::new(99.0).expect("99%");
    let res_t2 = run_survival_analysis(&ds, &an_t2, &km_t2).expect("km t2");
    let mut doc_t2 = ProjectDocument::default();
    doc_t2.add_data_sheet(ds.clone()).expect("add ds");
    doc_t2.add_result_sheet(res_t2).expect("add res");
    gs.spec.primary_source_sheet_id = SheetId::new("km-t2");
    let scene_t2 = crate::compile_graph(&gs, &doc_t2).expect("compile t2");
    let text_t2 = FigureCaptionFacts::resolve(&gs, &scene_t2, &doc_t2).render_english();
    assert!(text_t2.contains("Multiplicity adjustment executed: Šídák (alpha = 0.01)."), "{text_t2}");
    assert!(!text_t2.contains("Tamhane T2"), "caption must report executed Šídák: {text_t2}");

    // 3. Fisher LSD on Kaplan-Meier -> unadjusted (no Multiplicity adjustment executed claim).
    let km_lsd = make_km_spec(MultiplicitySpec { method: MultiplicityMethod::FisherLsd, threshold: 0.05, ..MultiplicitySpec::default() });
    let an_lsd = AnalysisSpec::new("km-lsd", ds.id.clone(), AnalysisKind::Survival(km_lsd.clone())).expect("an lsd");
    let res_lsd = run_survival_analysis(&ds, &an_lsd, &km_lsd).expect("km lsd");
    let mut doc_lsd = ProjectDocument::default();
    doc_lsd.add_data_sheet(ds.clone()).expect("add ds");
    doc_lsd.add_result_sheet(res_lsd).expect("add res");
    gs.spec.primary_source_sheet_id = SheetId::new("km-lsd");
    let scene_lsd = crate::compile_graph(&gs, &doc_lsd).expect("compile lsd");
    let text_lsd = FigureCaptionFacts::resolve(&gs, &scene_lsd, &doc_lsd).render_english();
    assert!(!text_lsd.contains("Multiplicity adjustment executed"), "Fisher LSD on KM is unadjusted: {text_lsd}");

    // 4. Sibling: FactorialAnova requesting Scheffé replaced with Šídák on 2-level simple effects.
    let mut fac_spec = curvebook_doc::FactorialAnovaSpec::default();
    fac_spec.multiplicity.method = MultiplicityMethod::Scheffe;
    let mut fac_res = ResultSheet::new(AnalysisSpec::new("fac-scheffe", "c5", AnalysisKind::FactorialAnova(fac_spec)).expect("fac")).expect("res");
    fac_res.status = ResultStatus::UpToDate;
    fac_res.tabs.push(curvebook_doc::ResultTab {
        id: String::from("mc-simple"),
        title: String::from("Simple Effects"),
        kind: curvebook_doc::ResultTabKind::MultipleComparisons,
        column_headers: vec![String::from("Adjusted P")],
        row_labels: vec![String::from("A vs B")],
        rows: vec![vec![curvebook_doc::ResultCell::Number { value: 0.02, prefix: None, units: None }]],
        footnotes: vec![String::from(
            "Scheffe correction was replaced with Sidak for 2-level simple effects (1 df per slice), adjusted across all 2 simple-effect comparisons.",
        )],
    });
    let mut clauses = Vec::new();
    append_executed_adjustment(&mut clauses, &fac_res);
    assert_eq!(
        clauses,
        vec![CaptionClause::ExecutedAdjustment { method: "Šídák", is_fdr: false, threshold: 0.05 }],
        "FactorialAnova caption must report Šídák when Scheffé was replaced"
    );

    // 5. Reviewer polish (#23): header-only "Sidak Adjusted P" fallback without footnotes.
    fac_res.tabs[0].footnotes.clear();
    fac_res.tabs[0].column_headers = vec![String::from("Sidak Adjusted P")];
    let mut header_clauses = Vec::new();
    append_executed_adjustment(&mut header_clauses, &fac_res);
    assert_eq!(
        header_clauses,
        vec![CaptionClause::ExecutedAdjustment { method: "Šídák", is_fdr: false, threshold: 0.05 }],
        "FactorialAnova caption must also detect Sidak Adjusted P header fallback"
    );

    // 6. F13: Do not emit ExecutedAdjustment when no multiplicity-adjusted family actually executed.
    // 6a. 2-cohort KM skips pairwise comparisons -> no ExecutedAdjustment.
    let mut surv2 = SurvivalTable::new(2, 3).expect("surv2");
    surv2.cohorts[0].title = String::from("Arm 1");
    surv2.cohorts[1].title = String::from("Arm 2");
    for (r, t) in [2.0, 5.0, 8.0].into_iter().enumerate() {
        surv2.times[r] = Cell::number(t);
        surv2.cohorts[0].cells[r][0] = Cell::number(1.0);
        surv2.cohorts[1].cells[r][0] = Cell::number(if r == 2 { 0.0 } else { 1.0 });
    }
    let ds2 = DataSheet::new(SheetId::new("surv-2c"), "Surv2C", TableArchetype::Survival(surv2)).expect("ds2");
    let km2 = make_km_spec(MultiplicitySpec { method: MultiplicityMethod::Bonferroni, threshold: 0.05, ..MultiplicitySpec::default() });
    let res_km2 = run_survival_analysis(&ds2, &AnalysisSpec::new("km-2c", ds2.id.clone(), AnalysisKind::Survival(km2.clone())).expect("an"), &km2)
        .expect("km2");
    let mut c_km2 = Vec::new();
    append_executed_adjustment(&mut c_km2, &res_km2);
    assert!(c_km2.is_empty(), "2-cohort KM ran no pairwise comparisons; must not claim ExecutedAdjustment: {c_km2:?}");

    // 6b. NestedComparison with two_group_t_test (no MultipleComparisons tab) -> no ExecutedAdjustment.
    let nested_spec = curvebook_doc::NestedAnalysisSpec {
        two_group_t_test: true,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
        ..curvebook_doc::NestedAnalysisSpec::default()
    };
    let mut nested_res = ResultSheet::new(AnalysisSpec::new("nest-2", "c5", AnalysisKind::NestedComparison(nested_spec)).expect("n")).expect("res");
    nested_res.status = ResultStatus::UpToDate;
    let mut c_nest = Vec::new();
    append_executed_adjustment(&mut c_nest, &nested_res);
    assert!(c_nest.is_empty(), "NestedComparison without MultipleComparisons tab must not claim ExecutedAdjustment: {c_nest:?}");

    // 6c. TwoGroupComparison without MultiplicityFamilySize >= 2 -> no ExecutedAdjustment.
    let mut tg_spec = curvebook_doc::TwoGroupSpec::default();
    tg_spec.multiplicity.method = MultiplicityMethod::HolmBonferroni;
    let mut tg_res = ResultSheet::new(AnalysisSpec::new("tg-1", "c5", AnalysisKind::TwoGroupComparison(tg_spec)).expect("tg")).expect("res");
    tg_res.status = ResultStatus::UpToDate;
    let mut c_tg = Vec::new();
    append_executed_adjustment(&mut c_tg, &tg_res);
    assert!(c_tg.is_empty(), "TwoGroupComparison without MultiplicityFamilySize >= 2 must not claim ExecutedAdjustment: {c_tg:?}");

    // 6d. LinearTrend is a single 1-df contrast, never a multiplicity adjustment.
    assert_eq!(multiplicity_method_label(MultiplicityMethod::LinearTrend), None);
    let mut ow_trend = curvebook_doc::OneWayAnovaSpec::default();
    ow_trend.multiplicity.method = MultiplicityMethod::LinearTrend;
    let mut trend_res = ResultSheet::new(AnalysisSpec::new("ow-trend", "c5", AnalysisKind::OneWayAnova(ow_trend)).expect("ow")).expect("res");
    trend_res.status = ResultStatus::UpToDate;
    trend_res.tabs.push(fac_res.tabs[0].clone());
    let mut c_trend = Vec::new();
    append_executed_adjustment(&mut c_trend, &trend_res);
    assert!(c_trend.is_empty(), "LinearTrend must never emit ExecutedAdjustment: {c_trend:?}");
}

#[test]
fn pre_summarized_caption_counts_central_tendency_entries_not_sd_or_n_subcolumns() {
    use curvebook_doc::{GroupedTable, SubcolumnMode, XyTable};

    // F10-caption + CB-2122: 2-series MeanSdN XY table with 1 row (Mean=10, SD=2, N=6)
    // must report the recorded N (n = 6), never n = 3 (the number of summary cells).
    let mut xy = XyTable::new(SubcolumnMode::MeanSdN, 2, 1).expect("xy");
    xy.data_sets[0].title = String::from("Series A");
    xy.data_sets[1].title = String::from("Series B");
    xy.x_cells[0][0] = Cell::number(1.0);
    for (col_idx, vals) in [(0, [10.0, 2.0, 6.0]), (1, [4.0, 1.0, 6.0])] {
        for (sub, v) in vals.into_iter().enumerate() {
            xy.data_sets[col_idx].cells[0][sub] = Cell::number(v);
        }
    }
    let ds_xy = DataSheet::new(SheetId::new("xy-sum"), "XySum", TableArchetype::Xy(xy)).expect("ds_xy");
    let mut doc_xy = ProjectDocument::default();
    doc_xy.add_data_sheet(ds_xy.clone()).expect("add ds_xy");
    let gs_xy = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy-sum"), &ds_xy).expect("gs_xy");
    let sc_xy = ChartScene::new("g-xy-sum", "XySum", 300.0, 200.0, None);
    let text_xy = FigureCaptionFacts::resolve(&gs_xy, &sc_xy, &doc_xy).render_english();
    assert!(text_xy.contains("Series A (n = 6), Series B (n = 6)."), "{text_xy}");

    // Without a recorded N subcolumn (MeanSd), report summary entry count rather than cell count.
    let mut xy_no_n = XyTable::new(SubcolumnMode::MeanSd, 2, 1).expect("xy_no_n");
    xy_no_n.data_sets[0].title = String::from("Series A");
    xy_no_n.data_sets[1].title = String::from("Series B");
    xy_no_n.x_cells[0][0] = Cell::number(1.0);
    for (col_idx, vals) in [(0, [10.0, 2.0]), (1, [4.0, 1.0])] {
        for (sub, v) in vals.into_iter().enumerate() {
            xy_no_n.data_sets[col_idx].cells[0][sub] = Cell::number(v);
        }
    }
    let ds_xy_no_n = DataSheet::new(SheetId::new("xy-sum-non"), "XySumNoN", TableArchetype::Xy(xy_no_n)).expect("ds_xy_no_n");
    doc_xy.add_data_sheet(ds_xy_no_n.clone()).expect("add ds_xy_no_n");
    let gs_xy_no_n = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy-sum-non"), &ds_xy_no_n).expect("gs_xy_no_n");
    let sc_xy_no_n = ChartScene::new("g-xy-sum-non", "XySumNoN", 300.0, 200.0, None);
    let text_xy_no_n = FigureCaptionFacts::resolve(&gs_xy_no_n, &sc_xy_no_n, &doc_xy).render_english();
    assert!(text_xy_no_n.contains("Series A (1 summary entry, n not recorded), Series B (1 summary entry, n not recorded)."), "{text_xy_no_n}");

    // Same invariant for GroupedTable with SubcolumnMode::MeanSdN (2 rows of N=5 -> n = 10, not n = 6).
    let mut grp = GroupedTable::new(SubcolumnMode::MeanSdN, 1, 2).expect("grp");
    grp.data_sets[0].title = String::from("Treated");
    for r in 0..2 {
        for (sub, v) in [10.0 + r as f64, 1.5, 5.0].into_iter().enumerate() {
            grp.data_sets[0].cells[r][sub] = Cell::number(v);
        }
    }
    let ds_grp = DataSheet::new(SheetId::new("grp-sum"), "GrpSum", TableArchetype::Grouped(grp)).expect("ds_grp");
    let mut doc_grp = ProjectDocument::default();
    doc_grp.add_data_sheet(ds_grp.clone()).expect("add ds_grp");
    let gs_grp = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp-sum"), &ds_grp).expect("gs_grp");
    let sc_grp = ChartScene::new("g-grp-sum", "GrpSum", 300.0, 200.0, None);
    let text_grp = FigureCaptionFacts::resolve(&gs_grp, &sc_grp, &doc_grp).render_english();
    assert!(text_grp.contains("Treated (n = 10)."), "{text_grp}");

    // GroupedTable with MeanSd (2 rows, no N) reports 2 summary entries with n not recorded.
    let mut grp_no_n = GroupedTable::new(SubcolumnMode::MeanSd, 1, 2).expect("grp_no_n");
    grp_no_n.data_sets[0].title = String::from("Treated");
    for r in 0..2 {
        for (sub, v) in [10.0 + r as f64, 1.5].into_iter().enumerate() {
            grp_no_n.data_sets[0].cells[r][sub] = Cell::number(v);
        }
    }
    let ds_grp_no_n = DataSheet::new(SheetId::new("grp-sum-non"), "GrpSumNoN", TableArchetype::Grouped(grp_no_n)).expect("ds_grp_no_n");
    doc_grp.add_data_sheet(ds_grp_no_n.clone()).expect("add ds_grp_no_n");
    let gs_grp_no_n = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp-sum-non"), &ds_grp_no_n).expect("gs_grp_no_n");
    let sc_grp_no_n = ChartScene::new("g-grp-sum-non", "GrpSumNoN", 300.0, 200.0, None);
    let text_grp_no_n = FigureCaptionFacts::resolve(&gs_grp_no_n, &sc_grp_no_n, &doc_grp).render_english();
    assert!(text_grp_no_n.contains("Treated (2 summary entries, n not recorded)."), "{text_grp_no_n}");
}
