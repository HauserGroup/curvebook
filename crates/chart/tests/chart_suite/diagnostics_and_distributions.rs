//! Survival, forest, heatmap, Bland-Altman, GLM/ANOVA diagnostics, and theoretical distribution overlay tests.

use super::common::all_points_finite;
use super::common::scene_texts;
use crate::annotations_and_layout::{filled_marker_centers, simple_xy_doc};
use crate::common::assert_all_primitives_finite;
use crate::common::assert_scenes_bit_identical;
use crate::common::compile_guarded;
use crate::scales_axes::extract_y_tick_numbers;
use crate::xy_col::{TestRes, find_label_y, make_doc, solid_fill_path_count};
use curvebook_chart::ChartScene;
use curvebook_chart::PathCmd;
use curvebook_chart::PointPt;
use curvebook_chart::ScenePrimitive;
use curvebook_chart::compile_graph;
use curvebook_chart::preflight_check_scene;
use curvebook_doc::AnalysisKind;
use curvebook_doc::AnalysisSpec;
use curvebook_doc::AxisScale;
use curvebook_doc::AxisThreshold;
use curvebook_doc::BlandAltmanSpec;
use curvebook_doc::Cell;
use curvebook_doc::ClusterDistance;
use curvebook_doc::ClusterLinkage;
use curvebook_doc::ColorChannelMapping;
use curvebook_doc::ColumnDesignHint;
use curvebook_doc::ColumnTable;
use curvebook_doc::ContingencyTable;
use curvebook_doc::CovariateProfile;
use curvebook_doc::CoxTieMethod;
use curvebook_doc::CurveSamplePoint;
use curvebook_doc::DataSheet;
use curvebook_doc::DescriptiveSpec;
use curvebook_doc::DiagnosticPlotKind;
use curvebook_doc::DistributionTailShade;
use curvebook_doc::ErrorBarMetric;
use curvebook_doc::FactorialAnovaSpec;
use curvebook_doc::FittedCurveOverlay;
use curvebook_doc::GlmFamily;
use curvebook_doc::GlmSpec;
use curvebook_doc::GraphKind;
use curvebook_doc::GraphSheet;
use curvebook_doc::GraphSpec;
use curvebook_doc::GraphicalDataObject;
use curvebook_doc::GroupedArrangement;
use curvebook_doc::GroupedTable;
use curvebook_doc::HeatmapColumnLabelAngle;
use curvebook_doc::HeatmapColumnLabelMode;
use curvebook_doc::HeatmapLabelSpec;
use curvebook_doc::HeatmapRowLabelMode;
use curvebook_doc::MultipleVariablesTable;
use curvebook_doc::MultiplicitySpec;
use curvebook_doc::MultivariateGraphEncoding;
use curvebook_doc::MultivariatePlotMode;
use curvebook_doc::MultivariateSpec;
use curvebook_doc::NonlinearFitSpec;
use curvebook_doc::OneWayAnovaSpec;
use curvebook_doc::OneWayMethod;
use curvebook_doc::ProjectDocument;
use curvebook_doc::RegressionOverlaySpec;
use curvebook_doc::ResultCell;
use curvebook_doc::ResultScalarEntry;
use curvebook_doc::ResultSheet;
use curvebook_doc::ResultStatus;
use curvebook_doc::ResultTab;
use curvebook_doc::ResultTabKind;
use curvebook_doc::SeriesSpec;
use curvebook_doc::SheetId;
use curvebook_doc::SizeChannelMapping;
use curvebook_doc::SizePt;
use curvebook_doc::SubcolumnMode;
use curvebook_doc::SummaryMeasure;
use curvebook_doc::SurvivalAnalysisSpec;
use curvebook_doc::SurvivalDisplayMetric;
use curvebook_doc::SurvivalTable;
use curvebook_doc::TableArchetype;
use curvebook_doc::TheoreticalDistributionFamily;
use curvebook_doc::TheoreticalDistributionSpec;
use curvebook_doc::VariableColumn;
use curvebook_doc::VariableRole;
use curvebook_doc::XyTable;
use curvebook_fit::HookContext;
use curvebook_fit::execute_analysis as execute_fit_analysis;
use curvebook_math::ConfidenceLevel;
use curvebook_palette::LineDashStyle;
use curvebook_palette::PaletteId;
use curvebook_palette::Rgba8;
use curvebook_stats::anova::run_factorial_anova;
use curvebook_stats::anova::run_one_way_anova;
use curvebook_stats::column::run_descriptive_analysis;
use curvebook_stats::multivariate::run_multivariate_analysis;
use curvebook_stats::regression::run_glm_analysis;
use curvebook_stats::survival::run_survival_analysis;
use curvebook_stats::two_group::run_bland_altman_analysis;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn compile_checked_deterministic(graph: &GraphSheet, doc: &ProjectDocument, label: &str) -> TestResult<ChartScene> {
    let s1 = compile_graph(graph, doc)?;
    let s2 = compile_graph(graph, doc)?;
    assert_scenes_bit_identical(&s1, &s2);
    assert_all_primitives_finite(&s1);
    let preflight = preflight_check_scene(&s1);
    assert!(preflight.is_empty(), "{label}: preflight issues: {preflight:?}");
    Ok(s1)
}

fn diag_graph(id: &str, ds: &DataSheet, source_id: SheetId, kind: DiagnosticPlotKind) -> TestResult<GraphSheet> {
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(id), ds)?;
    gs.initialized = true;
    gs.spec.primary_source_sheet_id = source_id;
    gs.spec.kind = GraphKind::Diagnostic(kind);
    gs.spec.canvas_size_pt = SizePt::new(420.0, 280.0);
    gs.spec.x_axis.title = String::from("X");
    gs.spec.y_axis.title = String::from("Y");
    Ok(gs)
}

fn build_glm_mv_sheet() -> TestResult<DataSheet> {
    let mut mv = MultipleVariablesTable::new(5, 16)?;
    mv.variables[0].title = String::from("X1");
    mv.variables[1].title = String::from("X2");
    mv.variables[2].title = String::from("Y_lin");
    mv.variables[3].title = String::from("Y_pois");
    mv.variables[4].title = String::from("Y_bin");

    let rows = [
        (0.5_f64, 1.2_f64, 3.1_f64, 2.0_f64, 0.0_f64),
        (1.0, 0.8, 3.8, 3.0, 0.0),
        (1.5, 2.1, 5.7, 4.0, 0.0),
        (2.0, 1.5, 6.4, 5.0, 0.0),
        (2.5, 3.0, 8.2, 6.0, 1.0),
        (3.0, 2.2, 8.9, 8.0, 0.0),
        (3.5, 3.8, 11.1, 9.0, 1.0),
        (4.0, 2.9, 11.4, 11.0, 1.0),
        (4.5, 4.1, 13.5, 13.0, 0.0),
        (5.0, 3.6, 14.2, 16.0, 1.0),
        (5.5, 4.9, 16.4, 18.0, 1.0),
        (6.0, 4.2, 16.9, 21.0, 1.0),
        (6.5, 5.4, 18.8, 25.0, 1.0),
        (7.0, 4.8, 19.6, 28.0, 1.0),
        (7.5, 6.0, 21.7, 33.0, 1.0),
        (8.0, 5.5, 22.5, 38.0, 1.0),
    ];
    for (r, (x1, x2, yl, yp, yb)) in rows.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(x1);
        mv.variables[1].cells[r] = Cell::number(x2);
        mv.variables[2].cells[r] = Cell::number(yl);
        mv.variables[3].cells[r] = Cell::number(yp);
        mv.variables[4].cells[r] = Cell::number(yb);
    }
    Ok(DataSheet::new(SheetId::new("mv-glm"), "GLM Cohort", TableArchetype::MultipleVariables(mv))?)
}

fn build_cox_mv_sheet() -> TestResult<DataSheet> {
    let mut mv = MultipleVariablesTable::new(4, 14)?;
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[2].title = String::from("Age");
    mv.variables[3].title = String::from("Arm");
    mv.variables[3].lock_role(VariableRole::Categorical);

    let data = [
        (2.0_f64, 1.0_f64, 48.0_f64, "Ctrl"),
        (4.0, 1.0, 52.0, "Ctrl"),
        (6.0, 0.0, 55.0, "Ctrl"),
        (7.0, 1.0, 60.0, "Ctrl"),
        (9.0, 1.0, 64.0, "Ctrl"),
        (11.0, 1.0, 68.0, "Ctrl"),
        (14.0, 0.0, 71.0, "Ctrl"),
        (5.0, 1.0, 46.0, "Drug"),
        (8.0, 1.0, 51.0, "Drug"),
        (10.0, 0.0, 54.0, "Drug"),
        (13.0, 1.0, 59.0, "Drug"),
        (16.0, 1.0, 63.0, "Drug"),
        (19.0, 1.0, 67.0, "Drug"),
        (23.0, 0.0, 70.0, "Drug"),
    ];
    for (r, (t, st, age, arm)) in data.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(t);
        mv.variables[1].cells[r] = Cell::number(st);
        mv.variables[2].cells[r] = Cell::number(age);
        mv.variables[3].cells[r] = Cell::text(arm);
    }
    Ok(DataSheet::new(SheetId::new("mv-cox"), "Cox Trial", TableArchetype::MultipleVariables(mv))?)
}

#[test]
fn glm_homoscedasticity_actual_vs_predicted_residual_vs_row_and_param_corr_heatmap_compile() -> TestResult {
    let ds = build_glm_mv_sheet()?;
    for (tag, family, resp_col, expect_diag, expect_corr) in [
        ("lin", GlmFamily::Linear, 2_usize, "glm-linear-diagnostics", "glm-linear-correlation"),
        ("log", GlmFamily::Logistic, 4_usize, "glm-logistic-diagnostics", "glm-logistic-correlation"),
        ("pois", GlmFamily::Poisson, 3_usize, "glm-poisson-diagnostics", "glm-poisson-correlation"),
    ] {
        let glm_spec =
            GlmSpec { family, response_column: resp_col, predictor_columns: vec![0, 1], emit_influence_diagnostics: true, ..Default::default() };
        let an_spec = AnalysisSpec::new(SheetId::new(format!("res-{tag}")), ds.id.clone(), AnalysisKind::GeneralizedLinearModel(glm_spec.clone()))?;
        let res = run_glm_analysis(&ds, &an_spec, &glm_spec)?;
        assert!(res.tabs.iter().any(|t| t.id == expect_diag), "missing {expect_diag}");
        assert!(res.tabs.iter().any(|t| t.id == expect_corr), "missing {expect_corr}");

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone())?;
        doc.add_result_sheet(res.clone())?;

        // 1. HomoscedasticityPlot
        let g_homo = diag_graph(&format!("g-homo-{tag}"), &ds, res.id.clone(), DiagnosticPlotKind::HomoscedasticityPlot)?;
        let s_homo = compile_checked_deterministic(&g_homo, &doc, &format!("homo-{tag}"))?;
        assert!(s_homo.warnings.is_empty(), "homo-{tag} warnings: {:?}", s_homo.warnings);
        assert_eq!(s_homo.plotted_points.len(), 16, "homo-{tag} point count");
        let has_dashed = s_homo.primitives.iter().any(
            |p| matches!(p, ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if path.commands.len() == 2 && st.dash == LineDashStyle::Dashed),
        );
        assert!(has_dashed, "homo-{tag}: expected dashed reference line");

        // 2. ActualVsPredictedPlot
        let g_avp = diag_graph(&format!("g-avp-{tag}"), &ds, res.id.clone(), DiagnosticPlotKind::ActualVsPredictedPlot)?;
        let s_avp = compile_checked_deterministic(&g_avp, &doc, &format!("avp-{tag}"))?;
        assert!(s_avp.warnings.is_empty(), "avp-{tag} warnings: {:?}", s_avp.warnings);
        assert!(s_avp.plotted_points.len() >= 16, "avp-{tag} point count");
        let has_identity = s_avp.primitives.iter().any(
            |p| matches!(p, ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if path.commands.len() == 2 && st.dash == LineDashStyle::Dashed),
        );
        assert!(has_identity, "avp-{tag}: expected y=x identity reference line");
        if family == GlmFamily::Logistic {
            let texts = scene_texts(&s_avp);
            assert!(texts.iter().any(|t| t == "Calibration bins"), "logistic AvP should show calibration bins legend: {texts:?}");
            assert!(s_avp.plotted_points.len() > 16, "logistic AvP should include Hosmer-Lemeshow calibration bins");
        }

        // 3. ResidualVsRowPlot
        let g_rvr = diag_graph(&format!("g-rvr-{tag}"), &ds, res.id.clone(), DiagnosticPlotKind::ResidualVsRowPlot)?;
        let s_rvr = compile_checked_deterministic(&g_rvr, &doc, &format!("rvr-{tag}"))?;
        assert!(s_rvr.warnings.is_empty(), "rvr-{tag} warnings: {:?}", s_rvr.warnings);
        assert_eq!(s_rvr.plotted_points.len(), 16, "rvr-{tag} point count");
        let has_zero_line = s_rvr.primitives.iter().any(|p| {
            matches!(p, ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. }
                if st.dash == LineDashStyle::Dashed
                    && path.commands.len() == 2
                    && matches!((path.commands.first(), path.commands.get(1)), (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) if (a.y - b.y).abs() < 1e-6))
        });
        assert!(has_zero_line, "rvr-{tag}: expected horizontal y=0 dashed line");

        // 4. ParameterCorrelationHeatmap
        let g_corr = diag_graph(&format!("g-corr-{tag}"), &ds, res.id.clone(), DiagnosticPlotKind::ParameterCorrelationHeatmap)?;
        let s_corr = compile_checked_deterministic(&g_corr, &doc, &format!("corr-{tag}"))?;
        assert!(s_corr.warnings.is_empty(), "corr-{tag} warnings: {:?}", s_corr.warnings);
        let texts = scene_texts(&s_corr);
        assert!(texts.iter().any(|t| t == "1.00"), "corr-{tag}: expected diagonal 1.00 annotation in {texts:?}");
        assert!(texts.iter().any(|t| t == "r"), "corr-{tag}: expected colorbar title 'r' in {texts:?}");
        assert!(texts.iter().any(|t| t == "X1") && texts.iter().any(|t| t == "X2"), "corr-{tag}: missing axis labels in {texts:?}");
        assert!(texts.iter().any(|t| t == "-1") && texts.iter().any(|t| t == "1"), "corr-{tag}: missing [-1, 1] colorbar ticks in {texts:?}");
    }
    Ok(())
}

#[test]
fn anova_homoscedasticity_plot_handles_one_way_and_factorial_spearman_tabs() -> TestResult {
    // 1. One-Way ANOVA (ordinary & lognormal)
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 6)?;
    col.data_sets[0].title = String::from("Low");
    col.data_sets[1].title = String::from("Mid");
    col.data_sets[2].title = String::from("High");
    for (r, (a, b, c)) in
        [(5.1, 14.8, 30.2), (5.5, 16.0, 35.5), (4.9, 13.5, 27.1), (5.3, 15.2, 33.8), (5.0, 17.1, 41.0), (5.4, 14.3, 25.9)].into_iter().enumerate()
    {
        col.data_sets[0].cells[r][0] = Cell::number(a);
        col.data_sets[1].cells[r][0] = Cell::number(b);
        col.data_sets[2].cells[r][0] = Cell::number(c);
    }
    let col_ds = DataSheet::new(SheetId::new("col-ow"), "Dose Groups", TableArchetype::Column(col))?;
    for (tag, method) in [("ord", OneWayMethod::OrdinaryAnova), ("ln", OneWayMethod::LognormalOrdinary)] {
        let ow_spec = OneWayAnovaSpec { method, ..Default::default() };
        let an_spec = AnalysisSpec::new(SheetId::new(format!("res-ow-{tag}")), col_ds.id.clone(), AnalysisKind::OneWayAnova(ow_spec.clone()))?;
        let res = run_one_way_anova(&col_ds, &an_spec, &ow_spec)?;
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(col_ds.clone())?;
        doc.add_result_sheet(res.clone())?;

        let gs = diag_graph(&format!("g-ow-{tag}"), &col_ds, res.id.clone(), DiagnosticPlotKind::HomoscedasticityPlot)?;
        let sc = compile_checked_deterministic(&gs, &doc, &format!("ow-homo-{tag}"))?;
        assert!(sc.warnings.is_empty(), "ow-homo-{tag}: {:?}", sc.warnings);
        assert_eq!(sc.plotted_points.len(), 18);
    }

    // 2. Factorial ANOVA with Spearman heteroscedasticity test enabled
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2)?;
    grp.data_sets[0].title = String::from("Vehicle");
    grp.data_sets[1].title = String::from("Treated");
    grp.row_titles = vec![String::from("WT"), String::from("KO")];
    let vals = [([10.0, 11.0, 9.5], [20.0, 22.5, 18.0]), ([14.0, 15.2, 13.1], [40.0, 48.0, 33.0])];
    for (r, (v0, v1)) in vals.into_iter().enumerate() {
        for s in 0..3 {
            grp.data_sets[0].cells[r][s] = Cell::number(v0[s]);
            grp.data_sets[1].cells[r][s] = Cell::number(v1[s]);
        }
    }
    let grp_ds = DataSheet::new(SheetId::new("grp-fac"), "Two-Way Assay", TableArchetype::Grouped(grp))?;
    let fac_spec = FactorialAnovaSpec { heteroscedasticity_test: true, emit_consolidated_data_tab: true, ..Default::default() };
    let an_spec = AnalysisSpec::new(SheetId::new("res-fac"), grp_ds.id.clone(), AnalysisKind::FactorialAnova(fac_spec.clone()))?;
    let res = run_factorial_anova(&grp_ds, &an_spec, &fac_spec)?;
    assert!(res.tabs.iter().any(|t| t.id == "heteroscedasticity"));

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(grp_ds.clone())?;
    doc.add_result_sheet(res.clone())?;

    let gs = diag_graph("g-fac-homo", &grp_ds, res.id.clone(), DiagnosticPlotKind::HomoscedasticityPlot)?;
    let sc = compile_checked_deterministic(&gs, &doc, "factorial-homo")?;
    assert!(sc.warnings.is_empty(), "factorial-homo warnings: {:?}", sc.warnings);
    assert_eq!(sc.plotted_points.len(), 12);
    let texts = scene_texts(&sc);
    assert!(texts.iter().any(|t| t.contains("Spearman")), "expected Spearman heteroscedasticity badge in {texts:?}");
    Ok(())
}

