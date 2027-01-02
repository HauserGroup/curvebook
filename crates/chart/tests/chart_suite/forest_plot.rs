//! Forest plots: pooled rows versus studies and covariates, ratio-scale titles, and linked X axes.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use curvebook_chart::compile_graph;
use curvebook_chart::scene::{ChartScene, ScenePrimitive};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, GroupedTable, ProjectDocument, ResultCell, SheetId,
    SubcolumnMode, TableArchetype,
};
use curvebook_stats::survival::run_survival_analysis;

use super::common::{TestResult, doc_with_sheets, graph_for, scene_texts as plain_texts};
use super::survival_diagnostics_and_multivariate::{build_cox_mv_sheet, cox_spec_two_predictors};

fn forest_table_doc(labels: &[&str]) -> TestResult<(ProjectDocument, GraphSheet)> {
    let mut grp = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, labels.len())?;
    grp.row_titles = labels.iter().map(|l| String::from(*l)).collect();
    for r in 0..labels.len() {
        let est = 1.5 + 0.1 * r as f64;
        grp.data_sets[0].cells[r] = vec![Cell::number(est), Cell::number(est - 0.5), Cell::number(est + 0.5)];
    }
    let ds = DataSheet::new(SheetId::new("d-meta"), "Meta", TableArchetype::Grouped(grp))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-meta"), &ds)?;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs.spec.forest_show_pooled_diamond = true;
    Ok((doc, gs))
}

/// Forest rows drawn as pooled summaries carry a bold row label.
fn bold_labels(scene: &ChartScene) -> Vec<String> {
    let bold = |t: &curvebook_chart::PositionedText| t.rich.spans.iter().any(|s| s.weight == curvebook_text::SpanWeight::Bold);
    scene.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { bold(t).then(|| t.rich.plain_text()) } else { None }).collect()
}

#[test]
fn forest_plot_never_pools_a_row_that_is_already_a_pooled_estimate() -> TestResult {
    for label in [
        "Pooled estimate",
        "Pooled effect",
        "Pooled RR",
        "Pooled odds ratio",
        "Random effects (pooled)",
        "Overall effect",
        "Summary estimate",
        "Total (95% CI)",
        "Pooled",
    ] {
        let (doc, gs) = forest_table_doc(&["A", "B", label])?;
        let scene = compile_graph(&gs, &doc)?;
        assert_eq!(bold_labels(&scene), [label], "only the table's own pooled row is a summary");
        assert!(!plain_texts(&scene).iter().any(|t| t.starts_with("Pooled (FE")), "{label}: studies pooled twice");
    }
    for study in ["Pooled cohort 2019", "Total Health Study", "Total effect", "Summary trial A"] {
        let (doc, gs) = forest_table_doc(&["A", "B", study])?;
        let scene = compile_graph(&gs, &doc)?;
        assert_eq!(bold_labels(&scene), ["Pooled (FE, 95% CIs assumed)"], "`{study}` is a study");
    }
    Ok(())
}

#[test]
fn forest_plot_draws_a_covariate_named_total_as_a_covariate() -> TestResult {
    let ds = build_cox_mv_sheet()?;
    let cox_spec = cox_spec_two_predictors();
    let an = AnalysisSpec::new(SheetId::new("res-cox"), ds.id.clone(), AnalysisKind::Survival(cox_spec.clone()))?;
    let mut res = run_survival_analysis(&ds, &an, &cox_spec)?;
    let mut tabs = res.tabs.to_vec();
    for tab in &mut tabs {
        if let Some(first) = tab.row_labels.first_mut() {
            *first = String::from("Total");
        }
    }
    res.tabs = tabs.into();
    let doc = doc_with_sheets(vec![ds.clone()], vec![res.clone()])?;
    let gs = graph_for("g-cox-total", &ds, res.id, GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot))?;
    let scene = compile_graph(&gs, &doc)?;
    assert!(plain_texts(&scene).iter().any(|t| t == "Total"));
    assert!(bold_labels(&scene).is_empty(), "{:?}", bold_labels(&scene));
    Ok(())
}

type ContrastRow<'a> = (&'a str, Option<f64>, Option<(f64, f64)>, Option<f64>, bool);

