use curvebook_chart::scales::{
    AxisMapping, AxisOrientation, ResolvedAxis, ScaleDiagnostics, TickComputeConfig, TickKind, compute_axis_ticks_with_warnings,
};
use curvebook_chart::{ChartScene, ScenePrimitive, TextAnchor, compile_graph};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AspectMode, AxisScale, AxisSegment, AxisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DiagnosticPlotKind,
    FigureStyle, GraphKind, GraphSheet, GraphSpec, MultipleVariablesTable, ProjectDocument, RocCiMethod, RocSpec, SheetId, SizePt, SubcolumnMode,
    SurvivalTable, TableArchetype, TickLabelFormat, XyTable,
};
use curvebook_math::ConfidenceLevel;
use curvebook_stats::roc::roc_curve_analysis;
use curvebook_text::LocaleNumberPolicy;

use crate::common::{TestResult, assert_all_primitives_finite, scene_texts};

#[test]
fn symlog10_and_asinh_bijections_handle_zero_negatives_and_error_bars_without_log_warnings() -> TestResult {
    let mut diag = ScaleDiagnostics::default();
    let plot_span = (20.0, 220.0);
    for scale in [AxisScale::Symlog10 { linthresh: 1.0 }, AxisScale::Symlog10 { linthresh: 0.05 }, AxisScale::Asinh { scale: 1.5 }] {
        let mapping = AxisMapping { min: -1000.0, max: 1000.0, scale };
        let samples = [-1000.0, -100.0, -10.0, -1.0, -0.1, 0.0, 0.1, 1.0, 10.0, 100.0, 1000.0];
        let mut prev_pt = f64::NEG_INFINITY;
        for &val in &samples {
            let pt = mapping.map_value_tracked(val, plot_span.0, plot_span.1, &mut diag).expect("finite symlog/asinh point");
            assert!(pt > prev_pt, "non-monotonic mapping at {val} for {scale:?}: {pt} <= {prev_pt}");
            prev_pt = pt;
            let roundtrip = mapping.unmap_coord(pt, plot_span.0, plot_span.1).expect("inverse map");
            assert!((roundtrip - val).abs() <= 1e-9 * val.abs().max(1.0), "{scale:?}: {val} -> {pt} -> {roundtrip}");
        }
        let zero_pt = mapping.map_value(0.0, plot_span.0, plot_span.1).expect("map 0.0");
        assert!((zero_pt - 120.0).abs() < 1e-9, "symmetric domain midpoint must map 0.0 to 120.0, got {zero_pt}");

        let eb = mapping.map_error_bar(0.5, -2.5, 4.0, plot_span.0, plot_span.1, &mut diag).expect("error bar across zero");
        assert!(!eb.lower_clipped && !eb.upper_clipped, "error bar across zero must not clamp on {scale:?}");
        assert!(eb.lower_pt < zero_pt && eb.center_pt > zero_pt && eb.upper_pt > eb.center_pt);
    }
    assert!(diag.is_clean(), "zero and negative values on Symlog10/Asinh must not record diagnostics: {diag:?}");

    // Non-finite values record non_finite_skipped (never non_positive_on_log_axis).
    let mapping = AxisMapping { min: -100.0, max: 100.0, scale: AxisScale::Symlog10 { linthresh: 1.0 } };
    assert!(mapping.map_value_tracked(f64::NAN, 0.0, 100.0, &mut diag).is_none());
    assert!(mapping.map_value_tracked(f64::INFINITY, 0.0, 100.0, &mut diag).is_none());
    let mut warnings = Vec::new();
    diag.emit_warnings("Y", &mut warnings);
    assert!(!warnings.iter().any(|w| w.code == "non_positive_on_log_axis"), "unexpected log warning: {warnings:?}");
    assert!(warnings.iter().any(|w| w.code == "non_finite_axis_value"));

    // Invalid parameters are rejected by AxisSpec validation and mapping.
    for bad_scale in [
        AxisScale::Symlog10 { linthresh: 0.0 },
        AxisScale::Symlog10 { linthresh: -1.0 },
        AxisScale::Symlog10 { linthresh: f64::NAN },
        AxisScale::Symlog10 { linthresh: f64::INFINITY },
        AxisScale::Asinh { scale: 0.0 },
        AxisScale::Asinh { scale: -0.5 },
        AxisScale::Asinh { scale: f64::NAN },
    ] {
        assert!(bad_scale.transform(1.0).is_none());
        let mut ax = AxisSpec::linear("Bad");
        ax.segments[0].scale = bad_scale;
        assert!(ax.validate().is_err(), "{bad_scale:?} must fail AxisSpec::validate");
    }
    Ok(())
}

