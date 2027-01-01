//! Integration tests for Wave 1 survival/categorical charts, 5-channel multivariate plots,
//! all seven diagnostic plot subtypes, and multi-panel origin-aligned publication layouts.

use curvebook_chart::scene::{ChartScene, PathCmd, ScenePrimitive};
use curvebook_chart::{compile_graph, compile_layout};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AxisScale, AxisSpec, AxisThreshold, Cell, ColorChannelMapping, ColumnDesignHint, ColumnTable, ConstantValue,
    ContingencyTable, DataSheet, DiagnosticPlotKind, EquationDisplayMode, ErrorBarSpec, GraphAnnotation, GraphKind, GraphSheet, GraphicalDataObject,
    GroupedArrangement, InfoSheet, JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, LevelOrderKind, LevelOrderSpec, LinearRegressionSpec,
    MultipleVariablesTable, MultiplicitySpec, MultivariateGraphEncoding, MultivariatePlotMode, MultivariateSpec, PartsOfWholeLayout,
    PartsOfWholeTable, ProjectDocument, RectPt as DocRectPt, ReplicateOverlayStyle, ResultScalarEntry, ResultSheet, ResultStatus, RocCiMethod,
    RocSpec, SheetId, SizeChannelMapping, SubcolumnMode, SummaryMeasure, SurvivalAnalysisSpec, SurvivalTable, TableArchetype, VariableRole,
    WhiskerMethod, XyTable,
};
use curvebook_palette::{ColorRamp, ColormapId, LineDashStyle, PaletteId, Rgba8};
use curvebook_stats::{multivariate::run_multivariate_analysis, roc::run_roc_analysis, survival::run_survival_analysis};
use curvebook_text::SpanWeight;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn build_survival_doc(with_result_sheet: bool) -> TestResult<(ProjectDocument, GraphSheet)> {
    let mut surv = SurvivalTable::new(2, 10)?;
    surv.time_title = String::from("Months");
    surv.cohorts[0].title = String::from("Placebo");
    surv.cohorts[1].title = String::from("Treatment");
    let rows = [(1.0, 1, 0), (2.0, 1, 1), (3.0, 0, 0), (4.0, 1, 1), (6.0, 1, 0), (8.0, 0, 1), (10.0, 1, 0), (12.0, 1, 1), (15.0, 0, 0), (18.0, 1, 0)];
    for (r, (t, s0, s1)) in rows.into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(s0 as f64);
        surv.cohorts[1].cells[r][0] = Cell::number(s1 as f64);
    }

    let ds = DataSheet::new(SheetId::new("surv-data"), "Overall Survival", TableArchetype::Survival(surv))?;
    let mut doc = ProjectDocument::default();
    if with_result_sheet {
        let surv_spec = SurvivalAnalysisSpec::KaplanMeier {
            asymmetrical_greenwood_ci: false,
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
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
        };
        let mut spec = AnalysisSpec::new(SheetId::new("km-res"), ds.id.clone(), AnalysisKind::Survival(surv_spec.clone()))?;
        spec.selected_data_sets = vec![0, 1];
        let res = run_survival_analysis(&ds, &spec, &surv_spec)?;
        doc.add_result_sheet(res)?;
    }

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("surv-graph"), &ds)?;
    for s in &mut gs.spec.series {
        if let GraphicalDataObject::KaplanMeierStep { show_censored_ticks, show_greenwood_ci, ci_dashed, .. } = &mut s.gdo {
            *show_censored_ticks = true;
            *show_greenwood_ci = true;
            *ci_dashed = false;
        }
    }
    gs.spec.survival_number_at_risk = true;
    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(gs.clone())?;
    Ok((doc, gs))
}

#[test]
fn survival_direct_and_result_backed_emit_km_ci_censors_and_aligned_at_risk() -> TestResult {
    for backed in [false, true] {
        let (doc, gs) = build_survival_doc(backed)?;
        let scene = compile_graph(&gs, &doc)?;
        assert!(scene.warnings.is_empty(), "warnings={:?}", scene.warnings);

        // Greenwood shaded CI polygons (translucent fills inside plot rect)
        let ribbon_fills = scene
            .primitives
            .iter()
            .filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), stroke: None, clip: Some(_), .. } if f.color.a > 0 && f.color.a < 120))
            .count();
        assert!(ribbon_fills >= 2, "expected shaded CI ribbons, got {ribbon_fills}");

        // Censoring ticks are short 7pt vertical segments inside plot_rect
        let censor_ticks = scene
            .primitives
            .iter()
            .filter(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() == 2 => {
                    matches!((path.commands.first(), path.commands.get(1)), (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) if (a.x - b.x).abs() < 1e-6 && ((b.y - a.y).abs() - 7.0).abs() < 0.5)
                }
                _ => false,
            })
            .count();
        assert!(censor_ticks >= 3, "expected censoring ticks, got {censor_ticks}");

        // Number at risk label and aligned tick columns beneath X axis
        assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Number at risk"))));
        let tick_xs: Vec<f64> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } if path.commands.len() == 2 => {
                    match (path.commands.first(), path.commands.get(1)) {
                        (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b)))
                            if (a.y - scene.plot_rect_pt.bottom()).abs() < 0.5 && (b.y - (a.y + 4.0)).abs() < 0.5 =>
                        {
                            Some(a.x)
                        }
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect();
        let nar_xs: Vec<f64> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t)
                    if t.anchor_pt.y > scene.plot_rect_pt.bottom() + 45.0 && t.rich.plain_text().chars().all(|c| c.is_ascii_digit()) =>
                {
                    Some(t.anchor_pt.x)
                }
                _ => None,
            })
            .collect();
        assert!(!tick_xs.is_empty() && !nar_xs.is_empty());
        for nx in nar_xs {
            assert!(tick_xs.iter().any(|&tx| (tx - nx).abs() < 0.5), "at-risk column x={nx} did not align with any X tick");
        }
    }
    Ok(())
}