fn contrast_family_doc(
    method: curvebook_doc::MultiplicityMethod,
    est_header: &str,
    ci_header: Option<&str>,
    adj_header: &str,
    rows: Vec<ContrastRow<'_>>,
    is_fdr: bool,
) -> TestResult<(ProjectDocument, GraphSheet, SheetId)> {
    use curvebook_doc::{
        CiBound, ColumnDesignHint, ColumnTable, MultiplicitySpec, OneWayAnovaSpec, PairwiseComparisonRecord, ResultSheet, ResultStatus, ResultTab,
        ResultTabKind,
    };
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2)?;
    let ds = DataSheet::new(SheetId::new("ds-cf"), "CF", TableArchetype::Column(col))?;
    let mut spec = AnalysisSpec::new(
        SheetId::new("res-cf"),
        ds.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            multiplicity: MultiplicitySpec { method, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }),
    )?;
    spec.confidence_level = curvebook_math::ConfidenceLevel::DEFAULT_95;
    let res_id = spec.id.clone();
    let mut res = ResultSheet::new(spec)?;
    res.status = ResultStatus::UpToDate;
    let mut headers = vec![String::from(est_header), String::from(adj_header)];
    if let Some(ch) = ci_header {
        headers.push(String::from(ch));
    }
    headers.push(String::from("Significant"));
    let mut row_labels = Vec::with_capacity(rows.len());
    let mut tab_rows = Vec::with_capacity(rows.len());
    for (idx, (lbl, est, ci, p_val, sig)) in rows.into_iter().enumerate() {
        row_labels.push(String::from(lbl));
        let mut r = vec![
            est.map_or(ResultCell::Empty, |v| ResultCell::Number { value: v, prefix: None, units: None }),
            p_val.map_or(ResultCell::Empty, |p| ResultCell::PValue { raw: p, formatted: format!("{p:.4}"), stars: String::new() }),
        ];
        if ci_header.is_some() {
            r.push(match ci {
                Some((lo, hi)) => ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) },
                None => ResultCell::Empty,
            });
        }
        r.push(ResultCell::Boolean(sig));
        tab_rows.push(r);
        if let Some(p) = p_val {
            res.pairwise_comparisons.push(PairwiseComparisonRecord {
                group_a: 0,
                group_b: idx + 1,
                label_a: String::from("T"),
                label_b: format!("C{idx}"),
                estimate_diff: est,
                raw_p_or_q: p,
                is_fdr_q: is_fdr,
                significant: sig,
                ci_lower: None,
                ci_upper: None,
                ci_coverage: None,
                standard_error: None,
            });
        }
    }
    res.tabs.push(ResultTab {
        id: String::from("multiple-comparisons"),
        title: String::from("Multiple comparisons"),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: headers,
        row_labels,
        rows: tab_rows,
        footnotes: vec![String::from("One contrast unestimable due to insufficient data.")],
    });
    let doc = doc_with_sheets(vec![ds.clone()], vec![res])?;
    let mut gs = graph_for("g-cf", &ds, res_id.clone(), GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot))?;
    gs.spec.forest_show_pooled_diamond = true;
    Ok((doc, gs, res_id))
}

