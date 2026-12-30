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