#[test]
fn symlog10_and_asinh_nice_ticks_and_xy_compile_cleanly() -> TestResult {
    let policy = LocaleNumberPolicy::publication();
    let plot = curvebook_chart::RectPt::new(40.0, 20.0, 260.0, 160.0);

    // 1. Wide symmetric [-1000, 1000] with linthresh=1 -> clean symmetric decades + 0.
    let mut spec = AxisSpec::linear("Flux");
    spec.segments[0] = AxisSegment { min: Some(-1000.0), max: Some(1000.0), scale: AxisScale::Symlog10 { linthresh: 1.0 }, ..AxisSegment::default() };
    let mut w = Vec::new();
    let ax = ResolvedAxis::resolve(&spec, AxisOrientation::Horizontal, plot, None, &mut w);
    let ticks = compute_axis_ticks_with_warnings(
        &ax,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None },
        &mut w,
    );
    let majors: Vec<f64> = ticks.iter().filter(|t| t.kind == TickKind::Major).map(|t| t.value).collect();
    assert_eq!(majors, vec![-1000.0, -100.0, -10.0, -1.0, 0.0, 1.0, 10.0, 100.0, 1000.0]);
    let minors: Vec<f64> = ticks.iter().filter(|t| t.kind == TickKind::Minor).map(|t| t.value).collect();
    assert!(!minors.is_empty() && minors.iter().any(|&v| v < 0.0) && minors.iter().any(|&v| v > 0.0));
    assert!(!w.iter().any(|item| item.code == "non_positive_on_log_axis"), "unexpected warning: {w:?}");

    // 2. Small core [-1, 1] with linthresh=1 -> clean linear ticks around zero.
    spec.segments[0].min = Some(-1.0);
    spec.segments[0].max = Some(1.0);
    let ax_small = ResolvedAxis::resolve(&spec, AxisOrientation::Vertical, plot, None, &mut w);
    let small_ticks = compute_axis_ticks_with_warnings(
        &ax_small,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None },
        &mut w,
    );
    let small_majors: Vec<f64> = small_ticks.iter().filter(|t| t.kind == TickKind::Major).map(|t| t.value).collect();
    assert!(small_majors.contains(&0.0) && small_majors.contains(&-1.0) && small_majors.contains(&1.0), "got {small_majors:?}");

    // 3. Extreme range [-1e20, 1e20] stays bounded and non-overlapping.
    spec.segments[0].min = Some(-1e20);
    spec.segments[0].max = Some(1e20);
    let ax_ext = ResolvedAxis::resolve(&spec, AxisOrientation::Horizontal, plot, None, &mut w);
    let ext_ticks = compute_axis_ticks_with_warnings(
        &ax_ext,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None },
        &mut w,
    );
    let ext_majors: Vec<f64> = ext_ticks.iter().filter(|t| t.kind == TickKind::Major).map(|t| t.value).collect();
    assert!(ext_majors.len() >= 3 && ext_majors.len() <= 16 && ext_majors.contains(&0.0), "ext_majors={ext_majors:?}");

    // 4. End-to-end XY graph compile with negative, zero, and positive values on Symlog10 and Asinh.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6)?;
    for (r, (x, y)) in [(-500.0, -250.0), (-5.0, -2.0), (0.0, 0.0), (0.5, 0.3), (10.0, 15.0), (800.0, 900.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("xy-symlog"), "SymlogXY", TableArchetype::Xy(xy))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-symlog"), &ds)?;
    gs.spec.x_axis.segments[0].scale = AxisScale::Symlog10 { linthresh: 1.0 };
    gs.spec.y_axis.segments[0].scale = AxisScale::Asinh { scale: 1.0 };
    let scene = compile_graph(&gs, &doc)?;
    assert_all_primitives_finite(&scene);
    assert!(!scene.warnings.iter().any(|item| item.code == "non_positive_on_log_axis"), "warnings={:?}", scene.warnings);
    assert_eq!(scene.plotted_points.len(), 6, "all 6 negative/zero/positive points must plot");
    assert!(scene_texts(&scene).iter().any(|t| t == "0"), "expected 0 tick label");
    Ok(())
}

#[test]
fn aspect_mode_shrinks_plot_box_cleanly_for_biplot_roc_avp_and_xy() -> TestResult {
    // 1. XY DataAspect locks 1:1 data-to-point ratio inside margin rect.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2)?;
    xy.x_cells[0][0] = Cell::number(0.0);
    xy.x_cells[1][0] = Cell::number(10.0);
    xy.data_sets[0].cells[0][0] = Cell::number(0.0);
    xy.data_sets[0].cells[1][0] = Cell::number(2.0);
    let xy_ds = DataSheet::new(SheetId::new("xy-asp"), "AspectXY", TableArchetype::Xy(xy))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(xy_ds.clone())?;

    let mut gs_xy = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy-asp"), &xy_ds)?;
    gs_xy.spec.canvas_size_pt = SizePt::new(252.0, 252.0);
    gs_xy.spec.x_axis.segments[0].min = Some(0.0);
    gs_xy.spec.x_axis.segments[0].max = Some(10.0);
    gs_xy.spec.y_axis.segments[0].min = Some(0.0);
    gs_xy.spec.y_axis.segments[0].max = Some(2.0);
    gs_xy.spec.aspect_mode = AspectMode::DataAspect;
    let sc_data_aspect = compile_graph(&gs_xy, &doc)?;
    assert_all_primitives_finite(&sc_data_aspect);
    let dx_per_pt = 10.0 / sc_data_aspect.plot_rect_pt.width;
    let dy_per_pt = 2.0 / sc_data_aspect.plot_rect_pt.height;
    assert!((dx_per_pt - dy_per_pt).abs() <= 1e-9, "DataAspect 1:1 mismatch: dx={dx_per_pt}, dy={dy_per_pt}");

    gs_xy.spec.aspect_mode = AspectMode::Fixed(1.0);
    let sc_fixed = compile_graph(&gs_xy, &doc)?;
    assert!((sc_fixed.plot_rect_pt.width - sc_fixed.plot_rect_pt.height).abs() <= 1e-9, "Fixed(1.0) must make plot box square");

    // 2. PCA Biplot under UnifiedV1 defaults to 1:1 DataAspect.
    let mut mv = MultipleVariablesTable::new(3, 5)?;
    for r in 0..5 {
        mv.variables[0].cells[r] = Cell::number((r as f64) * 2.0 - 4.0);
        mv.variables[1].cells[r] = Cell::number(((r * 3) % 5) as f64 * 0.5 - 1.0);
        mv.variables[2].cells[r] = Cell::number(1.0 + (r as f64) * 0.4);
    }
    let mv_ds = DataSheet::new(SheetId::new("mv-pca"), "PCA", TableArchetype::MultipleVariables(mv))?;
    doc.add_data_sheet(mv_ds.clone())?;
    let mut gs_pca = GraphSheet::new_uninitialized_for_data(SheetId::new("g-pca"), &mv_ds)?;
    gs_pca.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot);
    gs_pca.spec.canvas_size_pt = SizePt::new(320.0, 180.0);
    let sc_pca = compile_graph(&gs_pca, &doc)?;
    assert_all_primitives_finite(&sc_pca);
    let (x_lo, x_hi) = sc_pca.resolved_x_domain.expect("pca x domain");
    let (y_lo, y_hi) = sc_pca.resolved_y_domain.expect("pca y domain");
    let pca_rx = (x_hi - x_lo) / sc_pca.plot_rect_pt.width;
    let pca_ry = (y_hi - y_lo) / sc_pca.plot_rect_pt.height;
    assert!((pca_rx - pca_ry).abs() <= 1e-9, "PCA biplot must lock 1:1 data scale: rx={pca_rx}, ry={pca_ry}");

    // 3. ROC curve under UnifiedV1 defaults to square 1:1 plot box.
    let mut roc_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?;
    for r in 0..4 {
        roc_col.data_sets[0].cells[r][0] = Cell::number(r as f64);
        roc_col.data_sets[1].cells[r][0] = Cell::number((r + 5) as f64);
    }
    let roc_ds = DataSheet::new(SheetId::new("roc-ds"), "ROC", TableArchetype::Column(roc_col))?;
    doc.add_data_sheet(roc_ds.clone())?;
    let roc_cfg = RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() };
    let mut roc_spec = AnalysisSpec::new(SheetId::new("roc-res"), roc_ds.id.clone(), AnalysisKind::RocCurve(roc_cfg))?;
    roc_spec.selected_data_sets = vec![0, 1];
    let _ = roc_curve_analysis(&[0.0, 1.0, 2.0, 3.0], &[5.0, 6.0, 7.0, 8.0], RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95)?;
    let _ = roc_spec;
    let mut gs_roc = GraphSheet::new_uninitialized_for_data(SheetId::new("g-roc"), &roc_ds)?;
    gs_roc.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve);
    gs_roc.spec.canvas_size_pt = SizePt::new(320.0, 180.0);
    let sc_roc = compile_graph(&gs_roc, &doc)?;
    assert!((sc_roc.plot_rect_pt.width - sc_roc.plot_rect_pt.height).abs() <= 1e-9, "ROC plot box must be 1:1 square");

    // 4. ActualVsPredictedPlot under UnifiedV1 defaults to 1:1 DataAspect.
    let mut gs_avp = GraphSheet::new_uninitialized_for_data(SheetId::new("g-avp"), &xy_ds)?;
    gs_avp.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ActualVsPredictedPlot);
    gs_avp.spec.canvas_size_pt = SizePt::new(320.0, 180.0);
    let sc_avp = compile_graph(&gs_avp, &doc)?;
    assert!((sc_avp.plot_rect_pt.width - sc_avp.plot_rect_pt.height).abs() <= 1e-9, "ActualVsPredicted must lock 1:1");

    // Invalid Fixed aspect ratios fail validation.
    for bad in [0.0, -1.5, f64::NAN, f64::INFINITY] {
        let mut bad_spec = gs_xy.spec.clone();
        bad_spec.aspect_mode = AspectMode::Fixed(bad);
        assert!(bad_spec.validate_geometry_and_bounds().is_err(), "Fixed({bad}) must be rejected");
    }
    Ok(())
}