#[test]
fn gap_statistic_plot_renders_error_bars_and_optimal_k_marker() -> TestResult {
    let mut mv = MultipleVariablesTable::new(2, 18)?;
    mv.variables[0].title = String::from("Dim1");
    mv.variables[1].title = String::from("Dim2");
    let pts = [
        (0.0, 0.1),
        (0.2, -0.1),
        (-0.1, 0.2),
        (0.1, 0.0),
        (-0.2, -0.1),
        (0.05, 0.15),
        (10.0, 10.1),
        (10.2, 9.9),
        (9.8, 10.2),
        (10.1, 10.0),
        (9.9, 9.8),
        (10.15, 10.05),
        (20.0, 0.1),
        (20.2, -0.2),
        (19.9, 0.2),
        (20.1, 0.0),
        (19.8, -0.1),
        (20.05, 0.15),
    ];
    for (r, (x, y)) in pts.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("mv-clust"), "Three Clusters", TableArchetype::MultipleVariables(mv))?;
    let clust_spec = MultivariateSpec::Clustering {
        k_means_k: None,
        distance: ClusterDistance::Euclidean,
        linkage: ClusterLinkage::Ward,
        k_sweep_max: Some(5),
        consensus_optimal_k: true,
        kmeans_algorithm: Default::default(),
        cluster_direction: Default::default(),
        cut_height: None,
        emit_anova_tab: false,
    };
    let an_spec = AnalysisSpec::new(SheetId::new("res-gap"), ds.id.clone(), AnalysisKind::Multivariate(clust_spec.clone()))?;
    let res = run_multivariate_analysis(&ds, &an_spec, &clust_spec)?;
    assert!(res.tabs.iter().any(|t| t.id == "gap-statistic"));

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;

    let gs = diag_graph("g-gap", &ds, res.id.clone(), DiagnosticPlotKind::GapStatisticPlot)?;
    let sc = compile_checked_deterministic(&gs, &doc, "gap-statistic")?;
    assert!(sc.warnings.is_empty(), "gap warnings: {:?}", sc.warnings);
    assert_eq!(sc.plotted_points.len(), 5, "expected k=1..=5 Gap points");
    let texts = scene_texts(&sc);
    assert!(texts.iter().any(|t| t.starts_with("k* = ")), "expected optimal-k callout in {texts:?}");

    let has_opt_v_dashed = sc.primitives.iter().any(|p| {
        matches!(p, ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. }
            if st.dash == LineDashStyle::Dashed
                && path.commands.len() == 2
                && matches!((path.commands.first(), path.commands.get(1)), (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) if (a.x - b.x).abs() < 1e-6))
    });
    assert!(has_opt_v_dashed, "expected vertical dashed optimal-k line");
    Ok(())
}

#[test]
fn lognormal_qq_plot_consumes_lognormal_qq_tab_and_rejects_non_positive() -> TestResult {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 8)?;
    col.data_sets[0].title = String::from("Positive");
    col.data_sets[1].title = String::from("HasZero");
    let pos = [1.2, 2.5, 4.1, 6.8, 11.2, 18.5, 31.0, 54.0];
    let bad = [0.0, 2.5, 4.1, 6.8, 11.2, 18.5, 31.0, 54.0];
    for r in 0..8 {
        col.data_sets[0].cells[r][0] = Cell::number(pos[r]);
        col.data_sets[1].cells[r][0] = Cell::number(bad[r]);
    }
    let ds = DataSheet::new(SheetId::new("col-lnqq"), "Lognormal Sample", TableArchetype::Column(col))?;
    let desc_spec = DescriptiveSpec { emit_qq_tabs: true, ..Default::default() };
    let mut an_spec = AnalysisSpec::new(SheetId::new("res-lnqq"), ds.id.clone(), AnalysisKind::DescriptiveStats(desc_spec.clone()))?;
    an_spec.selected_data_sets = vec![0, 1];
    let res = run_descriptive_analysis(&ds, &an_spec, &desc_spec)?;
    assert!(res.tabs.iter().any(|t| t.id == "lognormal-qq"));

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;

    // Dataset 0 (strictly positive) compiles cleanly with 8 Blom lognormal Q-Q points + dashed line.
    let g_pos = diag_graph("g-lnqq-pos", &ds, res.id.clone(), DiagnosticPlotKind::LognormalQqPlot)?;
    let s_pos = compile_checked_deterministic(&g_pos, &doc, "lognormal-qq-pos")?;
    assert!(s_pos.warnings.is_empty(), "lognormal-qq-pos warnings: {:?}", s_pos.warnings);
    assert_eq!(s_pos.plotted_points.len(), 8);
    let has_ref_line = s_pos.primitives.iter().any(
        |p| matches!(p, ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if path.commands.len() == 2 && st.dash == LineDashStyle::Dashed),
    );
    assert!(has_ref_line, "expected dashed Blom reference line on LognormalQqPlot");

    // Raw dataset 1 (contains 0.0) without result sheet warns cleanly and draws empty open frame.
    let mut doc_raw = ProjectDocument::default();
    doc_raw.add_data_sheet(ds.clone())?;
    let mut g_bad = diag_graph("g-lnqq-bad", &ds, ds.id.clone(), DiagnosticPlotKind::LognormalQqPlot)?;
    g_bad.spec.series[0].data_set_index = 1;
    let s_bad = compile_checked_deterministic(&g_bad, &doc_raw, "lognormal-qq-nonpositive")?;
    assert!(s_bad.warnings.iter().any(|w| w.code == "non_positive_lognormal_qq"));
    assert!(s_bad.plotted_points.is_empty());
    Ok(())
}

#[test]
fn logistic_roc_tab_calibration_and_cox_profiles_and_residuals_compile_cleanly() -> TestResult {
    // 1. Multiple Logistic ROC (both FittedCurveOverlay and tab-only `glm-logistic-roc` fallback) + calibration-only `glm-logistic-calibration`.
    let glm_ds = build_glm_mv_sheet()?;
    let log_spec = GlmSpec {
        family: GlmFamily::Logistic,
        response_column: 4,
        predictor_columns: vec![0, 1],
        emit_influence_diagnostics: true,
        ..Default::default()
    };
    let log_an = AnalysisSpec::new(SheetId::new("res-log"), glm_ds.id.clone(), AnalysisKind::GeneralizedLinearModel(log_spec.clone()))?;
    let log_res = run_glm_analysis(&glm_ds, &log_an, &log_spec)?;
    assert!(log_res.tabs.iter().any(|t| t.id == "glm-logistic-roc"));
    assert!(log_res.tabs.iter().any(|t| t.id == "glm-logistic-calibration"));

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(glm_ds.clone())?;
    doc.add_result_sheet(log_res.clone())?;

    let g_roc = diag_graph("g-log-roc", &glm_ds, log_res.id.clone(), DiagnosticPlotKind::RocCurve)?;
    let s_roc = compile_checked_deterministic(&g_roc, &doc, "logistic-roc-full")?;
    assert!(s_roc.warnings.is_empty(), "logistic ROC warnings: {:?}", s_roc.warnings);
    assert!(scene_texts(&s_roc).iter().any(|t| t.contains("AUC =")));

    // Tab-only ROC (`fitted_curves` stripped, leaving only `glm-logistic-roc` tab).
    let mut tab_only_roc = log_res.clone();
    tab_only_roc.id = SheetId::new("res-log-tab-roc");
    tab_only_roc.fitted_curves.clear();
    doc.add_result_sheet(tab_only_roc.clone())?;
    let g_roc_tab = diag_graph("g-log-roc-tab", &glm_ds, tab_only_roc.id.clone(), DiagnosticPlotKind::RocCurve)?;
    let s_roc_tab = compile_checked_deterministic(&g_roc_tab, &doc, "logistic-roc-tab-only")?;
    assert!(s_roc_tab.warnings.is_empty(), "tab-only ROC warnings: {:?}", s_roc_tab.warnings);
    assert!(scene_texts(&s_roc_tab).iter().any(|t| t.contains("AUC =")));

    // Calibration-only (`glm-logistic-calibration` retained, row diagnostics stripped).
    let mut cal_only = log_res;
    cal_only.id = SheetId::new("res-log-cal-only");
    cal_only.tabs.retain(|t| t.id == "glm-logistic-calibration");
    doc.add_result_sheet(cal_only.clone())?;
    let g_cal = diag_graph("g-log-cal", &glm_ds, cal_only.id.clone(), DiagnosticPlotKind::ActualVsPredictedPlot)?;
    let s_cal = compile_checked_deterministic(&g_cal, &doc, "logistic-calibration-only")?;
    assert!(s_cal.warnings.is_empty(), "calibration-only warnings: {:?}", s_cal.warnings);
    assert!(!s_cal.plotted_points.is_empty(), "expected Hosmer-Lemeshow bin markers");

    // 2. Cox PH covariate-profile overlays (`cox_profile:0`, `cox_profile:1`, `cox-profile-survival`)
    //    + Cox residuals (`cox-snell-residuals`, `cox-covariate-residuals`) + `cox-covariance`.
    let cox_ds = build_cox_mv_sheet()?;
    let cox_spec = SurvivalAnalysisSpec::CoxProportionalHazards {
        time_column: 0,
        status_column: 1,
        predictor_columns: vec![2, 3],
        reference_levels: vec![(3, String::from("Ctrl"))],
        tie_method: CoxTieMethod::Efron,
        formula: None,
        covariate_profiles: vec![
            CovariateProfile {
                label: String::from("Young Drug"),
                numeric_values: vec![(2, 48.0)],
                categorical_values: vec![(3, String::from("Drug"))],
            },
            CovariateProfile {
                label: String::from("Older Ctrl"),
                numeric_values: vec![(2, 68.0)],
                categorical_values: vec![(3, String::from("Ctrl"))],
            },
        ],
        nested_comparison: None,
        emit_cox_snell_residuals: true,
        ci_method: Default::default(),
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
    };
    let cox_an = AnalysisSpec::new(SheetId::new("res-cox"), cox_ds.id.clone(), AnalysisKind::Survival(cox_spec.clone()))?;
    let cox_res = run_survival_analysis(&cox_ds, &cox_an, &cox_spec)?;
    assert!(cox_res.fitted_curves.iter().any(|c| c.equation_id == "cox_profile:0"));
    assert!(cox_res.fitted_curves.iter().any(|c| c.equation_id == "cox_profile:1"));
    assert!(cox_res.tabs.iter().any(|t| t.id == "cox-profile-survival"));
    assert!(cox_res.tabs.iter().any(|t| t.id == "cox-snell-residuals"));
    assert!(cox_res.tabs.iter().any(|t| t.id == "cox-covariate-residuals"));
    assert!(cox_res.tabs.iter().any(|t| t.id == "cox-covariance"));

    let mut cox_doc = ProjectDocument::default();
    cox_doc.add_data_sheet(cox_ds.clone())?;
    cox_doc.add_result_sheet(cox_res.clone())?;

    let mut g_surv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cox-prof"), &cox_ds)?;
    g_surv.initialized = true;
    g_surv.spec.primary_source_sheet_id = cox_res.id.clone();
    g_surv.spec.kind = GraphKind::Survival;
    g_surv.spec.canvas_size_pt = SizePt::new(440.0, 290.0);
    let s_surv = compile_checked_deterministic(&g_surv, &cox_doc, "cox-profile-survival")?;
    let surv_texts = scene_texts(&s_surv);
    assert!(surv_texts.iter().any(|t| t == "Baseline"), "missing Baseline in {surv_texts:?}");
    assert!(surv_texts.iter().any(|t| t == "Young Drug"), "missing 'Young Drug' profile label in {surv_texts:?}");
    assert!(surv_texts.iter().any(|t| t == "Older Ctrl"), "missing 'Older Ctrl' profile label in {surv_texts:?}");

    // Tab-only `cox-profile-survival` fallback when `fitted_curves` is empty.
    let mut cox_tab_only = cox_res.clone();
    cox_tab_only.id = SheetId::new("res-cox-tab-only");
    cox_tab_only.fitted_curves.clear();
    cox_doc.add_result_sheet(cox_tab_only.clone())?;
    let mut g_surv_tab = g_surv.clone();
    g_surv_tab.spec.primary_source_sheet_id = cox_tab_only.id.clone();
    let s_surv_tab = compile_checked_deterministic(&g_surv_tab, &cox_doc, "cox-profile-tab-only")?;
    let surv_tab_texts = scene_texts(&s_surv_tab);
    assert!(surv_tab_texts.iter().any(|t| t == "Young Drug"), "missing 'Young Drug' from tab fallback: {surv_tab_texts:?}");
    assert!(surv_tab_texts.iter().any(|t| t == "Older Ctrl"), "missing 'Older Ctrl' from tab fallback: {surv_tab_texts:?}");

    // Cox ResidualVsRowPlot (both `cox-snell-residuals` and `cox-covariate-residuals`-only).
    let g_cox_rvr = diag_graph("g-cox-rvr", &cox_ds, cox_res.id.clone(), DiagnosticPlotKind::ResidualVsRowPlot)?;
    let s_cox_rvr = compile_checked_deterministic(&g_cox_rvr, &cox_doc, "cox-snell-rvr")?;
    assert_eq!(s_cox_rvr.plotted_points.len(), 14);

    let mut cox_cov_only = cox_res.clone();
    cox_cov_only.id = SheetId::new("res-cox-cov-resid");
    cox_cov_only.tabs.retain(|t| t.id == "cox-covariate-residuals");
    cox_doc.add_result_sheet(cox_cov_only.clone())?;
    let g_cox_cov = diag_graph("g-cox-cov", &cox_ds, cox_cov_only.id.clone(), DiagnosticPlotKind::ResidualVsRowPlot)?;
    let s_cox_cov = compile_checked_deterministic(&g_cox_cov, &cox_doc, "cox-covariate-rvr")?;
    assert_eq!(s_cox_cov.plotted_points.len(), 14);

    // Cox ParameterCorrelationHeatmap (`cox-covariance`).
    let g_cox_corr = diag_graph("g-cox-corr", &cox_ds, cox_res.id.clone(), DiagnosticPlotKind::ParameterCorrelationHeatmap)?;
    let s_cox_corr = compile_checked_deterministic(&g_cox_corr, &cox_doc, "cox-corr-heatmap")?;
    assert!(scene_texts(&s_cox_corr).iter().any(|t| t == "1.00"));
    Ok(())
}

#[test]
fn theoretical_distribution_continuous_tail_shading_and_discrete_pmf_overlays_render_deterministically() -> TestResult {
    // Minimal dummy source table for `execute_fit_analysis`.
    let mut dummy_xy = XyTable::new(SubcolumnMode::Single, 1, 2)?;
    dummy_xy.x_cells[0][0] = Cell::number(0.0);
    dummy_xy.data_sets[0].cells[0][0] = Cell::number(0.0);
    dummy_xy.x_cells[1][0] = Cell::number(1.0);
    dummy_xy.data_sets[0].cells[1][0] = Cell::number(1.0);
    let dummy_ds = DataSheet::new(SheetId::new("xy-seed"), "Seed", TableArchetype::Xy(dummy_xy))?;

    // 1. All 4 continuous distributions (Normal, StudentT, FisherF, ChiSquare) across all 4 shading modes.
    let continuous_cases = [
        (
            "normal-lower",
            TheoreticalDistributionSpec {
                family: TheoreticalDistributionFamily::Normal,
                parameters: vec![0.0, 1.0],
                parameter_hooks: Vec::new(),
                cumulative: false,
                tail_shade: DistributionTailShade::LowerTail { cutoff: -1.645 },
            },
            1_usize,
        ),
        (
            "normal-between",
            TheoreticalDistributionSpec {
                family: TheoreticalDistributionFamily::Normal,
                parameters: vec![10.0, 2.5],
                parameter_hooks: Vec::new(),
                cumulative: false,
                tail_shade: DistributionTailShade::Between { lower: 7.5, upper: 12.5 },
            },
            1_usize,
        ),
        (
            "student-t-twotailed",
            TheoreticalDistributionSpec {
                family: TheoreticalDistributionFamily::StudentT,
                parameters: vec![12.0],
                parameter_hooks: Vec::new(),
                cumulative: false,
                tail_shade: DistributionTailShade::TwoTailed { lower: -2.179, upper: 2.179 },
            },
            2_usize,
        ),
        (
            "fisher-f-upper",
            TheoreticalDistributionSpec {
                family: TheoreticalDistributionFamily::FisherF,
                parameters: vec![4.0, 20.0],
                parameter_hooks: Vec::new(),
                cumulative: false,
                tail_shade: DistributionTailShade::UpperTail { cutoff: 2.866 },
            },
            1_usize,
        ),
        (
            "chisq-upper",
            TheoreticalDistributionSpec {
                family: TheoreticalDistributionFamily::ChiSquare,
                parameters: vec![5.0],
                parameter_hooks: Vec::new(),
                cumulative: false,
                tail_shade: DistributionTailShade::UpperTail { cutoff: 11.07 },
            },
            1_usize,
        ),
    ];

    for (tag, dist_spec, expected_shaded_polys) in continuous_cases {
        let mut nl = NonlinearFitSpec::new("plot_distribution");
        nl.plot_distribution = Some(dist_spec);
        let an_spec = AnalysisSpec::new(SheetId::new(format!("res-{tag}")), dummy_ds.id.clone(), AnalysisKind::NonlinearRegression(nl))?;
        let res = execute_fit_analysis(&an_spec, &dummy_ds, &HookContext::default())?;

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(dummy_ds.clone())?;
        doc.add_result_sheet(res.clone())?;

        // Pattern A: Single-series XY graph with `regression_overlay` (auto-renders tail polygons).
        let mut g_ov = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-ov-{tag}")), &dummy_ds)?;
        g_ov.initialized = true;
        g_ov.spec.canvas_size_pt = SizePt::new(420.0, 280.0);
        g_ov.spec.series[0].show_raw_data = false;
        g_ov.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: res.id.clone(),
            sample_segments: 256,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: true,
        });
        let s_ov = compile_checked_deterministic(&g_ov, &doc, &format!("dist-ov-{tag}"))?;
        assert!(s_ov.warnings.is_empty(), "dist-ov-{tag} warnings: {:?}", s_ov.warnings);

        let shaded_polys = s_ov
            .primitives
            .iter()
            .filter(|p| {
                matches!(p, ScenePrimitive::Path { path, fill: Some(f), stroke: None, clip: Some(_) }
                    if f.color.a > 0 && f.color.a < 255 && path.commands.len() >= 5 && matches!(path.commands.last(), Some(PathCmd::Close)))
            })
            .count();
        assert_eq!(shaded_polys, expected_shaded_polys, "dist-ov-{tag}: expected {expected_shaded_polys} shaded tail polygon(s), got {shaded_polys}");

        // Pattern B: Direct XY graph sourced from `res.id` (`analyzable_data`) with multi-dataset series.
        let analyzable = res.analyzable_data.as_ref().expect("analyzable_data");
        let mut g_dir = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-dir-{tag}")), analyzable)?;
        g_dir.initialized = true;
        g_dir.spec.canvas_size_pt = SizePt::new(420.0, 280.0);
        g_dir.spec.primary_source_sheet_id = res.id.clone();
        for s in &mut g_dir.spec.series {
            s.source_sheet_id = res.id.clone();
        }
        let s_dir = compile_checked_deterministic(&g_dir, &doc, &format!("dist-dir-{tag}"))?;
        assert!(s_dir.warnings.is_empty(), "dist-dir-{tag} warnings: {:?}", s_dir.warnings);
        let dir_shaded_polys = s_dir
            .primitives
            .iter()
            .filter(|p| {
                matches!(p, ScenePrimitive::Path { path, fill: Some(f), stroke: None, clip: Some(_) }
                    if f.color.a > 0 && f.color.a < 255 && path.commands.len() >= 5 && matches!(path.commands.last(), Some(PathCmd::Close)))
            })
            .count();
        assert_eq!(dir_shaded_polys, expected_shaded_polys, "dist-dir-{tag}: expected {expected_shaded_polys} shaded tail polygon(s)");
    }

    // 2. Discrete distributions (`Binomial` & `Poisson`): integer-step PMF lollipop / spike, bar, and CDF step modes.
    for (tag, dist_spec, bar_mode) in [
        (
            "binom-lollipop",
            TheoreticalDistributionSpec {
                family: TheoreticalDistributionFamily::Binomial,
                parameters: vec![10.0, 0.4],
                parameter_hooks: Vec::new(),
                cumulative: false,
                tail_shade: DistributionTailShade::Between { lower: 3.0, upper: 6.0 },
            },
            false,
        ),
        (
            "binom-bars",
            TheoreticalDistributionSpec {
                family: TheoreticalDistributionFamily::Binomial,
                parameters: vec![8.0, 0.5],
                parameter_hooks: Vec::new(),
                cumulative: false,
                tail_shade: DistributionTailShade::None,
            },
            true,
        ),
        (
            "poisson-upper-lollipop",
            TheoreticalDistributionSpec {
                family: TheoreticalDistributionFamily::Poisson,
                parameters: vec![4.0],
                parameter_hooks: Vec::new(),
                cumulative: false,
                tail_shade: DistributionTailShade::UpperTail { cutoff: 6.0 },
            },
            false,
        ),
        (
            "poisson-cdf-step",
            TheoreticalDistributionSpec {
                family: TheoreticalDistributionFamily::Poisson,
                parameters: vec![3.0],
                parameter_hooks: Vec::new(),
                cumulative: true,
                tail_shade: DistributionTailShade::LowerTail { cutoff: 4.0 },
            },
            false,
        ),
    ] {
        let mut nl = NonlinearFitSpec::new("plot_distribution");
        nl.plot_distribution = Some(dist_spec.clone());
        let an_spec = AnalysisSpec::new(SheetId::new(format!("res-{tag}")), dummy_ds.id.clone(), AnalysisKind::NonlinearRegression(nl))?;
        let res = execute_fit_analysis(&an_spec, &dummy_ds, &HookContext::default())?;

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(dummy_ds.clone())?;
        doc.add_result_sheet(res.clone())?;

        let mut g = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{tag}")), &dummy_ds)?;
        g.initialized = true;
        g.spec.canvas_size_pt = SizePt::new(420.0, 280.0);
        g.spec.series[0].show_raw_data = false;
        if bar_mode {
            g.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
                summary: SummaryMeasure::Mean,
                fill_color: PaletteId::OkabeIto.color_at(0),
                border_color: Rgba8::BLACK,
                border_width_pt: 0.75,
                replicate_overlay: None,
            };
        }
        g.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: res.id.clone(),
            sample_segments: 256,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: true,
        });
        let sc = compile_checked_deterministic(&g, &doc, tag)?;
        assert!(sc.warnings.is_empty(), "{tag} warnings: {:?}", sc.warnings);

        if bar_mode {
            let bars = sc
                .primitives
                .iter()
                .filter(|p| matches!(p, ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } if path.commands.len() == 5))
                .count();
            assert_eq!(bars, 9, "{tag}: expected 9 discrete Binomial(8, 0.5) PMF bars (k=0..=8), got {bars}");
        } else if !dist_spec.cumulative {
            let vertical_stems = sc
                .primitives
                .iter()
                .filter(|p| {
                    matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) }
                        if path.commands.len() == 2
                            && matches!((path.commands.first(), path.commands.get(1)), (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) if (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() > 0.3))
                })
                .count();
            assert!(vertical_stems >= 5, "{tag}: expected discrete integer-step PMF spikes, got {vertical_stems}");
        } else {
            let has_step_curve = sc
                .primitives
                .iter()
                .any(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() >= 10));
            assert!(has_step_curve, "{tag}: expected discrete CDF staircase curve");
        }
    }
    Ok(())
}

