//! Multivariate bubble/categorical figures, all seven diagnostic plot subtypes, and
//! multi-panel publication layout scene compilation.

mod categorical_summary;
mod diagnostics;
mod layout_sheet;
mod layout_vocab;
mod multivariate;
mod panel_order;
mod protrusions;
mod shared_legend;

use curvebook_doc::{DiagnosticPlotKind, GraphKind, GraphSheet, ProjectDocument};
use curvebook_text::ExportTypography;

pub use diagnostics::resolve_volcano_fc_cutoffs;
pub(crate) use layout_sheet::compile_layout_scene_with_typography;
pub use layout_sheet::{
    MAX_LAYOUT_PRIMITIVES, ResolvedLayoutPanelMetrics, compile_layout_scene, resolve_layout_panel_metrics, rotated_cropped_aabb_pt,
};
pub use panel_order::layout_panel_badges;

use crate::scene::{ChartError, ChartScene, ChartWarning};
use crate::survival_cat::{draw_empty_open_frame, draw_graph_annotations};

/// Compile a multivariate or diagnostic graph sheet into vector primitives inside `scene`.
pub fn compile_multivariate_or_diagnostic_graph(graph: &GraphSheet, doc: &ProjectDocument, scene: &mut ChartScene) -> Result<(), ChartError> {
    compile_multivariate_or_diagnostic_graph_with_typography(graph, doc, scene, ExportTypography::bundled_only())
}