#[test]
fn autolimit_margin_pins_bar_and_survival_baselines_flush_at_zero() -> TestResult {
    // 1. Column bar chart with asymmetric autolimit_margin: Some((0.0, 0.12)) -> flush 0.0 bottom + top headroom.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3)?;
    for (r, (a, b)) in [(18.0, 40.0), (22.0, 52.0), (20.0, 60.0)].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(a);
        col.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let col_ds = DataSheet::new(SheetId::new("col-margin"), "Bars", TableArchetype::Column(col))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(col_ds.clone())?;
    let mut gs_col = GraphSheet::new_uninitialized_for_data(SheetId::new("g-col-margin"), &col_ds)?;
    for (idx, s) in gs_col.spec.series.iter_mut().enumerate() {
        s.gdo = curvebook_doc::GraphicalDataObject::BarWithReplicates {
            summary: curvebook_doc::SummaryMeasure::Mean,
            fill_color: gs_col.spec.palette.color_at(idx).with_alpha(210),
            border_color: curvebook_palette::Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm),
        };
    }
    gs_col.spec.y_axis.autolimit_margin = Some((0.0, 0.12));
    let sc_col = compile_graph(&gs_col, &doc)?;
    let (y_lo, y_hi) = sc_col.resolved_y_domain.expect("col y domain");
    assert_eq!(y_lo, 0.0, "bar baseline must pin flush at 0.0");
    assert!(y_hi >= 65.0, "expected top headroom above 60, got {y_hi}");

    // 2. XY line graph touching 0 with Some((0.0, 0.10)) pins lower bound flush at 0.0 (not negative).
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    for (r, (x, y)) in [(0.0, 0.0), (5.0, 45.0), (10.0, 100.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let xy_ds = DataSheet::new(SheetId::new("xy-margin"), "Curve", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(xy_ds.clone())?;
    let mut gs_xy = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy-margin"), &xy_ds)?;
    gs_xy.spec.y_axis.autolimit_margin = Some((0.0, 0.10));
    gs_xy.spec.x_axis.autolimit_margin = Some((0.0, 0.0));
    let sc_xy = compile_graph(&gs_xy, &doc)?;
    assert_eq!(sc_xy.resolved_y_domain, Some((0.0, 120.0)));
    assert_eq!(sc_xy.resolved_x_domain, Some((0.0, 10.0)));

    // 3. Survival graph with asymmetric y_axis.autolimit_margin = Some((0.0, 0.08)) pins 0.0 and adds 8% top headroom.
    let mut surv = SurvivalTable::new(1, 3)?;
    for (r, (t, ev)) in [(2.0, 1.0), (6.0, 1.0), (10.0, 0.0)].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(ev);
    }
    let surv_ds = DataSheet::new(SheetId::new("surv-margin"), "Surv", TableArchetype::Survival(surv))?;
    doc.add_data_sheet(surv_ds.clone())?;
    let mut gs_surv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-surv-margin"), &surv_ds)?;
    gs_surv.spec.x_axis.autolimit_margin = Some((0.0, 0.10));
    gs_surv.spec.y_axis.autolimit_margin = Some((0.0, 0.08));
    let sc_surv = compile_graph(&gs_surv, &doc)?;
    let (sx_lo, sx_hi) = sc_surv.resolved_x_domain.expect("surv x domain");
    let (sy_lo, sy_hi) = sc_surv.resolved_y_domain.expect("surv y domain");
    assert_eq!(sx_lo, 0.0);
    assert!((sx_hi - 11.0).abs() < 1e-9, "expected 10% headroom on max time 10 -> 11, got {sx_hi}");
    assert_eq!(sy_lo, 0.0);
    assert!((sy_hi - 1.08).abs() < 1e-9, "expected 8% headroom above 1.0 -> 1.08, got {sy_hi}");

    // Negative or non-finite autolimit_margin fails validation.
    let mut bad_ax = AxisSpec::linear("Bad");
    bad_ax.autolimit_margin = Some((-0.05, 0.1));
    assert!(bad_ax.validate().is_err());
    bad_ax.autolimit_margin = Some((0.0, f64::NAN));
    assert!(bad_ax.validate().is_err());
    Ok(())
}

#[test]
fn axis_end_scientific_multiplier_anchors_once_and_keeps_v13_compat() -> TestResult {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    for (r, (x, y)) in [(0.0, 0.0), (0.00005, 1_000_000.0), (0.00015, 2_000_000.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("xy-sci-mult"), "SciMult", TableArchetype::Xy(xy))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-sci-mult"), &ds)?;
    gs.spec.x_axis.segments[0].min = Some(0.0);
    gs.spec.x_axis.segments[0].max = Some(0.00015);
    gs.spec.y_axis.segments[0].min = Some(0.0);
    gs.spec.y_axis.segments[0].max = Some(2_000_000.0);

    let sc: ChartScene = compile_graph(&gs, &doc)?;
    assert_all_primitives_finite(&sc);
    let texts = scene_texts(&sc);

    let y_mult_count = texts.iter().filter(|t| t.as_str() == "\u{00D7}106").count();
    let x_mult_count = texts.iter().filter(|t| t.as_str() == "\u{00D7}10-4").count();
    assert_eq!(y_mult_count, 1, "expected exactly one Y-axis ×10^6 multiplier in {texts:?}");
    assert_eq!(x_mult_count, 1, "expected exactly one X-axis ×10^-4 multiplier in {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("e6") || t.contains("e-4")), "tick labels should factor out 10^n: {texts:?}");

    // Check superscript span formatting and axis-end placement.
    let y_mult_prim = sc
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "\u{00D7}106" => Some(t),
            _ => None,
        })
        .expect("Y multiplier primitive");
    assert!(y_mult_prim.anchor_pt.y <= sc.plot_rect_pt.y, "Y multiplier must anchor above top of plot rect");
    assert_eq!(y_mult_prim.anchor, TextAnchor::Start);

    // LegacyV1 keeps pre-refactor ScientificE labels with no axis-end multiplier (F2.11).
    let mut gs_legacy = gs.clone();
    gs_legacy.spec.figure_style = FigureStyle::legacy_v1();
    let sc_legacy = compile_graph(&gs_legacy, &doc)?;
    let legacy_texts = scene_texts(&sc_legacy);
    assert!(!legacy_texts.iter().any(|t| t.starts_with('\u{00D7}')), "LegacyV1 must not emit axis-end multipliers: {legacy_texts:?}");

    // Backward-compatible v13 JSON deserialization without aspect_mode or autolimit_margin.
    let mut json_val = serde_json::to_value(&gs.spec)?;
    let obj = json_val.as_object_mut().expect("GraphSpec JSON object");
    obj.remove("aspect_mode");
    if let Some(y_obj) = obj.get_mut("y_axis").and_then(|v| v.as_object_mut()) {
        y_obj.remove("autolimit_margin");
    }
    let decoded: GraphSpec = serde_json::from_value(json_val)?;
    assert_eq!(decoded.aspect_mode, AspectMode::Auto);
    assert_eq!(decoded.y_axis.autolimit_margin, None);
    Ok(())
}

#[test]
fn default_xy_dose_response_scene_invariants() -> TestResult {
    use curvebook_chart::{detect_inlay_overlaps, preflight_check_scene};
    use curvebook_doc::{
        EmbeddedTableStyle, EquationDisplayMode, ErrorBarMetric, FramePreset, GraphAnnotation, NonlinearFitSpec, RectPt as DocRectPt,
        RegressionOverlaySpec, ResultStatus,
    };
    use curvebook_fit::{HookContext, execute_analysis};

    let log_concs = [-9.0_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let mut table = XyTable::new(SubcolumnMode::RawReplicates(3), 2, log_concs.len())?;
    table.x_title = String::from("Log10 [Compound X] (M)");
    table.data_sets[0].title = String::from("Wild-Type");
    table.data_sets[1].title = String::from("Variant R1");
    let offsets_wt = [-2.4_f64, 0.3, 2.1];
    let offsets_vr = [-1.9_f64, 0.2, 1.7];
    for (row, &x) in log_concs.iter().enumerate() {
        table.x_cells[row][0] = Cell::number(x);
        let y_wt = 8.0 + 88.0 / (1.0 + 10.0_f64.powf((-6.85 - x) * 1.15));
        let y_vr = 10.0 + 72.0 / (1.0 + 10.0_f64.powf((-5.95 - x) * 0.95));
        let phase = if row % 2 == 0 { 1.0 } else { -1.0 };
        for rep in 0..3 {
            table.data_sets[0].cells[row][rep] = Cell::number(((y_wt + offsets_wt[rep] * phase) * 100.0).round() / 100.0);
            table.data_sets[1].cells[row][rep] = Cell::number(((y_vr + offsets_vr[rep] * phase) * 100.0).round() / 100.0);
        }
    }

    let ds = DataSheet::new(SheetId::new("ds-dose"), "Dose-Response Assay", TableArchetype::Xy(table))?;
    let nl_spec = AnalysisSpec::new(
        SheetId::new("res-4pl"),
        ds.id.clone(),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
    )?;
    let nl_res = execute_analysis(&nl_spec, &ds, &HookContext::default())?;
    assert_eq!(nl_res.status, ResultStatus::UpToDate);

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(nl_res)?;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-dose"), &ds)?;
    // Verify unmodified default error-bar metric is 95% CI on modern UnifiedV1 graphs.
    for s in &gs.spec.series {
        assert_eq!(s.y_error_bars.as_ref().map(|eb| eb.metric), Some(ErrorBarMetric::ConfidenceInterval95));
    }
    gs.spec.canvas_size_pt = SizePt::new(440.0, 304.0);
    gs.spec.frame_preset = FramePreset::OpenL;
    gs.spec.x_axis.title = String::from("Log10 [Compound X] (M)");
    gs.spec.y_axis.title = String::from("Normalized Signal (%)");
    gs.spec.legend.visible = true;
    gs.spec.legend.bordered = true;
    gs.spec.legend.position_pt = Some((64.0, 30.0));
    for s in &mut gs.spec.series {
        s.regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new("res-4pl"),
            sample_segments: 256,
            show_confidence_band: true,
            show_prediction_band: false,
            shaded_ribbon: true,
        });
    }
    gs.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-4pl"),
        data_set_index: 0,
        mode: EquationDisplayMode::Symbolic,
        bounds_pt: DocRectPt::new(64.0, 74.0, 0.0, 0.0),
        font_size_pt: 8.2,
        bordered: true,
    });
    gs.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-4pl"),
        tab_id: Some(String::from("nonlinear_parameters")),
        bounds_pt: DocRectPt::new(64.0, 124.0, 155.0, 56.0),
        selected_rows: Some(vec![4, 5, 6, 7]),
        selected_cols: Some(vec![0]),
        style: EmbeddedTableStyle { font_size_pt: 7.0, ..EmbeddedTableStyle::default() },
    });
    doc.add_graph_sheet(gs.clone())?;

    let scene = compile_graph(&gs, &doc)?;
    assert_all_primitives_finite(&scene);
    assert_eq!(scene.resolved_y_domain, Some((0.0, 120.0)), "positive dose-response Y domain must anchor at 0.0..120.0");

    let mut y_spec = gs.spec.y_axis.clone();
    y_spec.segments[0].min = Some(0.0);
    y_spec.segments[0].max = Some(120.0);
    let mut w = Vec::new();
    let y_resolved = ResolvedAxis::resolve(&y_spec, AxisOrientation::Vertical, scene.plot_rect_pt, Some((0.0, 120.0)), &mut w);
    let policy = LocaleNumberPolicy::default();
    let y_ticks = compute_axis_ticks_with_warnings(
        &y_resolved,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: false, categorical_ticks: None },
        &mut w,
    );
    let major_vals: Vec<f64> = y_ticks.iter().filter(|t| t.kind == TickKind::Major).map(|t| t.value).collect();
    assert_eq!(major_vals, vec![0.0, 20.0, 40.0, 60.0, 80.0, 100.0, 120.0]);

    assert_eq!(scene.inlay_bounds.len(), 3, "expected Legend + ModelEquation + EmbeddedResultTable inlays: {:?}", scene.inlay_bounds);
    let overlap_issues = detect_inlay_overlaps(&scene);
    assert!(overlap_issues.is_empty(), "expected zero inlay_overlap/inlay_overlaps_data issues: {overlap_issues:?}");
    let preflight = preflight_check_scene(&scene);
    assert!(
        !preflight.iter().any(|i| i.code == "inlay_overlap" || i.code == "inlay_overlaps_data"),
        "preflight must report zero inlay issues: {preflight:?}"
    );
    Ok(())
}

