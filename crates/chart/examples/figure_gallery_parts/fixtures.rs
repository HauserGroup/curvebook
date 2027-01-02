//! Canonical single-column (`252 × 180 pt`, `89 × 63.5 mm`) figure fixtures covering all
//! primary graph families and all 16 diagnostic plot subtypes (`FD4`, `F1.1`, `F6.2`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BlandAltmanSpec, Cell, ClusterDistance, ClusterLinkage, ColorChannelMapping, ColumnDesignHint, ColumnTable,
    ContingencyTable, DataSheet, DescriptiveSpec, DiagnosticPlotKind, ErrorBarSpec, FigureStyle, GlmFamily, GlmSpec, GraphKind, GraphSheet,
    GroupedTable, HistogramDisplayStyle, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode, MultivariateSpec,
    PartsOfWholeTable, ProjectDocument, SheetId, SizeChannelMapping, SizePt, SubcolumnMode, SurvivalTable, TableArchetype, VariableRole, XyTable,
};
use curvebook_palette::{ColorRamp, ColormapId, PaletteId};
use curvebook_stats::column::run_descriptive_analysis;
use curvebook_stats::multivariate::run_multivariate_analysis;
use curvebook_stats::regression::run_glm_analysis;
use curvebook_stats::two_group::run_bland_altman_analysis;

/// Single-column journal width (`89 mm ≈ 252 pt`) by `63.5 mm ≈ 180 pt` (`F6.2`).
pub(crate) const SINGLE_COLUMN_SIZE_PT: SizePt = SizePt { width: 252.0, height: 180.0 };

pub(crate) struct GalleryCase {
    pub(crate) id: &'static str,
    pub(crate) title: &'static str,
    pub(crate) family: &'static str,
    pub(crate) doc: ProjectDocument,
    pub(crate) graph: GraphSheet,
}

fn finish_graph(mut gs: GraphSheet, title: &str) -> GraphSheet {
    gs.spec.canvas_size_pt = SINGLE_COLUMN_SIZE_PT;
    gs.spec.figure_style = FigureStyle::unified_v1();
    if gs.spec.title.is_empty() {
        gs.spec.title = String::from(title);
    }
    gs
}

fn diag_graph(id: &str, ds: &DataSheet, source_id: SheetId, kind: DiagnosticPlotKind, title: &str) -> Result<GraphSheet, String> {
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(id), ds).map_err(|e| e.to_string())?;
    gs.spec.kind = GraphKind::Diagnostic(kind);
    gs.spec.primary_source_sheet_id = source_id;
    gs.spec.multivariate = None;
    gs.spec.legend.visible = false;
    Ok(finish_graph(gs, title))
}

fn set_cell(cells: &mut [Cell], idx: usize, val: Cell) {
    if let Some(slot) = cells.get_mut(idx) {
        *slot = val;
    }
}

fn build_xy_case() -> Result<GalleryCase, String> {
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 4).map_err(|e| e.to_string())?;
    if let Some(ds0) = xy.data_sets.get_mut(0) {
        ds0.title = String::from("Ctrl");
    }
    if let Some(ds1) = xy.data_sets.get_mut(1) {
        ds1.title = String::from("Drug");
    }
    for (r, (x, y0, y1)) in
        [(0.0, [1.0, 1.3], [1.2, 1.5]), (2.0, [2.1, 2.4], [3.6, 4.0]), (5.0, [4.0, 4.5], [6.8, 7.2]), (10.0, [7.8, 8.3], [11.0, 11.6])]
            .into_iter()
            .enumerate()
    {
        if let Some(x_row) = xy.x_cells.get_mut(r) {
            set_cell(x_row, 0, Cell::number(x));
        }
        if let Some(ds0) = xy.data_sets.get_mut(0)
            && let Some(row) = ds0.cells.get_mut(r)
        {
            *row = vec![Cell::number(y0[0]), Cell::number(y0[1])];
        }
        if let Some(ds1) = xy.data_sets.get_mut(1)
            && let Some(row) = ds1.cells.get_mut(r)
        {
            *row = vec![Cell::number(y1[0]), Cell::number(y1[1])];
        }
    }
    let ds = DataSheet::new(SheetId::new("fd4-xy"), "Dose", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("fd4-g-xy"), &ds).map_err(|e| e.to_string())?;
    gs.spec.x_axis.title = String::from("Concentration (uM)");
    gs.spec.y_axis.title = String::from("Response (%)");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    Ok(GalleryCase { id: "01_xy", title: "XY Scatter (Replicates)", family: "GraphKind::Xy", doc, graph: finish_graph(gs, "Dose Response") })
}