#[test]
fn contrast_family_forest_honors_coverage_null_unestimable_and_subset_filter() -> TestResult {
    use curvebook_doc::MultiplicityMethod;

    // 1. Simultaneous (Tukey) difference contrasts -> null 0, simultaneous CI, pooled diamond suppressed.
    let (doc_sim, gs_sim, res_sim) = contrast_family_doc(
        MultiplicityMethod::TukeyHsd,
        "Mean Diff.",
        Some("95% Simultaneous CI of Diff."),
        "Adjusted P",
        vec![
            ("B vs. A", Some(2.5), Some((0.8, 4.2)), Some(0.004), true),
            ("C vs. A", Some(-0.4), Some((-2.1, 1.3)), Some(0.72), false),
            ("D vs. A", None, None, None, false),
        ],
        false,
    )?;
    let sc_sim = compile_graph(&gs_sim, &doc_sim)?;
    let t_sim = plain_texts(&sc_sim);
    let (lo_sim, _) = sc_sim.resolved_x_domain.expect("x domain");
    assert!(lo_sim < 0.0, "difference contrast forest must include null 0: {lo_sim}");
    assert!(t_sim.iter().any(|t| t.contains("simultaneous CI")), "missing simultaneous label: {t_sim:?}");
    assert!(t_sim.iter().any(|t| t == "D vs. A"), "unestimable contrast row must be preserved: {t_sim:?}");
    assert!(t_sim.iter().any(|t| t.contains("unavailable")), "unestimable row must show reason: {t_sim:?}");
    assert!(sc_sim.warnings.iter().any(|w| w.code == "pooled_diamond_suppressed_for_contrasts"));

    // 2. Display filter (`forest_significant_only = true`) leaves ResultSheet adjustment set untouched
    //    and reports the exact same family identities/counts as R38.13 bracket subset disclosure.
    let mut gs_filt = gs_sim.clone();
    gs_filt.spec.forest_significant_only = true;
    let sc_filt = compile_graph(&gs_filt, &doc_sim)?;
    let t_filt = plain_texts(&sc_filt);
    assert!(t_filt.iter().any(|t| t == "B vs. A"));
    // Non-significant rows are dimmed instead of hidden (`R38.38`).
    assert!(t_filt.iter().any(|t| t == "C vs. A"), "non-significant row must remain visible (dimmed): {t_filt:?}");
    let dimmed_c = sc_filt.primitives.iter().any(|p| match p {
        ScenePrimitive::Text(t) if t.rich.plain_text() == "C vs. A" => t.color.a < 180,
        _ => false,
    });
    assert!(dimmed_c, "non-significant row C vs. A must be rendered dimmed");
    let mut doc_with_summary = doc_sim.clone();
    if let Some(res_mut) = doc_with_summary.result_sheets.iter_mut().find(|r| r.id == res_sim) {
        res_mut.tabs.push(curvebook_doc::ResultTab {
            id: String::from("multiple-row-summary"),
            title: String::from("Summary"),
            kind: curvebook_doc::ResultTabKind::MainSummary,
            column_headers: vec![String::from("Value")],
            row_labels: vec![String::from("Rows planned"), String::from("Rows estimable")],
            rows: vec![vec![ResultCell::Integer(3)], vec![ResultCell::Integer(2)]],
            footnotes: Vec::new(),
        });
    }
    let expected_disc =
        curvebook_chart::column_grouped::describe_comparison_family_disclosure(1, doc_with_summary.result_sheet(&res_sim), Some("significant only"));
    let disc_lbl = expected_disc.label.expect("subset label");
    assert_eq!(disc_lbl, "1 of 3 planned comparisons shown (2 estimable); significant only");
    assert!(t_filt.iter().any(|t| t.contains(&disc_lbl)), "expected `{disc_lbl}` in {t_filt:?}");
    assert!(sc_filt.warnings.iter().any(|w| w.code == "comparison_subset_shown"));
    assert_eq!(doc_sim.result_sheet(&res_sim).expect("res").pairwise_comparisons.len(), 2, "adjustment family must stay intact");

    // 3. Ratio contrasts (OR/HR) -> null line at 1 (log10 domain > 0).
    let (doc_rat, gs_rat, _) = contrast_family_doc(
        MultiplicityMethod::TukeyHsd,
        "Hazard Ratio",
        Some("95% Simultaneous CI of Ratio"),
        "Adjusted P",
        vec![("High vs. Low", Some(2.0), Some((1.2, 3.3)), Some(0.008), true), ("Mid vs. Low", Some(1.4), Some((0.9, 2.2)), Some(0.14), false)],
        false,
    )?;
    let sc_rat = compile_graph(&gs_rat, &doc_rat)?;
    let (lo_rat, hi_rat) = sc_rat.resolved_x_domain.expect("ratio x domain");
    assert!(lo_rat > 0.0 && lo_rat < 1.0 && hi_rat > 1.0, "ratio contrast forest must span null 1 on positive axis: ({lo_rat}, {hi_rat})");

    // 4. Marginal (Fisher's LSD) -> labeled marginal + SP8.6 advisory.
    let (doc_mar, gs_mar, _) = contrast_family_doc(
        MultiplicityMethod::FisherLsd,
        "Mean Diff.",
        Some("95% Marginal CI of Diff."),
        "Unadjusted P",
        vec![("B vs. A", Some(1.8), Some((0.3, 3.3)), Some(0.02), true)],
        false,
    )?;
    let sc_mar = compile_graph(&gs_mar, &doc_mar)?;
    assert!(plain_texts(&sc_mar).iter().any(|t| t.contains("marginal CI, unadjusted")));
    assert!(sc_mar.warnings.iter().any(|w| w.code == "marginal_ci_coverage"));

    // 5. Omitted (Holm-Bonferroni & BH FDR) -> point estimate only, adj. P / FDR q shown, CI omitted disclosed.
    for (method, adj_hdr, is_fdr, expected_tag) in [
        (MultiplicityMethod::HolmBonferroni, "Adjusted P", false, "adj. P"),
        (MultiplicityMethod::BenjaminiHochbergFdr, "FDR q value", true, "FDR q"),
    ] {
        let (doc_om, gs_om, _) = contrast_family_doc(
            method,
            "Mean Diff.",
            None,
            adj_hdr,
            vec![("B vs. A", Some(3.0), None, Some(0.012), true), ("C vs. A", Some(0.5), None, Some(0.41), false)],
            is_fdr,
        )?;
        let sc_om = compile_graph(&gs_om, &doc_om)?;
        let texts = plain_texts(&sc_om);
        assert!(sc_om.warnings.iter().any(|w| w.code == "contrast_ci_omitted"), "{method:?} must warn contrast_ci_omitted");
        assert!(
            texts.iter().any(|t| t.contains(expected_tag) && t.contains("CI omitted")),
            "{method:?} missing `{expected_tag}` / `CI omitted`: {texts:?}"
        );
    }
    Ok(())
}

#[test]
fn forest_axis_titled_log_ratio_stays_linear_around_zero() -> TestResult {
    for (title, ratio) in [
        ("Odds ratio", true),
        ("Hazard ratio (log scale)", true),
        ("Log-scale odds ratio", true),
        ("OR (log10 axis)", true),
        ("Log odds ratio", false),
        ("log(OR)", false),
        ("ln HR", false),
        ("Difference in log odds", false),
    ] {
        let (doc, mut gs) = forest_table_doc(&["A", "B"])?;
        gs.spec.x_axis.title = String::from(title);
        let scene = compile_graph(&gs, &doc)?;
        let (lo, _) = scene.resolved_x_domain.expect("x domain");
        // The no-effect line is always in view: 0 on a linear scale, 1 on a ratio scale.
        assert_eq!(lo > 0.0, ratio, "`{title}` domain starts at {lo}");
    }
    Ok(())
}

