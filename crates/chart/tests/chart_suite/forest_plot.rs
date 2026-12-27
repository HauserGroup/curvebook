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