fn build_column_ds(id: &str) -> Result<DataSheet, String> {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).map_err(|e| e.to_string())?;
    for (c, (name, vals)) in [("Veh", [2.0, 2.3, 2.7, 2.2]), ("Low", [4.1, 4.5, 4.8, 4.3]), ("High", [7.0, 7.5, 8.0, 7.3])].into_iter().enumerate() {
        if let Some(ds) = col.data_sets.get_mut(c) {
            ds.title = String::from(name);
            for (r, v) in vals.into_iter().enumerate() {
                if let Some(row) = ds.cells.get_mut(r) {
                    set_cell(row, 0, Cell::number(v));
                }
            }
        }
    }
    DataSheet::new(SheetId::new(id), "Groups", TableArchetype::Column(col)).map_err(|e| e.to_string())
}

fn build_column_case() -> Result<GalleryCase, String> {
    let ds = build_column_ds("fd4-col")?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("fd4-g-col"), &ds).map_err(|e| e.to_string())?;
    gs.spec.x_axis.title = String::from("Treatment Group");
    gs.spec.y_axis.title = String::from("Signal (AU)");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    Ok(GalleryCase {
        id: "02_column",
        title: "Column Points + 95% CI",
        family: "GraphKind::Column",
        doc,
        graph: finish_graph(gs, "Treatment Groups"),
    })
}

fn build_grouped_case() -> Result<GalleryCase, String> {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).map_err(|e| e.to_string())?;
    grp.row_titles = vec![String::from("D1"), String::from("D7")];
    if let Some(ds0) = grp.data_sets.get_mut(0) {
        ds0.title = String::from("Ctrl");
        ds0.cells = vec![vec![Cell::number(3.0), Cell::number(3.4)], vec![Cell::number(4.0), Cell::number(4.5)]].into();
    }
    if let Some(ds1) = grp.data_sets.get_mut(1) {
        ds1.title = String::from("Tx");
        ds1.cells = vec![vec![Cell::number(3.2), Cell::number(3.6)], vec![Cell::number(7.1), Cell::number(7.6)]].into();
    }
    let ds = DataSheet::new(SheetId::new("fd4-grp"), "Grouped", TableArchetype::Grouped(grp)).map_err(|e| e.to_string())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("fd4-g-grp"), &ds).map_err(|e| e.to_string())?;
    gs.spec.x_axis.title = String::from("Timepoint (Day)");
    gs.spec.y_axis.title = String::from("Signal (AU)");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    Ok(GalleryCase { id: "03_grouped", title: "Grouped Two-Way", family: "GraphKind::Grouped", doc, graph: finish_graph(gs, "Timepoint Comparison") })
}

fn build_contingency_case() -> Result<GalleryCase, String> {
    let mut cont = ContingencyTable::new(2, 2).map_err(|e| e.to_string())?;
    cont.row_titles = vec![String::from("Pos"), String::from("Neg")];
    if let Some(ds0) = cont.data_sets.get_mut(0) {
        ds0.title = String::from("A");
        ds0.cells = vec![vec![Cell::number(14.0)], vec![Cell::number(26.0)]].into();
    }
    if let Some(ds1) = cont.data_sets.get_mut(1) {
        ds1.title = String::from("B");
        ds1.cells = vec![vec![Cell::number(31.0)], vec![Cell::number(9.0)]].into();
    }
    let ds = DataSheet::new(SheetId::new("fd4-cont"), "Contingency", TableArchetype::Contingency(cont)).map_err(|e| e.to_string())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("fd4-g-cont"), &ds).map_err(|e| e.to_string())?;
    gs.spec.x_axis.title = String::from("Outcome");
    gs.spec.y_axis.title = String::from("Subjects (n)");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    Ok(GalleryCase {
        id: "04_contingency",
        title: "Contingency Counts",
        family: "GraphKind::Contingency",
        doc,
        graph: finish_graph(gs, "Contingency"),
    })
}