#[test]
fn default_xy_small_n_draws_replicates_and_central_mark_and_mixed_n_keeps_ci_bars() -> TestResult {
    let mut table = XyTable::new(SubcolumnMode::RawReplicates(5), 1, 2)?;
    // Row 0: n = 3 (omits default 95% CI bar -> must emit 3 replicate markers + central mark).
    table.x_cells[0][0] = Cell::number(1.0);
    for (rep, y) in [10.0, 12.0, 14.0].into_iter().enumerate() {
        table.data_sets[0].cells[0][rep] = Cell::number(y);
    }
    // Row 1: n = 5 (keeps default 95% CI bar + single summary marker).
    table.x_cells[1][0] = Cell::number(2.0);
    for (rep, y) in [20.0, 21.0, 22.0, 23.0, 24.0].into_iter().enumerate() {
        table.data_sets[0].cells[1][rep] = Cell::number(y);
    }

    let ds = DataSheet::new(SheetId::new("ds-mix"), "Mixed N", TableArchetype::Xy(table))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mix"), &ds)?;
    doc.add_graph_sheet(gs.clone())?;

    let scene = compile_graph(&gs, &doc)?;
    let row0_pts = scene.plotted_points.iter().filter(|p| p.source_cell.row == 0).count();
    let row1_pts = scene.plotted_points.iter().filter(|p| p.source_cell.row == 1).count();
    assert_eq!(row0_pts, 3, "n=3 default XY row must plot all 3 individual replicates, got {row0_pts}");
    assert_eq!(row1_pts, 1, "n=5 default XY row must plot its summary center marker, got {row1_pts}");
    let has_eb_group = scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "error-bars"));
    assert!(has_eb_group, "n=5 row must still emit error-bars group");
    Ok(())
}