#[test]
fn linked_axis_follows_results_that_a_member_graph_looks_up_by_source() -> TestResult {
    use curvebook_doc::{AxisLinkGroup, AxisSlot};
    let ds = build_cox_mv_sheet()?;
    let cox_spec = cox_spec_two_predictors();
    let an = AnalysisSpec::new(SheetId::new("res-cox"), ds.id.clone(), AnalysisKind::Survival(cox_spec.clone()))?;
    let res = run_survival_analysis(&ds, &an, &cox_spec)?;
    let (other_doc, other) = forest_table_doc(&["A", "B"])?;
    let mut doc = doc_with_sheets(vec![ds.clone(), other_doc.data_sheets[0].clone()], vec![res])?;
    let member = graph_for("g-cox", &ds, ds.id.clone(), GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot))?;
    doc.add_graph_sheet(member.clone())?;
    doc.add_graph_sheet(other.clone())?;
    doc.axis_link_groups.push(AxisLinkGroup {
        id: String::from("link-x"),
        name: String::from("Linked X"),
        axis_slot: AxisSlot::X,
        members: vec![member.id, other.id.clone()],
        manual_limits: None,
    });
    let upper = |doc: &ProjectDocument| compile_graph(&other, doc).map(|s| s.resolved_x_domain.expect("x domain").1);
    let before = upper(&doc)?;

    // Recalculation widens one interval; the graph itself and its data table are unchanged.
    let widened = before * 100.0;
    let mut tabs = doc.result_sheets[0].tabs.to_vec();
    for cell in tabs.iter_mut().flat_map(|t| t.rows.iter_mut().flatten()) {
        if let ResultCell::ConfidenceInterval { upper, .. } = cell {
            *upper = curvebook_doc::CiBound::Finite(widened);
        }
    }
    doc.result_sheets[0].tabs = tabs.into();
    let after = upper(&doc)?;
    assert!(after >= widened, "linked X axis kept the old limits: before {before}, after {after}, interval reaches {widened}");
    Ok(())
}