fn build_parts_of_whole_case() -> Result<GalleryCase, String> {
    let mut pow = PartsOfWholeTable::new(1, 3).map_err(|e| e.to_string())?;
    pow.slice_labels = vec![String::from("A"), String::from("B"), String::from("C")];
    if let Some(ds0) = pow.data_sets.get_mut(0) {
        ds0.cells = vec![vec![Cell::number(50.0)], vec![Cell::number(30.0)], vec![Cell::number(20.0)]].into();
    }
    let ds = DataSheet::new(SheetId::new("fd4-pow"), "Shares", TableArchetype::PartsOfWhole(pow)).map_err(|e| e.to_string())?;
    let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("fd4-g-pow"), &ds).map_err(|e| e.to_string())?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    Ok(GalleryCase {
        id: "05_parts_of_whole",
        title: "Parts of Whole (Donut)",
        family: "GraphKind::PartsOfWhole",
        doc,
        graph: finish_graph(gs, "Composition"),
    })
}

fn build_survival_case() -> Result<GalleryCase, String> {
    let mut surv = SurvivalTable::new(2, 5).map_err(|e| e.to_string())?;
    if let Some(c0) = surv.cohorts.get_mut(0) {
        c0.title = String::from("Ctrl");
    }
    if let Some(c1) = surv.cohorts.get_mut(1) {
        c1.title = String::from("Tx");
    }
    for (r, (t, s0, s1)) in [(2.0, 1.0, 0.0), (4.0, 1.0, 1.0), (6.0, 0.0, 0.0), (8.0, 1.0, 1.0), (10.0, 1.0, 0.0)].into_iter().enumerate() {
        set_cell(&mut surv.times, r, Cell::number(t));
        if let Some(c0) = surv.cohorts.get_mut(0)
            && let Some(row) = c0.cells.get_mut(r)
        {
            set_cell(row, 0, Cell::number(s0));
        }
        if let Some(c1) = surv.cohorts.get_mut(1)
            && let Some(row) = c1.cells.get_mut(r)
        {
            set_cell(row, 0, Cell::number(s1));
        }
    }
    let ds = DataSheet::new(SheetId::new("fd4-surv"), "Survival", TableArchetype::Survival(surv)).map_err(|e| e.to_string())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("fd4-g-surv"), &ds).map_err(|e| e.to_string())?;
    gs.spec.survival_number_at_risk = true;
    gs.spec.x_axis.title = String::from("Time (Days)");
    gs.spec.y_axis.title = String::from("Survival Probability");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    Ok(GalleryCase {
        id: "06_survival",
        title: "Kaplan-Meier Survival",
        family: "GraphKind::Survival",
        doc,
        graph: finish_graph(gs, "Survival Curve"),
    })
}

fn build_histogram_case() -> Result<GalleryCase, String> {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 8).map_err(|e| e.to_string())?;
    if let Some(ds0) = col.data_sets.get_mut(0) {
        ds0.title = String::from("Samples");
        for (r, v) in [1.8, 2.2, 2.5, 2.7, 3.0, 3.2, 3.6, 4.1].into_iter().enumerate() {
            if let Some(row) = ds0.cells.get_mut(r) {
                set_cell(row, 0, Cell::number(v));
            }
        }
    }
    let ds = DataSheet::new(SheetId::new("fd4-hist"), "Distribution", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("fd4-g-hist"), &ds).map_err(|e| e.to_string())?;
    gs.spec.kind = GraphKind::Histogram;
    gs.spec.histogram.display_style = HistogramDisplayStyle::Bars;
    gs.spec.histogram.show_gaussian_overlay = true;
    gs.spec.legend.visible = false;
    gs.spec.x_axis.title = String::from("Measurement (AU)");
    gs.spec.y_axis.title = String::from("Count (n)");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    Ok(GalleryCase {
        id: "07_histogram",
        title: "Histogram + Gaussian",
        family: "GraphKind::Histogram",
        doc,
        graph: finish_graph(gs, "Distribution"),
    })
}