#[test]
fn frozen_stale_result_still_renders_graph_and_resolves_title_hook() -> TestResult {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, DescriptiveSpec, ResultScalarEntry, ResultSheet, ResultStatus};

    let mut table = XyTable::new(SubcolumnMode::RawReplicates(1), 1, 3)?;
    for (r, (x, y)) in [(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)].into_iter().enumerate() {
        table.x_cells[r][0] = Cell::number(x);
        table.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("ds-fs"), "Source", TableArchetype::Xy(table.clone()))?;
    let spec = AnalysisSpec::new(SheetId::new("res-fs"), ds.id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?;
    let mut rs = ResultSheet::new(spec)?;
    rs.frozen = true;
    rs.status = ResultStatus::FrozenStale;
    rs.analyzable_data = Some(DataSheet::new(SheetId::new("res-fs"), "Snapshot", TableArchetype::Xy(table))?);
    rs.scalars.push(ResultScalarEntry { key: String::from("Mean"), value: 4.0, units: None, data_set_index: Some(0) });

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds)?;
    doc.add_result_sheet(rs)?;
    let snap = doc.result_sheet(&SheetId::new("res-fs")).and_then(|r| r.analyzable_data.as_ref()).expect("snap").clone();
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-fs"), &snap)?;
    gs.spec.title = String::from("Mean={{result:res-fs:Mean}}");
    doc.add_graph_sheet(gs.clone())?;

    let scene = compile_graph(&gs, &doc)?;
    assert_eq!(scene.plotted_points.len(), 3, "FrozenStale analyzable_data must remain plotted");
    assert!(
        scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Mean=4"))),
        "FrozenStale result hook must resolve in graph title"
    );
    Ok(())
}