#[test]
fn parts_of_whole_all_three_layouts_and_contingency_modes() -> TestResult {
    let mut pow = PartsOfWholeTable::new(1, 4)?;
    pow.slice_labels = vec![String::from("CD4"), String::from("CD8"), String::from("NK"), String::from("B-Cell")];
    for (r, v) in [45.0, 25.0, 20.0, 10.0].into_iter().enumerate() {
        pow.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let ds = DataSheet::new(SheetId::new("pow"), "Immune Subset", TableArchetype::PartsOfWhole(pow))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    for layout in [PartsOfWholeLayout::Pie, PartsOfWholeLayout::Donut, PartsOfWholeLayout::StackedFractionBar] {
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-pow"), &ds)?;
        gs.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout, show_center_total: true };
        let scene = compile_graph(&gs, &doc)?;
        assert!(!scene.primitives.is_empty());
        match layout {
            PartsOfWholeLayout::Pie | PartsOfWholeLayout::Donut => {
                assert!(
                    scene.primitives.iter().any(
                        |p| matches!(p, ScenePrimitive::Path { path, .. } if path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. })))
                    )
                );
                if layout == PartsOfWholeLayout::Donut {
                    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Total: 100"))));
                }
            }
            PartsOfWholeLayout::StackedFractionBar => {
                assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "100%")));
            }
        }
    }

    let mut cont = ContingencyTable::new(2, 3)?;
    cont.row_titles = vec![String::from("Low"), String::from("Mid"), String::from("High")];
    cont.data_sets[0].title = String::from("Success");
    cont.data_sets[1].title = String::from("Failure");
    for (r, (a, b)) in [(12.0, 28.0), (20.0, 20.0), (35.0, 5.0)].into_iter().enumerate() {
        cont.data_sets[0].cells[r][0] = Cell::number(a);
        cont.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let cds = DataSheet::new(SheetId::new("cont"), "Dose Contingency", TableArchetype::Contingency(cont))?;
    doc.add_data_sheet(cds.clone())?;
    for (arr, title) in [(GroupedArrangement::Interleaved, "Count"), (GroupedArrangement::Stacked, "Percent (%)")] {
        let mut cgs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cont"), &cds)?;
        cgs.spec.grouped_arrangement = arr;
        cgs.spec.y_axis.title = String::from(title);
        let scene = compile_graph(&cgs, &doc)?;
        assert!(scene.primitives.len() >= 12);
        if title.contains('%') {
            assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "100")));
        }
    }
    Ok(())
}

#[test]
fn multivariate_five_channel_bubble_area_proportional_and_categorical_summary_g7() -> TestResult {
    let mut mv = MultipleVariablesTable::new(5, 8)?;
    mv.variables[0].title = String::from("Conc");
    mv.variables[1].title = String::from("Response");
    mv.variables[2].title = String::from("Subtype");
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[3].title = String::from("Weight");
    mv.variables[4].title = String::from("SampleID");
    mv.variables[4].lock_role(VariableRole::Label);

    let data = [
        (1.0, 12.0, "Alpha", 4.0, "S1"),
        (2.0, 18.0, "Alpha", 9.0, "S2"),
        (2.5, 15.0, "Alpha", 16.0, "S3"),
        (1.5, 22.0, "Alpha", 4.0, "S4"),
        (6.0, 42.0, "Beta", 4.0, "S5"),
        (7.5, 48.0, "Beta", 16.0, "S6"),
        (8.0, 40.0, "Beta", 9.0, "S7"),
        (6.8, 52.0, "Beta", 16.0, "S8"),
    ];
    for (r, (x, y, grp, w, lbl)) in data.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(y);
        mv.variables[2].cells[r] = Cell::text(grp);
        mv.variables[3].cells[r] = Cell::number(w);
        mv.variables[4].cells[r] = Cell::text(lbl);
    }
    let ds = DataSheet::new(SheetId::new("mv"), "MultiVar", TableArchetype::MultipleVariables(mv))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    // 1. Categorical color + variable area-proportional size + labels + hulls + ellipses
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv"), &ds)?;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Categorical { column: 2, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 3.0, max_radius_pt: 12.0 },
        label_column: Some(4),
        x_level_order_override: None,
        show_convex_hulls: true,
        show_confidence_ellipses: true,
    });
    let scene = compile_graph(&gs, &doc)?;
    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "S1")));
    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(s), .. } if s.dash == LineDashStyle::Dashed)));

    // Verify Alpha uses Circle (CubicTo) and Beta uses Square (4-line rect) + verify S4 (w=4 -> r=6) vs S3 (w=16 -> r=12) area ratio
    let has_squares = scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { path, clip: Some(_), .. } if path.commands.len() == 5));
    let circle_radii: Vec<f64> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(_), stroke: Some(st), clip: Some(_), .. }
                if path.commands.len() == 6 && st.dash == LineDashStyle::Solid =>
            {
                if let (Some(PathCmd::CubicTo { to: bottom, .. }), Some(PathCmd::CubicTo { to: top, .. })) =
                    (path.commands.get(1), path.commands.get(3))
                {
                    Some((bottom.y - top.y).abs() * 0.5)
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect();
    assert!(has_squares, "expected Beta group to use Square marker shape");
    assert!(circle_radii.iter().any(|&r| (r - 6.0).abs() < 0.25) && circle_radii.iter().any(|&r| (r - 12.0).abs() < 0.25), "radii={circle_radii:?}");

    // 2. Continuous Viridis colorbar
    let mut gs_cont = gs.clone();
    if let Some(enc) = &mut gs_cont.spec.multivariate {
        enc.color = ColorChannelMapping::continuous(3, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, Some((0.0, 20.0)));
    }
    let scene_cont = compile_graph(&gs_cont, &doc)?;
    assert!(scene_cont.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "20")));

    // 3. CategoricalSummary with x_level_order_override = Explicit(["Beta", "Alpha"])
    for gdo in [
        GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            fill_color: Rgba8::rgb(0, 114, 178),
            stroke_color: Rgba8::BLACK,
            show_outliers: true,
            show_all_points: true,
        },
        GraphicalDataObject::Violin {
            fill_color: Rgba8::rgb(0, 158, 115),
            stroke_color: Rgba8::BLACK,
            clip_to_observed_range: true,
            show_median_and_quartiles: true,
            half_violin_with_points: false,
        },
        GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgb(213, 94, 0),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        },
    ] {
        let mut gs_cat = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cat"), &ds)?;
        gs_cat.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars: Some(ErrorBarSpec::default()) },
            x_column: 2,
            y_column: 1,
            color: ColorChannelMapping::Constant(Rgba8::BLACK),
            size: SizeChannelMapping::Constant { radius_pt: 4.5 },
            label_column: None,
            x_level_order_override: Some(LevelOrderSpec {
                order: LevelOrderKind::Explicit(vec![String::from("Beta"), String::from("Alpha")]),
                reversed: false,
            }),
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let sc = compile_graph(&gs_cat, &doc)?;
        let beta_x = sc.primitives.iter().find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "Beta" => Some(t.anchor_pt.x),
            _ => None,
        });
        let alpha_x = sc.primitives.iter().find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "Alpha" => Some(t.anchor_pt.x),
            _ => None,
        });
        assert!(beta_x.is_some() && alpha_x.is_some() && beta_x < alpha_x, "explicit order Beta -> Alpha violated");
    }
    Ok(())
}