fn build_mv_ds(id: &str) -> Result<DataSheet, String> {
    let mut mv = MultipleVariablesTable::new(5, 6).map_err(|e| e.to_string())?;
    let specs: [(&str, VariableRole, [f64; 6]); 4] = [
        ("X", VariableRole::Continuous, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]),
        ("Y", VariableRole::Continuous, [2.5, 4.8, 6.9, 9.1, 11.4, 13.8]),
        ("S", VariableRole::Continuous, [10.0, 22.0, 35.0, 48.0, 55.0, 65.0]),
        ("C", VariableRole::Continuous, [0.1, 0.25, 0.45, 0.65, 0.82, 0.95]),
    ];
    for (idx, (title, role, vals)) in specs.into_iter().enumerate() {
        if let Some(var) = mv.variables.get_mut(idx) {
            var.title = String::from(title);
            var.role = role;
            var.cells = vals.into_iter().map(Cell::number).collect::<Vec<_>>().into();
        }
    }
    if let Some(var4) = mv.variables.get_mut(4) {
        var4.title = String::from("Grp");
        var4.lock_role(VariableRole::Categorical);
        var4.cells = ["WT", "WT", "WT", "KO", "KO", "KO"].into_iter().map(Cell::text).collect::<Vec<_>>().into();
    }
    DataSheet::new(SheetId::new(id), "MV", TableArchetype::MultipleVariables(mv)).map_err(|e| e.to_string())
}

fn build_mv_bubble_case() -> Result<GalleryCase, String> {
    let ds = build_mv_ds("fd4-mv-b")?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("fd4-g-mv-b"), &ds).map_err(|e| e.to_string())?;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(3, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, None),
        size: SizeChannelMapping::Variable { column: 2, min_radius_pt: 2.5, max_radius_pt: 7.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    gs.spec.x_axis.title = String::from("Predictor X (AU)");
    gs.spec.y_axis.title = String::from("Response Y (AU)");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    Ok(GalleryCase {
        id: "08_multivariate_bubble",
        title: "Multivariate Bubble Scatter",
        family: "GraphKind::MultipleVariables (Bubble)",
        doc,
        graph: finish_graph(gs, "Bubble Scatter"),
    })
}