#[test]
fn estimation_plot_legacy_v1_preserves_legacy_effect_axis_ticks() -> TestResult {
    use curvebook_doc::{AxisSegment, ColumnDesignHint, ColumnTable, DiagnosticPlotKind, FigureStyle, GraphKind};

    // 1. Two-group Gardner-Altman estimation plot: pin Y domain to [10, 15] with group A mean = 10
    //    and group B mean = 14.5 so the floating effect axis spans exactly [0, 5]. Under UnifiedV1,
    //    `prev_nice_linear_step` refines step 2 -> 1 to hit endpoint 5; LegacyV1 keeps step 2.
    let mut two_tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5)?;
    two_tbl.data_sets[0].title = String::from("Ctrl");
    two_tbl.data_sets[1].title = String::from("Drug");
    for (r, (&a, &b)) in [9.8, 9.9, 10.0, 10.1, 10.2].iter().zip([14.3, 14.4, 14.5, 14.6, 14.7].iter()).enumerate() {
        two_tbl.data_sets[0].cells[r][0] = Cell::number(a);
        two_tbl.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let mut doc = ProjectDocument::default();
    let ds = DataSheet::new(SheetId::new("ds-est2"), "TwoGroup", TableArchetype::Column(two_tbl))?;
    doc.add_data_sheet(ds.clone())?;
    let mut gs_unified = GraphSheet::new_uninitialized_for_data(SheetId::new("g-est2"), &ds)?;
    gs_unified.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_unified.spec.y_axis.segments = vec![AxisSegment { min: Some(10.0), max: Some(15.0), ..AxisSegment::default() }];
    gs_unified.spec.figure_style = FigureStyle::unified_v1();
    let mut gs_legacy = gs_unified.clone();
    gs_legacy.spec.figure_style = FigureStyle::legacy_v1();

    let sc_unified = compile_graph(&gs_unified, &doc)?;
    let sc_legacy = compile_graph(&gs_legacy, &doc)?;
    let diff_ticks_of = |sc: &ChartScene| -> Vec<String> {
        sc.primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t)
                    if t.anchor == TextAnchor::Start && t.anchor_pt.x > sc.plot_rect_pt.right() && t.rotation_deg.abs() < 1e-6 =>
                {
                    Some(t.rich.plain_text())
                }
                _ => None,
            })
            .collect()
    };
    let u_diff_ticks = diff_ticks_of(&sc_unified);
    let l_diff_ticks = diff_ticks_of(&sc_legacy);
    assert_eq!(u_diff_ticks, vec!["0", "1", "2", "3", "4", "5"], "UnifiedV1 effect axis should refine step to hit 5");
    assert_eq!(l_diff_ticks, vec!["0", "2", "4"], "LegacyV1 Gardner-Altman effect axis must preserve legacy tick stride");

    // 2. Empty Column and Histogram fallback axes must also thread `LegacyV1` rather than hardcoding `false`.
    let empty_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?;
    let mut edoc = ProjectDocument::default();
    let eds = DataSheet::new(SheetId::new("ds-empty"), "Empty", TableArchetype::Column(empty_col))?;
    edoc.add_data_sheet(eds.clone())?;
    for kind in [GraphKind::Column, GraphKind::Histogram] {
        let mut g_u = GraphSheet::new_uninitialized_for_data(SheetId::new("g-empty"), &eds)?;
        g_u.spec.kind = kind;
        g_u.spec.y_axis.segments = vec![AxisSegment { min: Some(0.0), max: Some(5.0), ..AxisSegment::default() }];
        g_u.spec.figure_style = FigureStyle::unified_v1();
        let mut g_l = g_u.clone();
        g_l.spec.figure_style = FigureStyle::legacy_v1();

        let y_ticks = |sc: &ChartScene| -> Vec<String> {
            sc.primitives
                .iter()
                .filter_map(|p| match p {
                    ScenePrimitive::Text(t) if t.anchor == TextAnchor::End && t.rotation_deg.abs() < 1e-6 => Some(t.rich.plain_text()),
                    _ => None,
                })
                .collect()
        };
        let ut = y_ticks(&compile_graph(&g_u, &edoc)?);
        let lt = y_ticks(&compile_graph(&g_l, &edoc)?);
        assert_ne!(ut, lt, "empty {kind:?} fallback axis must differentiate LegacyV1 from UnifiedV1: u={ut:?} l={lt:?}");
    }
    Ok(())
}

#[test]
fn xy_small_n_replicate_markers_binary_search_emits_all_replicates_accurately() -> TestResult {
    use curvebook_doc::{ErrorBarSpec, SubcolumnMode, XyTable};

    let n_rows = 400_usize;
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, n_rows)?;
    xy.data_sets[0].title = String::from("Signal");
    for r in 0..n_rows {
        xy.x_cells[r][0] = Cell::number(r as f64);
        xy.data_sets[0].cells[r][0] = Cell::number((r as f64) * 0.5);
        xy.data_sets[0].cells[r][1] = Cell::number((r as f64) * 0.5 + 2.0);
    }
    let ds = DataSheet::new(SheetId::new("xy-small-n"), "SmallN", TableArchetype::Xy(xy))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-small-n"), &ds)?;
    gs.spec.figure_style = FigureStyle::unified_v1();
    gs.spec.series[0].y_error_bars = Some(ErrorBarSpec::default());
    let scene = compile_graph(&gs, &doc)?;
    assert_eq!(scene.plotted_points.len(), n_rows * 2, "every small-n row must emit both replicate markers");
    assert_eq!(scene.overplotting_mitigated_points.len(), n_rows * 2, "all small-n replicate markers should be marked overplotting-mitigated");
    Ok(())
}

