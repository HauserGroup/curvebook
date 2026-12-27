//! Canonical single-column (`89 mm` / `252 × 180 pt`) reference-render harness (`FD4`, `F1.1`, `F6.2`)
//! and `ResolvedFigureStyle` cascade tests (`F2.7`, `F2.11`).

#[allow(dead_code)]
#[path = "../../examples/figure_gallery_parts/fixtures.rs"]
mod gallery_fixtures;

use curvebook_chart::{ScenePrimitive, UNIFIED_V1_STYLE, compile_graph, legacy_figure_style_for_family, preflight_check_scene, resolve_figure_style};
use curvebook_doc::{
    Cell, ColorChannelMapping, ColumnDesignHint, ColumnTable, ConnectingLineStyle, ContingencyTable, DataSheet, DiagnosticPlotKind, ErrorBarMetric,
    ErrorBarSpec, FigureStrokeRoles, FigureStyle, FigureStyleProfile, FigureTypeRoles, GraphKind, GraphSheet, GraphicalDataObject, GroupedTable,
    HistogramDisplayStyle, LineConnectionKind, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode, PartsOfWholeTable,
    ProjectDocument, SheetId, SizeChannelMapping, SizePt, SubcolumnMode, SurvivalTable, TableArchetype, VariableRole, WhiskerMethod, XyTable,
};
use curvebook_palette::{ColorRamp, ColormapId, LineDashStyle, PaletteId, Rgba8};

use crate::common::{TestResult, assert_all_primitives_finite};

/// Single-column journal width (`89 mm ≈ 252 pt`) by `63.5 mm ≈ 180 pt` (`F6.2`).
const SINGLE_COLUMN_SIZE_PT: SizePt = SizePt { width: 252.0, height: 180.0 };