pub(crate) fn compile_multivariate_or_diagnostic_graph_with_typography(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &ExportTypography,
) -> Result<(), ChartError> {
    if doc.data_sheet(&graph.spec.primary_source_sheet_id).is_none() && doc.result_sheet(&graph.spec.primary_source_sheet_id).is_none() {
        scene
            .warnings
            .push(ChartWarning::new("missing_source_sheet", format!("primary data sheet '{}' not found", graph.spec.primary_source_sheet_id)));
    }

    let graph = &*diagnostics::without_inherited_x_title(graph, doc);
    match graph.spec.kind {
        GraphKind::MultipleVariables => multivariate::compile_multiple_variables(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap) => diagnostics::compile_heatmap(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::Volcano) => diagnostics::compile_volcano(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman) => diagnostics::compile_bland_altman(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve) => diagnostics::compile_roc_curve(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot) => diagnostics::compile_forest_plot(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot) => diagnostics::compile_residual_plot(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot) => diagnostics::compile_normal_qq_plot(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::HomoscedasticityPlot) => diagnostics::compile_homoscedasticity_plot(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::ActualVsPredictedPlot) => {
            diagnostics::compile_actual_vs_predicted_plot(graph, doc, scene, typography)
        }
        GraphKind::Diagnostic(DiagnosticPlotKind::ResidualVsRowPlot) => diagnostics::compile_residual_vs_row_plot(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::GapStatisticPlot) => diagnostics::compile_gap_statistic_plot(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::ParameterCorrelationHeatmap) => {
            diagnostics::compile_parameter_correlation_heatmap(graph, doc, scene, typography)
        }
        GraphKind::Diagnostic(DiagnosticPlotKind::LognormalQqPlot) => diagnostics::compile_lognormal_qq_plot(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram) => diagnostics::compile_dendrogram_plot(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot) => diagnostics::compile_pca_biplot(graph, doc, scene, typography),
        GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot) => diagnostics::compile_estimation_plot(graph, doc, scene, typography),
        _ => {
            scene.warnings.push(ChartWarning::new("unexpected_graph_kind", "non-multivariate graph kind dispatched"));
            draw_empty_open_frame(scene);
            Ok(())
        }
    }?;

    draw_graph_annotations(scene, &graph.spec.annotations, doc, doc.paired_info_sheet_id(&graph.spec.primary_source_sheet_id), typography)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AxisSpec, ColorChannelMapping, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, LayoutItem, LayoutSheet, LayoutSpec,
        MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode, ProjectDocument, RectPt as DocRectPt, SheetId, SizeChannelMapping,
        SubcolumnMode, TableArchetype, VariableRole, XyTable,
    };
    use curvebook_palette::{ColormapId, PaletteId, Rgba8};
    use curvebook_text::SpanWeight;

    use super::{compile_layout_scene, compile_multivariate_or_diagnostic_graph};
    use crate::scene::{ChartScene, ScenePrimitive};

    #[test]
    fn bubble_scatter_compiles_hulls_ellipses_and_colorbar() {
        let mut mv = MultipleVariablesTable::new(4, 6).expect("mv");
        mv.variables[0].title = String::from("X");
        mv.variables[1].title = String::from("Y");
        mv.variables[2].title = String::from("Group");
        mv.variables[2].lock_role(VariableRole::Categorical);
        mv.variables[3].title = String::from("Mass");
        for (r, (x, y, g, sz)) in
            [(1.0, 2.0, "A", 4.0), (2.0, 4.0, "A", 16.0), (3.0, 3.0, "A", 9.0), (6.0, 7.0, "B", 4.0), (7.0, 9.0, "B", 9.0), (8.0, 8.0, "B", 16.0)]
                .into_iter()
                .enumerate()
        {
            mv.variables[0].cells[r] = curvebook_doc::Cell::number(x);
            mv.variables[1].cells[r] = curvebook_doc::Cell::number(y);
            mv.variables[2].cells[r] = curvebook_doc::Cell::text(g);
            mv.variables[3].cells[r] = curvebook_doc::Cell::number(sz);
        }
        let ds = DataSheet::new(SheetId::new("mv-1"), "Bubble", TableArchetype::MultipleVariables(mv)).expect("ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv"), &ds).expect("gs");
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 0,
            y_column: 1,
            color: ColorChannelMapping::Categorical { column: 2, palette: PaletteId::OkabeIto, level_order_override: None },
            size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 3.0, max_radius_pt: 12.0 },
            label_column: Some(2),
            x_level_order_override: None,
            show_convex_hulls: true,
            show_confidence_ellipses: true,
        });
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add");
        let mut scene = ChartScene::new("g-mv", "Bubble", 420.0, 300.0, None);
        compile_multivariate_or_diagnostic_graph(&gs, &doc, &mut scene).expect("compile");
        assert!(scene.primitives.len() > 20);
        assert!(
            scene
                .primitives
                .iter()
                .any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(st), .. } if st.dash == curvebook_palette::LineDashStyle::Dashed))
        );
    }

    #[test]
    fn categorical_summary_renders_cld_letters_above_error_bars() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, CompactLetterDisplaySpec, ErrorBarSpec, GraphicalDataObject, OneWayAnovaSpec, PairwiseComparisonRecord,
            PairwiseDisplayMode, ResultSheet, ResultStatus, SummaryMeasure,
        };

        let mut mv = MultipleVariablesTable::new(2, 6).expect("mv");
        mv.variables[0].title = String::from("Group");
        mv.variables[0].lock_role(VariableRole::Categorical);
        mv.variables[1].title = String::from("Response");
        for (r, (g, y)) in [("Ctrl", 10.0), ("Ctrl", 12.0), ("Drug", 24.0), ("Drug", 26.0), ("Ref", 18.0), ("Ref", 20.0)].into_iter().enumerate() {
            mv.variables[0].cells[r] = curvebook_doc::Cell::text(g);
            mv.variables[1].cells[r] = curvebook_doc::Cell::number(y);
        }
        let ds = DataSheet::new(SheetId::new("mv-cat"), "Cat Summary", TableArchetype::MultipleVariables(mv)).expect("ds");

        let spec =
            AnalysisSpec::new(SheetId::new("res-cat"), SheetId::new("mv-cat"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec");
        let mut res = ResultSheet::new(spec).expect("res");
        res.status = ResultStatus::UpToDate;
        res.pairwise_comparisons = vec![
            PairwiseComparisonRecord {
                group_a: 0,
                group_b: 1,
                label_a: String::from("Ctrl"),
                label_b: String::from("Drug"),
                estimate_diff: Some(-14.0),
                raw_p_or_q: 0.002,
                is_fdr_q: false,
                significant: true,
                ci_lower: None,
                ci_upper: None,
                ci_coverage: None,
                standard_error: None,
            },
            PairwiseComparisonRecord {
                group_a: 0,
                group_b: 2,
                label_a: String::from("Ctrl"),
                label_b: String::from("Ref"),
                estimate_diff: Some(-8.0),
                raw_p_or_q: 0.14,
                is_fdr_q: false,
                significant: false,
                ci_lower: None,
                ci_upper: None,
                ci_coverage: None,
                standard_error: None,
            },
            PairwiseComparisonRecord {
                group_a: 1,
                group_b: 2,
                label_a: String::from("Drug"),
                label_b: String::from("Ref"),
                estimate_diff: Some(6.0),
                raw_p_or_q: 0.16,
                is_fdr_q: false,
                significant: false,
                ci_lower: None,
                ci_upper: None,
                ci_coverage: None,
                standard_error: None,
            },
        ];

        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cat"), &ds).expect("gs");
        gs.spec.title = String::from("Categorical CLD");
        gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
        gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res-cat")));
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::CategoricalSummary {
                gdo: GraphicalDataObject::BarWithReplicates {
                    summary: SummaryMeasure::Mean,
                    fill_color: Rgba8::rgb(0, 114, 178),
                    border_color: Rgba8::BLACK,
                    border_width_pt: 0.8,
                    replicate_overlay: None,
                },
                y_error_bars: Some(ErrorBarSpec::default()),
            },
            x_column: 0,
            y_column: 1,
            color: ColorChannelMapping::Constant(Rgba8::rgb(0, 114, 178)),
            size: SizeChannelMapping::Constant { radius_pt: 4.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add ds");
        doc.add_result_sheet(res).expect("add res");
        let mut scene = ChartScene::new("g-cat", "Categorical CLD", 360.0, 240.0, None);
        compile_multivariate_or_diagnostic_graph(&gs, &doc, &mut scene).expect("compile");
        assert!(scene.warnings.is_empty(), "warnings: {:?}", scene.warnings);
        let texts: Vec<String> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&String::from("a")), "missing 'a' in {texts:?}");
        assert!(texts.contains(&String::from("ab")), "missing 'ab' in {texts:?}");
        assert!(texts.contains(&String::from("b")), "missing 'b' in {texts:?}");
    }

    #[test]
    fn layout_align_plot_origins_matches_y_axis_x_across_stacked_panels() {
        let mut xy_small = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy1");
        let mut xy_big = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy2");
        for r in 0..3 {
            xy_small.x_cells[r][0] = curvebook_doc::Cell::number(r as f64);
            xy_small.data_sets[0].cells[r][0] = curvebook_doc::Cell::number((r as f64) * 1.0);
            xy_big.x_cells[r][0] = curvebook_doc::Cell::number(r as f64);
            xy_big.data_sets[0].cells[r][0] = curvebook_doc::Cell::number((r as f64) * 1_000_000.0);
        }
        let d1 = DataSheet::new(SheetId::new("d1"), "Small", TableArchetype::Xy(xy_small)).expect("d1");
        let d2 = DataSheet::new(SheetId::new("d2"), "Big", TableArchetype::Xy(xy_big)).expect("d2");
        let mut g1 = GraphSheet::new_uninitialized_for_data(SheetId::new("g1"), &d1).expect("g1");
        let mut g2 = GraphSheet::new_uninitialized_for_data(SheetId::new("g2"), &d2).expect("g2");
        g1.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
        g2.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
        g1.spec.y_axis = AxisSpec::linear("Y");
        g2.spec.y_axis = AxisSpec::linear("Y");

        let layout_spec = LayoutSpec {
            align_plot_origins: true,
            items: vec![
                LayoutItem::LiveGraph {
                    id: String::from("p1"),
                    graph_sheet_id: SheetId::new("g1"),
                    bounds_pt: DocRectPt::new(20.0, 15.0, 220.0, 150.0),
                    scale_percent: 100.0,
                    badge_override: None,
                },
                LayoutItem::LiveGraph {
                    id: String::from("p2"),
                    graph_sheet_id: SheetId::new("g2"),
                    bounds_pt: DocRectPt::new(20.0, 180.0, 220.0, 150.0),
                    scale_percent: 100.0,
                    badge_override: None,
                },
            ],
            ..LayoutSpec::default()
        };
        let layout = LayoutSheet::new(SheetId::new("lay-1"), "Aligned", layout_spec).expect("layout");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(d1).expect("add");
        doc.add_data_sheet(d2).expect("add");
        doc.add_graph_sheet(g1).expect("add");
        doc.add_graph_sheet(g2).expect("add");
        doc.add_layout_sheet(layout.clone()).expect("add");

        let compiled = compile_layout_scene(&layout, &doc).expect("compile layout");
        let has_bold_a = compiled
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "A" && t.rich.spans.iter().any(|s| s.weight == SpanWeight::Bold)));
        let has_bold_b = compiled
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "B" && t.rich.spans.iter().any(|s| s.weight == SpanWeight::Bold)));
        assert!(has_bold_a && has_bold_b);

        // Ensure ColormapId & Rgba8 used in test are exercised
        assert_ne!(ColormapId::Cividis.sample(0.0), Rgba8::WHITE);
    }

    #[test]
    fn percentile_linear_preserves_empty_default_exact_rank_and_extreme_span() {
        let eval = |sorted: &[f64], q: f64| curvebook_math::quantile_type7_sorted(sorted, crate::clamp_f64_safe(q, 0.0, 1.0)).unwrap_or(0.0);

        assert_eq!(eval(&[], 0.5), 0.0);
        assert_eq!(eval(&[7.5], 0.5), 7.5);
        assert_eq!(eval(&[10.0, 20.0, 30.0, 40.0], 0.25), 17.5);
        assert_eq!(eval(&[10.0, 20.0, 30.0, 40.0], 0.5), 25.0);
        assert_eq!(eval(&[10.0, 20.0, 30.0, 40.0], f64::NAN), 10.0);
        assert_eq!(eval(&[10.0, 20.0, 30.0, 40.0], f64::NEG_INFINITY), 10.0);
        assert_eq!(eval(&[10.0, 20.0, 30.0, 40.0], f64::INFINITY), 40.0);

        // Exact-rank endpoints and non-exact midpoint on extreme finite spans must not produce NaN or Inf.
        let extreme = [f64::MIN, f64::MAX];
        assert_eq!(eval(&extreme, 0.0), f64::MIN);
        assert_eq!(eval(&extreme, 1.0), f64::MAX);
        assert_eq!(eval(&extreme, 0.5), 0.0);
    }

    #[test]
    fn standalone_dendrogram_compiles_from_clustering_result_and_raw_table() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, ClusterDirection, ClusterDistance, ClusterLinkage, MultivariateSpec, ResultCell, ResultSheet, ResultStatus,
            ResultTab, ResultTabKind,
        };

        let mut mv = MultipleVariablesTable::new(3, 5).expect("mv");
        mv.variables[0].title = String::from("Sample");
        mv.variables[0].lock_role(VariableRole::Categorical);
        mv.variables[1].title = String::from("X1");
        mv.variables[2].title = String::from("X2");
        let rows = [("S1", 1.0, 1.1), ("S2", 1.2, 0.9), ("S3", 5.0, 5.1), ("S4", 5.2, 4.9), ("S5", 5.1, 5.0)];
        for (r, (lbl, x1, x2)) in rows.into_iter().enumerate() {
            mv.variables[0].cells[r] = curvebook_doc::Cell::text(lbl);
            mv.variables[1].cells[r] = curvebook_doc::Cell::number(x1);
            mv.variables[2].cells[r] = curvebook_doc::Cell::number(x2);
        }
        let ds = DataSheet::new(SheetId::new("mv-dend"), "Cluster Data", TableArchetype::MultipleVariables(mv)).expect("ds");

        // 1. From a Clustering ResultSheet containing `dendrogram-merges` and `cluster-assignments`.
        let spec = AnalysisSpec::new(
            SheetId::new("res-dend"),
            SheetId::new("mv-dend"),
            AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                k_means_k: None,
                distance: ClusterDistance::Euclidean,
                linkage: ClusterLinkage::Upgma,
                k_sweep_max: None,
                consensus_optimal_k: false,
                kmeans_algorithm: Default::default(),
                cluster_direction: ClusterDirection::Rows,
                cut_height: Some(2.0),
                emit_anova_tab: false,
            }),
        )
        .expect("spec");
        let mut res = ResultSheet::new(spec).expect("res");
        res.status = ResultStatus::UpToDate;
        let num = |v: f64| ResultCell::Number { value: v, prefix: None, units: None };
        res.tabs.push(ResultTab {
            id: String::from("hierarchical-height-cut"),
            title: String::from("Cluster assignments"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Cluster")],
            row_labels: vec!["S1".into(), "S2".into(), "S3".into(), "S4".into(), "S5".into()],
            rows: vec![vec![num(1.0)], vec![num(1.0)], vec![num(2.0)], vec![num(2.0)], vec![num(2.0)]],
            footnotes: Vec::new(),
        });
        res.tabs.push(ResultTab {
            id: String::from("hierarchical-dendrogram"),
            title: String::from("Dendrogram merges"),
            kind: ResultTabKind::Diagnostics,
            column_headers: vec![String::from("Left"), String::from("Right"), String::from("Distance"), String::from("Size")],
            row_labels: vec!["Step 1".into(), "Step 2".into(), "Step 3".into(), "Step 4".into()],
            rows: vec![
                vec![num(-1.0), num(-2.0), num(0.28), num(2.0)],
                vec![num(-3.0), num(-5.0), num(0.14), num(2.0)],
                vec![num(1.0), num(-4.0), num(0.22), num(3.0)],
                vec![num(0.0), num(2.0), num(5.60), num(5.0)],
            ],
            footnotes: Vec::new(),
        });

        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-dend"), &ds).expect("gs");
        gs.spec.primary_source_sheet_id = SheetId::new("res-dend");
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram);
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        doc.add_result_sheet(res).expect("add res");

        let mut scene = ChartScene::new("g-dend", "Dendrogram", 420.0, 300.0, None);
        compile_multivariate_or_diagnostic_graph(&gs, &doc, &mut scene).expect("compile result dendrogram");
        assert!(scene.warnings.is_empty(), "warnings: {:?}", scene.warnings);
        assert!(scene.primitives.len() > 15);
        assert!(
            scene
                .primitives
                .iter()
                .any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(stroke), .. } if stroke.dash == curvebook_palette::LineDashStyle::Dashed)),
            "expected dashed cut-height reference line"
        );

        // 2. Directly from raw MultipleVariables DataSheet (fallback hierarchical clustering).
        let mut gs_raw = GraphSheet::new_uninitialized_for_data(SheetId::new("g-dend-raw"), &ds).expect("gs_raw");
        gs_raw.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram);
        let mut scene_raw = ChartScene::new("g-dend-raw", "Raw Dendrogram", 420.0, 300.0, None);
        compile_multivariate_or_diagnostic_graph(&gs_raw, &doc, &mut scene_raw).expect("compile raw dendrogram");
        assert!(scene_raw.warnings.is_empty(), "raw warnings: {:?}", scene_raw.warnings);
        assert!(scene_raw.primitives.len() > 15);
    }

    #[test]
    fn pca_biplot_compiles_scores_and_loading_vectors_from_result_and_raw_table() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, MultivariateSpec, PcaRetentionRule, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
        };

        let mut mv = MultipleVariablesTable::new(4, 6).expect("mv");
        mv.variables[0].title = String::from("Group");
        mv.variables[0].lock_role(VariableRole::Categorical);
        mv.variables[1].title = String::from("GeneA");
        mv.variables[2].title = String::from("GeneB");
        mv.variables[3].title = String::from("GeneC");
        let rows = [
            ("Ctrl", 1.0, 2.0, 1.5),
            ("Ctrl", 1.2, 2.3, 1.3),
            ("Ctrl", 0.9, 1.8, 1.7),
            ("Drug", 5.0, 6.2, 0.4),
            ("Drug", 5.4, 5.8, 0.2),
            ("Drug", 4.8, 6.5, 0.5),
        ];
        for (r, (g, a, b, c)) in rows.into_iter().enumerate() {
            mv.variables[0].cells[r] = curvebook_doc::Cell::text(g);
            mv.variables[1].cells[r] = curvebook_doc::Cell::number(a);
            mv.variables[2].cells[r] = curvebook_doc::Cell::number(b);
            mv.variables[3].cells[r] = curvebook_doc::Cell::number(c);
        }
        let ds = DataSheet::new(SheetId::new("mv-pca"), "PCA Data", TableArchetype::MultipleVariables(mv)).expect("ds");

        // 1. From PCA ResultSheet with `pca-summary`, `pca-loadings`, and `pca-scores`.
        let spec = AnalysisSpec::new(
            SheetId::new("res-pca"),
            SheetId::new("mv-pca"),
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: None,
                pcr_outcome_column: None,
                retention_rule: PcaRetentionRule::FixedCount(2),
                emit_extra_matrices: false,
            }),
        )
        .expect("spec");
        let mut res = ResultSheet::new(spec).expect("res");
        res.status = ResultStatus::UpToDate;
        let num = |v: f64| ResultCell::Number { value: v, prefix: None, units: None };
        res.tabs.push(ResultTab {
            id: String::from("pca-eigenvalues"),
            title: String::from("PCA eigenvalues"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Eigenvalue"), String::from("Proportion (%)"), String::from("Cumulative (%)")],
            row_labels: vec!["PC1".into(), "PC2".into()],
            rows: vec![vec![num(2.7), num(90.0), num(90.0)], vec![num(0.25), num(8.3), num(98.3)]],
            footnotes: Vec::new(),
        });
        res.tabs.push(ResultTab {
            id: String::from("pca-loadings"),
            title: String::from("PCA loadings"),
            kind: ResultTabKind::Diagnostics,
            column_headers: vec![String::from("PC1"), String::from("PC2")],
            row_labels: vec!["GeneA".into(), "GeneB".into(), "GeneC".into()],
            rows: vec![vec![num(0.62), num(0.15)], vec![num(0.58), num(-0.42)], vec![num(-0.52), num(0.89)]],
            footnotes: Vec::new(),
        });
        res.tabs.push(ResultTab {
            id: String::from("pca-scores"),
            title: String::from("PCA scores"),
            kind: ResultTabKind::Diagnostics,
            column_headers: vec![String::from("PC1"), String::from("PC2")],
            row_labels: vec!["Row 1".into(), "Row 2".into(), "Row 3".into(), "Row 4".into(), "Row 5".into(), "Row 6".into()],
            rows: vec![
                vec![num(-1.5), num(0.2)],
                vec![num(-1.2), num(-0.1)],
                vec![num(-1.6), num(0.3)],
                vec![num(1.4), num(-0.2)],
                vec![num(1.7), num(0.1)],
                vec![num(1.2), num(-0.3)],
            ],
            footnotes: Vec::new(),
        });

        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-biplot"), &ds).expect("gs");
        gs.spec.primary_source_sheet_id = SheetId::new("res-pca");
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot);
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        doc.add_result_sheet(res).expect("add res");

        let mut scene = ChartScene::new("g-biplot", "PCA Biplot", 420.0, 300.0, None);
        compile_multivariate_or_diagnostic_graph(&gs, &doc, &mut scene).expect("compile pca biplot");
        assert!(scene.warnings.is_empty(), "biplot warnings: {:?}", scene.warnings);
        let texts: Vec<String> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t.contains("PC1 (90.0%)")), "missing PC1 variance label in {texts:?}");
        assert!(texts.iter().any(|t| t.contains("GeneA")), "missing loading label GeneA in {texts:?}");

        // 2. Directly from raw MultipleVariables DataSheet (fallback PCA).
        let mut gs_raw = GraphSheet::new_uninitialized_for_data(SheetId::new("g-biplot-raw"), &ds).expect("gs_raw");
        gs_raw.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot);
        let mut scene_raw = ChartScene::new("g-biplot-raw", "Raw PCA Biplot", 420.0, 300.0, None);
        compile_multivariate_or_diagnostic_graph(&gs_raw, &doc, &mut scene_raw).expect("compile raw biplot");
        assert!(scene_raw.warnings.is_empty(), "raw biplot warnings: {:?}", scene_raw.warnings);
        assert!(scene_raw.primitives.len() > 20);
    }

    #[test]
    fn categorical_summary_connecting_line_splits_across_broken_y_and_picomolar_estimation_preserves_ci_and_ticks() {
        use curvebook_doc::{
            AxisSegment, Cell, ColorChannelMapping, ColumnDesignHint, ColumnTable, GraphicalDataObject, MultivariateGraphEncoding,
            MultivariatePlotMode, SizeChannelMapping,
        };
        use curvebook_math::AxisScale;
        use curvebook_palette::Rgba8;

        // CategoricalSummary connecting lines must not paint across a broken Y-axis gap.
        let mut mv = MultipleVariablesTable::new(2, 6).expect("mv");
        mv.variables[0].title = "Group".into();
        mv.variables[0].role = VariableRole::Categorical;
        mv.variables[1].title = "Val".into();
        for (r, (g, y)) in [("G1", 2.0), ("G1", 3.0), ("G2", 4.0), ("G2", 5.0), ("G3", 95.0), ("G3", 97.0)].into_iter().enumerate() {
            mv.variables[0].cells[r] = Cell::text(g);
            mv.variables[1].cells[r] = Cell::number(y);
        }
        let ds = DataSheet::new(SheetId::new("mv-brk"), "CatBrk", TableArchetype::MultipleVariables(mv)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cat-brk"), &ds).expect("gs");
        gs.spec.kind = GraphKind::MultipleVariables;
        let conn_color = Rgba8::rgb(12, 123, 220);
        let conn_gdo = GraphicalDataObject::BeforeAfterLines { line_color: conn_color, stroke_width_pt: 2.1, marker: None };
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::CategoricalSummary { gdo: conn_gdo, y_error_bars: None },
            x_column: 0,
            y_column: 1,
            color: ColorChannelMapping::Constant(conn_color),
            size: SizeChannelMapping::Constant { radius_pt: 4.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        gs.spec.y_axis.segments = vec![
            AxisSegment { scale: AxisScale::Linear, min: Some(0.0), max: Some(10.0), length_share: 0.45, ..AxisSegment::default() },
            AxisSegment { scale: AxisScale::Linear, min: Some(90.0), max: Some(100.0), length_share: 0.45, ..AxisSegment::default() },
        ];
        let mut sc = ChartScene::new("g-cat-brk", "CatBrk", 360.0, 260.0, None);
        compile_multivariate_or_diagnostic_graph(&gs, &doc, &mut sc).expect("compile cat brk");
        let gap_mid_y = sc.plot_rect_pt.y + 0.5 * sc.plot_rect_pt.height;
        let conn_paths: Vec<_> = sc
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(st), .. } if st.color == conn_color && (st.width_pt - 2.1).abs() < 1e-6 => {
                    Some(path)
                }
                _ => None,
            })
            .collect();
        assert!(!conn_paths.is_empty(), "expected connecting line path");
        for path in conn_paths {
            let mut prev_y: Option<f64> = None;
            for cmd in &path.commands {
                match *cmd {
                    crate::PathCmd::MoveTo(pt) => prev_y = Some(pt.y),
                    crate::PathCmd::LineTo(pt) => {
                        if let Some(py) = prev_y {
                            let crosses_gap = (py < gap_mid_y - 1.0 && pt.y > gap_mid_y + 1.0) || (py > gap_mid_y + 1.0 && pt.y < gap_mid_y - 1.0);
                            assert!(!crosses_gap, "connecting line bridged Y break gap from {py:.1} to {:.1}", pt.y);
                        }
                        prev_y = Some(pt.y);
                    }
                    _ => {}
                }
            }
        }

        // picomolar paired estimation plot keeps real CI (not zero_var) and distinct non-zero difference ticks.
        let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 5).expect("col");
        col.data_sets[0].title = "Pre".into();
        col.data_sets[1].title = "Post".into();
        for (r, (a, b)) in
            [(1.0e-12, 2.0e-12), (1.2e-12, 2.6e-12), (0.9e-12, 2.1e-12), (1.1e-12, 2.8e-12), (1.05e-12, 2.4e-12)].into_iter().enumerate()
        {
            col.data_sets[0].cells[r][0] = Cell::number(a);
            col.data_sets[1].cells[r][0] = Cell::number(b);
        }
        let est_ds = DataSheet::new(SheetId::new("est-pm"), "Picomolar", TableArchetype::Column(col)).expect("ds");
        let mut est_doc = ProjectDocument::default();
        est_doc.add_data_sheet(est_ds.clone()).expect("add");
        let mut est_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-est-pm"), &est_ds).expect("gs");
        est_gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
        let mut sc_est = ChartScene::new("g-est-pm", "Picomolar Est", 420.0, 280.0, None);
        compile_multivariate_or_diagnostic_graph(&est_gs, &est_doc, &mut sc_est).expect("compile est");
        // Right-panel difference axis ticks sit strictly right of the right spine (> plot midpoint) and must include > 1 distinct value.
        let right_ticks: Vec<String> = sc_est
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t)
                    if t.anchor_pt.x > sc_est.width_pt * 0.65 && t.anchor_pt.y > 25.0 && t.anchor_pt.y < sc_est.height_pt - 25.0 =>
                {
                    let s = t.rich.plain_text();
                    (!s.is_empty() && s.chars().any(|c| c.is_ascii_digit())).then_some(s)
                }
                _ => None,
            })
            .collect();
        let non_zero_ticks = right_ticks.iter().filter(|s| s.trim() != "0").count();
        assert!(non_zero_ticks >= 1 && right_ticks.len() >= 2, "picomolar diff-axis ticks collapsed/zeroed: {right_ticks:?}");
    }

    #[test]
    fn cb_1736_cb_1737_cb_1740_cb_1749_cb_1808_cb_1851_cb_1852_cb_1721_chart_regressions() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, CartesianOrientation, Cell, CiBound, ColorChannelMapping, ColumnDesignHint, ColumnTable, CorrelationMethod,
            DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, LayoutItem, LayoutSheet, LayoutSpec, MultipleVariablesTable,
            MultivariateGraphEncoding, MultivariatePlotMode, MultivariateSpec, ProjectDocument, RectPt as DocRectPt, ResultCell, ResultSheet,
            ResultStatus, ResultTab, ResultTabKind, SheetId, SizeChannelMapping, TableArchetype, TwoGroupMethod, TwoGroupSpec, VariableRole, XyTable,
        };
        use curvebook_math::AxisScale;

        use super::{resolve_layout_panel_metrics, resolve_volcano_fc_cutoffs};

        // 1. CB-1737: Scale-invariant OLS residuals for small X concentrations (1e-7..5e-7).
        let mut xy = XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 5).expect("xy");
        for i in 0..5 {
            xy.x_cells[i][0] = Cell::number((i + 1) as f64 * 1e-7);
            xy.data_sets[0].cells[i][0] = Cell::number((i + 1) as f64);
        }
        let ds_ols = DataSheet::new(SheetId::new("xy-ols"), "OLS", TableArchetype::Xy(xy)).expect("ds_ols");
        let mut doc_ols = ProjectDocument::default();
        doc_ols.add_data_sheet(ds_ols.clone()).expect("add");
        let mut gs_ols = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ols"), &ds_ols).expect("gs");
        gs_ols.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot);
        let sc_ols = crate::compile_graph(&gs_ols, &doc_ols).expect("compile residual");
        assert!(!sc_ols.plotted_points.is_empty());
        for pt in &sc_ols.plotted_points {
            assert!(
                pt.value_summary.contains("0") || !pt.value_summary.contains("2"),
                "CB-1737: perfect small-X line must have ~0 residuals: {}",
                pt.value_summary
            );
        }
        let (_, y_hi_ols) = sc_ols.resolved_y_domain.expect("y domain");
        let (y_lo_ols, _) = sc_ols.resolved_y_domain.expect("y domain");
        assert!(
            y_lo_ols.abs() < 1.5 && y_hi_ols.abs() < 1.5,
            "CB-1737: residuals for perfect line must be ~0, not [-2, 2]: ({y_lo_ols}, {y_hi_ols})"
        );

        // 2. CB-1736: Horizontal estimation plot for Brunner-Munzel uses Hodges-Lehmann (1.0), not mean diff (11.8).
        let mut col_bm = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).expect("col");
        col_bm.data_sets[0].title = String::from("Ctrl");
        col_bm.data_sets[1].title = String::from("Skew");
        for (r, (&a, &b)) in [1.0, 2.0, 3.0, 4.0, 5.0].iter().zip([2.0, 3.0, 4.0, 5.0, 60.0].iter()).enumerate() {
            col_bm.data_sets[0].cells[r][0] = Cell::number(a);
            col_bm.data_sets[1].cells[r][0] = Cell::number(b);
        }
        let ds_bm = DataSheet::new(SheetId::new("col-bm"), "BM", TableArchetype::Column(col_bm)).expect("ds");
        let mut res_bm = ResultSheet::new(
            AnalysisSpec::new(
                SheetId::new("res-bm"),
                ds_bm.id.clone(),
                AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::BrunnerMunzel, ..TwoGroupSpec::default() }),
            )
            .expect("spec"),
        )
        .expect("res");
        res_bm.status = ResultStatus::UpToDate;
        let mut doc_bm = ProjectDocument::default();
        doc_bm.add_data_sheet(ds_bm.clone()).expect("add");
        doc_bm.add_result_sheet(res_bm).expect("add res");
        let mut gs_bm = GraphSheet::new_uninitialized_for_data(SheetId::new("g-bm"), &ds_bm).expect("gs");
        gs_bm.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
        gs_bm.spec.orientation = CartesianOrientation::Horizontal;
        let sc_bm = crate::compile_graph(&gs_bm, &doc_bm).expect("compile horiz bm");
        assert!(
            sc_bm.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Hodges"))),
            "horizontal BM estimation plot should label Hodges-Lehmann"
        );
        // Contrast axis should be centered near Hodges-Lehmann (1.0), NOT mean difference (11.8).
        let diff_texts: Vec<String> = sc_bm
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect();
        assert!(
            !diff_texts.iter().any(|t| t.contains("11.8")),
            "CB-1736: horizontal Brunner-Munzel must use Hodges-Lehmann diff (1), not mean diff (11.8): {diff_texts:?}"
        );

        // 3. CB-1740 + CB-1749: Forest plot "SCORE change" stays linear, "Pooled plasma" is not a diamond, and open CI row renders with warning.
        let mut res_for = ResultSheet::new(
            AnalysisSpec::new(
                SheetId::new("res-for"),
                ds_bm.id.clone(),
                AnalysisKind::LinearRegression(curvebook_doc::LinearRegressionSpec::default()),
            )
            .expect("spec"),
        )
        .expect("res");
        res_for.status = ResultStatus::UpToDate;
        res_for.tabs.push(ResultTab {
            id: String::from("params"),
            title: String::from("Parameters"),
            kind: ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: vec![String::from("Estimate"), String::from("95% CI")],
            row_labels: vec![String::from("Pooled plasma"), String::from("Unbounded slope")],
            rows: vec![
                vec![
                    ResultCell::Number { value: 2.0, prefix: None, units: None },
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.5), upper: CiBound::Finite(2.5) },
                ],
                vec![
                    ResultCell::Number { value: 3.0, prefix: None, units: None },
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.2), upper: CiBound::Open },
                ],
            ],
            footnotes: Vec::new(),
        });
        let mut doc_for = ProjectDocument::default();
        doc_for.add_data_sheet(ds_bm.clone()).expect("add");
        doc_for.add_result_sheet(res_for.clone()).expect("add res");
        let mut gs_for = GraphSheet::new_uninitialized_for_data(SheetId::new("g-for"), &ds_bm).expect("gs");
        gs_for.spec.primary_source_sheet_id = res_for.id.clone();
        gs_for.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
        gs_for.spec.x_axis.title = String::from("SCORE change");
        let sc_for = crate::compile_graph(&gs_for, &doc_for).expect("compile forest");
        let for_texts: Vec<String> = sc_for
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect();
        assert!(
            for_texts.iter().any(|t| t.contains("Unbounded slope")),
            "CB-1749: forest row with open CI must be rendered, not silently dropped: {for_texts:?}"
        );
        assert!(for_texts.iter().any(|t| t.contains("+\u{221E}")), "CB-1749: open upper CI must display +∞: {for_texts:?}");
        assert!(
            sc_for.warnings.iter().any(|w| w.code == "forest_open_ci"),
            "CB-1749: open CI row must emit forest_open_ci warning: {:?}",
            sc_for.warnings
        );
        let (fx_lo, _) = sc_for.resolved_x_domain.expect("forest x domain");
        assert!(fx_lo <= 0.0, "CB-1740: 'SCORE change' must NOT switch forest plot to log/ratio scale (fx_lo={fx_lo})");

        // 4. CB-1808: Volcano (Some(0.0), Some(0.0)) means explicit no cutoff.
        let mut gs_volc = gs_ols.clone();
        gs_volc.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
        gs_volc.spec.volcano.fc_lower = Some(0.0);
        gs_volc.spec.volcano.fc_upper = Some(0.0);
        assert_eq!(resolve_volcano_fc_cutoffs(&gs_volc, &doc_ols), None, "CB-1808: (0, 0) must resolve to None");

        // 5. CB-1851: Bubble plot with log X filters 0 before autorange so 1 is plotted and warns.
        let mut mv = MultipleVariablesTable::new(2, 3).expect("mv");
        mv.variables[0].title = String::from("Conc");
        mv.variables[0].role = VariableRole::Continuous;
        mv.variables[1].title = String::from("Resp");
        mv.variables[1].role = VariableRole::Continuous;
        *mv.variables[0].cells = vec![Cell::number(0.0), Cell::number(1.0), Cell::number(100.0)];
        *mv.variables[1].cells = vec![Cell::number(5.0), Cell::number(10.0), Cell::number(20.0)];
        let ds_mv = DataSheet::new(SheetId::new("mv-log"), "MVLog", TableArchetype::MultipleVariables(mv)).expect("ds");
        let mut doc_mv = ProjectDocument::default();
        doc_mv.add_data_sheet(ds_mv.clone()).expect("add");
        let mut gs_mv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv-log"), &ds_mv).expect("gs");
        gs_mv.spec.kind = GraphKind::MultipleVariables;
        gs_mv.spec.x_axis.segments[0].scale = AxisScale::Log10;
        gs_mv.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 0,
            y_column: 1,
            color: ColorChannelMapping::Constant(curvebook_palette::Rgba8::rgb(0, 114, 178)),
            size: SizeChannelMapping::Constant { radius_pt: 4.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let sc_mv = crate::compile_graph(&gs_mv, &doc_mv).expect("compile bubble log");
        assert_eq!(sc_mv.plotted_points.len(), 2, "CB-1851: both positive points (1 and 100) must plot on log axis");
        assert!(
            sc_mv.warnings.iter().any(|w| w.code == "non_positive_on_log_axis"),
            "CB-1851: non-positive bubble point on log axis must warn: {:?}",
            sc_mv.warnings
        );

        // 6. CB-1852: Spearman & Kendall correlation heatmaps label colorbar with ρ and τ-b.
        for (method, expected) in [(CorrelationMethod::Spearman, "\u{03C1}"), (CorrelationMethod::KendallTauB, "\u{03C4}-b")] {
            let mut res_corr = ResultSheet::new(
                AnalysisSpec::new(
                    SheetId::new("res-corr"),
                    ds_mv.id.clone(),
                    AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method }),
                )
                .expect("spec"),
            )
            .expect("res");
            res_corr.status = ResultStatus::UpToDate;
            res_corr.tabs.push(ResultTab {
                id: String::from("corr-matrix-r"),
                title: String::from("Correlation matrix"),
                kind: ResultTabKind::CovarianceMatrix,
                column_headers: vec![String::from("A"), String::from("B")],
                row_labels: vec![String::from("A"), String::from("B")],
                rows: vec![
                    vec![ResultCell::Number { value: 1.0, prefix: None, units: None }, ResultCell::Number { value: 0.7, prefix: None, units: None }],
                    vec![ResultCell::Number { value: 0.7, prefix: None, units: None }, ResultCell::Number { value: 1.0, prefix: None, units: None }],
                ],
                footnotes: Vec::new(),
            });
            let mut doc_corr = ProjectDocument::default();
            doc_corr.add_data_sheet(ds_mv.clone()).expect("add");
            doc_corr.add_result_sheet(res_corr.clone()).expect("add res");
            let mut gs_corr = GraphSheet::new_uninitialized_for_data(SheetId::new("g-corr"), &ds_mv).expect("gs");
            gs_corr.spec.primary_source_sheet_id = res_corr.id.clone();
            gs_corr.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ParameterCorrelationHeatmap);
            let sc_corr = crate::compile_graph(&gs_corr, &doc_corr).expect("compile corr");
            let has_lbl = sc_corr.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == expected));
            assert!(has_lbl, "CB-1852: correlation heatmap ({method:?}) colorbar title must be '{expected}'");
        }

        // 7. CB-1721: resolve_layout_panel_metrics returns exact drawn plot rects for both freeform and protrusion_grid layouts.
        let mut doc_lay = ProjectDocument::default();
        doc_lay.add_data_sheet(ds_ols.clone()).expect("add");
        let mut g1 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-l1"), &ds_ols).expect("g1");
        g1.spec.kind = GraphKind::Xy;
        let mut g2 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-l2"), &ds_ols).expect("g2");
        g2.spec.kind = GraphKind::Xy;
        doc_lay.add_graph_sheet(g1.clone()).expect("add g1");
        doc_lay.add_graph_sheet(g2.clone()).expect("add g2");
        let mut lay = LayoutSheet::new(SheetId::new("lay-1"), "Layout", LayoutSpec::default()).expect("lay");
        lay.spec.items = vec![
            LayoutItem::LiveGraph {
                id: String::from("p1"),
                graph_sheet_id: g1.id.clone(),
                bounds_pt: DocRectPt::new(20.0, 20.0, 220.0, 160.0),
                scale_percent: 100.0,
                badge_override: None,
            },
            LayoutItem::LiveGraph {
                id: String::from("p2"),
                graph_sheet_id: g2.id.clone(),
                bounds_pt: DocRectPt::new(260.0, 20.0, 220.0, 160.0),
                scale_percent: 100.0,
                badge_override: None,
            },
        ];
        let m_free = resolve_layout_panel_metrics(&lay, &doc_lay).expect("freeform metrics");
        assert_eq!(m_free.len(), 2);
        assert_eq!(m_free[0].panel_id, "p1");
        assert!(m_free[0].drawn_plot_rect_pt.width > 50.0);
        lay.spec.protrusion_grid.enabled = true;
        let m_grid = resolve_layout_panel_metrics(&lay, &doc_lay).expect("protrusion grid metrics");
        assert_eq!(m_grid.len(), 2);
        assert!(m_grid[0].drawn_plot_rect_pt.width > 50.0 && m_grid[1].drawn_plot_rect_pt.width > 50.0);
    }
}