#[test]
fn wave3b_edge_cases_empty_single_row_nan_1x1_corr_and_dirty_failed_guards() -> TestResult {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 1)?;
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.data_sets[0].cells[0][0] = Cell::number(2.0);
    let seed_ds = DataSheet::new(SheetId::new("xy-edge"), "Edge", TableArchetype::Xy(xy))?;

    let make_res = |id: &str, tab: ResultTab, status: ResultStatus| -> TestResult<ResultSheet> {
        let spec = AnalysisSpec::new(SheetId::new(id), seed_ds.id.clone(), AnalysisKind::GeneralizedLinearModel(GlmSpec::default()))?;
        let mut r = ResultSheet::new(spec)?;
        r.status = status;
        r.tabs.push(tab);
        Ok(r)
    };

    // 1. Empty tabs for all 6 new DiagnosticPlotKinds -> clean warning + empty open frame, zero panics.
    let empty_cases = [
        (
            DiagnosticPlotKind::HomoscedasticityPlot,
            "glm-linear-diagnostics",
            ResultTabKind::Diagnostics,
            vec!["Observed Y", "Predicted Y", "Raw residual"],
        ),
        (
            DiagnosticPlotKind::ActualVsPredictedPlot,
            "glm-linear-diagnostics",
            ResultTabKind::Diagnostics,
            vec!["Observed Y", "Predicted Y", "Raw residual"],
        ),
        (
            DiagnosticPlotKind::ResidualVsRowPlot,
            "glm-linear-diagnostics",
            ResultTabKind::Diagnostics,
            vec!["Observed Y", "Predicted Y", "Raw residual"],
        ),
        (
            DiagnosticPlotKind::GapStatisticPlot,
            "gap-statistic",
            ResultTabKind::CurveCoordinates,
            vec!["Clusters (k)", "log(W)", "E[log(W*)]", "Gap(k)", "SE(sim)"],
        ),
        (DiagnosticPlotKind::ParameterCorrelationHeatmap, "glm-linear-correlation", ResultTabKind::CovarianceMatrix, vec!["Intercept"]),
        (
            DiagnosticPlotKind::LognormalQqPlot,
            "lognormal-qq",
            ResultTabKind::NormalQq,
            vec!["Data Set", "Order Index", "Lognormal Expected (ln)", "Lognormal Observed ln(Y)"],
        ),
    ];
    for (idx, (kind, tab_id, tab_kind, hdrs)) in empty_cases.into_iter().enumerate() {
        let tab = ResultTab {
            id: String::from(tab_id),
            title: String::from("Empty"),
            kind: tab_kind,
            column_headers: hdrs.into_iter().map(String::from).collect(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        };
        let res = make_res(&format!("res-empty-{idx}"), tab, ResultStatus::UpToDate)?;
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(seed_ds.clone())?;
        doc.add_result_sheet(res.clone())?;
        let gs = diag_graph(&format!("g-empty-{idx}"), &seed_ds, res.id.clone(), kind)?;
        let sc = compile_checked_deterministic(&gs, &doc, &format!("empty-{kind:?}"))?;
        assert!(!sc.warnings.is_empty(), "empty-{kind:?} must emit empty/insufficient warning");
    }

    // 2. Single-row + NaN-injected tabs across Homoscedasticity, ActualVsPredicted, ResidualVsRow, GapStatistic.
    let single_diag_tab = ResultTab {
        id: String::from("glm-linear-diagnostics"),
        title: String::from("Single + NaN"),
        kind: ResultTabKind::Diagnostics,
        column_headers: vec![String::from("Observed Y"), String::from("Predicted Y"), String::from("Raw residual")],
        row_labels: vec![String::from("Row 1"), String::from("Row 2")],
        rows: vec![
            vec![
                ResultCell::Number { value: 5.5, prefix: None, units: None },
                ResultCell::Number { value: 5.0, prefix: None, units: None },
                ResultCell::Number { value: 0.5, prefix: None, units: None },
            ],
            vec![
                ResultCell::Number { value: f64::NAN, prefix: None, units: None },
                ResultCell::Number { value: f64::INFINITY, prefix: None, units: None },
                ResultCell::Number { value: f64::NAN, prefix: None, units: None },
            ],
        ],
        footnotes: Vec::new(),
    };
    let single_res = make_res("res-single", single_diag_tab, ResultStatus::UpToDate)?;
    let mut doc_s = ProjectDocument::default();
    doc_s.add_data_sheet(seed_ds.clone())?;
    doc_s.add_result_sheet(single_res.clone())?;
    for kind in [DiagnosticPlotKind::HomoscedasticityPlot, DiagnosticPlotKind::ActualVsPredictedPlot, DiagnosticPlotKind::ResidualVsRowPlot] {
        let gs = diag_graph("g-single", &seed_ds, single_res.id.clone(), kind)?;
        let sc = compile_checked_deterministic(&gs, &doc_s, &format!("single-{kind:?}"))?;
        assert!(sc.warnings.is_empty(), "single-{kind:?}: {:?}", sc.warnings);
        assert_eq!(sc.plotted_points.len(), 1);
    }

    // Single-row + NaN SE GapStatisticPlot
    let single_gap_tab = ResultTab {
        id: String::from("gap-statistic"),
        title: String::from("Single Gap"),
        kind: ResultTabKind::CurveCoordinates,
        column_headers: vec![
            String::from("Clusters (k)"),
            String::from("log(W)"),
            String::from("E[log(W*)]"),
            String::from("Gap(k)"),
            String::from("SE(sim)"),
        ],
        row_labels: vec![String::from("k = 1"), String::from("k = 2")],
        rows: vec![
            vec![
                ResultCell::Number { value: 1.0, prefix: None, units: None },
                ResultCell::Number { value: 2.0, prefix: None, units: None },
                ResultCell::Number { value: 2.4, prefix: None, units: None },
                ResultCell::Number { value: 0.4, prefix: None, units: None },
                ResultCell::Number { value: f64::NAN, prefix: None, units: None },
            ],
            vec![
                ResultCell::Number { value: 2.0, prefix: None, units: None },
                ResultCell::Number { value: f64::NAN, prefix: None, units: None },
                ResultCell::Number { value: f64::NAN, prefix: None, units: None },
                ResultCell::Number { value: f64::NAN, prefix: None, units: None },
                ResultCell::Number { value: 0.05, prefix: None, units: None },
            ],
        ],
        footnotes: Vec::new(),
    };
    let single_gap_res = make_res("res-single-gap", single_gap_tab, ResultStatus::UpToDate)?;
    doc_s.add_result_sheet(single_gap_res.clone())?;
    let g_sgap = diag_graph("g-sgap", &seed_ds, single_gap_res.id.clone(), DiagnosticPlotKind::GapStatisticPlot)?;
    let s_sgap = compile_checked_deterministic(&g_sgap, &doc_s, "single-gap-nan")?;
    assert_eq!(s_sgap.plotted_points.len(), 1);

    // 3. 1x1 correlation matrix + 2x2 matrix with NaN off-diagonal
    let corr_1x1_tab = ResultTab {
        id: String::from("glm-linear-correlation"),
        title: String::from("1x1 Correlation"),
        kind: ResultTabKind::CovarianceMatrix,
        column_headers: vec![String::from("Intercept")],
        row_labels: vec![String::from("Intercept")],
        rows: vec![vec![ResultCell::Number { value: 1.0, prefix: None, units: None }]],
        footnotes: Vec::new(),
    };
    let corr_1x1_res = make_res("res-corr-1x1", corr_1x1_tab, ResultStatus::UpToDate)?;
    doc_s.add_result_sheet(corr_1x1_res.clone())?;
    let g_c1 = diag_graph("g-c1", &seed_ds, corr_1x1_res.id.clone(), DiagnosticPlotKind::ParameterCorrelationHeatmap)?;
    let s_c1 = compile_checked_deterministic(&g_c1, &doc_s, "corr-1x1")?;
    assert!(s_c1.warnings.is_empty());
    let c1_texts = scene_texts(&s_c1);
    assert!(c1_texts.iter().any(|t| t == "Intercept") && c1_texts.iter().any(|t| t == "1.00"));

    let corr_nan_tab = ResultTab {
        id: String::from("glm-linear-correlation"),
        title: String::from("NaN Off-Diag Correlation"),
        kind: ResultTabKind::CovarianceMatrix,
        column_headers: vec![String::from("B0"), String::from("B1")],
        row_labels: vec![String::from("B0"), String::from("B1")],
        rows: vec![
            vec![ResultCell::Number { value: 1.0, prefix: None, units: None }, ResultCell::Number { value: f64::NAN, prefix: None, units: None }],
            vec![ResultCell::Number { value: f64::NAN, prefix: None, units: None }, ResultCell::Number { value: 1.0, prefix: None, units: None }],
        ],
        footnotes: Vec::new(),
    };
    let corr_nan_res = make_res("res-corr-nan", corr_nan_tab, ResultStatus::UpToDate)?;
    doc_s.add_result_sheet(corr_nan_res.clone())?;
    let g_cnan = diag_graph("g-cnan", &seed_ds, corr_nan_res.id.clone(), DiagnosticPlotKind::ParameterCorrelationHeatmap)?;
    let s_cnan = compile_checked_deterministic(&g_cnan, &doc_s, "corr-nan-offdiag")?;
    assert!(s_cnan.warnings.is_empty());

    // 4. Dirty / Failed result status blocks stale data on new diagnostic plots.
    let mut dirty_res = single_res.clone();
    dirty_res.id = SheetId::new("res-dirty");
    dirty_res.status = ResultStatus::Dirty;
    doc_s.add_result_sheet(dirty_res.clone())?;
    let g_dirty = diag_graph("g-dirty", &seed_ds, dirty_res.id.clone(), DiagnosticPlotKind::ActualVsPredictedPlot)?;
    let s_dirty = compile_checked_deterministic(&g_dirty, &doc_s, "dirty-avp")?;
    assert!(s_dirty.plotted_points.is_empty());
    assert!(s_dirty.warnings.iter().any(|w| w.code.starts_with("pending_")));

    let mut failed_res = single_res.clone();
    failed_res.id = SheetId::new("res-failed");
    failed_res.status = ResultStatus::Failed { code: curvebook_doc::ErrorCode::BadInput, message: String::from("convergence failure") };
    doc_s.add_result_sheet(failed_res.clone())?;
    let g_failed = diag_graph("g-failed", &seed_ds, failed_res.id.clone(), DiagnosticPlotKind::ResidualVsRowPlot)?;
    let s_failed = compile_checked_deterministic(&g_failed, &doc_s, "failed-rvr")?;
    assert!(s_failed.plotted_points.is_empty());
    assert!(s_failed.warnings.iter().any(|w| w.code.starts_with("failed_")));

    // 5. Explicit multi-series RegressionOverlaySpec on TwoTailed Normal distribution (series 0, 1, 2).
    let mut nl_two = NonlinearFitSpec::new("plot_distribution");
    nl_two.plot_distribution = Some(TheoreticalDistributionSpec {
        family: TheoreticalDistributionFamily::Normal,
        parameters: vec![0.0, 1.0],
        parameter_hooks: Vec::new(),
        cumulative: false,
        tail_shade: DistributionTailShade::TwoTailed { lower: -1.96, upper: 1.96 },
    });
    let an_two = AnalysisSpec::new(SheetId::new("res-norm-multi"), seed_ds.id.clone(), AnalysisKind::NonlinearRegression(nl_two))?;
    let res_two = execute_fit_analysis(&an_two, &seed_ds, &HookContext::default())?;
    doc_s.add_result_sheet(res_two.clone())?;

    let mut g_multi = GraphSheet::new_uninitialized_for_data(SheetId::new("g-norm-multi"), &seed_ds)?;
    g_multi.initialized = true;
    g_multi.spec.canvas_size_pt = SizePt::new(420.0, 280.0);
    let base_series = g_multi.spec.series[0].clone();
    g_multi.spec.series = (0..3)
        .map(|idx| SeriesSpec {
            data_set_index: idx,
            show_raw_data: false,
            legend_label: Some(match idx {
                0 => String::from("PDF"),
                1 => String::from("Lower 2.5%"),
                _ => String::from("Upper 2.5%"),
            }),
            regression_overlay: Some(RegressionOverlaySpec {
                result_sheet_id: res_two.id.clone(),
                sample_segments: 256,
                show_confidence_band: false,
                show_prediction_band: false,
                shaded_ribbon: true,
            }),
            ..base_series.clone()
        })
        .collect();
    let s_multi = compile_checked_deterministic(&g_multi, &doc_s, "dist-multi-series-twotailed")?;
    assert!(s_multi.warnings.is_empty(), "dist-multi-series warnings: {:?}", s_multi.warnings);
    let multi_polys = s_multi
        .primitives
        .iter()
        .filter(|p| {
            matches!(p, ScenePrimitive::Path { path, fill: Some(f), stroke: None, clip: Some(_) }
                if f.color.a > 0 && f.color.a < 255 && path.commands.len() >= 5 && matches!(path.commands.last(), Some(PathCmd::Close)))
        })
        .count();
    assert_eq!(multi_polys, 2, "expected 2 explicit shaded tail polygons, got {multi_polys}");

    // 6. Unstandardized PCA covariance matrix normalized into [-1, 1] ParameterCorrelationHeatmap.
    let mut mv_pca = MultipleVariablesTable::new(3, 6)?;
    mv_pca.variables[0].title = String::from("V1");
    mv_pca.variables[1].title = String::from("V2");
    mv_pca.variables[2].title = String::from("V3");
    for (r, (a, b, c)) in [(10.0, 200.0, 5.0), (20.0, 410.0, 4.0), (30.0, 590.0, 6.0), (40.0, 810.0, 3.0), (50.0, 990.0, 7.0), (60.0, 1210.0, 2.0)]
        .into_iter()
        .enumerate()
    {
        mv_pca.variables[0].cells[r] = Cell::number(a);
        mv_pca.variables[1].cells[r] = Cell::number(b);
        mv_pca.variables[2].cells[r] = Cell::number(c);
    }
    let pca_ds = DataSheet::new(SheetId::new("mv-pca"), "PCA", TableArchetype::MultipleVariables(mv_pca))?;
    let pca_spec = MultivariateSpec::Pca {
        standardize: false,
        parallel_analysis_seed: None,
        pcr_outcome_column: None,
        retention_rule: Default::default(),
        emit_extra_matrices: true,
    };
    let pca_an = AnalysisSpec::new(SheetId::new("res-pca"), pca_ds.id.clone(), AnalysisKind::Multivariate(pca_spec.clone()))?;
    let pca_res = run_multivariate_analysis(&pca_ds, &pca_an, &pca_spec)?;
    assert!(pca_res.tabs.iter().any(|t| t.id == "pca-cov-corr-matrix"));
    let mut doc_pca = ProjectDocument::default();
    doc_pca.add_data_sheet(pca_ds.clone())?;
    doc_pca.add_result_sheet(pca_res.clone())?;
    let g_pca = diag_graph("g-pca-corr", &pca_ds, pca_res.id.clone(), DiagnosticPlotKind::ParameterCorrelationHeatmap)?;
    let s_pca = compile_checked_deterministic(&g_pca, &doc_pca, "pca-cov-normalized-heatmap")?;
    assert!(s_pca.warnings.is_empty());
    assert!(scene_texts(&s_pca).iter().any(|t| t == "1.00"));
    Ok(())
}