#[test]
fn f24_unlinked_column_roc_and_forest_respect_remapped_series() -> TestResult {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, XyTable};

    // 1. Unlinked Column ROC with remapped series [1, 2] ignores inserted col 0.
    let mut col_roc = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    col_roc.data_sets[0].title = "Inserted".into();
    col_roc.data_sets[1].title = "Controls".into();
    col_roc.data_sets[2].title = "Cases".into();
    for r in 0..4 {
        col_roc.data_sets[0].cells[r][0] = Cell::number(100.0 + r as f64);
        col_roc.data_sets[1].cells[r][0] = Cell::number(1.0 + r as f64);
        col_roc.data_sets[2].cells[r][0] = Cell::number(10.0 + r as f64);
    }
    let ds_roc = DataSheet::new(SheetId::new("col-roc-f24"), "ColRoc", TableArchetype::Column(col_roc))?;
    let mut gs_roc = GraphSheet::new_uninitialized_for_data(SheetId::new("g-roc-f24"), &ds_roc)?;
    gs_roc.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve);
    gs_roc.spec.series.try_remove(0); // Remapped to [1, 2].
    let mut doc_roc = ProjectDocument::default();
    doc_roc.add_data_sheet(ds_roc)?;
    let sc_roc = compile_graph(&gs_roc, &doc_roc)?;
    let roc_texts = plain_texts(&sc_roc);
    assert!(roc_texts.iter().any(|t| t.contains("AUC = 1.000")), "remapped Column ROC [1, 2] must have AUC=1.000: {roc_texts:?}");

    // 2. Unlinked 3-column Column Forest with remapped series [1, 2, 3] ignores inserted col 0.
    let mut col_f = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 2)?;
    col_f.row_titles = vec!["StudyA".into(), "StudyB".into()];
    for (r, (est, lo, hi)) in [(1.5, 1.1, 1.9), (2.2, 1.7, 2.7)].into_iter().enumerate() {
        col_f.data_sets[0].cells[r][0] = Cell::number(99.0);
        col_f.data_sets[1].cells[r][0] = Cell::number(est);
        col_f.data_sets[2].cells[r][0] = Cell::number(lo);
        col_f.data_sets[3].cells[r][0] = Cell::number(hi);
    }
    let ds_cf = DataSheet::new(SheetId::new("col-f-f24"), "ColForest", TableArchetype::Column(col_f))?;
    let mut gs_cf = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cf-f24"), &ds_cf)?;
    gs_cf.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs_cf.spec.series.try_remove(0); // Remapped to [1, 2, 3].
    let mut doc_cf = ProjectDocument::default();
    doc_cf.add_data_sheet(ds_cf)?;
    let sc_cf = compile_graph(&gs_cf, &doc_cf)?;
    let (cf_lo, cf_hi) = sc_cf.resolved_x_domain.expect("col forest x domain");
    assert!(cf_lo < 1.5 && cf_hi < 10.0, "3-col Column Forest must read remapped [1, 2, 3], not col 0=99: ({cf_lo}, {cf_hi})");

    // 3. Unlinked Grouped and XY subcolumn Forest with remapped series [1] ignore inserted col 0.
    let mut grp_f = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 2, 2)?;
    grp_f.row_titles = vec!["S1".into(), "S2".into()];
    for r in 0..2 {
        grp_f.data_sets[0].cells[r] = vec![Cell::number(80.0), Cell::number(70.0), Cell::number(90.0)];
        grp_f.data_sets[1].cells[r] = vec![Cell::number(2.0), Cell::number(1.2), Cell::number(2.8)];
    }
    let ds_gf = DataSheet::new(SheetId::new("grp-f-f24"), "GrpForest", TableArchetype::Grouped(grp_f))?;
    let mut gs_gf = GraphSheet::new_uninitialized_for_data(SheetId::new("g-gf-f24"), &ds_gf)?;
    gs_gf.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs_gf.spec.series.try_remove(0); // Remapped to [1].
    let mut doc_gf = ProjectDocument::default();
    doc_gf.add_data_sheet(ds_gf)?;
    let sc_gf = compile_graph(&gs_gf, &doc_gf)?;
    let (_, gf_hi) = sc_gf.resolved_x_domain.expect("grouped forest x domain");
    assert!(gf_hi < 10.0, "Grouped subcolumn Forest must read remapped series [1], not col 0=80: hi={gf_hi}");

    let mut xy_f = XyTable::new(SubcolumnMode::UpperLowerLimits, 2, 2)?;
    xy_f.row_titles = vec!["S1".into(), "S2".into()];
    for r in 0..2 {
        xy_f.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy_f.data_sets[0].cells[r] = vec![Cell::number(80.0), Cell::number(70.0), Cell::number(90.0)];
        xy_f.data_sets[1].cells[r] = vec![Cell::number(2.0), Cell::number(1.2), Cell::number(2.8)];
    }
    let ds_xyf = DataSheet::new(SheetId::new("xy-f-f24"), "XyForest", TableArchetype::Xy(xy_f))?;
    let mut gs_xyf = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xyf-f24"), &ds_xyf)?;
    gs_xyf.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs_xyf.spec.series.try_remove(0); // Remapped to [1].
    let mut doc_xyf = ProjectDocument::default();
    doc_xyf.add_data_sheet(ds_xyf)?;
    let sc_xyf = compile_graph(&gs_xyf, &doc_xyf)?;
    let (_, xyf_hi) = sc_xyf.resolved_x_domain.expect("xy forest x domain");
    assert!(xyf_hi < 10.0, "XY subcolumn Forest must read remapped series [1], not col 0=80: hi={xyf_hi}");
    Ok(())
}