#[test]
fn fd4_single_column_reference_renders_pass_preflight_across_all_families() -> TestResult {
    let mut doc = ProjectDocument::default();

    // 1. XY
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 4)?;
    xy.data_sets[0].title = String::from("Ctrl");
    xy.data_sets[1].title = String::from("Drug");
    for (r, (x, y0, y1)) in
        [(0.0, [1.0, 1.3], [1.2, 1.5]), (2.0, [2.1, 2.4], [3.6, 4.0]), (5.0, [4.0, 4.5], [6.8, 7.2]), (10.0, [7.8, 8.3], [11.0, 11.6])]
            .into_iter()
            .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r] = vec![Cell::number(y0[0]), Cell::number(y0[1])];
        xy.data_sets[1].cells[r] = vec![Cell::number(y1[0]), Cell::number(y1[1])];
    }
    let xy_ds = DataSheet::new(SheetId::new("ref-xy"), "Dose", TableArchetype::Xy(xy))?;
    let mut xy_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-xy"), &xy_ds)?;
    xy_gs.spec.title = String::from("Dose Response");
    doc.add_data_sheet(xy_ds)?;

    // 2. Column
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    col.data_sets[0].title = String::from("Veh");
    col.data_sets[1].title = String::from("Low");
    col.data_sets[2].title = String::from("High");
    for (c, vals) in [[2.0, 2.3, 2.7, 2.2], [4.1, 4.5, 4.8, 4.3], [7.0, 7.5, 8.0, 7.3]].into_iter().enumerate() {
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let col_ds = DataSheet::new(SheetId::new("ref-col"), "Groups", TableArchetype::Column(col))?;
    let col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-col"), &col_ds)?;
    doc.add_data_sheet(col_ds.clone())?;

    // 3. Grouped
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    grp.row_titles = vec![String::from("D1"), String::from("D7")];
    grp.data_sets[0].title = String::from("Ctrl");
    grp.data_sets[1].title = String::from("Tx");
    grp.data_sets[0].cells = vec![vec![Cell::number(3.0), Cell::number(3.4)], vec![Cell::number(4.0), Cell::number(4.5)]].into();
    grp.data_sets[1].cells = vec![vec![Cell::number(3.2), Cell::number(3.6)], vec![Cell::number(7.1), Cell::number(7.6)]].into();
    let grp_ds = DataSheet::new(SheetId::new("ref-grp"), "Grouped", TableArchetype::Grouped(grp))?;
    let grp_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-grp"), &grp_ds)?;
    doc.add_data_sheet(grp_ds)?;

    // 4. Contingency
    let mut cont = ContingencyTable::new(2, 2)?;
    cont.row_titles = vec![String::from("Pos"), String::from("Neg")];
    cont.data_sets[0].title = String::from("A");
    cont.data_sets[1].title = String::from("B");
    cont.data_sets[0].cells = vec![vec![Cell::number(14.0)], vec![Cell::number(26.0)]].into();
    cont.data_sets[1].cells = vec![vec![Cell::number(31.0)], vec![Cell::number(9.0)]].into();
    let cont_ds = DataSheet::new(SheetId::new("ref-cont"), "Contingency", TableArchetype::Contingency(cont))?;
    let cont_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-cont"), &cont_ds)?;
    doc.add_data_sheet(cont_ds)?;

    // 5. Parts of whole
    let mut pow = PartsOfWholeTable::new(1, 3)?;
    pow.slice_labels = vec![String::from("A"), String::from("B"), String::from("C")];
    pow.data_sets[0].cells = vec![vec![Cell::number(50.0)], vec![Cell::number(30.0)], vec![Cell::number(20.0)]].into();
    let pow_ds = DataSheet::new(SheetId::new("ref-pow"), "Shares", TableArchetype::PartsOfWhole(pow))?;
    let pow_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-pow"), &pow_ds)?;
    doc.add_data_sheet(pow_ds)?;

    // 6. Survival
    let mut surv = SurvivalTable::new(2, 5)?;
    surv.cohorts[0].title = String::from("Ctrl");
    surv.cohorts[1].title = String::from("Tx");
    for (r, (t, s0, s1)) in [(2.0, 1.0, 0.0), (4.0, 1.0, 1.0), (6.0, 0.0, 0.0), (8.0, 1.0, 1.0), (10.0, 1.0, 0.0)].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(s0);
        surv.cohorts[1].cells[r][0] = Cell::number(s1);
    }
    let surv_ds = DataSheet::new(SheetId::new("ref-surv"), "Survival", TableArchetype::Survival(surv))?;
    let mut surv_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-surv"), &surv_ds)?;
    surv_gs.spec.survival_number_at_risk = false;
    doc.add_data_sheet(surv_ds)?;

    // 7. Histogram
    let mut hist_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 8)?;
    hist_col.data_sets[0].title = String::from("Samples");
    for (r, v) in [1.8, 2.2, 2.5, 2.7, 3.0, 3.2, 3.6, 4.1].into_iter().enumerate() {
        hist_col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let hist_ds = DataSheet::new(SheetId::new("ref-hist"), "Distribution", TableArchetype::Column(hist_col))?;
    let mut hist_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-hist"), &hist_ds)?;
    hist_gs.spec.kind = GraphKind::Histogram;
    hist_gs.spec.histogram.display_style = HistogramDisplayStyle::Bars;
    hist_gs.spec.histogram.show_gaussian_overlay = true;
    hist_gs.spec.legend.visible = false;
    doc.add_data_sheet(hist_ds)?;

    // 8. Multivariate bubble & categorical
    let mut mv = MultipleVariablesTable::new(5, 4)?;
    mv.variables[0].title = String::from("X");
    mv.variables[0].role = VariableRole::Continuous;
    mv.variables[0].cells = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)].into();
    mv.variables[1].title = String::from("Y");
    mv.variables[1].role = VariableRole::Continuous;
    mv.variables[1].cells = vec![Cell::number(2.5), Cell::number(5.0), Cell::number(7.2), Cell::number(9.1)].into();
    mv.variables[2].title = String::from("S");
    mv.variables[2].role = VariableRole::Continuous;
    mv.variables[2].cells = vec![Cell::number(10.0), Cell::number(25.0), Cell::number(40.0), Cell::number(60.0)].into();
    mv.variables[3].title = String::from("C");
    mv.variables[3].role = VariableRole::Continuous;
    mv.variables[3].cells = vec![Cell::number(0.1), Cell::number(0.4), Cell::number(0.7), Cell::number(0.95)].into();
    mv.variables[4].title = String::from("Grp");
    mv.variables[4].role = VariableRole::Categorical;
    mv.variables[4].cells = vec![Cell::text("WT"), Cell::text("WT"), Cell::text("KO"), Cell::text("KO")].into();
    let mv_ds = DataSheet::new(SheetId::new("ref-mv"), "MV", TableArchetype::MultipleVariables(mv))?;
    let mut mv_bubble_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-mv-bubble"), &mv_ds)?;
    mv_bubble_gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(3, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, None),
        size: SizeChannelMapping::Variable { column: 2, min_radius_pt: 2.5, max_radius_pt: 8.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let mut mv_cat_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-mv-cat"), &mv_ds)?;
    mv_cat_gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary { gdo: col_gs.spec.series[0].gdo.clone(), y_error_bars: Some(ErrorBarSpec::default()) },
        x_column: 4,
        y_column: 1,
        color: ColorChannelMapping::Categorical { column: 4, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Constant { radius_pt: 2.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    doc.add_data_sheet(mv_ds.clone())?;

    // 9. Representative diagnostic plots
    let mut diag_roc = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-roc"), &col_ds)?;
    diag_roc.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve);
    let mut diag_volcano = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-volcano"), &mv_ds)?;
    diag_volcano.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    diag_volcano.spec.multivariate = None;
    diag_volcano.spec.legend.visible = false;
    let mut diag_ba = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-ba"), &mv_ds)?;
    diag_ba.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    diag_ba.spec.multivariate = None;
    let mut diag_qq = GraphSheet::new_uninitialized_for_data(SheetId::new("ref-g-qq"), &mv_ds)?;
    diag_qq.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
    diag_qq.spec.multivariate = None;

    let mut graphs = vec![
        ("xy", xy_gs),
        ("column", col_gs),
        ("grouped", grp_gs),
        ("contingency", cont_gs),
        ("parts_of_whole", pow_gs),
        ("survival", surv_gs),
        ("histogram", hist_gs),
        ("multivariate_bubble", mv_bubble_gs),
        ("multivariate_categorical", mv_cat_gs),
        ("diagnostic_roc", diag_roc),
        ("diagnostic_volcano", diag_volcano),
        ("diagnostic_bland_altman", diag_ba),
        ("diagnostic_qq", diag_qq),
    ];

    for (name, gs) in &mut graphs {
        gs.spec.canvas_size_pt = SINGLE_COLUMN_SIZE_PT;
        gs.spec.figure_style = FigureStyle::unified_v1();
        let scene = compile_graph(gs, &doc)?;
        assert_all_primitives_finite(&scene);
        assert!(!scene.primitives.is_empty(), "{name}: empty reference render");
        let issues = preflight_check_scene(&scene);
        assert!(issues.is_empty(), "{name} (252x180 pt UnifiedV1): preflight issues: {issues:?}");
    }
    Ok(())
}

#[test]
fn figure_style_cascade_resolves_profile_project_and_graph_layers() -> TestResult {
    let mut doc = ProjectDocument::default();
    let xy = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    let ds = DataSheet::new(SheetId::new("cascade-xy"), "XY", TableArchetype::Xy(xy))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("cascade-g"), &ds)?;

    // Default PR 1b profile for newly created graphs is UnifiedV1 (252x180 pt).
    let unified = resolve_figure_style(&doc, &gs.spec);
    assert_eq!(unified, UNIFIED_V1_STYLE);
    assert_eq!(unified.profile, FigureStyleProfile::UnifiedV1);
    assert_eq!(unified.arrow_pt, 1.0);
    assert_eq!(unified.leader_pt, 0.5);
    assert_eq!(unified.typography().title_pt, 12.0);
    assert_eq!(unified.typography().fit_summary_pt, 8.5);

    // Switching profile to LegacyV1 yields frozen per-family legacy defaults.
    gs.spec.figure_style = FigureStyle::legacy_v1();
    let legacy = resolve_figure_style(&doc, &gs.spec);
    assert_eq!(legacy, legacy_figure_style_for_family(GraphKind::Xy));
    assert_eq!(legacy.profile, FigureStyleProfile::LegacyV1);
    assert_eq!(legacy.arrow_pt, 1.25);

    // Project override applies beneath graph override (F2.7).
    gs.spec.figure_style = FigureStyle::unified_v1();
    doc.figure_style = Some(FigureStyle {
        profile: FigureStyleProfile::UnifiedV1,
        type_roles: FigureTypeRoles { title_pt: Some(14.0), tick_pt: Some(9.0), ..FigureTypeRoles::default() },
        stroke_roles: FigureStrokeRoles { arrow_pt: Some(1.2), ..FigureStrokeRoles::default() },
        ..FigureStyle::unified_v1()
    });
    gs.spec.figure_style.type_roles.tick_pt = Some(8.0);
    let cascaded = resolve_figure_style(&doc, &gs.spec);
    assert_eq!(cascaded.title_pt, 14.0, "project title override inherited");
    assert_eq!(cascaded.arrow_pt, 1.2, "project arrow override inherited");
    assert_eq!(cascaded.tick_pt, 8.0, "graph tick override wins over project override");
    Ok(())
}