#[test]
fn wave3b_regression_lognormal_qq_normal_only_tab_and_mv_anova_homoscedasticity() -> TestResult {
    let num = |value: f64| ResultCell::Number { value, prefix: None, units: None };

    // Regression 1: LognormalQqPlot must NOT silently plot linear Normal Q-Q coordinates when a
    // linked ResultSheet has only a Normal-only `ResultTabKind::NormalQq` tab (no "lognormal"/"ln(" headers).
    // Case 1A: source has negative values -> falls through to raw lognormal validation and rejects with `non_positive_lognormal_qq`.
    let mut col_neg = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5)?;
    col_neg.data_sets[0].title = String::from("Signed");
    for (r, v) in [-2.0, -0.5, 1.0, 2.5, 4.0].into_iter().enumerate() {
        col_neg.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let ds_neg = DataSheet::new(SheetId::new("col-neg"), "Signed", TableArchetype::Column(col_neg))?;
    let normal_only_tab = ResultTab {
        id: String::from("normal-qq"),
        title: String::from("Normal Q-Q"),
        kind: ResultTabKind::NormalQq,
        column_headers: vec![String::from("Data Set"), String::from("Order Index"), String::from("Normal Expected"), String::from("Normal Observed")],
        row_labels: Vec::new(),
        rows: [(-1.2, -2.0), (-0.5, -0.5), (0.0, 1.0), (0.5, 2.5), (1.2, 4.0)]
            .into_iter()
            .enumerate()
            .map(|(i, (e, o))| vec![ResultCell::Text(String::from("Signed")), num((i + 1) as f64), num(e), num(o)])
            .collect(),
        footnotes: Vec::new(),
    };
    let an_neg = AnalysisSpec::new(
        SheetId::new("res-norm-only-neg"),
        ds_neg.id.clone(),
        AnalysisKind::DescriptiveStats(DescriptiveSpec { emit_qq_tabs: true, ..Default::default() }),
    )?;
    let mut res_neg = ResultSheet::new(an_neg)?;
    res_neg.status = ResultStatus::UpToDate;
    res_neg.tabs.push(normal_only_tab);
    let mut doc_r1 = ProjectDocument::default();
    doc_r1.add_data_sheet(ds_neg.clone())?;
    doc_r1.add_result_sheet(res_neg.clone())?;
    let g_r1a = diag_graph("g-lnqq-neg-normal-tab", &ds_neg, res_neg.id.clone(), DiagnosticPlotKind::LognormalQqPlot)?;
    let s_r1a = compile_checked_deterministic(&g_r1a, &doc_r1, "lnqq-normal-only-tab-neg")?;
    assert!(s_r1a.plotted_points.is_empty(), "must not plot linear Normal Q-Q rows for negative data");
    assert!(
        s_r1a.warnings.iter().any(|w| w.code == "non_positive_lognormal_qq"),
        "expected non_positive_lognormal_qq warning, got {:?}",
        s_r1a.warnings
    );

    // Case 1B: strictly positive skewed data with a Normal-only Q-Q tab -> falls through to true ln(Y) Blom quantiles.
    let mut col_pos = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5)?;
    col_pos.data_sets[0].title = String::from("PosSkew");
    for (r, v) in [1.0, 2.5, 6.0, 18.0, 55.0].into_iter().enumerate() {
        col_pos.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let ds_pos = DataSheet::new(SheetId::new("col-pos"), "PosSkew", TableArchetype::Column(col_pos))?;
    let normal_only_pos_tab = ResultTab {
        id: String::from("normal-qq"),
        title: String::from("Normal Q-Q"),
        kind: ResultTabKind::NormalQq,
        column_headers: vec![String::from("Data Set"), String::from("Order Index"), String::from("Normal Expected"), String::from("Normal Observed")],
        row_labels: Vec::new(),
        rows: [(0.0, 1.0), (10.0, 2.5), (20.0, 6.0), (35.0, 18.0), (50.0, 55.0)]
            .into_iter()
            .enumerate()
            .map(|(i, (e, o))| vec![ResultCell::Text(String::from("PosSkew")), num((i + 1) as f64), num(e), num(o)])
            .collect(),
        footnotes: Vec::new(),
    };
    let an_pos = AnalysisSpec::new(
        SheetId::new("res-norm-only-pos"),
        ds_pos.id.clone(),
        AnalysisKind::DescriptiveStats(DescriptiveSpec { emit_qq_tabs: true, ..Default::default() }),
    )?;
    let mut res_pos = ResultSheet::new(an_pos)?;
    res_pos.status = ResultStatus::UpToDate;
    res_pos.tabs.push(normal_only_pos_tab);
    doc_r1.add_data_sheet(ds_pos.clone())?;
    doc_r1.add_result_sheet(res_pos.clone())?;
    let g_r1b = diag_graph("g-lnqq-pos-normal-tab", &ds_pos, res_pos.id.clone(), DiagnosticPlotKind::LognormalQqPlot)?;
    let s_r1b = compile_checked_deterministic(&g_r1b, &doc_r1, "lnqq-normal-only-tab-pos")?;
    assert!(s_r1b.warnings.is_empty(), "lnqq pos warnings: {:?}", s_r1b.warnings);
    assert_eq!(s_r1b.plotted_points.len(), 5);
    assert!(
        s_r1b.plotted_points.iter().all(|p| !p.value_summary.contains("55")),
        "expected ln(Y) quantiles (~4.01), not untransformed linear 55.0: {:?}",
        s_r1b.plotted_points.iter().map(|p| &p.value_summary).collect::<Vec<_>>()
    );

    // Regression 2: HomoscedasticityPlot on OneWayAnova with MultipleVariablesTable treats each
    // selected numeric column as a group (mirroring `extract_numeric_columns`), skipping Categorical/Label.
    let mut mv_anova = MultipleVariablesTable::new(4, 5)?;
    mv_anova.variables[0].title = String::from("GroupA");
    mv_anova.variables[0].lock_role(VariableRole::Continuous);
    mv_anova.variables[1].title = String::from("GroupB");
    mv_anova.variables[1].lock_role(VariableRole::Continuous);
    mv_anova.variables[2].title = String::from("GroupC");
    mv_anova.variables[2].lock_role(VariableRole::Continuous);
    mv_anova.variables[3].title = String::from("BatchTag");
    mv_anova.variables[3].lock_role(VariableRole::Categorical);
    for r in 0..5 {
        mv_anova.variables[0].cells[r] = Cell::number(10.0 + r as f64 * 0.5);
        mv_anova.variables[1].cells[r] = Cell::number(20.0 + r as f64 * 1.5);
        mv_anova.variables[2].cells[r] = Cell::number(35.0 + r as f64 * 3.0);
        mv_anova.variables[3].cells[r] = Cell::text(if r % 2 == 0 { "X" } else { "Y" });
    }
    let ds_mv_anova = DataSheet::new(SheetId::new("mv-oneway"), "MV One-Way", TableArchetype::MultipleVariables(mv_anova))?;
    let ow_ord = OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() };
    let an_mv_ord = AnalysisSpec::new(SheetId::new("res-mv-ord"), ds_mv_anova.id.clone(), AnalysisKind::OneWayAnova(ow_ord.clone()))?;
    let res_mv_ord = run_one_way_anova(&ds_mv_anova, &an_mv_ord, &ow_ord)?;

    let ow_log = OneWayAnovaSpec { method: OneWayMethod::LognormalOrdinary, ..Default::default() };
    let mut an_mv_log = AnalysisSpec::new(SheetId::new("res-mv-log"), ds_mv_anova.id.clone(), AnalysisKind::OneWayAnova(ow_log.clone()))?;
    an_mv_log.selected_data_sets = vec![0, 2];
    let res_mv_log = run_one_way_anova(&ds_mv_anova, &an_mv_log, &ow_log)?;

    let mut doc_r2 = ProjectDocument::default();
    doc_r2.add_data_sheet(ds_mv_anova.clone())?;
    doc_r2.add_result_sheet(res_mv_ord.clone())?;
    doc_r2.add_result_sheet(res_mv_log.clone())?;

    let g_mv_ord = diag_graph("g-mv-homo-ord", &ds_mv_anova, res_mv_ord.id.clone(), DiagnosticPlotKind::HomoscedasticityPlot)?;
    let s_mv_ord = compile_checked_deterministic(&g_mv_ord, &doc_r2, "mv-oneway-ordinary-homoscedasticity")?;
    assert!(s_mv_ord.warnings.is_empty(), "mv one-way ordinary warnings: {:?}", s_mv_ord.warnings);
    assert_eq!(s_mv_ord.plotted_points.len(), 15, "expected 3 numeric columns x 5 rows = 15 points");
    assert!(s_mv_ord.plotted_points.iter().any(|p| p.series_label == "GroupA"));
    assert!(s_mv_ord.plotted_points.iter().any(|p| p.series_label == "GroupB"));
    assert!(s_mv_ord.plotted_points.iter().any(|p| p.series_label == "GroupC"));
    assert!(s_mv_ord.plotted_points.iter().all(|p| p.series_label != "X" && p.series_label != "Y"));

    let g_mv_log = diag_graph("g-mv-homo-log", &ds_mv_anova, res_mv_log.id.clone(), DiagnosticPlotKind::HomoscedasticityPlot)?;
    let s_mv_log = compile_checked_deterministic(&g_mv_log, &doc_r2, "mv-oneway-lognormal-homoscedasticity")?;
    assert!(s_mv_log.warnings.is_empty(), "mv one-way lognormal warnings: {:?}", s_mv_log.warnings);
    assert_eq!(s_mv_log.plotted_points.len(), 10, "expected 2 selected numeric columns x 5 rows = 10 points");
    assert!(s_mv_log.plotted_points.iter().all(|p| p.series_label == "GroupA" || p.series_label == "GroupC"));
    Ok(())
}

#[test]
fn wave3b_regression_param_corr_missing_diag_and_direct_distribution_legend() -> TestResult {
    // Regression 3: ParameterCorrelationHeatmap must NOT misclassify a k×k raw MV table with
    // all-None diagonal and values in [-1, 1] as an already-computed correlation matrix.
    let mut mv_miss_diag = MultipleVariablesTable::new(3, 3)?;
    mv_miss_diag.variables[0].title = String::from("X1");
    mv_miss_diag.variables[1].title = String::from("X2");
    mv_miss_diag.variables[2].title = String::from("X3");
    let raw_rows: [[Option<f64>; 3]; 3] = [[None, Some(0.2), Some(-0.4)], [Some(0.8), None, Some(0.5)], [Some(-0.1), Some(0.9), None]];
    for (r, row) in raw_rows.iter().enumerate() {
        for (c, val) in row.iter().enumerate() {
            if let Some(v) = val {
                mv_miss_diag.variables[c].cells[r] = Cell::number(*v);
            }
        }
    }
    let ds_miss = DataSheet::new(SheetId::new("mv-miss-diag"), "Missing Diag Raw", TableArchetype::MultipleVariables(mv_miss_diag))?;
    let mut doc_r3 = ProjectDocument::default();
    doc_r3.add_data_sheet(ds_miss.clone())?;
    let mut g_r3 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-corr-miss-diag"), &ds_miss)?;
    g_r3.initialized = true;
    g_r3.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ParameterCorrelationHeatmap);
    g_r3.spec.canvas_size_pt = SizePt::new(380.0, 320.0);
    let s_r3 = compile_checked_deterministic(&g_r3, &doc_r3, "param-corr-missing-diag-raw")?;
    assert!(s_r3.warnings.is_empty(), "missing diag corr warnings: {:?}", s_r3.warnings);
    let r3_texts = scene_texts(&s_r3);
    let ones_count = r3_texts.iter().filter(|t| t.as_str() == "1.00").count();
    assert!(ones_count >= 3, "computed correlation matrix should have 1.00 diagonal cells, got texts: {r3_texts:?}");
    assert!(
        !r3_texts.iter().any(|t| t == "0.20" || t == "0.80"),
        "should compute correlation matrix rather than plotting raw asymmetric off-diagonals: {r3_texts:?}"
    );

    // Regression 4: XY §6.2 distribution legend swatch shares `shade_accent_color` (switching to
    // palette.color_at(2) when primary == palette.color_at(1)), and direct `analyzable_data`
    // continuous distributions show a solid line without marker in the legend matching the plot.
    let mut xy_seed = XyTable::new(SubcolumnMode::Single, 1, 2)?;
    xy_seed.x_cells[0][0] = Cell::number(0.0);
    xy_seed.x_cells[1][0] = Cell::number(1.0);
    xy_seed.data_sets[0].cells[0][0] = Cell::number(0.1);
    xy_seed.data_sets[0].cells[1][0] = Cell::number(0.2);
    let ds_seed = DataSheet::new(SheetId::new("xy-r4-seed"), "Seed", TableArchetype::Xy(xy_seed))?;
    let mut nl_r4 = NonlinearFitSpec::new("plot_distribution");
    nl_r4.plot_distribution = Some(TheoreticalDistributionSpec {
        family: TheoreticalDistributionFamily::Normal,
        parameters: vec![0.0, 1.0],
        parameter_hooks: Vec::new(),
        cumulative: false,
        tail_shade: DistributionTailShade::UpperTail { cutoff: 1.645 },
    });
    let an_r4 = AnalysisSpec::new(SheetId::new("res-r4-norm"), ds_seed.id.clone(), AnalysisKind::NonlinearRegression(nl_r4))?;
    let res_r4 = execute_fit_analysis(&an_r4, &ds_seed, &HookContext::default())?;
    let mut doc_r4 = ProjectDocument::default();
    doc_r4.add_data_sheet(ds_seed.clone())?;
    doc_r4.add_result_sheet(res_r4.clone())?;

    let mut g_r4 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-r4-direct-dist"), &ds_seed)?;
    g_r4.initialized = true;
    g_r4.spec.canvas_size_pt = SizePt::new(440.0, 290.0);
    g_r4.spec.palette = PaletteId::OkabeIto;
    let c1 = PaletteId::OkabeIto.color_at(1);
    let c2 = PaletteId::OkabeIto.color_at(2);
    assert_ne!(c1, c2);
    g_r4.spec.primary_source_sheet_id = res_r4.id.clone();
    g_r4.spec.legend.visible = true;
    // Direct `analyzable_data` continuous distribution with default marker-only GDO whose color == palette.color_at(1).
    g_r4.spec.series = vec![SeriesSpec {
        source_sheet_id: res_r4.id.clone(),
        data_set_index: 0,
        gdo: GraphicalDataObject::ScatterAndLine {
            marker: Some(curvebook_palette::MarkerStyle {
                shape: curvebook_palette::MarkerShape::Circle,
                fill_mode: curvebook_palette::MarkerFillMode::Filled,
                size_pt: 5.0,
                fill_color: c1,
                stroke_color: c1,
                stroke_width_pt: 0.75,
            }),
            line: None,
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        },
        show_raw_data: true,
        legend_label: Some(String::from("Normal PDF")),
        regression_overlay: None,
        ..g_r4.spec.series[0].clone()
    }];
    let s_r4 = compile_checked_deterministic(&g_r4, &doc_r4, "direct-dist-legend-accent-and-line")?;
    assert!(s_r4.warnings.is_empty(), "direct dist legend warnings: {:?}", s_r4.warnings);

    // Shaded tail polygon inside clip rect must use palette.color_at(2) (since primary == palette.color_at(1)).
    let rendered_tail_uses_c2 = s_r4.primitives.iter().any(|p| {
        matches!(p, ScenePrimitive::Path { path, fill: Some(f), stroke: None, clip: Some(_) }
            if f.color.r == c2.r && f.color.g == c2.g && f.color.b == c2.b && f.color.a > 0 && f.color.a < 255
            && path.commands.len() >= 5 && matches!(path.commands.last(), Some(PathCmd::Close)))
    });
    assert!(rendered_tail_uses_c2, "rendered tail polygon should switch to palette.color_at(2)");

    // Unclipped legend swatch rect must also use palette.color_at(2) (matching the rendered tail polygon).
    let legend_swatch_uses_c2 = s_r4.primitives.iter().any(|p| {
        matches!(p, ScenePrimitive::Path { fill: Some(f), stroke: Some(st), clip: None, .. }
            if f.color.r == c2.r && f.color.g == c2.g && f.color.b == c2.b
            && st.color.r == c2.r && st.color.g == c2.g && st.color.b == c2.b)
    });
    assert!(legend_swatch_uses_c2, "auto-shade legend swatch must match rendered shade_accent_color (palette.color_at(2))");

    // Unclipped legend sample for the continuous direct-distribution PDF must draw a solid line in `c1` and NO marker in `c1`.
    let legend_line_uses_c1 = s_r4.primitives.iter().any(|p| {
        matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: None }
            if st.color == c1 && path.commands.len() == 2)
    });
    assert!(legend_line_uses_c1, "direct continuous distribution legend must draw a line segment in curve color");
    let legend_marker_uses_c1 = s_r4.primitives.iter().any(|p| {
        matches!(p, ScenePrimitive::Path { fill: Some(f), clip: None, .. }
            if f.color == c1)
    });
    assert!(!legend_marker_uses_c1, "direct continuous distribution legend must not emit a scatter marker when no markers are drawn");

    Ok(())
}

#[test]
fn cox_ph_baseline_and_covariate_survival_curves_compile() -> TestResult {
    let mut mv = MultipleVariablesTable::new(4, 10)?;
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[2].title = String::from("Dose");
    mv.variables[3].title = String::from("Arm");
    mv.variables[3].lock_role(VariableRole::Categorical);

    let data = [
        (2.0_f64, 1.0_f64, 10.0_f64, "Ctrl"),
        (4.0, 1.0, 12.0, "Ctrl"),
        (6.0, 0.0, 14.0, "Ctrl"),
        (8.0, 1.0, 18.0, "Ctrl"),
        (10.0, 1.0, 20.0, "Ctrl"),
        (5.0, 1.0, 22.0, "Drug"),
        (9.0, 0.0, 25.0, "Drug"),
        (13.0, 1.0, 28.0, "Drug"),
        (16.0, 1.0, 32.0, "Drug"),
        (21.0, 0.0, 35.0, "Drug"),
    ];
    for (r, (t, st, dose, arm)) in data.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(t);
        mv.variables[1].cells[r] = Cell::number(st);
        mv.variables[2].cells[r] = Cell::number(dose);
        mv.variables[3].cells[r] = Cell::text(arm);
    }

    let ds = DataSheet::new(SheetId::new("surv-mv"), "Cox Trial", TableArchetype::MultipleVariables(mv))?;
    let cox_spec = SurvivalAnalysisSpec::CoxProportionalHazards {
        time_column: 0,
        status_column: 1,
        predictor_columns: vec![2, 3],
        reference_levels: vec![(3, String::from("Ctrl"))],
        tie_method: CoxTieMethod::Breslow,
        formula: None,
        covariate_profiles: Vec::new(),
        nested_comparison: None,
        emit_cox_snell_residuals: false,
        ci_method: Default::default(),
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
    };
    let analysis_spec = AnalysisSpec::new(SheetId::new("res-cox"), ds.id.clone(), AnalysisKind::Survival(cox_spec.clone()))?;
    let cox_res = run_survival_analysis(&ds, &analysis_spec, &cox_spec)?;
    assert!(cox_res.fitted_curves.len() >= 3, "expected baseline + 2 covariate curves");

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(cox_res.clone())?;

    for (gid, source_id) in [("g-cox-ds", ds.id.clone()), ("g-cox-res", cox_res.id.clone())] {
        let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new(gid), &ds)?;
        graph.initialized = true;
        graph.spec.primary_source_sheet_id = source_id;
        graph.spec.kind = GraphKind::Survival;
        graph.spec.survival_number_at_risk = true;

        let scene = compile_graph(&graph, &doc)?;
        assert!(
            !scene.warnings.iter().any(|w| w.code == "empty_survival_data"),
            "unexpected empty_survival_data warning for `{gid}`: {:?}",
            scene.warnings
        );

        let texts = scene_texts(&scene);
        assert!(texts.iter().any(|t| t == "Baseline"), "missing Baseline legend label in {texts:?}");
        assert!(texts.iter().any(|t| t == "Dose"), "missing Dose covariate legend label in {texts:?}");
        assert!(texts.iter().any(|t| t.contains("Arm[Drug vs Ctrl]")), "missing categorical covariate label in {texts:?}");
        assert!(!texts.iter().any(|t| t.contains("Number at risk")), "Cox overlay should not draw zeroed KM risk table: {texts:?}");

        let step_paths = scene
            .primitives
            .iter()
            .filter(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() >= 4))
            .count();
        assert!(step_paths >= 3, "expected >= 3 Cox step curves for `{gid}`, got {step_paths}");
    }
    Ok(())
}