#[test]
fn zero_dose_anchor_dynamic_bounds_ticks_and_non_anchor_preservation() -> TestResult {
    use curvebook_doc::{AxisSegment, AxisSpec, TickLabelFormat};

    // 1. Dynamic bounds with exact X = 0 + nanomolar doses [1e-9 .. 1e-4].
    let spec = AxisSpec::broken_log10_with_zero("Dose (M)");
    let mut warnings = Vec::new();
    let axis = ResolvedAxis::resolve_from_samples(
        &spec,
        AxisOrientation::Horizontal,
        (60.0, 460.0),
        &[0.0, 1e-9, 1e-8, 1e-7, 1e-6, 1e-5, 1e-4],
        false,
        0.0,
        &mut warnings,
    );
    assert_eq!(axis.segments.len(), 2);
    assert!(axis.segments[0].zero_dose_anchor);
    assert!(!axis.segments[1].zero_dose_anchor);
    assert!((axis.segments[1].domain_min - 1e-9).abs() < 1e-20, "seg1 min={:e}", axis.segments[1].domain_min);
    assert!((axis.segments[1].domain_max - 1e-4).abs() < 1e-16, "seg1 max={:e}", axis.segments[1].domain_max);
    assert!((axis.segments[0].domain_min + 1e-10).abs() < 1e-22, "seg0 min={:e}", axis.segments[0].domain_min);
    assert!((axis.segments[0].domain_max - 1e-10).abs() < 1e-22, "seg0 max={:e}", axis.segments[0].domain_max);
    let m0 = axis.map_value(0.0).expect("x = 0 must map to segment 0");
    assert_eq!(m0.segment_index, 0);
    let expected_mid = 0.5 * (axis.segments[0].span_start_pt + axis.segments[0].span_end_pt);
    assert!((m0.coord_pt - expected_mid).abs() < 1e-9);
    for &dose in &[1e-9, 1e-8, 1e-6, 1e-4] {
        assert_eq!(axis.map_value(dose).expect("positive dose maps").segment_index, 1);
    }

    // 2. Adding a smaller positive concentration (1e-12) dynamically shrinks segment 0 so 1e-12 lands in segment 1.
    let axis_pico = ResolvedAxis::resolve_from_samples(
        &spec,
        AxisOrientation::Horizontal,
        (60.0, 460.0),
        &[0.0, 1e-12, 1e-9, 1e-6, 1e-4],
        false,
        0.0,
        &mut warnings,
    );
    assert!((axis_pico.segments[1].domain_min - 1e-12).abs() < 1e-24);
    assert!((axis_pico.segments[0].domain_max - 1e-13).abs() < 1e-25);
    assert_eq!(axis_pico.map_value(1e-12).expect("1e-12 maps").segment_index, 1, "1e-12 must never land in segment 0");
    assert_eq!(axis_pico.map_value(0.0).expect("0 maps").segment_index, 0);

    // 3. Fallback when no positive values exist: segment 0 is [-0.5, +0.5].
    let axis_only_zero = ResolvedAxis::resolve_from_samples(&spec, AxisOrientation::Horizontal, (60.0, 460.0), &[0.0], false, 0.0, &mut warnings);
    assert!((axis_only_zero.segments[0].domain_min + 0.5).abs() < 1e-12);
    assert!((axis_only_zero.segments[0].domain_max - 0.5).abs() < 1e-12);

    // 4. Existing non-anchor broken axes (zero_dose_anchor == false) stay untouched.
    let mut non_anchor = AxisSpec::linear("Legacy Broken");
    non_anchor.segments = vec![
        AxisSegment { scale: AxisScale::Linear, min: Some(0.0), max: Some(5.0), length_share: 0.3, ..AxisSegment::default() },
        AxisSegment { scale: AxisScale::Log10, min: Some(10.0), max: Some(1000.0), length_share: 0.7, ..AxisSegment::default() },
    ];
    let resolved_non_anchor =
        ResolvedAxis::resolve_from_samples(&non_anchor, AxisOrientation::Horizontal, (60.0, 460.0), &[0.0, 2.0, 100.0], false, 0.0, &mut warnings);
    assert!(!resolved_non_anchor.segments[0].zero_dose_anchor);
    assert_eq!(resolved_non_anchor.segments[0].domain_min, 0.0);
    assert_eq!(resolved_non_anchor.segments[0].domain_max, 5.0);
    assert_eq!(resolved_non_anchor.segments[1].domain_min, 10.0);
    assert_eq!(resolved_non_anchor.segments[1].domain_max, 1000.0);

    // 5. Strictly ONE major tick at 0.0 labelled "0" and ZERO minor ticks across spans & tick formats.
    let policy = LocaleNumberPolicy::default();
    for &(span_start, span_end) in &[(40.0, 90.0), (40.0, 640.0)] {
        let zoomed = ResolvedAxis::resolve_from_samples(
            &spec,
            AxisOrientation::Horizontal,
            (span_start, span_end),
            &[0.0, 1e-9, 1e-4],
            false,
            0.0,
            &mut warnings,
        );
        for fmt in [
            TickLabelFormat::Decimal,
            TickLabelFormat::PowerOfTenSuperscript,
            TickLabelFormat::ScientificE,
            TickLabelFormat::Antilog,
            TickLabelFormat::EngineeringSi,
        ] {
            let ticks = compute_axis_ticks_with_warnings(
                &zoomed,
                TickComputeConfig { tick_format: fmt, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None },
                &mut warnings,
            );
            let seg0_ticks: Vec<_> = ticks.iter().filter(|t| t.segment_index == 0).collect();
            assert_eq!(seg0_ticks.len(), 1, "format={fmt:?}: expected strictly 1 tick on zero_dose_anchor segment, got {seg0_ticks:?}");
            assert_eq!(seg0_ticks[0].kind, TickKind::Major);
            assert_eq!(seg0_ticks[0].value, 0.0);
            assert_eq!(seg0_ticks[0].label.as_ref().map(|r| r.plain_text()).as_deref(), Some("0"), "format={fmt:?}");
        }
    }
    Ok(())
}