#[test]
fn contrast_forest_multi_family_concentration_est_col_dismiss_and_unadjusted() -> TestResult {
    use curvebook_doc::{CiBound, MultiplicityMethod, ResultCell, ResultTab, ResultTabKind};

    let (mut doc, mut gs, res_id) = contrast_family_doc(
        MultiplicityMethod::None,
        "Estimate A",
        Some("95% Marginal CI"),
        "Unadjusted P",
        vec![("B vs. A", Some(99.0), Some((90.0, 108.0)), Some(0.02), true)],
        false,
    )?;
    if let Some(res_mut) = doc.result_sheets.iter_mut().find(|r| r.id == res_id) {
        if let Some(tab0) = res_mut.tabs.first_mut() {
            tab0.id = String::from("fam-a");
            tab0.title = String::from("Factor A");
            // Ensure "Diff (B - A)" wins over "Estimate A" and "Concentration" stays linear.
            tab0.column_headers = vec![
                String::from("Estimate A"),
                String::from("Concentration"),
                String::from("Diff (B - A)"),
                String::from("95% Marginal CI"),
                String::from("Unadjusted P"),
            ];
            tab0.row_labels = vec![String::from("B vs. A")];
            tab0.rows = vec![vec![
                ResultCell::Number { value: 99.0, prefix: None, units: None },
                ResultCell::Number { value: 500.0, prefix: None, units: None },
                ResultCell::Number { value: -1.5, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(-3.0), upper: CiBound::Finite(0.0) },
                ResultCell::PValue { raw: 0.02, formatted: String::from("0.02"), stars: String::new() },
            ]];
        }
        // Add a second comparison family tab to verify multi-family notice + tab selector.
        res_mut.tabs.push(ResultTab {
            id: String::from("fam-b"),
            title: String::from("Factor B"),
            kind: ResultTabKind::MultipleComparisons,
            column_headers: vec![String::from("Diff (Y - X)"), String::from("95% Simultaneous CI"), String::from("Adjusted P")],
            row_labels: vec![String::from("Y vs. X")],
            rows: vec![vec![
                ResultCell::Number { value: 2.0, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.5), upper: CiBound::Finite(3.5) },
                ResultCell::PValue { raw: 0.01, formatted: String::from("0.01"), stars: String::new() },
            ]],
            footnotes: Vec::new(),
        });
    }
    gs.spec.dismissed_advisories.push(String::from("marginal_ci_coverage"));
    let sc = compile_graph(&gs, &doc)?;
    let texts = plain_texts(&sc);
    assert!(texts.iter().any(|t| t == "B vs. A"), "expected Factor A row: {texts:?}");
    let (lo, hi) = sc.resolved_x_domain.expect("x domain");
    assert!(lo < 0.0 && hi < 50.0, "Diff (B - A) must beat Estimate A and Concentration must stay linear: ({lo}, {hi})");
    assert!(!sc.warnings.iter().any(|w| w.code == "marginal_ci_coverage"), "dismissed advisory must stay suppressed");
    assert!(
        sc.warnings.iter().any(|w| w.code == "multiple_contrast_families" && w.message.contains("Factor B")),
        "expected multi-family disclosure naming Factor B: {:?}",
        sc.warnings
    );

    // Selecting second tab switches plotted family and discloses Factor A.
    gs.spec.forest_family_tab_id = Some(String::from("fam-b"));
    let sc_b = compile_graph(&gs, &doc)?;
    let texts_b = plain_texts(&sc_b);
    assert!(texts_b.iter().any(|t| t == "Y vs. X"), "expected Factor B row: {texts_b:?}");
    assert!(
        sc_b.warnings.iter().any(|w| w.code == "multiple_contrast_families" && w.message.contains("Factor A")),
        "expected disclosure naming Factor A: {:?}",
        sc_b.warnings
    );

    // Unadjusted omitted CI says "unadjusted P", never "adjusted P".
    if let Some(res_mut) = doc.result_sheets.iter_mut().find(|r| r.id == res_id)
        && let Some(tab0) = res_mut.tabs.iter_mut().find(|t| t.id == "fam-a")
    {
        tab0.column_headers = vec![String::from("Diff (B - A)"), String::from("Unadjusted P")];
        tab0.rows = vec![vec![
            ResultCell::Number { value: -1.5, prefix: None, units: None },
            ResultCell::PValue { raw: 0.02, formatted: String::from("0.02"), stars: String::new() },
        ]];
    }
    gs.spec.forest_family_tab_id = Some(String::from("fam-a"));
    gs.spec.x_axis.title.clear();
    let sc_u = compile_graph(&gs, &doc)?;
    let t_u = plain_texts(&sc_u);
    assert!(t_u.iter().any(|t| t.contains("unadjusted P")), "expected 'unadjusted P' in {t_u:?}");
    assert!(!t_u.iter().any(|t| t.contains("; adjusted P shown")), "must not say 'adjusted P shown' when unadjusted: {t_u:?}");
    Ok(())
}