#[test]
fn glm_linear_poisson_logistic_residuals_and_qq_compile() -> TestResult {
    let mut mv = MultipleVariablesTable::new(4, 12)?;
    mv.variables[0].title = String::from("X1");
    mv.variables[1].title = String::from("Y_lin");
    mv.variables[2].title = String::from("Y_pois");
    mv.variables[3].title = String::from("Y_bin");

    let rows = [
        (0.5_f64, 2.2_f64, 2.0_f64, 0.0_f64),
        (1.0, 3.1, 3.0, 0.0),
        (1.5, 4.4, 3.0, 0.0),
        (2.0, 4.9, 5.0, 1.0),
        (2.5, 6.2, 6.0, 0.0),
        (3.0, 6.8, 7.0, 0.0),
        (3.5, 8.3, 9.0, 1.0),
        (4.0, 9.1, 10.0, 1.0),
        (4.5, 9.8, 12.0, 0.0),
        (5.0, 11.4, 15.0, 1.0),
        (5.5, 12.1, 17.0, 1.0),
        (6.0, 13.5, 20.0, 1.0),
    ];
    for (r, (x, y_l, y_p, y_b)) in rows.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(y_l);
        mv.variables[2].cells[r] = Cell::number(y_p);
        mv.variables[3].cells[r] = Cell::number(y_b);
    }

    let ds = DataSheet::new(SheetId::new("glm-mv"), "GLM Diagnostics", TableArchetype::MultipleVariables(mv))?;

    for (suffix, family, resp_col, expect_tab_id) in [
        ("lin", GlmFamily::Linear, 1usize, "glm-linear-residuals"),
        ("pois", GlmFamily::Poisson, 2usize, "glm-poisson-residuals"),
        ("log", GlmFamily::Logistic, 3usize, "glm-logistic-predictions"),
    ] {
        let glm_spec = GlmSpec {
            family,
            response_column: resp_col,
            predictor_columns: vec![0],
            reference_levels: Vec::new(),
            compute_vif: false,
            ..Default::default()
        };
        let spec =
            AnalysisSpec::new(SheetId::new(format!("res-glm-{suffix}")), ds.id.clone(), AnalysisKind::GeneralizedLinearModel(glm_spec.clone()))?;
        let res = run_glm_analysis(&ds, &spec, &glm_spec)?;
        assert!(res.tabs.iter().any(|t| t.id == expect_tab_id), "missing expected tab `{expect_tab_id}`");

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone())?;
        doc.add_result_sheet(res.clone())?;

        for kind in [DiagnosticPlotKind::ResidualPlot, DiagnosticPlotKind::NormalQqPlot] {
            for (link_tag, source_id) in [("res", res.id.clone()), ("ds", ds.id.clone())] {
                let mut g = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{suffix}-{link_tag}")), &ds)?;
                g.initialized = true;
                g.spec.primary_source_sheet_id = source_id;
                g.spec.kind = GraphKind::Diagnostic(kind);

                let scene = compile_graph(&g, &doc)?;
                assert!(!scene.warnings.iter().any(|w| w.code.starts_with("empty_")), "unexpected empty warning on {suffix}/{kind:?}/{link_tag}");

                let point_count = scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), clip: Some(_), .. })).count();
                assert!(point_count >= 12, "expected >= 12 plotted points for {suffix}/{kind:?}/{link_tag}, got {point_count}");

                let has_dashed_ref = scene.primitives.iter().any(|p| {
                    matches!(p, ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if path.commands.len() == 2 && st.dash == LineDashStyle::Dashed)
                });
                assert!(has_dashed_ref, "expected dashed reference line on {suffix}/{kind:?}/{link_tag}");

                if family == GlmFamily::Logistic && kind == DiagnosticPlotKind::ResidualPlot {
                    // Response residuals (Observed Y - Predicted probability) must span negative values too,
                    // while fitted probabilities stay within [0, 1].
                    let has_negative_y_tick =
                        scene_texts(&scene).iter().any(|t| t.starts_with('-') && t.trim_start_matches('-').parse::<f64>().is_ok());
                    assert!(has_negative_y_tick, "expected negative response residual ticks for logistic GLM residual plot");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn heatmap_uses_linked_clustering_distance_and_linkage() -> TestResult {
    // Craft 4 rows where Euclidean/Ward pairs R_small_pos ([1,2,3]) with R_small_neg ([3,2,1]),
    // whereas Pearson/Complete pairs R_small_pos ([1,2,3]) with R_scaled_pos ([100,200,300]) (r = +1.0).
    let mut mv = MultipleVariablesTable::new(4, 4)?;
    mv.variables[0].title = String::from("Sample");
    mv.variables[0].lock_role(VariableRole::Label);
    mv.variables[1].title = String::from("F1");
    mv.variables[2].title = String::from("F2");
    mv.variables[3].title = String::from("F3");

    let matrix = [
        ("RowSmallPos", [1.0_f64, 2.0_f64, 3.0_f64]),
        ("RowMid", [10.0, 15.0, 12.0]),
        ("RowSmallNeg", [3.0, 2.0, 1.0]),
        ("RowScaledPos", [100.0, 200.0, 300.0]),
    ];
    for (r, (lbl, vals)) in matrix.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(lbl);
        mv.variables[1].cells[r] = Cell::number(vals[0]);
        mv.variables[2].cells[r] = Cell::number(vals[1]);
        mv.variables[3].cells[r] = Cell::number(vals[2]);
    }

    let ds = DataSheet::new(SheetId::new("hm-clust-ds"), "Patterns", TableArchetype::MultipleVariables(mv))?;

    let row_y_order = |scene: &ChartScene| -> Vec<String> {
        let mut labels: Vec<(f64, String)> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => {
                    let s = t.rich.plain_text();
                    s.starts_with("Row").then_some((t.anchor_pt.y, s))
                }
                _ => None,
            })
            .collect();
        labels.sort_by(|a, b| a.0.total_cmp(&b.0));
        labels.into_iter().map(|(_, s)| s).collect()
    };

    // 1. Default fallback (no Clustering ResultSheet): Euclidean / Ward.
    let mut doc_default = ProjectDocument::default();
    doc_default.add_data_sheet(ds.clone())?;
    let mut g_default = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hm-default"), &ds)?;
    g_default.initialized = true;
    g_default.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let scene_default = compile_graph(&g_default, &doc_default)?;
    let order_default = row_y_order(&scene_default);
    assert_eq!(order_default.len(), 4);
    let idx = |ord: &[String], name: &str| ord.iter().position(|s| s == name).unwrap() as isize;
    assert_eq!(
        (idx(&order_default, "RowSmallPos") - idx(&order_default, "RowSmallNeg")).abs(),
        1,
        "Euclidean/Ward fallback should pair RowSmallPos & RowSmallNeg: {order_default:?}"
    );

    // 2. Linked Clustering ResultSheet (Pearson / Complete): RowSmallPos & RowScaledPos must become adjacent.
    let clust_spec = MultivariateSpec::Clustering {
        k_means_k: Some(2),
        distance: ClusterDistance::Pearson,
        linkage: ClusterLinkage::Complete,
        k_sweep_max: None,
        consensus_optimal_k: false,
        kmeans_algorithm: Default::default(),
        cluster_direction: Default::default(),
        cut_height: None,
        emit_anova_tab: false,
    };
    let mut analysis = AnalysisSpec::new(SheetId::new("res-clust-pearson"), ds.id.clone(), AnalysisKind::Multivariate(clust_spec.clone()))?;
    analysis.selected_data_sets = vec![1, 2, 3];
    let clust_res = run_multivariate_analysis(&ds, &analysis, &clust_spec)?;

    let mut doc_clust = ProjectDocument::default();
    doc_clust.add_data_sheet(ds.clone())?;
    doc_clust.add_result_sheet(clust_res.clone())?;

    for (gid, src) in [("g-hm-upstream", ds.id.clone()), ("g-hm-direct", clust_res.id.clone())] {
        let mut g = GraphSheet::new_uninitialized_for_data(SheetId::new(gid), &ds)?;
        g.initialized = true;
        g.spec.primary_source_sheet_id = src;
        g.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
        let scene = compile_graph(&g, &doc_clust)?;
        let order = row_y_order(&scene);
        assert_eq!(
            (idx(&order, "RowSmallPos") - idx(&order, "RowScaledPos")).abs(),
            1,
            "Pearson/Complete clustering ({gid}) must pair RowSmallPos & RowScaledPos: {order:?}"
        );
        let texts = scene_texts(&scene);
        assert!(texts.iter().any(|t| t == "Clustered: Pearson / Complete"), "missing clustering cue for {gid}: {texts:?}");
        let dendro_segments = scene
            .primitives
            .iter()
            .filter(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } if path.commands.len() == 4 && matches!(path.commands.first(), Some(PathCmd::MoveTo(_)))))
            .count();
        assert!(dendro_segments >= 3, "expected >= 3 dendrogram merge branches for {gid}, got {dendro_segments}");
    }
    Ok(())
}

#[test]
fn fa_sec09_09_survival_censoring_nan_and_contingency_log() -> TestResult {
    let (mut doc, ds, _gs) = simple_xy_doc()?;

    // 1. NAR table with events == 0 and unchanged n_at_risk must emit ZERO censoring ticks;
    //    NaN/Inf time/survival points in fitted_curves must be filtered before max_time & drawing.
    let mut km_res = ResultSheet::new(AnalysisSpec::new(
        SheetId::new("km-nar"),
        ds.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            asymmetrical_greenwood_ci: false,
            log_rank_mantel_cox: false,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
        }),
    )?)?;
    km_res.status = ResultStatus::UpToDate;
    km_res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("km"),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 0.0, y: 1.0, ci_lower: Some(1.0), ci_upper: Some(1.0), pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 5.0, y: 0.8, ci_lower: Some(0.5), ci_upper: Some(0.95), pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: f64::NAN, y: 0.5, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: f64::INFINITY, y: 0.1, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    km_res.tabs.push(ResultTab {
        id: String::from("nar"),
        title: String::from("Number at Risk"),
        kind: ResultTabKind::NumberAtRisk,
        column_headers: vec![String::from("Cohort"), String::from("Time"), String::from("AtRisk"), String::from("Events")],
        row_labels: vec![String::from("t0"), String::from("t5")],
        rows: vec![
            vec![
                ResultCell::Text(String::from("Arm A")),
                ResultCell::Number { value: 0.0, prefix: None, units: None },
                ResultCell::Number { value: 10.0, prefix: None, units: None },
                ResultCell::Number { value: 0.0, prefix: None, units: None },
            ],
            vec![
                ResultCell::Text(String::from("Arm A")),
                ResultCell::Number { value: 5.0, prefix: None, units: None },
                ResultCell::Number { value: 10.0, prefix: None, units: None },
                ResultCell::Number { value: 0.0, prefix: None, units: None },
            ],
        ],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(km_res)?;

    let mut g_km = GraphSheet::new_uninitialized_for_data(SheetId::new("g-km-nar"), &ds)?;
    g_km.spec.kind = GraphKind::Survival;
    g_km.spec.primary_source_sheet_id = SheetId::new("km-nar");
    let km_scene = compile_graph(&g_km, &doc)?;
    assert!(all_points_finite(&km_scene));
    let censor_ticks = km_scene
        .primitives
        .iter()
        .filter(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() == 2 => {
                matches!((path.commands.first(), path.commands.get(1)), (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) if (a.x - b.x).abs() < 1e-6 && ((b.y - a.y).abs() - 7.0).abs() < 0.5)
            }
            _ => false,
        })
        .count();
    assert_eq!(censor_ticks, 0, "no spurious censor ticks expected when events=0 and n_at_risk unchanged");

    // 2. Stacked Contingency on Log10 must still draw bottom slice (acc=0 -> top) and warn log_axis_floor_clip.
    let mut cont = ContingencyTable::new(2, 2)?;
    cont.row_titles = vec![String::from("Cat A"), String::from("Cat B")];
    cont.data_sets[0].cells[0][0] = Cell::number(15.0);
    cont.data_sets[1].cells[0][0] = Cell::number(25.0);
    cont.data_sets[0].cells[1][0] = Cell::number(10.0);
    cont.data_sets[1].cells[1][0] = Cell::number(30.0);
    let cont_ds = DataSheet::new(SheetId::new("cont-log"), "ContLog", TableArchetype::Contingency(cont))?;
    doc.add_data_sheet(cont_ds.clone())?;

    let mut g_lin = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cont-lin"), &cont_ds)?;
    g_lin.spec.kind = GraphKind::Contingency;
    g_lin.spec.grouped_arrangement = GroupedArrangement::Stacked;
    let lin_scene = compile_graph(&g_lin, &doc)?;
    let lin_bars = lin_scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), clip: Some(_), .. })).count();

    let mut g_log = g_lin;
    g_log.spec.y_axis.segments[0].scale = AxisScale::Log10;
    g_log.spec.y_axis.segments[0].min = Some(1.0);
    g_log.spec.y_axis.segments[0].max = Some(100.0);
    let log_scene = compile_graph(&g_log, &doc)?;
    let log_bars = log_scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), clip: Some(_), .. })).count();
    assert_eq!(log_bars, lin_bars, "stacked Log10 contingency dropped bottom slices");
    assert!(log_scene.warnings.iter().any(|w| w.code == "log_axis_floor_clip"));
    Ok(())
}

#[test]
fn fa_sec09_10_forest_margin_log_floor_and_reciprocal_overlay() -> TestResult {
    // 1. Forest plot with legend.visible = false + wide CI strings reserves right margin so text stays within width_pt,
    //    clamps non-positive lower bound on Log10, and places missing estimate at geometric midpoint.
    let mut g_tbl = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 2)?;
    g_tbl.row_titles = vec![String::from("Study Alpha"), String::from("Study Beta")];
    // Row 0: est=1.5, lower=-0.2 (non-positive -> log_axis_floor_clip), upper=3.0
    g_tbl.data_sets[0].cells[0] = vec![Cell::number(1.5), Cell::number(-0.2), Cell::number(3.0)];
    // Row 1: missing est (empty), lower=0.25, upper=4.0 -> geometric midpoint sqrt(0.25*4) = 1.0
    g_tbl.data_sets[0].cells[1] = vec![Cell::empty(), Cell::number(0.25), Cell::number(4.0)];
    let f_ds = DataSheet::new(SheetId::new("f-ds"), "Forest", TableArchetype::Grouped(g_tbl))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(f_ds.clone())?;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f"), &f_ds)?;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs.spec.legend.visible = false;
    gs.spec.x_axis.segments[0].scale = AxisScale::Log10;
    gs.spec.x_axis.segments[0].min = Some(0.1);
    gs.spec.x_axis.segments[0].max = Some(10.0);
    let scene = compile_graph(&gs, &doc)?;
    assert!(all_points_finite(&scene));
    assert!(scene.warnings.iter().any(|w| w.code == "log_axis_floor_clip"));
    assert!(scene.plot_rect_pt.right() < scene.width_pt - 50.0, "ForestPlot must reserve right margin for CI text even when legend is hidden");
    let ci_texts: Vec<_> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text().contains('[') && t.rich.plain_text().contains(']') => Some(t),
            _ => None,
        })
        .collect();
    assert!(!ci_texts.is_empty());
    for t in &ci_texts {
        assert!(t.anchor_pt.x <= scene.width_pt, "CI text anchor {} exceeded width {}", t.anchor_pt.x, scene.width_pt);
    }

    // 2. XY Reciprocal scale FittedCurveOverlay spanning zero (-5..=5) resamples positive [1..=5] cleanly.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    for (r, (x, y)) in [(1.0, 2.0), (2.5, 4.0), (5.0, 8.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let xy_ds = DataSheet::new(SheetId::new("xy-rec"), "Recip", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(xy_ds.clone())?;
    let mut fit_res = ResultSheet::new(AnalysisSpec::new(
        SheetId::new("res-rec"),
        xy_ds.id.clone(),
        AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("linear")),
    )?)?;
    fit_res.status = ResultStatus::UpToDate;
    fit_res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("line"),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: -5.0, y: 2.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 5.0, y: 8.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    doc.add_result_sheet(fit_res)?;

    let mut g_rec = GraphSheet::new_uninitialized_for_data(SheetId::new("g-rec"), &xy_ds)?;
    g_rec.spec.x_axis.segments[0].scale = AxisScale::Reciprocal;
    g_rec.spec.x_axis.segments[0].min = Some(1.0);
    g_rec.spec.x_axis.segments[0].max = Some(5.0);
    g_rec.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-rec"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let rec_scene = compile_graph(&g_rec, &doc)?;
    let has_overlay = rec_scene
        .primitives
        .iter()
        .any(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() == 256));
    assert!(has_overlay, "zero-spanning curve overlay should still render positive [1, 5] Reciprocal domain");
    Ok(())
}

fn compile_column_heatmap(rows: &[[Option<Cell>; 3]]) -> TestRes<ChartScene> {
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, rows.len())?;
    table.data_sets[0].title = String::from("C1");
    table.data_sets[1].title = String::from("C2");
    table.data_sets[2].title = String::from("C3");
    for (r, row) in rows.iter().enumerate() {
        for (c, cell_opt) in row.iter().enumerate() {
            if let Some(cell) = cell_opt {
                table.data_sets[c].cells[r][0] = cell.clone();
            }
        }
    }
    let ds = DataSheet::new(SheetId::new("col_hm"), "HM", TableArchetype::Column(table))?;
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let mut doc = make_doc("HM")?;
    doc.add_data_sheet(ds)?;
    let graph = GraphSheet {
        id: SheetId::new("g_hm"),
        title: String::from("HM"),
        initialized: true,
        spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.add_graph_sheet(graph.clone())?;
    Ok(compile_graph(&graph, &doc)?)
}