#[test]
fn all_seven_diagnostic_plot_kinds_compile_rich_geometry() -> TestResult {
    let mut doc = ProjectDocument::default();

    // 1. Heatmap (+ Dendrogram + Colorbar) backed by MultipleVariables AND CorrelationMatrix ResultSheet
    let mut hm_mv = MultipleVariablesTable::new(4, 5)?;
    for (c, var) in hm_mv.variables.iter_mut().enumerate() {
        var.title = format!("Gene{c}");
        for (r, cell) in var.cells.iter_mut().enumerate() {
            *cell = Cell::number(((r * 4 + c) as f64) * 0.25 - 1.5);
        }
    }
    let hm_ds = DataSheet::new(SheetId::new("hm-ds"), "Expr", TableArchetype::MultipleVariables(hm_mv))?;
    let mv_spec = MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None };
    let corr_spec = AnalysisSpec::new(SheetId::new("hm-corr"), hm_ds.id.clone(), AnalysisKind::Multivariate(mv_spec.clone()))?;
    let corr_res = run_multivariate_analysis(&hm_ds, &corr_spec, &mv_spec)?;
    doc.add_data_sheet(hm_ds.clone())?;
    doc.add_result_sheet(corr_res)?;
    let mut hm_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hm"), &hm_ds)?;
    hm_gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
    let hm_scene = compile_graph(&hm_gs, &doc)?;
    assert!(hm_scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), .. })).count() >= 16);

    // 2. Volcano (-log10(p) vs log2FC + threshold crosshairs)
    let mut vol_mv = MultipleVariablesTable::new(3, 5)?;
    vol_mv.variables[0].title = String::from("log2FC");
    vol_mv.variables[1].title = String::from("p_value");
    vol_mv.variables[2].title = String::from("Target");
    vol_mv.variables[2].lock_role(VariableRole::Label);
    for (r, (fc, pv, lbl)) in
        [(-2.5, 0.0005, "TP53"), (0.2, 0.45, "ACTB"), (2.8, 0.0001, "EGFR"), (1.8, 0.02, "MYC"), (-1.4, 0.2, "GAPDH")].into_iter().enumerate()
    {
        vol_mv.variables[0].cells[r] = Cell::number(fc);
        vol_mv.variables[1].cells[r] = Cell::number(pv);
        vol_mv.variables[2].cells[r] = Cell::text(lbl);
    }
    let vol_ds = DataSheet::new(SheetId::new("vol-ds"), "DEGs", TableArchetype::MultipleVariables(vol_mv))?;
    doc.add_data_sheet(vol_ds.clone())?;
    let mut vol_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-vol"), &vol_ds)?;
    vol_gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    if let Some(m) = &mut vol_gs.spec.multivariate {
        m.label_column = Some(2);
    }
    vol_gs.spec.x_axis.thresholds = vec![
        AxisThreshold { value: -1.0, shade_to: None, color: Rgba8::BLACK, dash_style: LineDashStyle::Dashed, stroke_width_pt: 0.9, label: None },
        AxisThreshold { value: 1.0, shade_to: None, color: Rgba8::BLACK, dash_style: LineDashStyle::Dashed, stroke_width_pt: 0.9, label: None },
    ];
    let vol_scene = compile_graph(&vol_gs, &doc)?;
    assert!(vol_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "EGFR")));

    // 3. Bland-Altman
    let mut ba_col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 6)?;
    ba_col.data_sets[0].title = String::from("Method A");
    ba_col.data_sets[1].title = String::from("Method B");
    for (r, (a, b)) in [(10.2, 9.9), (15.4, 15.0), (20.1, 20.3), (25.5, 24.9), (30.0, 29.4), (35.2, 34.8)].into_iter().enumerate() {
        ba_col.data_sets[0].cells[r][0] = Cell::number(a);
        ba_col.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ba_ds = DataSheet::new(SheetId::new("ba-ds"), "Assay Agreement", TableArchetype::Column(ba_col))?;
    doc.add_data_sheet(ba_ds.clone())?;
    let mut ba_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ba"), &ba_ds)?;
    ba_gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    let ba_scene = compile_graph(&ba_gs, &doc)?;
    assert!(ba_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("Bias:"))));
    assert!(ba_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("+1.96 SD:"))));

    // 4. ROC Curve backed by RocResult
    let mut roc_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5)?;
    roc_col.data_sets[0].title = String::from("Controls");
    roc_col.data_sets[1].title = String::from("Cases");
    for (r, (ctrl, case)) in [(1.0, 5.2), (1.8, 6.1), (2.2, 7.0), (2.9, 8.4), (3.4, 9.1)].into_iter().enumerate() {
        roc_col.data_sets[0].cells[r][0] = Cell::number(ctrl);
        roc_col.data_sets[1].cells[r][0] = Cell::number(case);
    }
    let roc_ds = DataSheet::new(SheetId::new("roc-ds"), "Biomarker", TableArchetype::Column(roc_col))?;
    let roc_cfg = RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() };
    let mut roc_spec = AnalysisSpec::new(SheetId::new("roc-res"), roc_ds.id.clone(), AnalysisKind::RocCurve(roc_cfg))?;
    roc_spec.selected_data_sets = vec![0, 1];
    let roc_res = run_roc_analysis(&roc_ds, &roc_spec, &roc_cfg)?;
    doc.add_data_sheet(roc_ds.clone())?;
    doc.add_result_sheet(roc_res)?;
    let mut roc_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-roc"), &roc_ds)?;
    roc_gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve);
    let roc_scene = compile_graph(&roc_gs, &doc)?;
    assert!(roc_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("AUC = 1.000"))));

    // 5. Forest Plot on Log10 axis + pooled diamond
    let mut for_mv = MultipleVariablesTable::new(4, 3)?;
    for_mv.variables[0].title = String::from("HR");
    for_mv.variables[1].title = String::from("Lower");
    for_mv.variables[2].title = String::from("Upper");
    for_mv.variables[3].title = String::from("Cohort");
    for_mv.variables[3].lock_role(VariableRole::Label);
    for (r, (hr, lo, hi, lbl)) in
        [(0.55, 0.35, 0.86, "Trial A"), (0.70, 0.48, 1.02, "Trial B"), (0.62, 0.40, 0.96, "Trial C")].into_iter().enumerate()
    {
        for_mv.variables[0].cells[r] = Cell::number(hr);
        for_mv.variables[1].cells[r] = Cell::number(lo);
        for_mv.variables[2].cells[r] = Cell::number(hi);
        for_mv.variables[3].cells[r] = Cell::text(lbl);
    }
    let for_ds = DataSheet::new(SheetId::new("for-ds"), "Meta", TableArchetype::MultipleVariables(for_mv))?;
    doc.add_data_sheet(for_ds.clone())?;
    let mut for_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-for"), &for_ds)?;
    for_gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    for_gs.spec.x_axis.segments[0].scale = AxisScale::Log10;
    for_gs.spec.x_axis.title = String::from("Hazard Ratio");
    let for_scene = compile_graph(&for_gs, &doc)?;
    assert!(for_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Pooled"))));
    assert!(for_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { path, fill: Some(_), .. } if path.commands.len() == 5)));

    // 6. ResidualPlot & 7. NormalQqPlot
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8)?;
    for r in 0..8 {
        let x = (r + 1) as f64;
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(2.0 * x + if r % 2 == 0 { 0.4 } else { -0.4 });
    }
    let xy_ds = DataSheet::new(SheetId::new("xy-ds"), "Calibration", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(xy_ds.clone())?;
    let mut res_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-res"), &xy_ds)?;
    res_gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot);
    let res_scene = compile_graph(&res_gs, &doc)?;
    assert!(
        res_scene
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(st), clip: Some(_), .. } if st.dash == LineDashStyle::Dashed))
    );

    let mut qq_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-qq"), &xy_ds)?;
    qq_gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
    let qq_scene = compile_graph(&qq_gs, &doc)?;
    assert!(
        qq_scene
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(st), clip: Some(_), .. } if st.dash == LineDashStyle::Dashed))
    );
    Ok(())
}