#[test]
fn fd4_all_16_diagnostic_plot_kinds_pass_single_column_preflight() -> TestResult {
    let cases = gallery_fixtures::build_all_canonical_cases().map_err(|e| format!("gallery fixtures failed: {e}"))?;
    let mut seen_diags = std::collections::HashSet::new();

    for case in &cases {
        assert_eq!(case.graph.spec.canvas_size_pt, SINGLE_COLUMN_SIZE_PT, "{}: expected 252x180 pt", case.id);
        assert_eq!(case.graph.spec.figure_style.profile, FigureStyleProfile::UnifiedV1, "{}: expected UnifiedV1", case.id);
        if let GraphKind::Diagnostic(dk) = case.graph.spec.kind {
            seen_diags.insert(dk);
        }
        let scene = compile_graph(&case.graph, &case.doc)?;
        assert_all_primitives_finite(&scene);
        assert!(!scene.primitives.is_empty(), "{}: empty reference render", case.id);
        let issues = preflight_check_scene(&scene);
        assert!(issues.is_empty(), "{} (252x180 pt UnifiedV1): preflight issues: {issues:?}", case.id);
    }

    let all_16 = [
        DiagnosticPlotKind::Heatmap,
        DiagnosticPlotKind::Volcano,
        DiagnosticPlotKind::BlandAltman,
        DiagnosticPlotKind::RocCurve,
        DiagnosticPlotKind::ForestPlot,
        DiagnosticPlotKind::ResidualPlot,
        DiagnosticPlotKind::NormalQqPlot,
        DiagnosticPlotKind::HomoscedasticityPlot,
        DiagnosticPlotKind::ActualVsPredictedPlot,
        DiagnosticPlotKind::ResidualVsRowPlot,
        DiagnosticPlotKind::GapStatisticPlot,
        DiagnosticPlotKind::ParameterCorrelationHeatmap,
        DiagnosticPlotKind::Dendrogram,
        DiagnosticPlotKind::PcaBiplot,
        DiagnosticPlotKind::EstimationPlot,
        DiagnosticPlotKind::LognormalQqPlot,
    ];
    for kind in all_16 {
        // Exhaustive match ensures any future DiagnosticPlotKind variant must be added above.
        match kind {
            DiagnosticPlotKind::Heatmap
            | DiagnosticPlotKind::Volcano
            | DiagnosticPlotKind::BlandAltman
            | DiagnosticPlotKind::RocCurve
            | DiagnosticPlotKind::ForestPlot
            | DiagnosticPlotKind::ResidualPlot
            | DiagnosticPlotKind::NormalQqPlot
            | DiagnosticPlotKind::HomoscedasticityPlot
            | DiagnosticPlotKind::ActualVsPredictedPlot
            | DiagnosticPlotKind::ResidualVsRowPlot
            | DiagnosticPlotKind::GapStatisticPlot
            | DiagnosticPlotKind::ParameterCorrelationHeatmap
            | DiagnosticPlotKind::Dendrogram
            | DiagnosticPlotKind::PcaBiplot
            | DiagnosticPlotKind::EstimationPlot
            | DiagnosticPlotKind::LognormalQqPlot => {}
        }
        assert!(seen_diags.contains(&kind), "missing FD4 reference render for {kind:?}");
    }
    assert_eq!(seen_diags.len(), 16);
    Ok(())
}