#[test]
fn r1_x2_07_heatmap_missing_and_excluded_cells_not_coerced_to_zero() -> TestRes {
    let missing_rows = [
        [Some(Cell::number(10.0)), Some(Cell::number(20.0)), Some(Cell::number(30.0))],
        [Some(Cell::number(40.0)), Some(Cell::number(50.0)), Some(Cell::number(60.0))],
        [Some(Cell::number(70.0)), Some(Cell::number(80.0)), Some(Cell::number(90.0))],
        [Some(Cell::number(100.0)), None, Some(Cell::number(120.0))],
    ];
    let zero_rows = [
        [Some(Cell::number(10.0)), Some(Cell::number(20.0)), Some(Cell::number(30.0))],
        [Some(Cell::number(40.0)), Some(Cell::number(50.0)), Some(Cell::number(60.0))],
        [Some(Cell::number(70.0)), Some(Cell::number(80.0)), Some(Cell::number(90.0))],
        [Some(Cell::number(100.0)), Some(Cell::number(0.0)), Some(Cell::number(120.0))],
    ];
    let excluded_rows = [
        [Some(Cell::number(10.0)), Some(Cell::number(20.0)), Some(Cell::number(30.0))],
        [Some(Cell::number(40.0)), Some(Cell::number(50.0)), Some(Cell::number(60.0))],
        [Some(Cell::number(70.0)), Some(Cell::number(80.0)), Some(Cell::number(90.0))],
        [Some(Cell::number(100.0)), Some(Cell::excluded_number(0.0)), Some(Cell::number(120.0))],
    ];

    let missing_scene = compile_column_heatmap(&missing_rows)?;
    let zero_scene = compile_column_heatmap(&zero_rows)?;
    let excluded_scene = compile_column_heatmap(&excluded_rows)?;

    assert_ne!(missing_scene.primitives, zero_scene.primitives, "missing heatmap cell must differ from 0.0");
    assert_eq!(excluded_scene.primitives, missing_scene.primitives, "excluded cell must render like missing cell");
    assert!(solid_fill_path_count(&missing_scene) < solid_fill_path_count(&zero_scene), "missing cell must not emit a solid colormap fill rect");

    let missing_texts = scene_texts(&missing_scene);
    let zero_texts = scene_texts(&zero_scene);
    assert!(missing_texts.iter().any(|t| t == "10"), "colorbar min should stay 10, got {missing_texts:?}");
    assert!(!missing_texts.iter().any(|t| t == "0"), "missing cell must not stretch colorbar min to 0");
    assert!(zero_texts.iter().any(|t| t == "0"), "explicit 0.0 cell should set colorbar min to 0");

    // Diverging domain where 0.0 is strictly inside [-10, 10] must STILL render missing cells distinctly.
    let diverging_missing =
        [[Some(Cell::number(-10.0)), Some(Cell::number(5.0)), Some(Cell::number(10.0))], [Some(Cell::number(2.0)), None, Some(Cell::number(-4.0))]];
    let diverging_zero = [
        [Some(Cell::number(-10.0)), Some(Cell::number(5.0)), Some(Cell::number(10.0))],
        [Some(Cell::number(2.0)), Some(Cell::number(0.0)), Some(Cell::number(-4.0))],
    ];
    let div_miss_scene = compile_column_heatmap(&diverging_missing)?;
    let div_zero_scene = compile_column_heatmap(&diverging_zero)?;
    assert_ne!(
        div_miss_scene.primitives, div_zero_scene.primitives,
        "missing cell must remain distinct from 0.0 even inside symmetric diverging range"
    );

    // All-missing heatmap must warn cleanly and emit empty open frame.
    let all_missing_scene = compile_column_heatmap(&[[None, None, None], [None, None, None]])?;
    assert!(all_missing_scene.warnings.iter().any(|w| w.code == "empty_heatmap"));
    Ok(())
}

#[test]
fn r1_x2_07_heatmap_pairwise_complete_clustering_and_grouped_and_correlation_missing() -> TestRes {
    // 1. MultipleVariables table with Euclidean/Ward clustering where row "A2" has one missing value.
    // Pairwise-complete Euclidean puts "A2" (100, None, 100) next to "A1" (100, 100, 100), NOT "C5" (45, 45, 45).
    let mut mv = MultipleVariablesTable::new(4, 4)?;
    mv.variables[0].title = String::from("Label");
    mv.variables[0].role = VariableRole::Label;
    for (i, &lbl) in ["A1", "B0", "A2", "C5"].iter().enumerate() {
        mv.variables[0].cells[i] = Cell::text(lbl);
    }
    for c in 1..=3 {
        mv.variables[c].title = format!("F{c}");
        mv.variables[c].role = VariableRole::Continuous;
        mv.variables[c].cells[0] = Cell::number(100.0);
        mv.variables[c].cells[1] = Cell::number(0.0);
        mv.variables[c].cells[3] = Cell::number(45.0);
    }
    mv.variables[1].cells[2] = Cell::number(100.0);
    mv.variables[2].cells[2] = Cell::empty();
    mv.variables[3].cells[2] = Cell::number(100.0);

    let ds_mv = DataSheet::new(SheetId::new("mv_hm"), "MV HM", TableArchetype::MultipleVariables(mv))?;
    let mut spec_mv = GraphSpec::default_for_data_sheet(&ds_mv);
    spec_mv.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let cl_spec = AnalysisSpec::new(
        SheetId::new("res_cluster"),
        SheetId::new("mv_hm"),
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: None,
            distance: ClusterDistance::Euclidean,
            linkage: ClusterLinkage::Ward,
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: Default::default(),
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
    )?;
    let mut cl_res = ResultSheet::new(cl_spec)?;
    // A fresh (up-to-date) clustering result supplies the Euclidean/Ward metrics; a Dirty one is
    // ignored and, since R0.36, never replaced by a chart-side default clustering.
    cl_res.status = ResultStatus::UpToDate;

    let mut doc_mv = make_doc("MV Cluster HM")?;
    doc_mv.add_data_sheet(ds_mv)?;
    doc_mv.add_result_sheet(cl_res)?;
    let graph_mv = GraphSheet {
        id: SheetId::new("g_mv"),
        title: String::from("MV Cluster"),
        initialized: true,
        spec: spec_mv,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc_mv.add_graph_sheet(graph_mv.clone())?;
    let scene_mv = compile_graph(&graph_mv, &doc_mv)?;
    let mut ordered = [
        ("A1", find_label_y(&scene_mv, "A1").ok_or("missing A1 row label")?),
        ("B0", find_label_y(&scene_mv, "B0").ok_or("missing B0 row label")?),
        ("A2", find_label_y(&scene_mv, "A2").ok_or("missing A2 row label")?),
        ("C5", find_label_y(&scene_mv, "C5").ok_or("missing C5 row label")?),
    ];
    ordered.sort_by(|a, b| a.1.total_cmp(&b.1));
    let names: Vec<&str> = ordered.iter().map(|&(k, _)| k).collect();
    let pos_a1 = names.iter().position(|&k| k == "A1").ok_or("pos A1")?;
    let pos_a2 = names.iter().position(|&k| k == "A2").ok_or("pos A2")?;
    assert_eq!(pos_a1 / 2, pos_a2 / 2, "pairwise-complete clustering should pair A2 into the same first clade as A1 (order={names:?})");
    assert_eq!(pos_a1.abs_diff(pos_a2), 1, "A1 and A2 should be adjacent in dendrogram order (order={names:?})");

    // 2. Disjoint missing rows must skip clustering cleanly with a warning instead of failing/coercing.
    let disjoint_scene = compile_column_heatmap(&[[Some(Cell::number(10.0)), None, None], [None, Some(Cell::number(20.0)), None]])?;
    assert!(
        disjoint_scene.warnings.iter().any(|w| w.code == "clustering_skipped_missing_data"),
        "expected clustering_skipped_missing_data warning, got {:?}",
        disjoint_scene.warnings
    );

    // 3. Grouped table with all-excluded replicates in one cell must differ from 0.0.
    let mut g_miss = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    let mut g_zero = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    for g in [&mut g_miss, &mut g_zero] {
        g.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(12.0)];
        g.data_sets[1].cells[0] = vec![Cell::number(20.0), Cell::number(22.0)];
        g.data_sets[0].cells[1] = vec![Cell::number(30.0), Cell::number(32.0)];
    }
    g_miss.data_sets[1].cells[1] = vec![Cell::excluded_number(0.0), Cell::empty()];
    g_zero.data_sets[1].cells[1] = vec![Cell::number(0.0), Cell::number(0.0)];

    let compile_grouped = |gt: GroupedTable| -> TestRes<ChartScene> {
        let ds = DataSheet::new(SheetId::new("g_ds"), "Grp", TableArchetype::Grouped(gt))?;
        let mut spec = GraphSpec::default_for_data_sheet(&ds);
        spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
        let mut doc = make_doc("GrpHM")?;
        doc.add_data_sheet(ds)?;
        let gs = GraphSheet {
            id: SheetId::new("g_hm"),
            title: String::from("Grp"),
            initialized: true,
            spec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        doc.add_graph_sheet(gs.clone())?;
        Ok(compile_graph(&gs, &doc)?)
    };
    let grp_miss_scene = compile_grouped(g_miss)?;
    let grp_zero_scene = compile_grouped(g_zero)?;
    assert_ne!(grp_miss_scene.primitives, grp_zero_scene.primitives);

    // 4. CorrelationMatrix ResultSheet with missing ResultCell::Empty must differ from 0.0.
    let compile_corr = |missing_cell: ResultCell| -> TestRes<ChartScene> {
        let mut mv_src = MultipleVariablesTable::new(2, 2)?;
        mv_src.variables[0].cells[0] = Cell::number(1.0);
        mv_src.variables[1].cells[1] = Cell::number(2.0);
        let ds = DataSheet::new(SheetId::new("src"), "Src", TableArchetype::MultipleVariables(mv_src))?;
        let corr_spec = AnalysisSpec::new(
            SheetId::new("res_corr"),
            SheetId::new("src"),
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None }),
        )?;
        let mut res = ResultSheet::new(corr_spec)?;
        res.status = ResultStatus::UpToDate;
        res.tabs.push(ResultTab {
            id: String::from("corr"),
            title: String::from("Correlation"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("V1"), String::from("V2")],
            row_labels: vec![String::from("V1"), String::from("V2")],
            rows: vec![
                vec![ResultCell::Number { value: 1.0, prefix: None, units: None }, missing_cell.clone()],
                vec![missing_cell, ResultCell::Number { value: 1.0, prefix: None, units: None }],
            ],
            footnotes: Vec::new(),
        });
        let mut spec = GraphSpec::default_for_data_sheet(&ds);
        spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
        spec.primary_source_sheet_id = SheetId::new("res_corr");
        let mut doc = make_doc("CorrHM")?;
        doc.add_data_sheet(ds)?;
        doc.add_result_sheet(res)?;
        let gs = GraphSheet {
            id: SheetId::new("g_corr"),
            title: String::from("Corr"),
            initialized: true,
            spec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        doc.add_graph_sheet(gs.clone())?;
        Ok(compile_graph(&gs, &doc)?)
    };
    let corr_miss_scene = compile_corr(ResultCell::Empty)?;
    let corr_zero_scene = compile_corr(ResultCell::Number { value: 0.0, prefix: None, units: None })?;
    assert_ne!(corr_miss_scene.primitives, corr_zero_scene.primitives);
    Ok(())
}

#[test]
fn r1_s08_11_malformed_dendrogram_tabs_do_not_panic_under_compile_graph() {
    let poisoned_rows = vec![
        vec![
            ResultCell::Number { value: -1e300, prefix: None, units: None },
            ResultCell::Number { value: 1e300, prefix: None, units: None },
            ResultCell::Number { value: 0.4, prefix: None, units: None },
            ResultCell::Number { value: 2.0, prefix: None, units: None },
        ],
        vec![
            ResultCell::Number { value: -1.5, prefix: None, units: None },
            ResultCell::Number { value: isize::MIN as f64, prefix: None, units: None },
            ResultCell::Number { value: f64::NAN, prefix: None, units: None },
            ResultCell::Number { value: 3.0, prefix: None, units: None },
        ],
    ];

    // 1. CorrelationMatrix heatmap with poisoned `hierarchical-dendrogram` tab.
    let mut mv_corr = MultipleVariablesTable::new(3, 3).unwrap();
    for c in 0..3 {
        mv_corr.variables[c].title = format!("V{}", c + 1);
        mv_corr.variables[c].role = VariableRole::Continuous;
        for r in 0..3 {
            mv_corr.variables[c].cells[r] = Cell::number(((r * 3 + c) as f64) + 1.0);
        }
    }
    let ds_corr = DataSheet::new("d-corr", "Corr", TableArchetype::MultipleVariables(mv_corr)).unwrap();
    let corr_spec = AnalysisSpec::new(
        SheetId::new("res-corr"),
        SheetId::new("d-corr"),
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None }),
    )
    .unwrap();
    let mut corr_res = ResultSheet::new(corr_spec).unwrap();
    corr_res.status = ResultStatus::UpToDate;
    corr_res.tabs.push(ResultTab {
        id: String::from("corr"),
        title: String::from("Correlation"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("V1"), String::from("V2"), String::from("V3")],
        row_labels: vec![String::from("V1"), String::from("V2"), String::from("V3")],
        rows: vec![
            vec![
                ResultCell::Number { value: 1.0, prefix: None, units: None },
                ResultCell::Number { value: 0.4, prefix: None, units: None },
                ResultCell::Number { value: -0.2, prefix: None, units: None },
            ],
            vec![
                ResultCell::Number { value: 0.4, prefix: None, units: None },
                ResultCell::Number { value: 1.0, prefix: None, units: None },
                ResultCell::Number { value: 0.7, prefix: None, units: None },
            ],
            vec![
                ResultCell::Number { value: -0.2, prefix: None, units: None },
                ResultCell::Number { value: 0.7, prefix: None, units: None },
                ResultCell::Number { value: 1.0, prefix: None, units: None },
            ],
        ],
        footnotes: Vec::new(),
    });
    corr_res.tabs.push(ResultTab {
        id: String::from("hierarchical-dendrogram"),
        title: String::from("Dendrogram"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Left"), String::from("Right"), String::from("Distance"), String::from("Size")],
        row_labels: vec![String::from("Step 1"), String::from("Step 2")],
        rows: poisoned_rows.clone(),
        footnotes: Vec::new(),
    });
    let mut corr_doc = ProjectDocument::new("Corr Poisoned Dendro").unwrap();
    corr_doc.add_data_sheet(ds_corr.clone()).unwrap();
    corr_doc.add_result_sheet(corr_res).unwrap();
    let mut corr_graph = GraphSheet::new_uninitialized_for_data("g-corr", &ds_corr).unwrap();
    corr_graph.initialized = true;
    corr_graph.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    corr_graph.spec.primary_source_sheet_id = SheetId::new("res-corr");
    let corr_scene = compile_guarded(corr_doc, corr_graph);
    assert_all_primitives_finite(&corr_scene);

    // 2. Clustering heatmap with 130 rows (> 128 internal clustering cap) and poisoned 129-row `hierarchical-dendrogram` tab.
    let n_rows = 130usize;
    let mut mv_clust = MultipleVariablesTable::new(3, n_rows).unwrap();
    mv_clust.variables[0].role = VariableRole::Label;
    mv_clust.variables[1].role = VariableRole::Continuous;
    mv_clust.variables[2].role = VariableRole::Continuous;
    for r in 0..n_rows {
        mv_clust.variables[0].cells[r] = Cell::text(format!("R{r}"));
        mv_clust.variables[1].cells[r] = Cell::number(r as f64);
        mv_clust.variables[2].cells[r] = Cell::number((r as f64) * 2.0 + 1.0);
    }
    let ds_clust = DataSheet::new("d-cl", "Cluster", TableArchetype::MultipleVariables(mv_clust)).unwrap();
    let cl_spec = AnalysisSpec::new(
        SheetId::new("res-cl"),
        SheetId::new("d-cl"),
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: None,
            distance: ClusterDistance::Euclidean,
            linkage: ClusterLinkage::Ward,
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: Default::default(),
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
    )
    .unwrap();
    let mut cl_res = ResultSheet::new(cl_spec).unwrap();
    cl_res.status = ResultStatus::UpToDate;
    let mut bad_rows = Vec::with_capacity(n_rows - 1);
    bad_rows.push(poisoned_rows[0].clone());
    for step in 1..(n_rows - 1) {
        bad_rows.push(vec![
            ResultCell::Number { value: -((step + 1) as f64), prefix: None, units: None },
            ResultCell::Number { value: (step - 1) as f64, prefix: None, units: None },
            ResultCell::Number { value: 1.0, prefix: None, units: None },
            ResultCell::Number { value: (step + 2) as f64, prefix: None, units: None },
        ]);
    }
    cl_res.tabs.push(ResultTab {
        id: String::from("hierarchical-dendrogram"),
        title: String::from("Dendrogram"),
        kind: ResultTabKind::MainSummary,
        column_headers: Vec::new(),
        row_labels: Vec::new(),
        rows: bad_rows,
        footnotes: Vec::new(),
    });
    let mut cl_doc = ProjectDocument::new("Cluster Poisoned Dendro").unwrap();
    cl_doc.add_data_sheet(ds_clust.clone()).unwrap();
    cl_doc.add_result_sheet(cl_res).unwrap();
    let mut cl_graph = GraphSheet::new_uninitialized_for_data("g-cl", &ds_clust).unwrap();
    cl_graph.initialized = true;
    cl_graph.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let cl_scene = compile_guarded(cl_doc, cl_graph);
    assert_all_primitives_finite(&cl_scene);
}

#[test]
fn r2_s08_04_residual_and_qq_never_consume_bland_altman_pair_coords() -> TestResult {
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 6)?;
    // Values A ~ [10..15] (centered near 12.5, small OLS residuals), B = A - 1000 -> BlandAltman Diff = +1000!
    for r in 0..6 {
        let a = 10.0 + (r as f64);
        let b = a - 1000.0;
        col.data_sets[0].cells[r][0] = Cell::number(a);
        col.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ds = DataSheet::new(SheetId::new("ba-trap"), "Trap", TableArchetype::Column(col))?;
    let ba_spec = BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: false, ..BlandAltmanSpec::default() };
    let an_ba = AnalysisSpec::new(SheetId::new("res-ba-trap"), ds.id.clone(), AnalysisKind::BlandAltman(ba_spec))?;
    let res_ba = run_bland_altman_analysis(&ds, &an_ba, &ba_spec)?;
    assert!(res_ba.tabs.iter().any(|t| t.kind == ResultTabKind::Residuals), "BlandAltman emits Residuals-kind coord tab");

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res_ba.clone())?;

    for src in [ds.id.clone(), res_ba.id.clone()] {
        let mut g_res = GraphSheet::new_uninitialized_for_data(SheetId::new("g-res-trap"), &ds)?;
        g_res.spec.primary_source_sheet_id = src.clone();
        g_res.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot);
        let sc_res = compile_graph(&g_res, &doc)?;
        let res_texts = scene_texts(&sc_res);
        assert!(!res_texts.iter().any(|t| t == "1000"), "ResidualPlot ({src}) must NOT plot Bland-Altman Diff=1000: {res_texts:?}");
        assert_eq!(filled_marker_centers(&sc_res).len(), 6);

        let mut g_qq = GraphSheet::new_uninitialized_for_data(SheetId::new("g-qq-trap"), &ds)?;
        g_qq.spec.primary_source_sheet_id = src.clone();
        g_qq.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
        let sc_qq = compile_graph(&g_qq, &doc)?;
        let qq_texts = scene_texts(&sc_qq);
        assert!(!qq_texts.iter().any(|t| t == "1000"), "NormalQqPlot ({src}) must NOT plot Bland-Altman Diff=1000: {qq_texts:?}");
        assert_eq!(filled_marker_centers(&sc_qq).len(), 6);
    }
    Ok(())
}