fn build_mv_cat_case() -> Result<GalleryCase, String> {
    let col_ds = build_column_ds("fd4-mv-ref")?;
    let col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("fd4-mv-ref-g"), &col_ds).map_err(|e| e.to_string())?;
    let base_gdo = col_gs.spec.series.first().map(|s| s.gdo.clone()).ok_or_else(|| String::from("missing column series"))?;
    let ds = build_mv_ds("fd4-mv-c")?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("fd4-g-mv-c"), &ds).map_err(|e| e.to_string())?;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary { gdo: base_gdo, y_error_bars: Some(ErrorBarSpec::default()) },
        x_column: 4,
        y_column: 1,
        color: ColorChannelMapping::Categorical { column: 4, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Constant { radius_pt: 2.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    gs.spec.x_axis.title = String::from("Genotype");
    gs.spec.y_axis.title = String::from("Response Y (AU)");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    Ok(GalleryCase {
        id: "09_multivariate_categorical",
        title: "Multivariate Categorical",
        family: "GraphKind::MultipleVariables (Categorical)",
        doc,
        graph: finish_graph(gs, "Categorical Summary"),
    })
}

fn build_glm_mv_sheet() -> Result<DataSheet, String> {
    let mut mv = MultipleVariablesTable::new(4, 12).map_err(|e| e.to_string())?;
    let cols: [(&str, [f64; 12]); 4] = [
        ("X1", [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 5.5, 6.0]),
        ("X2", [1.2, 0.8, 2.1, 1.5, 3.0, 2.2, 3.8, 2.9, 4.1, 3.6, 4.9, 4.2]),
        ("Y", [3.1, 3.8, 5.7, 6.4, 8.2, 8.9, 11.1, 11.4, 13.5, 14.2, 16.4, 16.9]),
        ("Bin", [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0]),
    ];
    for (idx, (title, vals)) in cols.into_iter().enumerate() {
        if let Some(var) = mv.variables.get_mut(idx) {
            var.title = String::from(title);
            var.role = VariableRole::Continuous;
            var.cells = vals.into_iter().map(Cell::number).collect::<Vec<_>>().into();
        }
    }
    DataSheet::new(SheetId::new("fd4-glm-ds"), "GLM", TableArchetype::MultipleVariables(mv)).map_err(|e| e.to_string())
}

fn build_glm_diag_cases() -> Result<Vec<GalleryCase>, String> {
    let ds = build_glm_mv_sheet()?;
    let glm_spec = GlmSpec {
        family: GlmFamily::Linear,
        response_column: 2,
        predictor_columns: vec![0, 1],
        emit_influence_diagnostics: true,
        ..GlmSpec::default()
    };
    let an = AnalysisSpec::new(SheetId::new("fd4-glm-res"), ds.id.clone(), AnalysisKind::GeneralizedLinearModel(glm_spec.clone()))
        .map_err(|e| e.to_string())?;
    let res = run_glm_analysis(&ds, &an, &glm_spec).map_err(|e| e.to_string())?;
    let mut cases = Vec::new();
    for (id, title, family, kind) in [
        ("14_diag_forest", "Forest Plot", "DiagnosticPlotKind::ForestPlot", DiagnosticPlotKind::ForestPlot),
        ("18_diag_homoscedasticity", "Homoscedasticity", "DiagnosticPlotKind::HomoscedasticityPlot", DiagnosticPlotKind::HomoscedasticityPlot),
        (
            "19_diag_actual_vs_predicted",
            "Actual vs Predicted",
            "DiagnosticPlotKind::ActualVsPredictedPlot",
            DiagnosticPlotKind::ActualVsPredictedPlot,
        ),
        ("20_diag_residual_vs_row", "Residual vs Row", "DiagnosticPlotKind::ResidualVsRowPlot", DiagnosticPlotKind::ResidualVsRowPlot),
        (
            "22_diag_param_corr_heatmap",
            "Param Corr Heatmap",
            "DiagnosticPlotKind::ParameterCorrelationHeatmap",
            DiagnosticPlotKind::ParameterCorrelationHeatmap,
        ),
    ] {
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).map_err(|e| e.to_string())?;
        doc.add_result_sheet(res.clone()).map_err(|e| e.to_string())?;
        let gs = diag_graph(&format!("fd4-g-{id}"), &ds, res.id.clone(), kind, title)?;
        cases.push(GalleryCase { id, title, family, doc, graph: gs });
    }
    Ok(cases)
}