#[test]
fn f45_dispersion_and_whisker_labels_appear_in_unified_and_preserve_legacy_v1() -> TestResult {
    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5)?;
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Tx");
    for (c, vals) in [[2.0, 2.3, 2.7, 2.2, 2.5], [4.1, 4.5, 4.8, 4.3, 4.6]].into_iter().enumerate() {
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("f45-col"), "Groups", TableArchetype::Column(col))?;
    doc.add_data_sheet(ds.clone())?;

    let scene_texts = |scene: &curvebook_chart::ChartScene| -> Vec<String> {
        scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect()
    };

    for (metric, expected) in [
        (ErrorBarMetric::Sd, "SD"),
        (ErrorBarMetric::Sem, "SEM"),
        (ErrorBarMetric::ConfidenceInterval95, "95% CI"),
        (ErrorBarMetric::InterquartileRange, "IQR"),
        (ErrorBarMetric::Range, "Range"),
    ] {
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("f45-g-eb"), &ds)?;
        gs.spec.canvas_size_pt = SINGLE_COLUMN_SIZE_PT;
        gs.spec.figure_style = FigureStyle::unified_v1();
        for s in &mut gs.spec.series {
            s.y_error_bars = Some(ErrorBarSpec { metric, ..ErrorBarSpec::default() });
        }
        let scene = compile_graph(&gs, &doc)?;
        let texts = scene_texts(&scene);
        assert!(texts.iter().any(|t| t.contains("Error bars:") && t.contains(expected)), "expected {expected} subtitle in {texts:?}");
        assert!(preflight_check_scene(&scene).is_empty(), "preflight must stay clean for {metric:?}");

        // LegacyV1 omits the new dispersion subtitle to preserve F2.11 equivalence.
        gs.spec.figure_style = FigureStyle::legacy_v1();
        let legacy_scene = compile_graph(&gs, &doc)?;
        let legacy_texts = scene_texts(&legacy_scene);
        assert!(!legacy_texts.iter().any(|t| t.contains("Error bars:")), "LegacyV1 must not emit F4.5 subtitle");
    }

    for (whiskers, expected) in [
        (WhiskerMethod::Tukey1_5Iqr, "Tukey 1.5\u{00d7}IQR"),
        (WhiskerMethod::MinToMax, "min\u{2013}max"),
        (WhiskerMethod::Percentile10To90, "10\u{2013}90th percentile"),
        (WhiskerMethod::Percentile5To95, "5\u{2013}95th percentile"),
        (WhiskerMethod::Percentile2_5To97_5, "2.5\u{2013}97.5th percentile"),
        (WhiskerMethod::Percentile1To99, "1\u{2013}99th percentile"),
    ] {
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("f45-g-box"), &ds)?;
        gs.spec.canvas_size_pt = SINGLE_COLUMN_SIZE_PT;
        gs.spec.figure_style = FigureStyle::unified_v1();
        for s in &mut gs.spec.series {
            s.y_error_bars = None;
            s.gdo = GraphicalDataObject::BoxAndWhisker {
                whiskers,
                fill_color: Rgba8::rgb(180, 190, 205),
                stroke_color: Rgba8::BLACK,
                show_outliers: true,
                show_all_points: false,
            };
        }
        let scene = compile_graph(&gs, &doc)?;
        let texts = scene_texts(&scene);
        assert!(texts.iter().any(|t| t.contains("Whiskers:") && t.contains(expected)), "expected {expected} subtitle in {texts:?}");
        assert!(preflight_check_scene(&scene).is_empty(), "preflight must stay clean for {whiskers:?}");
    }
    Ok(())
}