#[test]
fn r2_s08_05_clustered_heatmap_respects_selected_data_sets() -> TestResult {
    let mut mv = MultipleVariablesTable::new(4, 4)?;
    mv.variables[0].title = String::from("FeatA");
    mv.variables[1].title = String::from("UnselectedMissing");
    mv.variables[2].title = String::from("FeatC");
    mv.variables[3].title = String::from("UnselectedD");
    for r in 0..4 {
        mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
        if r != 1 {
            // Unselected column has a missing value that would poison has_missing if included.
            mv.variables[1].cells[r] = Cell::number(50.0 + r as f64);
        }
        mv.variables[2].cells[r] = Cell::number(10.0 * ((r + 1) as f64));
        mv.variables[3].cells[r] = Cell::number(200.0 + r as f64);
    }
    let ds = DataSheet::new(SheetId::new("hm-sel-ds"), "Subset", TableArchetype::MultipleVariables(mv))?;

    let clust_spec = MultivariateSpec::Clustering {
        k_means_k: None,
        distance: ClusterDistance::Euclidean,
        linkage: ClusterLinkage::Ward,
        k_sweep_max: None,
        consensus_optimal_k: false,
        kmeans_algorithm: Default::default(),
        cluster_direction: Default::default(),
        cut_height: None,
        emit_anova_tab: false,
    };
    let mut an = AnalysisSpec::new(SheetId::new("res-clust-sel"), ds.id.clone(), AnalysisKind::Multivariate(clust_spec.clone()))?;
    an.selected_data_sets = vec![0, 2];
    let clust_res = run_multivariate_analysis(&ds, &an, &clust_spec)?;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(clust_res)?;

    let mut g = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hm-sel"), &ds)?;
    g.initialized = true;
    g.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let scene = compile_graph(&g, &doc)?;
    let texts = scene_texts(&scene);
    assert!(texts.iter().any(|t| t == "FeatA"), "missing FeatA: {texts:?}");
    assert!(texts.iter().any(|t| t == "FeatC"), "missing FeatC: {texts:?}");
    assert!(!texts.iter().any(|t| t == "UnselectedMissing"), "unselected missing col appeared: {texts:?}");
    assert!(!texts.iter().any(|t| t == "UnselectedD"), "unselected col appeared: {texts:?}");

    // Because UnselectedMissing was excluded, dendrogram branches attach cleanly.
    let dendro_segments = scene
        .primitives
        .iter()
        .filter(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } if path.commands.len() == 4))
        .count();
    assert!(dendro_segments >= 3, "expected dendrogram merges across selected cols, got {dendro_segments}");
    Ok(())
}

pub(crate) fn path_segments(path: &curvebook_chart::Path2D) -> Vec<(PointPt, PointPt)> {
    let mut out = Vec::new();
    let mut cur = None;
    for &cmd in &path.commands {
        match cmd {
            PathCmd::MoveTo(p) => cur = Some(p),
            PathCmd::LineTo(p) => {
                if let Some(prev) = cur {
                    out.push((prev, p));
                }
                cur = Some(p);
            }
            PathCmd::QuadTo { to, .. } | PathCmd::CubicTo { to, .. } => cur = Some(to),
            PathCmd::Close => {}
        }
    }
    out
}

#[test]
fn km_survival_metrics_point_to_point_sem_and_hundred_percent_censored() {
    let mut tbl = SurvivalTable::new(2, 6).expect("survival table");
    tbl.cohorts[0].title = String::from("Treated");
    tbl.cohorts[1].title = String::from("CensoredArm");
    for r in 0..6 {
        tbl.times[r] = Cell::number(((r + 1) * 4) as f64);
        // Cohort 0 has events at t = 4, 12, 20; Cohort 1 has zero events (100% censored).
        tbl.cohorts[0].cells[r][0] = Cell::number(if matches!(r, 0 | 2 | 4) { 1.0 } else { 0.0 });
        tbl.cohorts[1].cells[r][0] = Cell::number(0.0);
    }
    let ds = DataSheet::new(SheetId::new("surv-1"), "KM Cohorts", TableArchetype::Survival(tbl)).expect("data sheet");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add data");

    // 1. PercentCumulativeEvent + PointToPoint + Greenwood SEM error bars + Number at Risk
    let mut gs_ev = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ev"), &ds).expect("graph");
    gs_ev.initialized = true;
    gs_ev.spec.survival_number_at_risk = true;
    for s in &mut gs_ev.spec.series {
        if let GraphicalDataObject::KaplanMeierStep { display_metric, staircase, error_display, show_greenwood_ci, .. } = &mut s.gdo {
            *display_metric = SurvivalDisplayMetric::PercentCumulativeEvent;
            *staircase = false;
            *error_display = Some(ErrorBarMetric::Sem);
            *show_greenwood_ci = false;
        }
    }
    let scene_ev = compile_graph(&gs_ev, &doc).expect("compile event point-to-point KM");
    assert!(all_points_finite(&scene_ev));

    // PointToPoint emits sloped (diagonal) line segments where both X and Y change along the Treated curve.
    let treated_color = match gs_ev.spec.series[0].gdo {
        GraphicalDataObject::KaplanMeierStep { line_color, .. } => Some(line_color),
        _ => None,
    }
    .expect("KM step series");
    let has_sloped_segment = scene_ev.primitives.iter().any(|prim| match prim {
        ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if st.color == treated_color => {
            path_segments(path).into_iter().any(|(a, b)| (a.x - b.x).abs() > 2.0 && (a.y - b.y).abs() > 2.0)
        }
        _ => false,
    });
    assert!(has_sloped_segment, "staircase: false should produce diagonal PointToPoint curve segments");

    // PercentCumulativeEvent places Treated's later endpoint ABOVE (smaller screen Y than) its start!
    let treated_curve_pts: Vec<(f64, f64)> = scene_ev
        .primitives
        .iter()
        .filter_map(|prim| match prim {
            ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if st.color == treated_color && path.commands.len() >= 3 => {
                Some(path_segments(path).into_iter().flat_map(|(a, b)| vec![(a.x, a.y), (b.x, b.y)]).collect::<Vec<_>>())
            }
            _ => None,
        })
        .flatten()
        .collect();
    let min_x_y = treated_curve_pts.iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1;
    let max_x_y = treated_curve_pts.iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1;
    assert!(max_x_y < min_x_y - 5.0, "PercentCumulativeEvent curve must rise from lower Y to higher percentage ({max_x_y} < {min_x_y})");

    // 100%-censored arm renders flat line across the chart without events and appears in Number at Risk.
    let texts_ev = scene_texts(&scene_ev);
    assert!(texts_ev.iter().any(|t| t.contains("CensoredArm")), "number-at-risk table should list CensoredArm: {texts_ev:?}");

    // 2. FractionSurvival renders [0..1] Y axis ticks and descending curve + ConfidenceInterval95 error display
    let mut gs_frac = gs_ev.clone();
    for s in &mut gs_frac.spec.series {
        if let GraphicalDataObject::KaplanMeierStep { display_metric, staircase, error_display, .. } = &mut s.gdo {
            *display_metric = SurvivalDisplayMetric::FractionSurvival;
            *staircase = true;
            *error_display = Some(ErrorBarMetric::ConfidenceInterval95);
        }
    }
    let scene_frac = compile_graph(&gs_frac, &doc).expect("compile fraction survival");
    assert!(all_points_finite(&scene_frac));
    let frac_texts = scene_texts(&scene_frac);
    assert!(frac_texts.iter().any(|t| t == "0.5" || t == "1" || t == "0.2" || t == "0.8"), "FractionSurvival Y ticks expected: {frac_texts:?}");
    assert!(!frac_texts.iter().any(|t| t == "100" || t == "80"), "FractionSurvival should not show 0..100 ticks: {frac_texts:?}");
}

#[test]
fn forest_plot_log_scale_coordinate_oracle_warnings_and_ref_dedup() {
    // 1. Grouped table in UpperLowerLimits subcolumn mode ([Estimate, Lower, Upper])
    let mut g = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 3).expect("grouped table");
    g.row_titles = vec![String::from("Trial Alpha"), String::from("Trial Beta"), String::from("Broken Interval")];
    g.data_sets[0].title = String::from("Odds Ratio");
    // Trial Alpha: est = 2.0, lo = 1.0, hi = 3.5 -> valid
    g.data_sets[0].cells[0] = vec![Cell::number(2.0), Cell::number(1.0), Cell::number(3.5)];
    // Trial Beta: est = 0.5, lo = 0.25, hi = 1.0 -> valid
    g.data_sets[0].cells[1] = vec![Cell::number(0.5), Cell::number(0.25), Cell::number(1.0)];
    // Broken Interval: lower > est -> emits "invalid_forest_interval"
    g.data_sets[0].cells[2] = vec![Cell::number(1.2), Cell::number(2.5), Cell::number(3.0)];

    let ds_grp = DataSheet::new(SheetId::new("f-grp"), "Forest Studies", TableArchetype::Grouped(g)).expect("ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-forest"), &ds_grp).expect("gs");
    gs.initialized = true;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    assert!(!gs.spec.forest_show_pooled_diamond, "user Grouped forest plot must default forest_show_pooled_diamond = false");
    gs.spec.x_axis.segments[0].scale = AxisScale::Log10;
    gs.spec.x_axis.segments[0].min = Some(0.25);
    gs.spec.x_axis.segments[0].max = Some(4.0);
    // Styled user threshold at 1.0 must deduplicate hardcoded default reference line at x = 1.0.
    gs.spec.x_axis.thresholds = vec![AxisThreshold {
        value: 1.0,
        shade_to: None,
        color: Rgba8::rgb(180, 40, 40),
        dash_style: LineDashStyle::Dotted,
        stroke_width_pt: 1.2,
        label: Some(String::from("Null OR=1")),
    }];

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds_grp).expect("add data");
    let scene = compile_graph(&gs, &doc).expect("compile forest");
    assert!(all_points_finite(&scene));

    // Invalid interval warning triggered
    assert!(scene.warnings.iter().any(|w| w.code == "invalid_forest_interval"), "expected invalid_forest_interval warning, got {:?}", scene.warnings);

    // Pooled diamond suppressed when forest_show_pooled_diamond = false
    let texts = scene_texts(&scene);
    assert!(!texts.iter().any(|t| t.contains("Pooled")), "pooled diamond label must be omitted when flag is false");
    assert!(texts.iter().any(|t| t == "Trial Alpha") && texts.iter().any(|t| t == "Trial Beta"));

    // Log-scale D1 coordinate oracle (<= 0.5 pt): Trial Alpha OR = 2.0 on [0.25, 4.0]
    let frac_alpha = (2.0_f64.log10() - 0.25_f64.log10()) / (4.0_f64.log10() - 0.25_f64.log10());
    let expected_x_alpha = scene.plot_rect_pt.x + frac_alpha * scene.plot_rect_pt.width;
    let y_alpha = scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "Trial Alpha" => Some(t.anchor_pt.y),
            _ => None,
        })
        .expect("Trial Alpha row label");
    let alpha_marker_x = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } => {
                let mut min_x = f64::INFINITY;
                let mut max_x = f64::NEG_INFINITY;
                let mut min_y = f64::INFINITY;
                let mut max_y = f64::NEG_INFINITY;
                for cmd in &path.commands {
                    if let PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) = *cmd {
                        min_x = min_x.min(pt.x);
                        max_x = max_x.max(pt.x);
                        min_y = min_y.min(pt.y);
                        max_y = max_y.max(pt.y);
                    }
                }
                let cy = 0.5 * (min_y + max_y);
                ((cy - y_alpha).abs() < 8.0 && (max_x - min_x) < 16.0).then_some(0.5 * (min_x + max_x))
            }
            _ => None,
        })
        .next()
        .expect("Trial Alpha filled square marker");
    assert!(
        (alpha_marker_x - expected_x_alpha).abs() <= 0.5,
        "forest log-scale X oracle mismatch: actual={alpha_marker_x} expected={expected_x_alpha}"
    );

    // Ref line deduplication: count vertical full-height lines near x = 1.0 pixel coordinate
    let frac_one = (1.0_f64.log10() - 0.25_f64.log10()) / (4.0_f64.log10() - 0.25_f64.log10());
    let x_one_pt = scene.plot_rect_pt.x + frac_one * scene.plot_rect_pt.width;
    let ref_lines_at_one = scene
        .primitives
        .iter()
        .filter(|prim| match prim {
            ScenePrimitive::Path { path, stroke: Some(_), clip: Some(_), .. } => path_segments(path)
                .into_iter()
                .any(|(a, b)| (a.x - x_one_pt).abs() < 0.75 && (b.x - x_one_pt).abs() < 0.75 && (a.y - b.y).abs() > scene.plot_rect_pt.height * 0.8),
            _ => false,
        })
        .count();
    assert_eq!(ref_lines_at_one, 1, "must not draw duplicate vertical ref lines at x=1.0 (count={ref_lines_at_one})");

    // 2. Column table (3 columns: [Est, Lower, Upper]) + Grouped (MeanLowHigh) + pooled diamond enabled
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2).expect("col forest");
    col.row_titles = vec![String::from("Cohort X"), String::from("Cohort Y")];
    col.data_sets[0].cells = vec![vec![Cell::number(1.5)], vec![Cell::number(2.5)]];
    col.data_sets[1].cells = vec![vec![Cell::number(1.1)], vec![Cell::number(1.8)]];
    col.data_sets[2].cells = vec![vec![Cell::number(2.1)], vec![Cell::number(3.4)]];
    let ds_col = DataSheet::new(SheetId::new("f-col"), "Col Forest", TableArchetype::Column(col)).expect("ds");
    let mut gs_col = GraphSheet::new_uninitialized_for_data(SheetId::new("g-fcol"), &ds_col).expect("gs");
    gs_col.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    gs_col.spec.forest_show_pooled_diamond = true;
    doc.add_data_sheet(ds_col).expect("add col");
    let scene_col = compile_graph(&gs_col, &doc).expect("compile col forest");
    assert!(all_points_finite(&scene_col));
    assert!(scene_texts(&scene_col).iter().any(|t| t.contains("Pooled")), "explicit forest_show_pooled_diamond=true should render Pooled");

    // 3. Grouped MeanLowHigh ([Mean, -Err, +Err])
    let mut g_mlh = GroupedTable::new(SubcolumnMode::MeanLowHigh, 1, 2).expect("mlh");
    g_mlh.row_titles = vec![String::from("Arm 1"), String::from("Arm 2")];
    g_mlh.data_sets[0].cells =
        vec![vec![Cell::number(2.0), Cell::number(0.5), Cell::number(1.0)], vec![Cell::number(3.0), Cell::number(0.6), Cell::number(1.2)]];
    let ds_mlh = DataSheet::new(SheetId::new("f-mlh"), "MLH Forest", TableArchetype::Grouped(g_mlh)).expect("ds mlh");
    let gs_mlh = {
        let mut g = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mlh"), &ds_mlh).expect("gs");
        g.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
        g
    };
    doc.add_data_sheet(ds_mlh).expect("add mlh");
    let scene_mlh = compile_graph(&gs_mlh, &doc).expect("compile mlh forest");
    assert!(scene_mlh.warnings.is_empty(), "valid MeanLowHigh intervals must produce zero warnings: {:?}", scene_mlh.warnings);
    assert!(scene_texts(&scene_mlh).iter().any(|t| t == "Arm 1") && scene_texts(&scene_mlh).iter().any(|t| t == "Arm 2"));
}

#[test]
fn heatmap_thirteen_gene_label_modes_and_angles() {
    let mut mv = MultipleVariablesTable::new(6, 13).expect("13x6 gene matrix");
    mv.row_titles = (1..=13).map(|i| format!("Gene-{i:02}")).collect();
    for c in 0..6 {
        mv.variables[c] = VariableColumn::new(format!("SampleCondition{}", (b'A' + c as u8) as char), 13).expect("var");
        mv.variables[c].role = VariableRole::Continuous;
        for r in 0..13 {
            mv.variables[c].cells[r] = Cell::number(((r * 7 + c * 3) % 19) as f64 - 5.0);
        }
    }
    let ds = DataSheet::new(SheetId::new("hm-13"), "Genes", TableArchetype::MultipleVariables(mv)).expect("ds");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add");

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hm"), &ds).expect("gs");
    gs.initialized = true;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);

    // Horizontal0 vs Vertical90 dynamically increases bottom margin
    gs.spec.heatmap_labels = HeatmapLabelSpec {
        row_labels: HeatmapRowLabelMode::RowTitles,
        column_labels: HeatmapColumnLabelMode::ColumnTitles,
        column_angle: HeatmapColumnLabelAngle::Horizontal0,
        ..HeatmapLabelSpec::default()
    };
    let s_h = compile_graph(&gs, &doc).expect("compile 0deg");

    gs.spec.heatmap_labels.column_angle = HeatmapColumnLabelAngle::Vertical90;
    let s_v = compile_graph(&gs, &doc).expect("compile 90deg");
    assert!(s_v.plot_rect_pt.bottom() < s_h.plot_rect_pt.bottom() - 5.0, "Vertical90 must reserve larger bottom margin");
    let has_90 = s_v.primitives.iter().any(
        |p| matches!(p, ScenePrimitive::Text(t) if (t.rotation_deg.abs() - 90.0).abs() < 1e-3 && t.rich.plain_text().starts_with("SampleCondition")),
    );
    assert!(has_90, "expected +-90 deg rotated column titles");

    gs.spec.heatmap_labels.column_angle = HeatmapColumnLabelAngle::Angled45;
    let s_45 = compile_graph(&gs, &doc).expect("compile 45deg");
    assert!(s_45.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if (t.rotation_deg.abs() - 45.0).abs() < 1e-3)));

    // RowNumbers & ColumnLetters
    gs.spec.heatmap_labels = HeatmapLabelSpec {
        row_labels: HeatmapRowLabelMode::RowNumbers,
        column_labels: HeatmapColumnLabelMode::ColumnLetters,
        column_angle: HeatmapColumnLabelAngle::Horizontal0,
        ..HeatmapLabelSpec::default()
    };
    let s_num = compile_graph(&gs, &doc).expect("compile RowNumbers/ColLetters");
    let num_texts = scene_texts(&s_num);
    assert!(num_texts.iter().any(|t| t == "13") && num_texts.iter().any(|t| t == "F") && !num_texts.iter().any(|t| t == "Gene-01"));

    // None hides both row and col labels
    gs.spec.heatmap_labels = HeatmapLabelSpec {
        row_labels: HeatmapRowLabelMode::None,
        column_labels: HeatmapColumnLabelMode::None,
        column_angle: HeatmapColumnLabelAngle::Horizontal0,
        ..HeatmapLabelSpec::default()
    };
    let s_none = compile_graph(&gs, &doc).expect("compile None");
    let none_texts = scene_texts(&s_none);
    assert!(!none_texts.iter().any(|t| t == "Gene-01" || t.starts_with("SampleCondition")));
}