#[test]
fn zero_dose_anchor_xy_compile_curve_stub_and_log_warning() -> TestResult {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AxisSpec, Cell, CurveSamplePoint, DataSheet, FittedCurveOverlay, GraphKind, GraphSheet, NonlinearFitSpec,
        ProjectDocument, RegressionOverlaySpec, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };

    let doses = [0.0_f64, 1e-9, 1e-8, 1e-7, 1e-6, 1e-5, 1e-4];
    let bottom = 5.0_f64;
    let top = 100.0_f64;
    let ec50 = 1e-6_f64;
    let hill = 1.2_f64;
    let eval_4pl = |x: f64| if x == 0.0 { bottom } else { bottom + (top - bottom) / (1.0 + (ec50 / x).powf(hill)) };
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, doses.len())?;
    xy.data_sets[0].title = String::from("Agonist");
    for (r, &x) in doses.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(eval_4pl(x));
    }
    let ds = DataSheet::new(SheetId::new("ds-dose"), "Dose", TableArchetype::Xy(xy))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    // Build a fitted curve overlay that includes x = 0.0 + bridge + log samples across [5e-10, 1e-4].
    let mut curve_pts = vec![CurveSamplePoint { x: 0.0, y: bottom, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }];
    for j in 1..=4 {
        let x = (0.5e-9) * (j as f64) / 5.0;
        curve_pts.push(CurveSamplePoint { x, y: eval_4pl(x), ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None });
    }
    let lo_ln = (0.5e-9_f64).ln();
    let hi_ln = (1e-4_f64).ln();
    for k in 0..160 {
        let frac = (k as f64) / 159.0;
        let x = (lo_ln + frac * (hi_ln - lo_ln)).exp();
        curve_pts.push(CurveSamplePoint { x, y: eval_4pl(x), ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None });
    }
    let mut res = ResultSheet::new(AnalysisSpec::new(
        "res-4pl",
        "ds-dose",
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("agonist_vs_response_4pl"))),
    )?)?;
    res.status = ResultStatus::UpToDate;
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("agonist_vs_response_4pl"),
        converged: true,
        ambiguous: false,
        points: curve_pts,
    });
    doc.add_result_sheet(res)?;

    // Plain Log10 X axis without zero_dose_anchor omits X = 0 with extended `non_positive_on_log_axis` warning.
    let mut g_plain_log = GraphSheet::new_uninitialized_for_data(SheetId::new("g-plain-log"), &ds)?;
    g_plain_log.spec.kind = GraphKind::Xy;
    g_plain_log.spec.x_axis.segments[0].scale = AxisScale::Log10;
    g_plain_log.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-4pl"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    let sc_plain = compile_graph(&g_plain_log, &doc)?;
    let log_warns: Vec<&str> = sc_plain.warnings.iter().filter(|w| w.code == "non_positive_on_log_axis").map(|w| w.message.as_str()).collect();
    assert_eq!(log_warns.len(), 1, "expected 1 non_positive_on_log_axis warning, got {:?}", sc_plain.warnings);
    assert!(
        log_warns[0].contains("X = 0") && log_warns[0].contains("broken zero-dose axis"),
        "expected extended zero-dose guidance in warning, got: {}",
        log_warns[0]
    );
    assert_eq!(sc_plain.plotted_points.len(), doses.len() - 1, "X = 0 omitted on plain Log10 axis");

    // Non-X log axes (e.g. Log10 Y) with zero values must NOT emit the "X = 0 / broken zero-dose axis" suffix.
    let mut y_diag = ScaleDiagnostics::default();
    let log_map = AxisMapping { min: 1.0, max: 100.0, scale: AxisScale::Log10 };
    assert!(log_map.map_value_tracked(0.0, 20.0, 220.0, &mut y_diag).is_none());
    let mut y_warns = Vec::new();
    y_diag.emit_warnings("Y", &mut y_warns);
    assert_eq!(y_warns.len(), 1);
    assert_eq!(y_warns[0].code, "non_positive_on_log_axis");
    assert!(
        !y_warns[0].message.contains("X = 0") && !y_warns[0].message.contains("broken zero-dose axis"),
        "Log-Y warning must not mention X = 0: {}",
        y_warns[0].message
    );
    let mut x_warns = Vec::new();
    y_diag.emit_warnings("X", &mut x_warns);
    assert_eq!(x_warns.len(), 1);
    assert!(x_warns[0].message.contains("X = 0") && x_warns[0].message.contains("broken zero-dose axis"));

    // Broken zero_dose_anchor Log10 X axis plots ALL 7 points (including exact X = 0), emits zero
    // non_positive_on_log_axis warnings, and renders the curve baseline stub strictly on [x(0), break_edge].
    let mut g_broken = g_plain_log.clone();
    g_broken.id = SheetId::new("g-broken-zero");
    g_broken.spec.x_axis = AxisSpec::broken_log10_with_zero("Dose (M)");
    let sc_broken = compile_graph(&g_broken, &doc)?;
    assert!(
        !sc_broken.warnings.iter().any(|w| w.code == "non_positive_on_log_axis"),
        "zero_dose_anchor must not emit non_positive_on_log_axis: {:?}",
        sc_broken.warnings
    );
    assert_eq!(sc_broken.plotted_points.len(), doses.len(), "all 7 points including exact X = 0 must be plotted");

    // Locate x = 0 plotted point and verify no curve-overlay path inside segment 0 extends to x < x0_pt.
    let zero_pt = sc_broken.plotted_points.iter().find(|p| p.source_cell.row == 0).expect("row 0 (X = 0) plotted point");
    let seg0_curve_paths: Vec<_> = sc_broken
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() == 2 => {
                match (path.commands.first(), path.commands.get(1)) {
                    (Some(curvebook_chart::PathCmd::MoveTo(a)), Some(curvebook_chart::PathCmd::LineTo(b)))
                        if (a.y - b.y).abs() < 1e-3
                            && (a.y - zero_pt.center_pt.y).abs() < 1.5
                            && a.x <= zero_pt.center_pt.x + 1.0
                            && b.x > a.x + 1.0 =>
                    {
                        Some((*a, *b))
                    }
                    _ => None,
                }
            }
            _ => None,
        })
        .collect();
    assert!(!seg0_curve_paths.is_empty(), "expected horizontal y(0) curve stub in segment 0");
    for (a, b) in seg0_curve_paths {
        assert!(a.x >= zero_pt.center_pt.x - 1e-3, "curve stub must not extrapolate left into x < 0: start={} vs x(0)={}", a.x, zero_pt.center_pt.x);
        assert!(b.x > a.x, "curve stub must extend cleanly rightward from x(0) toward break edge");
    }
    Ok(())
}