fn build_cluster_cases() -> Result<Vec<GalleryCase>, String> {
    let mut mv = MultipleVariablesTable::new(3, 8).map_err(|e| e.to_string())?;
    let cols: [(&str, [f64; 8]); 3] = [
        ("F1", [0.1, 0.2, -0.1, 0.0, 10.0, 10.2, 9.9, 10.1]),
        ("F2", [0.2, -0.1, 0.1, 0.0, 10.1, 9.8, 10.2, 10.0]),
        ("F3", [0.0, 0.1, -0.2, 0.1, 9.9, 10.1, 10.0, 9.8]),
    ];
    for (idx, (title, vals)) in cols.into_iter().enumerate() {
        if let Some(var) = mv.variables.get_mut(idx) {
            var.title = String::from(title);
            var.role = VariableRole::Continuous;
            var.cells = vals.into_iter().map(Cell::number).collect::<Vec<_>>().into();
        }
    }
    let ds = DataSheet::new(SheetId::new("fd4-clust-ds"), "Cluster", TableArchetype::MultipleVariables(mv)).map_err(|e| e.to_string())?;
    let clust_spec = MultivariateSpec::Clustering {
        k_means_k: None,
        distance: ClusterDistance::Euclidean,
        linkage: ClusterLinkage::Ward,
        k_sweep_max: Some(4),
        consensus_optimal_k: true,
        kmeans_algorithm: curvebook_doc::KMeansAlgorithm::default(),
        cluster_direction: curvebook_doc::ClusterDirection::default(),
        cut_height: None,
        emit_anova_tab: false,
    };
    let an =
        AnalysisSpec::new(SheetId::new("fd4-clust-res"), ds.id.clone(), AnalysisKind::Multivariate(clust_spec.clone())).map_err(|e| e.to_string())?;
    let res = run_multivariate_analysis(&ds, &an, &clust_spec).map_err(|e| e.to_string())?;

    let mut cases = Vec::new();
    for (id, title, family, kind) in [
        ("21_diag_gap_statistic", "Gap Statistic", "DiagnosticPlotKind::GapStatisticPlot", DiagnosticPlotKind::GapStatisticPlot),
        ("23_diag_dendrogram", "Dendrogram", "DiagnosticPlotKind::Dendrogram", DiagnosticPlotKind::Dendrogram),
    ] {
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).map_err(|e| e.to_string())?;
        doc.add_result_sheet(res.clone()).map_err(|e| e.to_string())?;
        let gs = diag_graph(&format!("fd4-g-{id}"), &ds, res.id.clone(), kind, title)?;
        cases.push(GalleryCase { id, title, family, doc, graph: gs });
    }
    Ok(cases)
}