pub(crate) fn mv_encoding(plot_mode: MultivariatePlotMode, x_column: usize, y_column: usize) -> MultivariateGraphEncoding {
    MultivariateGraphEncoding {
        plot_mode,
        x_column,
        y_column,
        color: ColorChannelMapping::Constant(Rgba8::rgb(40, 80, 120)),
        size: SizeChannelMapping::Constant { radius_pt: 4.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    }
}

// ============================================================================
// FA-SEC09-04: Bland-Altman Xy Y0 vs Y1, MV column lookup, dynamic LoA captions
// ============================================================================

#[test]
fn sec09_04_bland_altman_xy_y0_vs_y1_and_x_vs_y0_modes() -> TestResult {
    // X is ~[1000..4000], Y0=[10..40], Y1=[11,19,32,38] -> (Y0 - Y1) bias = 0.0, avg ~ [10.5..39].
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4)?;
    xy.x_title = String::from("SampleOrder");
    xy.data_sets[0].title = String::from("Y0");
    xy.data_sets[1].title = String::from("Y1");
    for (r, (x, a, b)) in [(1000.0, 10.0, 11.0), (2000.0, 20.0, 19.0), (3000.0, 30.0, 32.0), (4000.0, 40.0, 38.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(a);
        xy.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ds = DataSheet::new(SheetId::new("ba-xy"), "XY BA", TableArchetype::Xy(xy))?;

    // Mode A: default None with 2 Y cols -> Y0 vs Y1 (bias = 0.0).
    let ba_y01 = BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: false, xy_compare_x_vs_y: None };
    let an_y01 = AnalysisSpec::new(SheetId::new("res-y01"), ds.id.clone(), AnalysisKind::BlandAltman(ba_y01))?;
    let mut res_y01 = run_bland_altman_analysis(&ds, &an_y01, &ba_y01)?;
    res_y01.fitted_curves.clear();
    res_y01.tabs.retain(|t| t.kind != ResultTabKind::Residuals);

    let mut doc = make_doc("BlandAltmanXY")?;
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res_y01.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-y01"), &ds)?;
    gs.initialized = true;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    gs.spec.primary_source_sheet_id = res_y01.id;
    let scene_y01 = compile_graph(&gs, &doc)?;
    let texts_y01 = scene_texts(&scene_y01);
    assert!(texts_y01.iter().any(|t| t == "Bias: 0.00"), "expected Y0 vs Y1 bias 0.00, got {texts_y01:?}");
    let x_ticks_y01 = scene_texts(&scene_y01).into_iter().filter_map(|t| t.parse::<f64>().ok()).fold(f64::NEG_INFINITY, f64::max);
    assert!(x_ticks_y01 < 100.0, "expected averages near 10..40 (Y0 vs Y1), not ~1000..4000 (X vs Y0): max_num={x_ticks_y01}");

    // Mode B: explicit xy_compare_x_vs_y = Some(true) -> X vs Y0 (mean diff ~ +2475.0).
    let ba_xy0 = BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: false, xy_compare_x_vs_y: Some(true) };
    let an_xy0 = AnalysisSpec::new(SheetId::new("res-xy0"), ds.id.clone(), AnalysisKind::BlandAltman(ba_xy0))?;
    let mut res_xy0 = run_bland_altman_analysis(&ds, &an_xy0, &ba_xy0)?;
    res_xy0.fitted_curves.clear();
    res_xy0.tabs.retain(|t| t.kind != ResultTabKind::Residuals);
    doc.add_result_sheet(res_xy0.clone())?;
    let mut gs2 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy0"), &ds)?;
    gs2.initialized = true;
    gs2.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    gs2.spec.primary_source_sheet_id = res_xy0.id;
    let scene_xy0 = compile_graph(&gs2, &doc)?;
    let texts_xy0 = scene_texts(&scene_xy0);
    assert!(texts_xy0.iter().any(|t| t == "Bias: 2475.00"), "expected X vs Y0 bias 2475.00, got {texts_xy0:?}");
    Ok(())
}

#[test]
fn sec09_04_bland_altman_mv_ignores_graph_multivariate_and_dynamic_loa_captions() -> TestResult {
    // 1. MultipleVariables: cols (0, 3) have diff +500; cols (1, 2) have diff +2.0.
    // Conflicting `graph.spec.multivariate = Some((0, 3))` must NOT override `BlandAltmanSpec { column_a: 1, column_b: 2 }`.
    let mut mv = MultipleVariablesTable::new(4, 5)?;
    mv.variables[0].title = String::from("TrapA");
    mv.variables[1].title = String::from("TrueA");
    mv.variables[2].title = String::from("TrueB");
    mv.variables[3].title = String::from("TrapB");
    for (r, diff) in [1.5, 2.0, 2.5, 1.8, 2.2].into_iter().enumerate() {
        let base = 10.0 + (r as f64) * 5.0;
        mv.variables[0].cells[r] = Cell::number(base + 500.0);
        mv.variables[1].cells[r] = Cell::number(base + diff);
        mv.variables[2].cells[r] = Cell::number(base);
        mv.variables[3].cells[r] = Cell::number(base);
    }
    let ds = DataSheet::new(SheetId::new("mv-ba"), "MV BA", TableArchetype::MultipleVariables(mv))?;
    let ba_spec = BlandAltmanSpec { column_a: 1, column_b: 2, percent_difference: false, xy_compare_x_vs_y: None };
    let mut an_mv = AnalysisSpec::new(SheetId::new("res-mv-ba"), ds.id.clone(), AnalysisKind::BlandAltman(ba_spec))?;
    an_mv.confidence_level = ConfidenceLevel::new(99.0)?;
    let mut res_mv = run_bland_altman_analysis(&ds, &an_mv, &ba_spec)?;
    res_mv.fitted_curves.clear();
    res_mv.tabs.retain(|t| t.kind != ResultTabKind::Residuals);

    let mut doc = make_doc("MVBA")?;
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res_mv.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv-ba"), &ds)?;
    gs.initialized = true;
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    gs.spec.primary_source_sheet_id = res_mv.id;
    gs.spec.multivariate = Some(mv_encoding(MultivariatePlotMode::BubbleScatter, 0, 3));
    let scene_mv = compile_graph(&gs, &doc)?;
    let texts_mv = scene_texts(&scene_mv);
    assert!(texts_mv.iter().any(|t| t == "Bias: 2.00"), "BlandAltman MV must honor column_a=1, column_b=2 over multivariate (0,3): {texts_mv:?}");
    assert!(scene_mv.plotted_points.iter().all(|p| p.source_cell.col == 1), "plotted points must map to column_a=1");
    assert!(texts_mv.iter().any(|t| t.starts_with("+2.58 SD:")), "99% confidence should label +2.58 SD: {texts_mv:?}");
    assert!(texts_mv.iter().any(|t| t.starts_with("-2.58 SD:")), "99% confidence should label -2.58 SD: {texts_mv:?}");

    // 2. 90% confidence level -> z ≈ 1.64 SD
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 5)?;
    for (r, (a, b)) in [(10.0, 9.0), (14.0, 12.0), (18.0, 17.5), (22.0, 20.0), (26.0, 25.0)].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(a);
        col.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ds_col = DataSheet::new(SheetId::new("col-90"), "Col90", TableArchetype::Column(col))?;
    let ba_90 = BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: false, xy_compare_x_vs_y: None };
    let mut an_90 = AnalysisSpec::new(SheetId::new("res-90"), ds_col.id.clone(), AnalysisKind::BlandAltman(ba_90))?;
    an_90.confidence_level = ConfidenceLevel::new(90.0)?;
    let res_90 = run_bland_altman_analysis(&ds_col, &an_90, &ba_90)?;
    doc.add_data_sheet(ds_col.clone())?;
    doc.add_result_sheet(res_90.clone())?;
    let mut gs_90 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-90"), &ds_col)?;
    gs_90.initialized = true;
    gs_90.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    gs_90.spec.primary_source_sheet_id = res_90.id;
    let scene_90 = compile_graph(&gs_90, &doc)?;
    let texts_90 = scene_texts(&scene_90);
    assert!(texts_90.iter().any(|t| t.starts_with("+1.64 SD:")), "90% confidence should label +1.64 SD: {texts_90:?}");
    assert!(texts_90.iter().any(|t| t.starts_with("-1.64 SD:")), "90% confidence should label -1.64 SD: {texts_90:?}");

    // 3. Custom Student-t ResultSheet LoA (k = 2.26 symmetric around bias=1.0 with sd_bias=2.0 -> [-3.52, 5.52])
    let t_spec = AnalysisSpec::new(SheetId::new("res-t"), ds_col.id.clone(), AnalysisKind::BlandAltman(ba_90))?;
    let mut res_t = ResultSheet::new(t_spec)?;
    res_t.status = ResultStatus::UpToDate;
    res_t.scalars = vec![
        ResultScalarEntry { key: String::from("bias"), data_set_index: None, value: 1.0, units: None },
        ResultScalarEntry { key: String::from("sd_bias"), data_set_index: None, value: 2.0, units: None },
        ResultScalarEntry { key: String::from("loa_lower"), data_set_index: None, value: -3.52, units: None },
        ResultScalarEntry { key: String::from("loa_upper"), data_set_index: None, value: 5.52, units: None },
    ];
    let coord_rows = vec![
        vec![ResultCell::Number { value: 10.0, prefix: None, units: None }, ResultCell::Number { value: -1.0, prefix: None, units: None }],
        vec![ResultCell::Number { value: 15.0, prefix: None, units: None }, ResultCell::Number { value: 1.0, prefix: None, units: None }],
        vec![ResultCell::Number { value: 20.0, prefix: None, units: None }, ResultCell::Number { value: 3.0, prefix: None, units: None }],
    ];
    res_t.tabs.push(ResultTab {
        id: String::from("bland-altman-coords"),
        title: String::from("Coords"),
        kind: ResultTabKind::Residuals,
        column_headers: vec![String::from("Average"), String::from("Difference")],
        row_labels: vec![String::from("1"), String::from("2"), String::from("3")],
        rows: coord_rows.clone(),
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(res_t.clone())?;
    let mut gs_t = GraphSheet::new_uninitialized_for_data(SheetId::new("g-t"), &ds_col)?;
    gs_t.initialized = true;
    gs_t.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    gs_t.spec.primary_source_sheet_id = res_t.id;
    let scene_t = compile_graph(&gs_t, &doc)?;
    let texts_t = scene_texts(&scene_t);
    assert!(texts_t.iter().any(|t| t == "+2.26 SD: 5.52"), "Student-t LoA should show +2.26 SD: 5.52: {texts_t:?}");
    assert!(texts_t.iter().any(|t| t == "-2.26 SD: -3.52"), "Student-t LoA should show -2.26 SD: -3.52: {texts_t:?}");

    // 4. Nonparametric / asymmetric LoA -> Upper LoA / Lower LoA (never ±1.96 SD)
    let np_spec = AnalysisSpec::new(SheetId::new("res-np"), ds_col.id.clone(), AnalysisKind::BlandAltman(ba_90))?;
    let mut res_np = ResultSheet::new(np_spec)?;
    res_np.status = ResultStatus::UpToDate;
    res_np.scalars = vec![
        ResultScalarEntry { key: String::from("bias"), data_set_index: None, value: 1.0, units: None },
        ResultScalarEntry { key: String::from("sd_bias"), data_set_index: None, value: 2.0, units: None },
        ResultScalarEntry { key: String::from("loa_lower"), data_set_index: None, value: -1.8, units: None },
        ResultScalarEntry { key: String::from("loa_upper"), data_set_index: None, value: 5.4, units: None },
    ];
    res_np.tabs.push(ResultTab {
        id: String::from("bland-altman-coords"),
        title: String::from("Quantile Bland-Altman"),
        kind: ResultTabKind::Residuals,
        column_headers: vec![String::from("Average"), String::from("Difference")],
        row_labels: vec![String::from("1"), String::from("2"), String::from("3")],
        rows: coord_rows,
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(res_np.clone())?;
    let mut gs_np = GraphSheet::new_uninitialized_for_data(SheetId::new("g-np"), &ds_col)?;
    gs_np.initialized = true;
    gs_np.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    gs_np.spec.primary_source_sheet_id = res_np.id;
    let scene_np = compile_graph(&gs_np, &doc)?;
    let texts_np = scene_texts(&scene_np);
    assert!(texts_np.iter().any(|t| t == "Upper LoA: 5.40"), "nonparametric LoA should label Upper LoA: {texts_np:?}");
    assert!(texts_np.iter().any(|t| t == "Lower LoA: -1.80"), "nonparametric LoA should label Lower LoA: {texts_np:?}");
    assert!(!texts_np.iter().any(|t| t.contains("1.96 SD")), "must never label 1.96 SD on quantile LoA: {texts_np:?}");
    Ok(())
}

// ============================================================================
// FA-SEC09-05: Pre-summarized Grouped Heatmap, Normal Q-Q, and Residual Plot
// ============================================================================

#[test]
fn sec09_05_pre_summarized_grouped_heatmap_normal_qq_and_residual_extract_subcol_zero_only() -> TestResult {
    let grouped_modes = [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MedianIqr, SubcolumnMode::UpperLowerLimits];

    for (idx, mode) in grouped_modes.into_iter().enumerate() {
        let mut gt = GroupedTable::new(mode, 2, 4)?;
        let expected_means = [10.0, 20.0, 30.0, 40.0];
        let trap_subs: &[f64] = match mode {
            SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN => &[9000.0, 3.0],
            SubcolumnMode::MedianIqr | SubcolumnMode::UpperLowerLimits => &[9000.0, 1.0],
            _ => &[],
        };
        for r in 0..4 {
            for c in 0..2 {
                gt.data_sets[c].cells[r][0] = Cell::number(expected_means[r]);
                for (s_off, &trap) in trap_subs.iter().enumerate() {
                    if let Some(cell) = gt.data_sets[c].cells[r].get_mut(1 + s_off) {
                        *cell = Cell::number(trap);
                    }
                }
            }
        }
        let ds_g = DataSheet::new(SheetId::new(format!("g-pre-{idx}")), "GroupedPre", TableArchetype::Grouped(gt))?;
        let mut doc = make_doc(&format!("PreSymG-{idx}"))?;
        doc.add_data_sheet(ds_g.clone())?;

        // 1. Grouped Heatmap colorbar bounds stay in [10, 40] (never polluted by 9000 or 3).
        let mut gs_hm = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hm"), &ds_g)?;
        gs_hm.initialized = true;
        gs_hm.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
        let scene_hm = compile_graph(&gs_hm, &doc)?;
        let cb_nums: Vec<f64> = scene_texts(&scene_hm).into_iter().filter_map(|t| t.parse::<f64>().ok()).collect();
        let hm_max = cb_nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!((hm_max - 40.0).abs() < 1e-6, "{mode:?} Heatmap max must equal 40.0 (subcol 0), got {cb_nums:?}");

        // 2. Grouped Normal Q-Q raw fallback plots ONLY 4 points (subcol 0) + emits warning.
        let mut gs_qq = GraphSheet::new_uninitialized_for_data(SheetId::new("g-qq"), &ds_g)?;
        gs_qq.initialized = true;
        gs_qq.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
        let scene_qq = compile_graph(&gs_qq, &doc)?;
        assert_eq!(scene_qq.plotted_points.len(), 4, "{mode:?} Grouped Q-Q must plot only 4 subcol-0 summaries");
        assert!(scene_qq.plotted_points.iter().all(|p| p.source_cell.subcol == 0));
        assert!(
            scene_qq.warnings.iter().any(|w| w.code == "pre_summarized_summary_only"),
            "{mode:?} Grouped Q-Q should warn about pre_summarized_summary_only: {:?}",
            scene_qq.warnings
        );

        // 3. Grouped Residual Plot raw fallback plots ONLY 4 points (residuals in [-15, 15], never 9000) + emits warning.
        let mut gs_res = GraphSheet::new_uninitialized_for_data(SheetId::new("g-res"), &ds_g)?;
        gs_res.initialized = true;
        gs_res.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot);
        let scene_res = compile_graph(&gs_res, &doc)?;
        assert_eq!(scene_res.plotted_points.len(), 4, "{mode:?} Grouped Residual must plot only 4 subcol-0 summaries");
        assert!(scene_res.plotted_points.iter().all(|p| p.source_cell.subcol == 0));
        assert!(
            scene_res.warnings.iter().any(|w| w.code == "pre_summarized_summary_only"),
            "{mode:?} Grouped Residual should warn about pre_summarized_summary_only"
        );
        let res_max_tick = extract_y_tick_numbers(&scene_res).into_iter().fold(f64::NEG_INFINITY, f64::max);
        assert!(res_max_tick < 100.0, "{mode:?} Grouped Residual y-axis corrupted by subcol traps: max={res_max_tick}");
    }

    // ColumnTable pre-summarized modes (MeanSdN, MeanSemN) in Q-Q & Residual plots (including N=2 insufficient Q-Q!).
    for (idx, mode) in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN].into_iter().enumerate() {
        let mut col4 = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, mode, 1, 4)?;
        for (r, &m) in [10.0, 20.0, 30.0, 40.0].iter().enumerate() {
            col4.data_sets[0].cells[r][0] = Cell::number(m);
            col4.data_sets[0].cells[r][1] = Cell::number(9000.0);
            col4.data_sets[0].cells[r][2] = Cell::number(5.0);
        }
        let ds_c4 = DataSheet::new(SheetId::new(format!("c4-{idx}")), "ColPre4", TableArchetype::Column(col4))?;
        let mut doc = make_doc(&format!("PreCol-{idx}"))?;
        doc.add_data_sheet(ds_c4.clone())?;

        let mut gs_qq = GraphSheet::new_uninitialized_for_data(SheetId::new("g-c-qq"), &ds_c4)?;
        gs_qq.initialized = true;
        gs_qq.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
        let scene_qq = compile_graph(&gs_qq, &doc)?;
        assert_eq!(scene_qq.plotted_points.len(), 4, "{mode:?} Column Q-Q must plot only 4 subcol-0 values");
        assert!(scene_qq.warnings.iter().any(|w| w.code == "pre_summarized_summary_only"));

        let mut gs_res = GraphSheet::new_uninitialized_for_data(SheetId::new("g-c-res"), &ds_c4)?;
        gs_res.initialized = true;
        gs_res.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot);
        let scene_res = compile_graph(&gs_res, &doc)?;
        assert_eq!(scene_res.plotted_points.len(), 4, "{mode:?} Column Residual must plot only 4 subcol-0 values");
        assert!(scene_res.warnings.iter().any(|w| w.code == "pre_summarized_summary_only"));

        // 2 rows x 3 subcols = 2 real observations (< 3 required for Q-Q), previously spoofed 6 pseudo-observations!
        let mut col2 = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, mode, 1, 2)?;
        for (r, &m) in [10.0, 20.0].iter().enumerate() {
            col2.data_sets[0].cells[r][0] = Cell::number(m);
            col2.data_sets[0].cells[r][1] = Cell::number(9000.0);
            col2.data_sets[0].cells[r][2] = Cell::number(5.0);
        }
        let ds_c2 = DataSheet::new(SheetId::new(format!("c2-{idx}")), "ColPre2", TableArchetype::Column(col2))?;
        doc.add_data_sheet(ds_c2.clone())?;
        let mut gs_qq2 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-c2-qq"), &ds_c2)?;
        gs_qq2.initialized = true;
        gs_qq2.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
        let scene_qq2 = compile_graph(&gs_qq2, &doc)?;
        assert!(scene_qq2.plotted_points.is_empty(), "2 pre-summarized rows must NOT render fake 6-point Q-Q");
        assert!(scene_qq2.warnings.iter().any(|w| w.code == "insufficient_qq_sample"));
    }

    Ok(())
}