#[test]
fn multipanel_layout_aligns_plot_origins_and_renders_badges_tables_callouts() -> TestResult {
    let mut xy_small = XyTable::new(SubcolumnMode::Single, 1, 4)?;
    let mut xy_wide = XyTable::new(SubcolumnMode::Single, 1, 4)?;
    for r in 0..4 {
        let x = (r + 1) as f64;
        xy_small.x_cells[r][0] = Cell::number(x);
        xy_small.data_sets[0].cells[r][0] = Cell::number(x);
        xy_wide.x_cells[r][0] = Cell::number(x);
        xy_wide.data_sets[0].cells[r][0] = Cell::number(x * 12_500.0);
    }
    let d1 = DataSheet::new(SheetId::new("d-small"), "Low Magnitude", TableArchetype::Xy(xy_small))?;
    let d2 = DataSheet::new(SheetId::new("d-wide"), "High Magnitude", TableArchetype::Xy(xy_wide))?;
    let mut g1 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-small"), &d1)?;
    let mut g2 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-wide"), &d2)?;
    g1.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
    g2.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
    g1.spec.y_axis = AxisSpec::linear("Conc (nM)");
    g2.spec.y_axis = AxisSpec::linear("Signal (cps)");

    let mut info = InfoSheet::new_preseeded(SheetId::new("info-1"), "Study Meta")?;
    info.set_constant("Lot", ConstantValue::Text(String::from("L-402")), None)?;

    let mut doc = ProjectDocument::default();
    doc.add_info_sheet(info)?;
    doc.add_data_sheet(d1)?;
    doc.add_data_sheet(d2.clone())?;
    doc.add_graph_sheet(g1.clone())?;
    doc.add_graph_sheet(g2.clone())?;

    // Note g1 has much narrower Y-tick labels than g2 -> sub_scene plot_rect_pt.x differs!
    let sg1 = compile_graph(&g1, &doc)?;
    let sg2 = compile_graph(&g2, &doc)?;
    assert!(sg2.plot_rect_pt.x > sg1.plot_rect_pt.x + 5.0, "expected wider left margin for g2: g1={} g2={}", sg1.plot_rect_pt.x, sg2.plot_rect_pt.x);

    let mut layout_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    layout_spec.align_plot_origins = true;
    layout_spec.items = vec![
        LayoutItem::LiveGraph {
            id: String::from("panel-1"),
            graph_sheet_id: SheetId::new("g-small"),
            bounds_pt: DocRectPt::new(16.0, 12.0, 225.0, 155.0),
            scale_percent: 100.0,
            badge_override: None,
        },
        LayoutItem::LiveGraph {
            id: String::from("panel-2"),
            graph_sheet_id: SheetId::new("g-wide"),
            bounds_pt: DocRectPt::new(16.0, 180.0, 225.0, 155.0),
            scale_percent: 100.0,
            badge_override: None,
        },
        LayoutItem::LiveTable {
            id: String::from("table-1"),
            source_sheet_id: d2.id,
            tab_id: None,
            bounds_pt: DocRectPt::new(260.0, 18.0, 210.0, 90.0),
            selected_rows: None,
            selected_cols: None,
            style: curvebook_doc::EmbeddedTableStyle::default(),
        },
        LayoutItem::TextCallout {
            id: String::from("note-1"),
            markdown: String::from("Batch <b>{{info:Lot}}</b> validated."),
            bounds_pt: DocRectPt::new(260.0, 130.0, 210.0, 40.0),
            font_size_pt: 9.5,
        },
    ];
    let layout = LayoutSheet::new(SheetId::new("lay-fig1"), "Figure 1", layout_spec)?;
    doc.add_layout_sheet(layout.clone())?;

    let page = compile_layout(&layout, &doc)?;
    assert!(page.warnings.is_empty(), "warnings={:?}", page.warnings);

    // Check bold badges "A" and "B"
    let has_badge_a = page
        .primitives
        .iter()
        .any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "A" && t.rich.spans.iter().any(|s| s.weight == SpanWeight::Bold)));
    let has_badge_b = page
        .primitives
        .iter()
        .any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "B" && t.rich.spans.iter().any(|s| s.weight == SpanWeight::Bold)));
    assert!(has_badge_a && has_badge_b);

    // Check aligned vertical Y-axis spine X coordinates inside panel 1 (y < 170) and panel 2 (y > 175)
    let spine_x_panel1 = find_vertical_spine_x(&page, 12.0, 167.0).ok_or("panel 1 spine missing")?;
    let spine_x_panel2 = find_vertical_spine_x(&page, 180.0, 335.0).ok_or("panel 2 spine missing")?;
    assert!((spine_x_panel1 - spine_x_panel2).abs() < 1e-4, "origins not aligned: p1={spine_x_panel1}, p2={spine_x_panel2}");

    // Check expanded info hook in TextCallout
    assert!(page.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "Batch L-402 validated.")));

    // Check graph annotation TextBox hook expansion too
    let mut ann_gs = g1;
    ann_gs.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: DocRectPt::new(60.0, 50.0, 120.0, 24.0),
        markdown: String::from("Lot: {{info:Lot}}"),
        bordered: true,
    });
    let ann_scene = compile_graph(&ann_gs, &doc)?;
    assert!(ann_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "Lot: L-402")));
    Ok(())
}