#[test]
fn contrast_forest_prefers_adjusted_p_over_preceding_unadjusted_p_for_labels_and_emphasis() -> TestResult {
    use curvebook_doc::{CiBound, NonlinearFitSpec, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, XyTable};

    // Build a NonlinearRegression ResultSheet whose Parameter Contrasts tab places "Unadjusted P"
    // before "Adjusted P" (matching crates/fit/src/result/contrasts_tab.rs) and has no explicit
    // "Significant" column or MultiplicitySpec.
    let xy = XyTable::new(SubcolumnMode::Single, 3, 2)?;
    let ds = DataSheet::new(SheetId::new("ds-nl-holm"), "Curves", TableArchetype::Xy(xy))?;
    let nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    let mut spec = AnalysisSpec::new(SheetId::new("res-nl-holm"), ds.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl)))?;
    spec.confidence_level = curvebook_math::ConfidenceLevel::DEFAULT_95;
    let res_id = spec.id.clone();
    let mut res = ResultSheet::new(spec)?;
    res.status = ResultStatus::UpToDate;
    res.tabs.push(ResultTab {
        id: String::from("curve_parameter_contrasts"),
        title: String::from("Parameter Contrasts"),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec![
            String::from("Parameter"),
            String::from("Comparison (B - A)"),
            String::from("Diff (B - A)"),
            String::from("95% CI"),
            String::from("Unadjusted P"),
            String::from("Adjusted P"),
            String::from("CI Method"),
        ],
        row_labels: vec![String::from("LogEC50: B - A"), String::from("LogEC50: C - A"), String::from("LogEC50: C - B")],
        rows: vec![
            // Pair 1: both raw and Holm-adjusted P < 0.05 -> significant
            vec![
                ResultCell::Text(String::from("LogEC50")),
                ResultCell::Text(String::from("B - A")),
                ResultCell::Number { value: 0.85, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.30), upper: CiBound::Finite(1.40) },
                ResultCell::PValue { raw: 0.007284, formatted: String::from("0.0073"), stars: String::new() },
                ResultCell::PValue { raw: 0.021852, formatted: String::from("0.0219"), stars: String::new() },
                ResultCell::Text(String::from("Wald")),
            ],
            // Pair 2: raw P = 0.0279 < 0.05, but Holm-adjusted P = 0.0558 >= 0.05 -> NOT significant!
            vec![
                ResultCell::Text(String::from("LogEC50")),
                ResultCell::Text(String::from("C - A")),
                ResultCell::Number { value: 0.48, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.05), upper: CiBound::Finite(0.91) },
                ResultCell::PValue { raw: 0.027882, formatted: String::from("0.0279"), stars: String::new() },
                ResultCell::PValue { raw: 0.055763, formatted: String::from("0.0558"), stars: String::new() },
                ResultCell::Text(String::from("Wald")),
            ],
            // Pair 3: both raw and Holm-adjusted P >= 0.05 -> NOT significant
            vec![
                ResultCell::Text(String::from("LogEC50")),
                ResultCell::Text(String::from("C - B")),
                ResultCell::Number { value: -0.12, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(-0.55), upper: CiBound::Finite(0.31) },
                ResultCell::PValue { raw: 0.574103, formatted: String::from("0.5741"), stars: String::new() },
                ResultCell::PValue { raw: 0.574103, formatted: String::from("0.5741"), stars: String::new() },
                ResultCell::Text(String::from("Wald")),
            ],
        ],
        footnotes: Vec::new(),
    });

    let doc = doc_with_sheets(vec![ds.clone()], vec![res])?;
    let mut gs = graph_for("g-nl-holm", &ds, res_id.clone(), GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot))?;

    // 1. Default view: must label adj. P (never unadj. P) and display Holm-adjusted P values.
    let sc = compile_graph(&gs, &doc)?;
    let texts = plain_texts(&sc);
    assert!(texts.iter().any(|t| t.contains("adj. P = 0.02")), "expected adjusted P for B - A: {texts:?}");
    assert!(texts.iter().any(|t| t.contains("adj. P = 0.06")), "expected adjusted P for C - A: {texts:?}");
    assert!(texts.iter().any(|t| t.contains("adj. P = 0.57")), "expected adjusted P for C - B: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("unadj. P")), "Holm forest must not label adjusted P as unadj. P: {texts:?}");

    // 2. Emphasis filter (`forest_significant_only = true`): must use Adjusted P (0.0558 >= 0.05),
    //    so only B - A remains emphasized and C - A is dimmed.
    gs.spec.forest_significant_only = true;
    let sc_filt = compile_graph(&gs, &doc)?;
    let texts_filt = plain_texts(&sc_filt);
    let label_alpha = |target: &str| {
        sc_filt.primitives.iter().find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == target => Some(t.color.a),
            _ => None,
        })
    };
    assert!(label_alpha("LogEC50: B - A").is_some_and(|a| a >= 180), "B - A (adj. P = 0.0219) must remain emphasized");
    assert!(label_alpha("LogEC50: C - A").is_some_and(|a| a < 180), "C - A (raw P = 0.0279, adj. P = 0.0558) must be dimmed under Holm");
    assert!(label_alpha("LogEC50: C - B").is_some_and(|a| a < 180), "C - B (adj. P = 0.5741) must be dimmed");
    assert!(
        texts_filt.iter().any(|t| t.contains("1 of 3 comparisons shown; significant only")),
        "expected 1 of 3 disclosure under Holm adjustment: {texts_filt:?}"
    );

    // 3. Abbreviated "Unadj. P" before "Adj. P" also selects "Adj. P", and "Raw P" alone labels "unadj. P".
    let mut doc_abbrev = doc.clone();
    if let Some(tab) = doc_abbrev.result_sheets[0].tabs.first_mut() {
        tab.column_headers[4] = String::from("Unadj. P");
        tab.column_headers[5] = String::from("Adj. P");
    }
    gs.spec.forest_significant_only = false;
    let sc_abbrev = compile_graph(&gs, &doc_abbrev)?;
    let t_abbrev = plain_texts(&sc_abbrev);
    assert!(t_abbrev.iter().any(|t| t.contains("adj. P")), "expected adj. P for Unadj. P / Adj. P pair: {t_abbrev:?}");
    assert!(!t_abbrev.iter().any(|t| t.contains("unadj. P")), "must not pick Unadj. P over Adj. P: {t_abbrev:?}");

    let mut doc_raw_only = doc;
    if let Some(tab) = doc_raw_only.result_sheets[0].tabs.first_mut() {
        tab.column_headers = vec![String::from("Diff (B - A)"), String::from("95% CI"), String::from("Raw P")];
        tab.rows = vec![vec![
            ResultCell::Number { value: 0.48, prefix: None, units: None },
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.05), upper: CiBound::Finite(0.91) },
            ResultCell::PValue { raw: 0.027882, formatted: String::from("0.0279"), stars: String::new() },
        ]];
        tab.row_labels = vec![String::from("LogEC50: C - A")];
    }
    let sc_raw = compile_graph(&gs, &doc_raw_only)?;
    let t_raw = plain_texts(&sc_raw);
    assert!(t_raw.iter().any(|t| t.contains("unadj. P")), "Raw P without adjusted column must label unadj. P: {t_raw:?}");
    assert!(!t_raw.iter().any(|t| t.contains("adj. P") && !t.contains("unadj. P")), "Raw P must not be mislabeled adj. P: {t_raw:?}");
    Ok(())
}