#[test]
fn f47_monochrome_print_differentiates_line_dashes_across_xy_and_km() -> TestResult {
    let mut doc = ProjectDocument::default();

    // Multi-series XY with connecting lines under MonochromePrint
    let mut xy = XyTable::new(SubcolumnMode::Single, 3, 4)?;
    for (r, (x, y0, y1, y2)) in [(1.0, 2.0, 3.0, 4.0), (2.0, 4.0, 5.0, 6.0), (3.0, 6.0, 7.0, 8.0), (4.0, 8.0, 9.0, 10.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y0);
        xy.data_sets[1].cells[r][0] = Cell::number(y1);
        xy.data_sets[2].cells[r][0] = Cell::number(y2);
    }
    let xy_ds = DataSheet::new(SheetId::new("f47-xy"), "XY", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(xy_ds.clone())?;
    let mut xy_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("f47-g-xy"), &xy_ds)?;
    xy_gs.spec.figure_style = FigureStyle::unified_v1();
    xy_gs.spec.set_palette(PaletteId::MonochromePrint);
    for (idx, s) in xy_gs.spec.series.iter_mut().enumerate() {
        let explicit_dash = if idx == 2 { LineDashStyle::LongDash } else { LineDashStyle::Solid };
        s.gdo = GraphicalDataObject::ScatterAndLine {
            marker: None,
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: explicit_dash,
                stroke_width_pt: 1.5,
                color: PaletteId::MonochromePrint.color_at(idx),
            }),
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
            area_fill: None,
        };
    }
    let xy_scene = compile_graph(&xy_gs, &doc)?;
    let xy_legend = curvebook_chart::scales::legend_entries_from_graph_spec(&xy_gs.spec, &doc);
    assert_eq!(xy_legend.len(), 3);
    assert_eq!(xy_legend[0].dash_style, Some(LineDashStyle::Solid));
    assert_eq!(xy_legend[1].dash_style, Some(LineDashStyle::Dashed));
    assert_eq!(xy_legend[2].dash_style, Some(LineDashStyle::LongDash), "explicit non-Solid user override preserved");
    let xy_has_dashed =
        xy_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(s), .. } if s.dash == LineDashStyle::Dashed));
    let xy_has_long_dash =
        xy_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(s), .. } if s.dash == LineDashStyle::LongDash));
    assert!(xy_has_dashed, "second XY series should render with a dashed stroke in MonochromePrint");
    assert!(xy_has_long_dash, "third XY series should preserve explicit LongDash override");

    // LegacyV1 keeps Solid for default series
    xy_gs.spec.figure_style = FigureStyle::legacy_v1();
    let legacy_xy_legend = curvebook_chart::scales::legend_entries_from_graph_spec(&xy_gs.spec, &doc);
    assert_eq!(legacy_xy_legend[1].dash_style, Some(LineDashStyle::Solid));

    // Multi-cohort Kaplan-Meier survival curves under MonochromePrint
    let mut surv = SurvivalTable::new(2, 4)?;
    surv.cohorts[0].title = String::from("Ctrl");
    surv.cohorts[1].title = String::from("Tx");
    for (r, (t, s0, s1)) in [(2.0, 1.0, 0.0), (4.0, 1.0, 1.0), (6.0, 0.0, 1.0), (8.0, 1.0, 0.0)].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(s0);
        surv.cohorts[1].cells[r][0] = Cell::number(s1);
    }
    let surv_ds = DataSheet::new(SheetId::new("f47-surv"), "Surv", TableArchetype::Survival(surv))?;
    doc.add_data_sheet(surv_ds.clone())?;
    let mut surv_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("f47-g-surv"), &surv_ds)?;
    surv_gs.spec.figure_style = FigureStyle::unified_v1();
    surv_gs.spec.set_palette(PaletteId::MonochromePrint);
    let surv_scene = compile_graph(&surv_gs, &doc)?;
    let surv_legend = curvebook_chart::scales::legend_entries_from_graph_spec(&surv_gs.spec, &doc);
    assert_eq!(surv_legend.len(), 2);
    assert_eq!(surv_legend[0].dash_style, Some(LineDashStyle::Solid));
    assert_eq!(surv_legend[1].dash_style, Some(LineDashStyle::Dashed));
    let has_dashed_stroke =
        surv_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(s), .. } if s.dash == LineDashStyle::Dashed));
    assert!(has_dashed_stroke, "second KM curve should render with a dashed stroke in MonochromePrint");
    Ok(())
}