fn find_vertical_spine_x(scene: &ChartScene, y_min: f64, y_max: f64) -> Option<f64> {
    scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: None } if st.color == Rgba8::BLACK && path.commands.len() == 2 => {
            match (path.commands.first(), path.commands.get(1)) {
                (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b)))
                    if (a.x - b.x).abs() < 1e-6 && (b.y - a.y).abs() > 40.0 && a.y >= y_min && b.y <= y_max =>
                {
                    Some(a.x)
                }
                _ => None,
            }
        }
        _ => None,
    })
}

#[test]
fn survival_graph_renders_model_equation_annotation() -> TestResult {
    let (mut doc, mut g) = build_survival_doc(false)?;
    let lin_spec = AnalysisSpec::new("res-surv-lin", "surv-data", AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
    let mut lin_res = ResultSheet::new(lin_spec)?;
    lin_res.status = ResultStatus::UpToDate;
    lin_res.scalars = vec![
        ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: -0.045, units: None },
        ResultScalarEntry { key: String::from("YIntercept"), data_set_index: Some(0), value: 0.98, units: None },
    ];
    doc.result_sheets.push(lin_res);
    g.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-surv-lin"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(140.0, 50.0, 150.0, 26.0),
        font_size_pt: 9.0,
        bordered: true,
    });
    let scene = compile_graph(&g, &doc)?;
    let joined: String = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(joined.contains("0.045") && joined.contains("0.98"), "joined={joined}");
    Ok(())
}

fn build_labeled_xy_doc(sheet_id: &str, col_titles: &[&str], ys: &[f64]) -> Result<(DataSheet, GraphSheet), Box<dyn std::error::Error>> {
    let mut xy = XyTable::new(SubcolumnMode::Single, col_titles.len(), 3)?;
    for (idx, title) in col_titles.iter().enumerate() {
        xy.data_sets[idx].title = (*title).to_owned();
    }
    for (row, x_row) in xy.x_cells.iter_mut().enumerate() {
        x_row[0] = Cell::number((row + 1) as f64);
        for (col, ds) in xy.data_sets.iter_mut().enumerate() {
            let base = ys.get(col).copied().unwrap_or(1.0);
            ds.cells[row][0] = Cell::number(base * ((row + 1) as f64));
        }
    }
    let ds = DataSheet::new(SheetId::new(sheet_id), sheet_id, TableArchetype::Xy(xy))?;
    let mut g = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{sheet_id}")), &ds)?;
    g.initialized = true;
    g.spec.x_axis.title = String::from("Time (min)");
    g.spec.y_axis.title = String::from("Response (AU)");
    Ok((ds, g))
}