/// X position of each vertical line that runs the height of the plot: the "no effect" line.
fn full_height_line_x(scene: &ChartScene) -> Vec<f64> {
    use curvebook_chart::scene::PathCmd;
    let plot = scene.plot_rect_pt;
    let mut xs = Vec::new();
    for p in &scene.primitives {
        let ScenePrimitive::Path { path, stroke: Some(_), .. } = p else { continue };
        if let [PathCmd::MoveTo(a), PathCmd::LineTo(b)] = path.commands.as_slice()
            && (a.x - b.x).abs() < 1e-9
            && (a.y - b.y).abs() > 0.9 * plot.height
            && a.x > plot.x + 1.0
            && a.x < plot.x + plot.width - 1.0
        {
            xs.push(a.x);
        }
    }
    xs
}

#[test]
fn a_ratio_forest_with_a_zero_estimate_keeps_its_no_effect_line_at_one() -> TestResult {
    let (mut doc, mut gs) = forest_table_doc(&["A", "B", "No events"])?;
    gs.spec.forest_show_pooled_diamond = false;
    gs.spec.x_axis.title = String::from("Odds ratio");
    let TableArchetype::Grouped(grp) = &mut doc.data_sheets[0].archetype else { panic!("grouped table") };
    grp.data_sets[0].cells[2] = [0.0, 0.0, 3.0].map(Cell::number).to_vec();
    let scene = compile_graph(&gs, &doc)?;
    let (lo, hi) = scene.resolved_x_domain.expect("x domain");
    let plot = scene.plot_rect_pt;
    let values: Vec<f64> = full_height_line_x(&scene).iter().map(|x| lo + (x - plot.x) / plot.width * (hi - lo)).collect();
    assert!(values.iter().any(|v| (v - 1.0).abs() < 0.01), "no line at 1: {values:?}");
    assert!(values.iter().all(|v| v.abs() > 0.01), "a ratio has no null value at 0: {values:?}");
    Ok(())
}

#[test]
fn a_lognormal_contrast_forest_names_its_scale_and_draws_ratios_when_asked() -> TestResult {
    use curvebook_doc::{CiBound, MultiplicityMethod};
    let ln2 = std::f64::consts::LN_2;
    let (mut doc, mut gs, _) = contrast_family_doc(
        MultiplicityMethod::TukeyHsd,
        "Log Mean Diff.",
        Some("95% Simultaneous CI of Diff."),
        "Adjusted P",
        vec![("B vs. A", Some(ln2), Some((0.1, 1.3)), Some(0.01), true), ("C vs. A", Some(-ln2), Some((-1.3, -0.1)), Some(0.02), true)],
        false,
    )?;
    let mut tabs = doc.result_sheets[0].tabs.to_vec();
    let tab = &mut tabs[0];
    tab.column_headers.extend([String::from("Geometric Mean Ratio (A / B)"), String::from("95% Simultaneous CI of Ratio")]);
    for (row, (ratio, lower, upper)) in tab.rows.iter_mut().zip([(2.0, 1.105, 3.669), (0.5, 0.2725, 0.905)]) {
        row.push(ResultCell::Number { value: ratio, prefix: None, units: None });
        row.push(ResultCell::ConfidenceInterval { lower: CiBound::Finite(lower), upper: CiBound::Finite(upper) });
    }
    doc.result_sheets[0].tabs = tabs.into();
    let scene = compile_graph(&gs, &doc)?;
    let texts = plain_texts(&scene);
    assert!(texts.iter().any(|t| t.starts_with("Difference of ln Means")), "the ln scale is not named: {texts:?}");
    assert!(scene.resolved_x_domain.expect("x domain").0 < 0.0);

    gs.spec.forest_ratio_scale = Some(true);
    let scene = compile_graph(&gs, &doc)?;
    let (lo, hi) = scene.resolved_x_domain.expect("x domain");
    assert!(lo > 0.0 && lo <= 0.2725 && hi >= 3.669, "the ratios must be drawn, not their logarithms: ({lo}, {hi})");
    Ok(())
}