#[test]
fn categorical_bubble_size_maps_discrete_radii_and_legend_labels() -> TestResult {
    let mut mv = MultipleVariablesTable::new(3, 4)?;
    mv.variables[0].title = String::from("X");
    mv.variables[0].role = VariableRole::Continuous;
    mv.variables[0].cells = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)].into();
    mv.variables[1].title = String::from("Y");
    mv.variables[1].role = VariableRole::Continuous;
    mv.variables[1].cells = vec![Cell::number(2.0), Cell::number(4.0), Cell::number(6.0), Cell::number(8.0)].into();
    mv.variables[2].title = String::from("DoseTier");
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[2].cells = vec![Cell::text("Low"), Cell::text("Medium"), Cell::text("High"), Cell::text("Low")].into();

    let ds = DataSheet::new(SheetId::new("cat-bub-ds"), "MV", TableArchetype::MultipleVariables(mv))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("cat-bub-g"), &ds)?;
    gs.spec.canvas_size_pt = SINGLE_COLUMN_SIZE_PT;
    gs.spec.figure_style = FigureStyle::unified_v1();
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Constant(Rgba8::rgb(0, 114, 178)),
        size: SizeChannelMapping::Variable { column: 2, min_radius_pt: 2.0, max_radius_pt: 8.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds)?;

    let scene = compile_graph(&gs, &doc)?;
    assert!(!scene.warnings.iter().any(|w| w.code == "missing_bubble_size"), "categorical text cells must not be dropped as missing");
    assert_eq!(scene.plotted_points.len(), 4, "all 4 points should render");
    let texts: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    for expected in ["DoseTier", "Low", "Medium", "High"] {
        assert!(texts.iter().any(|t| t == expected), "expected size guide label '{expected}' in {texts:?}");
    }
    // Radii for Low (2.0), Medium (5.0), High (8.0) are stored in plotted_points radius_pt (clamped >= 3.0).
    let r_low = scene.plotted_points[0].radius_pt;
    let r_med = scene.plotted_points[1].radius_pt;
    let r_high = scene.plotted_points[2].radius_pt;
    assert!((r_med - 5.0).abs() < 1e-6, "expected Medium radius 5.0, got {r_med}");
    assert!((r_high - 8.0).abs() < 1e-6, "expected High radius 8.0, got {r_high}");
    assert!(r_low < r_med && r_med < r_high, "expected strictly increasing radii: {r_low} < {r_med} < {r_high}");
    assert!(preflight_check_scene(&scene).is_empty(), "preflight must pass for categorical bubble scatter");
    Ok(())
}