fn bold_badges_with_anchor(scene: &ChartScene) -> Vec<(String, f64, f64)> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.spans.iter().any(|s| s.weight == SpanWeight::Bold) => {
                Some((t.rich.plain_text(), t.anchor_pt.x, t.anchor_pt.y))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn layout_panel_letters_follow_reading_order_and_respect_subpoint_offsets_and_legacy_f6_5() -> TestResult {
    let mut doc = ProjectDocument::default();
    let (d1, g1) = build_labeled_xy_doc("d1", &["Ctrl"], &[2.0])?;
    let (d2, g2) = build_labeled_xy_doc("d2", &["Ctrl"], &[3.0])?;
    let (d3, g3) = build_labeled_xy_doc("d3", &["Ctrl"], &[4.0])?;
    doc.add_data_sheet(d1)?;
    doc.add_data_sheet(d2)?;
    doc.add_data_sheet(d3)?;
    doc.add_graph_sheet(g1)?;
    doc.add_graph_sheet(g2)?;
    doc.add_graph_sheet(g3)?;

    // Third stored panel dragged to top-left (x=10, y=10), first panel right (x=220, y=10.5 -> 0.5pt vertical offset),
    // second panel bottom-left (x=10, y=180).
    let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    spec.align_plot_origins = false;
    spec.items = vec![
        LayoutItem::LiveGraph {
            id: String::from("p1-right"),
            graph_sheet_id: SheetId::new("g-d1"),
            bounds_pt: DocRectPt::new(220.0, 10.5, 180.0, 120.0),
            scale_percent: 100.0,
            badge_override: None,
        },
        LayoutItem::LiveGraph {
            id: String::from("p2-bottom"),
            graph_sheet_id: SheetId::new("g-d2"),
            bounds_pt: DocRectPt::new(10.0, 180.0, 180.0, 120.0),
            scale_percent: 100.0,
            badge_override: None,
        },
        LayoutItem::LiveGraph {
            id: String::from("p3-topleft"),
            graph_sheet_id: SheetId::new("g-d3"),
            bounds_pt: DocRectPt::new(10.0, 10.0, 180.0, 120.0),
            scale_percent: 100.0,
            badge_override: None,
        },
    ];
    let layout = LayoutSheet::new(SheetId::new("lay-order"), "Order", spec.clone())?;
    let page = compile_layout(&layout, &doc)?;
    let badges = bold_badges_with_anchor(&page);
    // p3-topleft -> A, p1-right -> B (0.5 pt offset did not swap A/B), p2-bottom -> C.
    assert!(badges.iter().any(|(b, x, y)| b == "A" && *x < 30.0 && *y < 40.0), "badges={badges:?}");
    assert!(badges.iter().any(|(b, x, y)| b == "B" && *x > 200.0 && *y < 40.0), "badges={badges:?}");
    assert!(badges.iter().any(|(b, x, y)| b == "C" && *x < 30.0 && *y > 170.0), "badges={badges:?}");

    // Manual `badge_override` wins.
    let mut ov_spec = spec.clone();
    if let LayoutItem::LiveGraph { badge_override, .. } = &mut ov_spec.items[2] {
        *badge_override = Some(String::from("S1"));
    }
    let ov_layout = LayoutSheet::new(SheetId::new("lay-ov"), "Override", ov_spec)?;
    let ov_page = compile_layout(&ov_layout, &doc)?;
    let ov_badges = bold_badges_with_anchor(&ov_page);
    assert!(ov_badges.iter().any(|(b, x, y)| b == "S1" && *x < 30.0 && *y < 40.0), "ov_badges={ov_badges:?}");

    // Legacy `LegacyV1` layout keeps stored order (`p1-right` gets A, `p3-topleft` gets C) per F2.11.
    let mut legacy_spec = spec;
    legacy_spec.style_profile = curvebook_doc::FigureStyleProfile::LegacyV1;
    let legacy_layout = LayoutSheet::new(SheetId::new("lay-leg"), "Legacy", legacy_spec)?;
    let legacy_page = compile_layout(&legacy_layout, &doc)?;
    let leg_badges = bold_badges_with_anchor(&legacy_page);
    assert!(leg_badges.iter().any(|(b, x, y)| b == "A" && *x > 200.0 && *y < 40.0), "leg_badges={leg_badges:?}");
    assert!(leg_badges.iter().any(|(b, x, y)| b == "C" && *x < 30.0 && *y < 40.0), "leg_badges={leg_badges:?}");
    Ok(())
}

#[test]
fn layout_visual_vocabulary_column_order_invariance_overrides_renames_and_isolation_f6_4() -> TestResult {
    let mut doc = ProjectDocument::default();
    // Panel 1 has columns ["Control", "Drug"], Panel 2 has reversed column order ["Drug", "Control"].
    let (d1, g1) = build_labeled_xy_doc("v1", &["Control", "Drug"], &[2.0, 5.0])?;
    let (d2, g2) = build_labeled_xy_doc("v2", &["Drug", "Control"], &[5.0, 2.0])?;
    let orig_g2_spec = g2.spec.clone();
    doc.add_data_sheet(d1)?;
    doc.add_data_sheet(d2)?;
    doc.add_graph_sheet(g1)?;
    doc.add_graph_sheet(g2)?;

    let mut lay1_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    lay1_spec.align_plot_origins = false;
    lay1_spec.items = vec![
        LayoutItem::LiveGraph {
            id: String::from("p1"),
            graph_sheet_id: SheetId::new("g-v1"),
            bounds_pt: DocRectPt::new(10.0, 10.0, 220.0, 150.0),
            scale_percent: 100.0,
            badge_override: None,
        },
        LayoutItem::LiveGraph {
            id: String::from("p2"),
            graph_sheet_id: SheetId::new("g-v2"),
            bounds_pt: DocRectPt::new(240.0, 10.0, 220.0, 150.0),
            scale_percent: 100.0,
            badge_override: None,
        },
    ];
    let lay1 = LayoutSheet::new(SheetId::new("lay-vocab-1"), "Vocab 1", lay1_spec)?;
    let page1 = compile_layout(&lay1, &doc)?;

    // Non-mutating: underlying GraphSpec in doc is untouched.
    assert_eq!(doc.graph_sheet(&SheetId::new("g-v2")).expect("g-v2").spec, orig_g2_spec);

    // Collect filled marker colours inside left panel (x < 230) vs right panel (x > 235).
    let expected_ctrl = curvebook_palette::PaletteId::default().color_at(0);
    let expected_drug = curvebook_palette::PaletteId::default().color_at(1);
    let has_fill_in_panel = |scene: &ChartScene, min_x: f64, max_x: f64, color: Rgba8| -> bool {
        scene.primitives.iter().any(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), .. } if f.color == color => {
                path.commands.iter().any(|c| matches!(c, PathCmd::MoveTo(pt) if pt.x >= min_x && pt.x <= max_x))
            }
            _ => false,
        })
    };
    assert!(has_fill_in_panel(&page1, 10.0, 230.0, expected_ctrl));
    assert!(has_fill_in_panel(&page1, 10.0, 230.0, expected_drug));
    assert!(has_fill_in_panel(&page1, 240.0, 460.0, expected_ctrl));
    assert!(has_fill_in_panel(&page1, 240.0, 460.0, expected_drug));

    // Explicit per-series colour override on g-v2 series 0 ("Drug") wins over layout vocab.
    let custom_magenta = Rgba8::rgb(255, 0, 180);
    if let Some(gs2) = doc.graph_sheet_mut(&SheetId::new("g-v2")) {
        gs2.spec.series[0].gdo.recolor(custom_magenta);
    }
    let page_override = compile_layout(&lay1, &doc)?;
    assert!(has_fill_in_panel(&page_override, 240.0, 460.0, custom_magenta), "explicit override must win");

    // Multi-layout isolation: placing g-v2 first on Layout 2 does not mutate Layout 1 or g-v2.
    let mut lay2_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    lay2_spec.items = vec![LayoutItem::LiveGraph {
        id: String::from("p2-only"),
        graph_sheet_id: SheetId::new("g-v2"),
        bounds_pt: DocRectPt::new(10.0, 10.0, 220.0, 150.0),
        scale_percent: 100.0,
        badge_override: None,
    }];
    let lay2 = LayoutSheet::new(SheetId::new("lay-vocab-2"), "Vocab 2", lay2_spec)?;
    let _page2 = compile_layout(&lay2, &doc)?;
    let page1_again = compile_layout(&lay1, &doc)?;
    assert_eq!(page_override.primitives, page1_again.primitives);

    // Renaming a column re-binds cleanly on next compile.
    if let Some(ds2) = doc.data_sheet_mut(&SheetId::new("v2"))
        && let TableArchetype::Xy(xy) = &mut ds2.archetype
    {
        xy.data_sets[1].title = String::from("Placebo");
    }
    let expected_third = curvebook_palette::PaletteId::default().color_at(2);
    let page_renamed = compile_layout(&lay1, &doc)?;
    assert!(has_fill_in_panel(&page_renamed, 240.0, 460.0, expected_third), "renamed label should bind to next vocab color");
    Ok(())
}