fn build_remaining_diag_cases() -> Result<Vec<GalleryCase>, String> {
    let mut cases = Vec::new();
    let mv_ds = build_mv_ds("fd4-diag-mv")?;
    let col_ds = build_column_ds("fd4-diag-col")?;

    // Heatmap
    {
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(mv_ds.clone()).map_err(|e| e.to_string())?;
        let gs = diag_graph("fd4-g-hm", &mv_ds, mv_ds.id.clone(), DiagnosticPlotKind::Heatmap, "Heatmap")?;
        cases.push(GalleryCase { id: "10_diag_heatmap", title: "Heatmap", family: "DiagnosticPlotKind::Heatmap", doc, graph: gs });
    }
    // Volcano
    {
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(mv_ds.clone()).map_err(|e| e.to_string())?;
        let gs = diag_graph("fd4-g-vol", &mv_ds, mv_ds.id.clone(), DiagnosticPlotKind::Volcano, "Volcano Plot")?;
        cases.push(GalleryCase { id: "11_diag_volcano", title: "Volcano Plot", family: "DiagnosticPlotKind::Volcano", doc, graph: gs });
    }
    // Bland-Altman
    {
        let ba_col = build_column_ds("fd4-ba-col")?;
        let ba_spec = BlandAltmanSpec::default();
        let an = AnalysisSpec::new(SheetId::new("fd4-ba-res"), ba_col.id.clone(), AnalysisKind::BlandAltman(ba_spec)).map_err(|e| e.to_string())?;
        let res = run_bland_altman_analysis(&ba_col, &an, &ba_spec).map_err(|e| e.to_string())?;
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ba_col.clone()).map_err(|e| e.to_string())?;
        doc.add_result_sheet(res.clone()).map_err(|e| e.to_string())?;
        let gs = diag_graph("fd4-g-ba", &ba_col, res.id, DiagnosticPlotKind::BlandAltman, "Bland-Altman")?;
        cases.push(GalleryCase { id: "12_diag_bland_altman", title: "Bland-Altman", family: "DiagnosticPlotKind::BlandAltman", doc, graph: gs });
    }
    // ROC Curve
    {
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(col_ds.clone()).map_err(|e| e.to_string())?;
        let gs = diag_graph("fd4-g-roc", &col_ds, col_ds.id.clone(), DiagnosticPlotKind::RocCurve, "ROC Curve")?;
        cases.push(GalleryCase { id: "13_diag_roc", title: "ROC Curve", family: "DiagnosticPlotKind::RocCurve", doc, graph: gs });
    }
    // Residual Plot & Normal QQ
    for (id, title, family, kind) in [
        ("15_diag_residual", "Residual Plot", "DiagnosticPlotKind::ResidualPlot", DiagnosticPlotKind::ResidualPlot),
        ("16_diag_normal_qq", "Normal Q-Q", "DiagnosticPlotKind::NormalQqPlot", DiagnosticPlotKind::NormalQqPlot),
    ] {
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(mv_ds.clone()).map_err(|e| e.to_string())?;
        let gs = diag_graph(&format!("fd4-g-{id}"), &mv_ds, mv_ds.id.clone(), kind, title)?;
        cases.push(GalleryCase { id, title, family, doc, graph: gs });
    }
    // Lognormal QQ
    {
        let ln_ds = build_column_ds("fd4-lnqq-ds")?;
        let desc_spec = DescriptiveSpec { emit_qq_tabs: true, ..DescriptiveSpec::default() };
        let an = AnalysisSpec::new(SheetId::new("fd4-lnqq-res"), ln_ds.id.clone(), AnalysisKind::DescriptiveStats(desc_spec.clone()))
            .map_err(|e| e.to_string())?;
        let res = run_descriptive_analysis(&ln_ds, &an, &desc_spec).map_err(|e| e.to_string())?;
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ln_ds.clone()).map_err(|e| e.to_string())?;
        doc.add_result_sheet(res.clone()).map_err(|e| e.to_string())?;
        let gs = diag_graph("fd4-g-lnqq", &ln_ds, res.id, DiagnosticPlotKind::LognormalQqPlot, "Lognormal Q-Q")?;
        cases.push(GalleryCase { id: "17_diag_lognormal_qq", title: "Lognormal Q-Q", family: "DiagnosticPlotKind::LognormalQqPlot", doc, graph: gs });
    }
    // PCA Biplot
    {
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(mv_ds.clone()).map_err(|e| e.to_string())?;
        let gs = diag_graph("fd4-g-pca", &mv_ds, mv_ds.id.clone(), DiagnosticPlotKind::PcaBiplot, "PCA Biplot")?;
        cases.push(GalleryCase { id: "24_diag_pca_biplot", title: "PCA Biplot", family: "DiagnosticPlotKind::PcaBiplot", doc, graph: gs });
    }
    // Estimation Plot
    {
        let mut est_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6).map_err(|e| e.to_string())?;
        for (c, (name, vals)) in
            [("Ctrl", [10.0, 11.0, 12.0, 10.5, 11.5, 11.0]), ("Tx", [14.0, 15.0, 16.0, 14.5, 15.5, 15.0])].into_iter().enumerate()
        {
            if let Some(ds) = est_col.data_sets.get_mut(c) {
                ds.title = String::from(name);
                for (r, v) in vals.into_iter().enumerate() {
                    if let Some(row) = ds.cells.get_mut(r) {
                        set_cell(row, 0, Cell::number(v));
                    }
                }
            }
        }
        let est_ds = DataSheet::new(SheetId::new("fd4-est-ds"), "Estimation", TableArchetype::Column(est_col)).map_err(|e| e.to_string())?;
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(est_ds.clone()).map_err(|e| e.to_string())?;
        let gs = diag_graph("fd4-g-est", &est_ds, est_ds.id.clone(), DiagnosticPlotKind::EstimationPlot, "Estimation Plot")?;
        cases.push(GalleryCase { id: "25_diag_estimation", title: "Estimation Plot", family: "DiagnosticPlotKind::EstimationPlot", doc, graph: gs });
    }
    Ok(cases)
}

pub(crate) fn build_all_canonical_cases() -> Result<Vec<GalleryCase>, String> {
    let mut cases = vec![
        build_xy_case()?,
        build_column_case()?,
        build_grouped_case()?,
        build_contingency_case()?,
        build_parts_of_whole_case()?,
        build_survival_case()?,
        build_histogram_case()?,
        build_mv_bubble_case()?,
        build_mv_cat_case()?,
    ];
    cases.extend(build_glm_diag_cases()?);
    cases.extend(build_cluster_cases()?);
    cases.extend(build_remaining_diag_cases()?);
    cases.sort_by(|a, b| a.id.cmp(b.id));
    Ok(cases)
}