#[test]
fn layout_linked_grid_drops_inner_labels_preserves_plot_areas_opt_out_and_legacy_f6_6() -> TestResult {
    let mut doc = ProjectDocument::default();
    for (idx, peak) in [4.0, 6.0, 5.0, 8.0].into_iter().enumerate() {
        let sid = format!("g{}", idx + 1);
        let (ds, gs) = build_labeled_xy_doc(&sid, &["A"], &[peak])?;
        doc.add_data_sheet(ds)?;
        doc.add_graph_sheet(gs)?;
    }

    let make_2x2_spec = || {
        let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
        spec.grid_template = Some((2, 2));
        spec.align_plot_origins = false;
        spec.row_labels = vec![String::from("HeLa"), String::from("HEK293")];
        spec.col_labels = vec![String::from("Vehicle"), String::from("Inhibitor")];
        spec.items = vec![
            LayoutItem::LiveGraph {
                id: String::from("r0c0"),
                graph_sheet_id: SheetId::new("g-g1"),
                bounds_pt: DocRectPt::new(16.0, 20.0, 200.0, 140.0),
                scale_percent: 100.0,
                badge_override: None,
            },
            LayoutItem::LiveGraph {
                id: String::from("r0c1"),
                graph_sheet_id: SheetId::new("g-g2"),
                bounds_pt: DocRectPt::new(236.0, 20.0, 200.0, 140.0),
                scale_percent: 100.0,
                badge_override: None,
            },
            LayoutItem::LiveGraph {
                id: String::from("r1c0"),
                graph_sheet_id: SheetId::new("g-g3"),
                bounds_pt: DocRectPt::new(16.0, 180.0, 200.0, 140.0),
                scale_percent: 100.0,
                badge_override: None,
            },
            LayoutItem::LiveGraph {
                id: String::from("r1c1"),
                graph_sheet_id: SheetId::new("g-g4"),
                bounds_pt: DocRectPt::new(236.0, 180.0, 200.0, 140.0),
                scale_percent: 100.0,
                badge_override: None,
            },
        ];
        spec
    };

    let count_text = |scene: &ChartScene, target: &str| -> usize {
        scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == target)).count()
    };

    // Unlinked: all 4 panels keep both X and Y axis titles.
    let lay_unlinked = LayoutSheet::new(SheetId::new("lay-unlinked"), "Unlinked", make_2x2_spec())?;
    let sc_unlinked = compile_layout(&lay_unlinked, &doc)?;
    assert_eq!(count_text(&sc_unlinked, "Time (min)"), 4);
    assert_eq!(count_text(&sc_unlinked, "Response (AU)"), 4);

    // Link all 4 panels on both X and Y.
    let members = vec![SheetId::new("g-g1"), SheetId::new("g-g2"), SheetId::new("g-g3"), SheetId::new("g-g4")];
    doc.axis_link_groups.push(curvebook_doc::AxisLinkGroup {
        id: String::from("lx"),
        name: String::from("Linked X"),
        axis_slot: curvebook_doc::AxisSlot::X,
        members: members.clone(),
        manual_limits: None,
    });
    doc.axis_link_groups.push(curvebook_doc::AxisLinkGroup {
        id: String::from("ly"),
        name: String::from("Linked Y"),
        axis_slot: curvebook_doc::AxisSlot::Y,
        members,
        manual_limits: None,
    });

    let lay_linked = LayoutSheet::new(SheetId::new("lay-linked"), "Linked", make_2x2_spec())?;
    let sc_linked = compile_layout(&lay_linked, &doc)?;
    // Leftmost column keeps Y titles (2), bottom row keeps X titles (2); inner titles dropped!
    assert_eq!(count_text(&sc_linked, "Time (min)"), 2);
    assert_eq!(count_text(&sc_linked, "Response (AU)"), 2);
    // User-set row and column labels emitted once at grid edges.
    assert_eq!(count_text(&sc_linked, "HeLa"), 1);
    assert_eq!(count_text(&sc_linked, "HEK293"), 1);
    assert_eq!(count_text(&sc_linked, "Vehicle"), 1);
    assert_eq!(count_text(&sc_linked, "Inhibitor"), 1);

    // Plot-area alignment: vertical Y spine X on top-left and bottom-left panels is identical even after label suppression.
    let spine_top_left = find_vertical_spine_x(&sc_linked, 20.0, 160.0).ok_or("top-left spine")?;
    let spine_bot_left = find_vertical_spine_x(&sc_linked, 180.0, 320.0).ok_or("bot-left spine")?;
    assert!((spine_top_left - spine_bot_left).abs() < 1e-6);

    // Per-panel opt-out: r0c1 keeps its own X and Y titles.
    let mut opt_out_spec = make_2x2_spec();
    opt_out_spec.keep_own_axis_label_panel_ids = vec![String::from("r0c1")];
    let lay_opt = LayoutSheet::new(SheetId::new("lay-opt"), "OptOut", opt_out_spec)?;
    let sc_opt = compile_layout(&lay_opt, &doc)?;
    assert_eq!(count_text(&sc_opt, "Time (min)"), 3);
    assert_eq!(count_text(&sc_opt, "Response (AU)"), 3);

    // Legacy `LegacyV1` layout keeps all 4 X and Y titles unchanged per F2.11.
    let mut legacy_spec = make_2x2_spec();
    legacy_spec.style_profile = curvebook_doc::FigureStyleProfile::LegacyV1;
    let lay_leg = LayoutSheet::new(SheetId::new("lay-leg-grid"), "LegacyGrid", legacy_spec)?;
    let sc_leg = compile_layout(&lay_leg, &doc)?;
    assert_eq!(count_text(&sc_leg, "Time (min)"), 4);
    assert_eq!(count_text(&sc_leg, "Response (AU)"), 4);
    Ok(())
}

#[test]
fn live_table_water_filling_preserves_narrow_numeric_columns_and_coalesces_borders() -> TestResult {
    use curvebook_chart::{PathCmd, RectPt, ScenePrimitive};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, EmbeddedTableStyle, LayoutItem, LayoutSheet, LayoutSpec, OneWayAnovaSpec, ProjectDocument, RectPt as DocRectPt,
        ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId,
    };

    let mut doc = ProjectDocument::default();
    let mut res = ResultSheet::new(AnalysisSpec::new("r-tbl-layout", "d-1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))?)?;
    res.status = ResultStatus::UpToDate;
    res.tabs = vec![ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::AnovaTable,
        column_headers: vec![String::from("Treatment Description"), String::from("N"), String::from("df"), String::from("P")],
        row_labels: Vec::new(),
        rows: vec![
            vec![
                ResultCell::Text(String::from("Long pharmacological treatment arm description with vehicle control")),
                ResultCell::Number { value: 12.0, prefix: None, units: None },
                ResultCell::Number { value: 11.0, prefix: None, units: None },
                ResultCell::Number { value: 0.002, prefix: None, units: None },
            ],
            vec![
                ResultCell::Text(String::from("High-dose combination therapy arm")),
                ResultCell::Number { value: 10.0, prefix: None, units: None },
                ResultCell::Number { value: 9.0, prefix: None, units: None },
                ResultCell::Number { value: 0.041, prefix: None, units: None },
            ],
        ],
        footnotes: Vec::new(),
    }]
    .into();
    doc.add_result_sheet(res)?;

    let mut l_spec = LayoutSpec::default();
    l_spec.add_item(LayoutItem::LiveTable {
        id: String::from("tbl-waterfill"),
        source_sheet_id: SheetId::new("r-tbl-layout"),
        tab_id: Some(String::from("summary")),
        bounds_pt: DocRectPt::new(20.0, 20.0, 200.0, 80.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle { outer_border_width_pt: 1.0, gridline_width_pt: 0.5, show_row_titles: false, ..EmbeddedTableStyle::default() },
    })?;

    let layout = LayoutSheet::new(SheetId::new("lay-tbl"), "Table Layout", l_spec)?;
    let scene = compile_layout(&layout, &doc)?;

    let find_x = |needle: &str| -> Option<f64> {
        scene.primitives.iter().find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == needle => Some(t.anchor_pt.x),
            _ => None,
        })
    };
    let x_n = find_x("N").ok_or("expected 'N' header")?;
    let x_df = find_x("df").ok_or("expected 'df' header")?;
    let x_p = find_x("P").ok_or("expected 'P' header")?;

    // Under water-filling shrink, narrow numeric columns (N, df, P) preserve their full desired
    // width (~18.3 pt for 2-digit numbers + 10 pt padding) rather than being proportionally crushed
    // to ~10 pt by the wide description column.
    let col_n_w = x_df - x_n;
    let col_df_w = x_p - x_df;
    assert!(col_n_w >= 18.0, "narrow column 'N' was crushed: width={col_n_w:.2}");
    assert!(col_df_w >= 18.0, "narrow column 'df' was crushed: width={col_df_w:.2}");

    // Verify no two emitted line border primitives overlap on the same horizontal/vertical line.
    let bounds = RectPt::new(20.0, 20.0, 200.0, 80.0);
    let mut lines: Vec<(bool, f64, f64, f64)> = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: None, stroke: Some(_), .. } = prim
            && path.commands.len() == 2
            && let (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) = (path.commands.first(), path.commands.get(1))
        {
            if (a.y - b.y).abs() < 1e-6 {
                lines.push((true, a.y, a.x.min(b.x), a.x.max(b.x)));
            } else if (a.x - b.x).abs() < 1e-6 {
                lines.push((false, a.x, a.y.min(b.y), a.y.max(b.y)));
            }
        }
    }
    assert!(lines.len() >= 4, "expected outer border + interior gridlines, got {}", lines.len());
    for i in 0..lines.len() {
        for j in (i + 1)..lines.len() {
            if let (Some(&(h1, f1, s1, e1)), Some(&(h2, f2, s2, e2))) = (lines.get(i), lines.get(j))
                && h1 == h2
                && (f1 - f2).abs() < 1e-6
            {
                let overlap = e1.min(e2) - s1.max(s2);
                assert!(overlap <= 1e-6, "double-stroked border detected on line fixed={f1} inside bounds {bounds:?}: [{s1}..{e1}] vs [{s2}..{e2}]");
            }
        }
    }
    Ok(())
}

#[test]
fn fit_summary_multi_entry_emits_coalesced_dividers_and_balanced_columns() {
    use curvebook_chart::{
        ChartScene, FitSummaryEntry, FitSummaryMetric, PathCmd, RectPt, ScenePrimitive, fit_summary_column_widths, render_fit_summary_card,
    };
    use curvebook_palette::Rgba8;

    let entries = vec![
        FitSummaryEntry {
            series_label: String::from("Drug A"),
            equation_label: String::from("4PL"),
            color: Rgba8::rgb(0, 114, 178),
            converged: true,
            ambiguous: false,
            imported_label: None,
            metrics: vec![
                FitSummaryMetric { label: String::from("R²"), formatted_value: String::from("0.9987") },
                FitSummaryMetric { label: String::from("EC50"), formatted_value: String::from("1.234e-7 mol/L (95% CI)") },
            ],
        },
        FitSummaryEntry {
            series_label: String::from("Drug B"),
            equation_label: String::from("4PL"),
            color: Rgba8::rgb(213, 94, 0),
            converged: true,
            ambiguous: false,
            imported_label: None,
            metrics: vec![FitSummaryMetric { label: String::from("R²"), formatted_value: String::from("0.9912") }],
        },
    ];

    let cols = fit_summary_column_widths(&entries, 80.0, 8.0);
    assert!(cols[0] > 10.0, "label column preserved: {cols:?}");
    assert!((cols[0] + cols[1] - 80.0).abs() < 1e-6, "column widths fit budget: {cols:?}");

    let mut scene = ChartScene::new("fs-test", "Fit Summary", 300.0, 200.0, Some(Rgba8::WHITE));
    let card = RectPt::new(160.0, 20.0, 120.0, 90.0);
    render_fit_summary_card(&mut scene, &entries, card, 8.0, true);

    let divider_lines = scene
        .primitives
        .iter()
        .filter(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(_), .. } if path.commands.len() == 2 => {
                matches!((path.commands.first(), path.commands.get(1)), (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) if (a.y - b.y).abs() < 1e-6)
            }
            _ => false,
        })
        .count();
    assert_eq!(divider_lines, 1, "expected 1 coalesced divider rule between 2 fit-summary entries");
}

#[test]
fn embedded_column_table_selection_names_groups_not_subcolumns() -> Result<(), Box<dyn std::error::Error>> {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 1)?;
    col.subcolumn_mode = SubcolumnMode::MeanSd;
    for (g, (title, mean, sd)) in [("Ctrl", 11.0, 1.5), ("Drug", 22.0, 2.5)].into_iter().enumerate() {
        col.data_sets[g].title = String::from(title);
        col.data_sets[g].cells[0] = vec![Cell::number(mean), Cell::number(sd)];
    }
    let ds = DataSheet::new(SheetId::new("d-msd"), "Summary", TableArchetype::Column(col))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let texts = |selected_cols: Option<Vec<usize>>| -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut layout = LayoutSheet::new(SheetId::new("lay-msd"), "Layout", LayoutSpec::default())?;
        layout.spec.items = vec![LayoutItem::LiveTable {
            id: String::from("t"),
            source_sheet_id: ds.id.clone(),
            tab_id: None,
            bounds_pt: DocRectPt::new(20.0, 20.0, 260.0, 80.0),
            selected_rows: None,
            selected_cols,
            style: curvebook_doc::EmbeddedTableStyle::default(),
        }];
        Ok(super::common::scene_texts(&compile_layout(&layout, &doc)?))
    };
    let has = |t: &[String], want: &str| t.iter().any(|s| s == want);
    let both = texts(Some(vec![0, 1]))?;
    assert!(["Ctrl", "Drug", "11", "22"].iter().all(|w| has(&both, w)) && !has(&both, "1.5"), "{both:?}");
    let second = texts(Some(vec![1]))?;
    assert!(has(&second, "Drug") && has(&second, "22") && !has(&second, "1.5"), "{second:?}");
    let all = texts(None)?;
    assert!(["11", "1.5", "22", "2.5"].iter().all(|w| has(&all, w)), "an unfiltered table still lists every subcolumn: {all:?}");
    Ok(())
}
