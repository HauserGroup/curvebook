//! Graph annotations, rendering budgets, fit-summary autoranging, embedded result tables, point brushing, and preflight.

use super::common::{all_points_finite, scene_texts};
use curvebook_chart::fit_summary::{
    DEFAULT_FIGURE_TYPOGRAPHY, FitSummaryPlacement, FitSummarySpec, MIN_USABLE_PLOT_WIDTH_PT, PlacementStrategy, evaluate_fit_summary_placement,
    extract_fit_summary_entries, measure_fit_summary_card,
};
use curvebook_chart::scales::{AxisOrientation, DEFAULT_AUTORANGE_HEADROOM, ResolvedAxis, segment_has_manual_limits, segment_is_auto_range};
use curvebook_chart::{
    ChartScene, CompileOptions, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, SourceCellId, TextAnchor, compile_graph,
    compile_graph_with_options, compile_layout, preflight_check_scene, select_point_override,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AnnotationShapeKind, AxisSegment, AxisSpec, BlandAltmanSpec, Cell, ColorChannelMapping, ColumnDesignHint,
    ColumnTable, CropInsetsPt, CurveSamplePoint, DataSheet, DescriptiveSpec, DiagnosticPlotKind, EmbeddedTableStyle, FittedCurveOverlay,
    GraphAnnotation, GraphKind, GraphSheet, GraphicalDataObject, GroupedTable, JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec,
    MAX_IMAGE_PIXELS, MultipleRowTestsSpec, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, MultivariateGraphEncoding,
    MultivariatePlotMode, NonlinearFitSpec, OneWayAnovaSpec, PointStyleOverride, ProjectDocument, ProjectImageAsset, RectPt as DocRectPt,
    RegressionOverlaySpec, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, RocSpec, SheetId, SizeChannelMapping,
    SizePt, SubcolumnMode, SurvivalAnalysisSpec, TableArchetype, XyTable, content_addressed_asset_id, graph::MAX_GRAPH_ANNOTATIONS,
    result::ErrorCode,
};
use curvebook_fit::{HookContext, execute_analysis};
use curvebook_math::AxisScale;
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_stats::two_group::{run_bland_altman_analysis, run_multiple_row_t_tests_analysis};
use curvebook_text::{RichSpan, RichText, SpanScript, SpanSlope, SpanWeight};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use std::io::Cursor;

fn build_sparse_dose_response_4pl() -> Result<(ProjectDocument, GraphSheet), Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::new("R205Sparse4PL")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8)?;
    xy.data_sets[0].title = String::from("Agonist A");
    let pts: [(f64, f64); 8] = [(-9.0, 10.0), (-8.0, 14.0), (-7.0, 28.0), (-6.0, 58.0), (-5.0, 86.0), (-4.0, 95.0), (-3.0, 99.0), (-2.0, 100.0)];
    for (r, (x, y)) in pts.into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x))?;
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new("xy-4pl", "Dose Response", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(ds.clone())?;

    let nl_spec =
        AnalysisSpec::new("res-4pl", "xy-4pl", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))?;
    let nl_res = execute_analysis(&nl_spec, &ds, &HookContext::default())?;
    assert_eq!(nl_res.status, ResultStatus::UpToDate);
    doc.add_result_sheet(nl_res)?;

    let mut graph = GraphSheet::new_uninitialized_for_data("g-4pl", &ds)?;
    graph.spec.title = String::from("Dose-Response 4PL");
    graph.spec.x_axis.title = String::from("log[Agonist] (M)");
    graph.spec.y_axis.title = String::from("Response (%)");
    graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-4pl"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    doc.add_graph_sheet(graph.clone())?;
    Ok((doc, graph))
}

fn build_dense_four_quadrant_scatter() -> Result<(ProjectDocument, GraphSheet), Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::new("R205DenseScatter")?;
    let n_rows = 16;
    let mut xy = XyTable::new(SubcolumnMode::Single, 4, n_rows)?;
    xy.data_sets[0].title = String::from("Ascending");
    xy.data_sets[1].title = String::from("Descending");
    xy.data_sets[2].title = String::from("Upper Band");
    xy.data_sets[3].title = String::from("Lower Band");
    for r in 0..n_rows {
        let x = (r as f64) * 6.5;
        xy.set_x_cell(r, Cell::number(x))?;
        xy.data_sets[0].cells[r][0] = Cell::number(5.0 + 0.9 * x);
        xy.data_sets[1].cells[r][0] = Cell::number(95.0 - 0.9 * x);
        xy.data_sets[2].cells[r][0] = Cell::number(82.0 + ((r % 3) as f64) * 6.0);
        xy.data_sets[3].cells[r][0] = Cell::number(6.0 + ((r % 3) as f64) * 6.0);
    }
    let ds = DataSheet::new("xy-dense", "Dense Multi-Series", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(ds.clone())?;

    let spec = AnalysisSpec::new("res-dense", "xy-dense", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line"))))?;
    let mut res = ResultSheet::new(spec)?;
    res.status = ResultStatus::UpToDate;
    for s in 0..2 {
        let slope = if s == 0 { 0.9 } else { -0.9 };
        let intercept = if s == 0 { 5.0 } else { 95.0 };
        res.scalars.push(ResultScalarEntry { key: String::from("R2"), data_set_index: Some(s), value: 0.994, units: None });
        res.scalars.push(ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(s), value: slope, units: None });
        let pts: Vec<CurveSamplePoint> = (0..=20)
            .map(|i| {
                let x = (i as f64) * 5.0;
                CurveSamplePoint { x, y: intercept + slope * x, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }
            })
            .collect();
        res.fitted_curves.push(FittedCurveOverlay {
            data_set_index: s,
            equation_id: String::from("straight_line"),
            converged: true,
            ambiguous: false,
            points: pts,
        });
    }
    doc.add_result_sheet(res)?;

    let mut graph = GraphSheet::new_uninitialized_for_data("g-dense", &ds)?;
    graph.spec.title = String::from("Dense Multi-Series");
    graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-dense"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    graph.spec.series[1].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-dense"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    doc.add_graph_sheet(graph.clone())?;
    Ok((doc, graph))
}

fn find_fit_summary_card_rect(scene: &ChartScene) -> Option<RectPt> {
    scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Path { path, fill: Some(fill), stroke: Some(_), clip: None }
            if fill.color == curvebook_palette::Rgba8::rgba(255, 255, 255, 245) =>
        {
            let mut min_x = f64::INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for cmd in &path.commands {
                if let PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) = *cmd {
                    min_x = min_x.min(pt.x);
                    min_y = min_y.min(pt.y);
                    max_x = max_x.max(pt.x);
                    max_y = max_y.max(pt.y);
                }
            }
            (min_x.is_finite() && min_y.is_finite()).then(|| RectPt::new(min_x, min_y, max_x - min_x, max_y - min_y))
        }
        _ => None,
    })
}

#[test]
fn prototype_evaluation_adjacent_vs_auto_inset_sparse_and_dense_plots() -> TestResult {
    // 1. Sparse 4PL dose-response curve (`360 x 260 pt`).
    let (sparse_doc, mut sparse_graph) = build_sparse_dose_response_4pl()?;
    sparse_graph.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    let adj_opts = CompileOptions { fit_summary: FitSummarySpec { enabled: true, ..FitSummarySpec::default() } };
    let sparse_scene = compile_graph_with_options(&sparse_graph, &sparse_doc, &adj_opts)?;
    let sparse_entries = extract_fit_summary_entries(&sparse_graph, &sparse_doc, 3);
    assert_eq!(sparse_entries.len(), 1);
    assert!(!sparse_entries[0].metrics.is_empty(), "expected extracted 4PL metrics");

    let card_rect = find_fit_summary_card_rect(&sparse_scene).ok_or("expected fit-summary card on sparse 4PL scene")?;
    assert!(
        card_rect.x > sparse_scene.plot_rect_pt.right(),
        "adjacent fit summary must sit outside plot_rect_pt: card_x={:.1}, plot_right={:.1}",
        card_rect.x,
        sparse_scene.plot_rect_pt.right()
    );
    assert!(card_rect.right() <= sparse_scene.width_pt + 0.5, "adjacent fit summary overflowed canvas right edge");
    assert!(sparse_scene.plot_rect_pt.width >= MIN_USABLE_PLOT_WIDTH_PT, "plot width must remain usable");
    assert!(preflight_check_scene(&sparse_scene).is_empty(), "sparse fit-summary scene must pass preflight cleanly");

    // Verify evaluation report directly on sparse plot: adjacent has 0 occlusions & is chosen.
    let sparse_eval =
        evaluate_fit_summary_placement(&sparse_scene, &sparse_entries, &[], None, 0.0, &adj_opts.fit_summary).ok_or("expected sparse evaluation")?;
    assert_eq!(sparse_eval.adjacent.occluded_points, 0);
    assert_eq!(sparse_eval.adjacent.occluded_curve_samples, 0);
    assert_eq!(sparse_eval.chosen.strategy, PlacementStrategy::AdjacentRight);
    assert!(sparse_eval.chosen.font_size_pt >= DEFAULT_FIGURE_TYPOGRAPHY.fit_summary_min_pt);

    // 2. Dense 4-quadrant scatter plot (`360 x 260 pt`).
    let (dense_doc, mut dense_graph) = build_dense_four_quadrant_scatter()?;
    dense_graph.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    let dense_scene = compile_graph_with_options(&dense_graph, &dense_doc, &adj_opts)?;
    let dense_entries = extract_fit_summary_entries(&dense_graph, &dense_doc, 2);
    assert_eq!(dense_entries.len(), 2);

    let dense_eval =
        evaluate_fit_summary_placement(&dense_scene, &dense_entries, &[], None, 0.0, &adj_opts.fit_summary).ok_or("expected dense evaluation")?;
    assert_eq!(dense_eval.adjacent.occluded_points, 0, "adjacent placement must have zero point occlusions on dense scatter");
    assert!(
        dense_eval.inset_candidates.iter().all(|c| c.occluded_points > 0),
        "all 4 inside-plot corners should occlude points on dense 4-quadrant scatter: {:?}",
        dense_eval.inset_candidates
    );
    assert!(dense_eval.best_inset.occluded_points > 0);
    assert_eq!(dense_eval.chosen.strategy, PlacementStrategy::AdjacentRight);

    // 3. Small / narrow viewport (`220 x 160 pt`): adjacent cannot retain MIN_USABLE_PLOT_WIDTH_PT
    //    without clipping; AdjacentPreferred gracefully falls back to AutoInset on sparse plot.
    let mut narrow_graph = sparse_graph;
    narrow_graph.spec.canvas_size_pt = SizePt::new(220.0, 160.0);
    narrow_graph.spec.legend.visible = false;
    let narrow_scene = compile_graph_with_options(&narrow_graph, &sparse_doc, &adj_opts)?;
    assert!(narrow_scene.plot_rect_pt.width >= MIN_USABLE_PLOT_WIDTH_PT, "narrow viewport must not crush plot width");
    let narrow_eval =
        evaluate_fit_summary_placement(&narrow_scene, &sparse_entries, &[], None, 0.0, &adj_opts.fit_summary).ok_or("expected narrow evaluation")?;
    assert!(!narrow_eval.adjacent.readable, "adjacent should report unreadable on 220 pt narrow canvas");
    assert_eq!(narrow_eval.chosen.strategy, PlacementStrategy::AutoInset, "narrow sparse plot should fall back to auto_inset");
    Ok(())
}

#[test]
fn backward_compatibility_saved_figures_and_decoupled_typography() -> TestResult {
    let (doc, graph) = build_sparse_dose_response_4pl()?;
    let legacy_scene = compile_graph(&graph, &doc)?;
    let default_opt_scene = compile_graph_with_options(&graph, &doc, &CompileOptions::default())?;
    assert_eq!(legacy_scene, default_opt_scene, "default CompileOptions must be bit-identical to compile_graph");
    assert!(find_fit_summary_card_rect(&legacy_scene).is_none(), "saved figures must not inject an unsolicited fit-summary card unless opted in");

    // Decoupled figure typography remains independent of UI chrome (13 pt / 11.5 pt) and >= 5 pt preflight floor.
    let typo = DEFAULT_FIGURE_TYPOGRAPHY;
    assert!((typo.title_pt - 12.0).abs() < 1e-12);
    assert!((typo.axis_title_pt - 10.0).abs() < 1e-12);
    assert!((typo.tick_label_pt - 8.5).abs() < 1e-12);
    assert!((typo.legend_pt - 8.5).abs() < 1e-12);
    assert!(typo.fit_summary_pt >= typo.fit_summary_min_pt);
    assert!(typo.fit_summary_min_pt > typo.preflight_floor_pt);

    let (w, h) = measure_fit_summary_card(&extract_fit_summary_entries(&graph, &doc, 3), typo.fit_summary_pt);
    assert!(w > 20.0 && h > 15.0);
    Ok(())
}

#[test]
fn manual_axis_limits_auto_range_false_are_never_overridden_by_headroom() {
    struct ManualLimitCase {
        scale: AxisScale,
        min: Option<f64>,
        max: Option<f64>,
        samples: &'static [f64],
    }

    let cases = [
        ManualLimitCase { scale: AxisScale::Linear, min: Some(0.0), max: Some(100.0), samples: &[12.0, 50.0, 99.0] },
        ManualLimitCase { scale: AxisScale::Linear, min: Some(-50.0), max: Some(-5.0), samples: &[-40.0, -10.0] },
        ManualLimitCase { scale: AxisScale::Linear, min: Some(100.0), max: Some(0.0), samples: &[10.0, 90.0] },
        ManualLimitCase { scale: AxisScale::Log10, min: Some(0.1), max: Some(100.0), samples: &[1.0, 10.0, 95.0] },
        ManualLimitCase { scale: AxisScale::Log2, min: Some(1.0), max: Some(64.0), samples: &[2.0, 32.0] },
        ManualLimitCase { scale: AxisScale::Ln, min: Some(0.5), max: Some(50.0), samples: &[1.0, 20.0] },
    ];
    for case in &cases {
        let mut spec = AxisSpec::linear("Y");
        spec.segments = vec![AxisSegment { min: case.min, max: case.max, scale: case.scale, ..AxisSegment::default() }];
        assert!(segment_has_manual_limits(&spec.segments[0]));
        assert!(!segment_is_auto_range(&spec.segments[0]));

        let mut warnings = Vec::new();
        let resolved = ResolvedAxis::resolve_from_samples(&spec, AxisOrientation::Vertical, (200.0, 20.0), case.samples, true, 0.25, &mut warnings);
        assert_eq!(resolved.segments.len(), 1);
        let seg = &resolved.segments[0];
        if let Some(lo) = case.min {
            assert_eq!(seg.domain_min.to_bits(), lo.to_bits(), "manual min overridden for {:?}", case.scale);
        }
        if let Some(hi) = case.max {
            assert_eq!(seg.domain_max.to_bits(), hi.to_bits(), "manual max overridden for {:?}", case.scale);
        }
    }

    // Partial manual limits: explicit max stays exact while auto min adapts; explicit min stays exact while auto max adds headroom.
    let mut partial_max = AxisSpec::linear("Y");
    partial_max.segments[0].max = Some(100.0);
    let mut w = Vec::new();
    let res_pmax = ResolvedAxis::resolve_from_samples(&partial_max, AxisOrientation::Vertical, (200.0, 20.0), &[10.0, 98.0], false, 0.20, &mut w);
    assert_eq!(res_pmax.segments[0].domain_max.to_bits(), 100.0_f64.to_bits());
    assert!(res_pmax.segments[0].domain_min <= 10.0);

    let mut partial_min = AxisSpec::linear("Y");
    partial_min.segments[0].min = Some(5.0);
    let res_pmin = ResolvedAxis::resolve_from_samples(&partial_min, AxisOrientation::Vertical, (200.0, 20.0), &[10.0, 98.0], false, 0.20, &mut w);
    assert_eq!(res_pmin.segments[0].domain_min.to_bits(), 5.0_f64.to_bits());
    assert!(res_pmin.segments[0].domain_max > 98.0);
}

#[test]
fn autoranging_edge_cases_zero_range_negative_log_nan_inf() {
    let auto_spec = |scale: AxisScale| {
        let mut s = AxisSpec::linear("Y");
        s.segments[0].scale = scale;
        assert!(segment_is_auto_range(&s.segments[0]));
        s
    };

    // 1. Strictly negative linear data `[-100.0, -10.0]` must NOT overshoot above 0.0 due to top headroom.
    const {
        assert!(DEFAULT_AUTORANGE_HEADROOM.clamp_negative_max_at_zero);
    }
    let mut w = Vec::new();
    let neg = ResolvedAxis::resolve_from_samples(
        &auto_spec(AxisScale::Linear),
        AxisOrientation::Vertical,
        (200.0, 20.0),
        &[-100.0, -50.0, -10.0],
        false,
        0.05,
        &mut w,
    );
    assert!(neg.segments[0].domain_min <= -100.0);
    assert!(
        neg.segments[0].domain_max <= 0.0 && neg.segments[0].domain_max >= -10.0,
        "all-negative linear data overshot past zero: [{}, {}]",
        neg.segments[0].domain_min,
        neg.segments[0].domain_max
    );

    // 2. Zero-range constant data (positive, zero, negative).
    for constant in [50.0, 0.0, -25.0] {
        let res = ResolvedAxis::resolve_from_samples(
            &auto_spec(AxisScale::Linear),
            AxisOrientation::Vertical,
            (200.0, 20.0),
            &[constant, constant, constant],
            false,
            0.05,
            &mut w,
        );
        let seg = &res.segments[0];
        assert!(seg.domain_min.is_finite() && seg.domain_max.is_finite() && seg.domain_min < constant && seg.domain_max > constant);
    }

    // 3. NaN / ±Inf in samples and non-finite / negative top_headroom_frac never produce NaN/Inf domains.
    for bad_headroom in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.5] {
        let res = ResolvedAxis::resolve_from_samples(
            &auto_spec(AxisScale::Linear),
            AxisOrientation::Vertical,
            (200.0, 20.0),
            &[f64::NAN, 10.0, f64::INFINITY, 80.0, f64::NEG_INFINITY],
            false,
            bad_headroom,
            &mut w,
        );
        let seg = &res.segments[0];
        assert!(seg.domain_min.is_finite() && seg.domain_max.is_finite());
        assert!(seg.domain_min <= 10.0 && seg.domain_max >= 80.0);
    }

    // 4. Log10 axis with non-positive values filtered cleanly & finite positive bounds preserved.
    let log_res = ResolvedAxis::resolve_from_samples(
        &auto_spec(AxisScale::Log10),
        AxisOrientation::Vertical,
        (200.0, 20.0),
        &[-5.0, 0.0, f64::NAN, 1.0, 100.0, f64::INFINITY],
        false,
        0.05,
        &mut w,
    );
    let lseg = &log_res.segments[0];
    assert!(lseg.domain_min > 0.0 && lseg.domain_min <= 1.0);
    assert!(lseg.domain_max.is_finite() && lseg.domain_max >= 100.0);
}

#[test]
fn fit_summary_compilation_is_bit_exact_deterministic() -> TestResult {
    let (doc, graph) = build_sparse_dose_response_4pl()?;
    for placement in [
        FitSummaryPlacement::AdjacentPreferred,
        FitSummaryPlacement::AdjacentRight,
        FitSummaryPlacement::AutoInset,
        FitSummaryPlacement::Explicit(PointPt::new(80.0, 40.0)),
    ] {
        let opts = CompileOptions { fit_summary: FitSummarySpec { enabled: true, placement, ..FitSummarySpec::default() } };
        let s1 = compile_graph_with_options(&graph, &doc, &opts)?;
        let s2 = compile_graph_with_options(&graph, &doc, &opts)?;
        assert_eq!(s1, s2, "fit-summary scene must be bit-exact deterministic for {placement:?}");
    }
    Ok(())
}

pub(crate) type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn encode_solid_png_rgba_asset(width: u32, height: u32, luma: u8) -> TestResult<ProjectImageAsset> {
    let gray = GrayImage::from_pixel(width, height, Luma([luma]));
    let mut bytes = Vec::new();
    DynamicImage::ImageLuma8(gray).write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)?;
    let asset_id = content_addressed_asset_id(&bytes);
    Ok(ProjectImageAsset { asset_id, media_type: curvebook_doc::ImageMimeKind::Png, pixel_size: (width, height), bytes })
}

pub(crate) fn simple_xy_doc() -> TestResult<(ProjectDocument, DataSheet, GraphSheet)> {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4)?;
    for (r, (x, y)) in [(1.0, 2.0), (2.0, 4.0), (4.0, 8.0), (8.0, 16.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("xy-1"), "Calibration", TableArchetype::Xy(xy))?;
    let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1"), &ds)?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_graph_sheet(gs.clone())?;
    Ok((doc, ds, gs))
}

#[test]
fn fa_x1_03_max_graph_annotations_enforced_in_validate() -> TestResult {
    let (_doc, _ds, mut gs) = simple_xy_doc()?;
    let shape = GraphAnnotation::Shape {
        kind: AnnotationShapeKind::Rectangle,
        bounds_pt: DocRectPt::new(10.0, 10.0, 20.0, 20.0),
        stroke_color: Rgba8::BLACK,
        stroke_width_pt: 1.0,
        dash: LineDashStyle::Solid,
        fill_color: None,
    };
    gs.spec.annotations = vec![shape.clone(); MAX_GRAPH_ANNOTATIONS];
    assert!(gs.spec.validate().is_ok());

    gs.spec.annotations.push(shape);
    assert!(gs.spec.validate().is_err(), "exceeding MAX_GRAPH_ANNOTATIONS must fail validate()");
    Ok(())
}

#[test]
fn fa_x1_03_graph_and_layout_enforce_pixel_budget_across_clones() -> TestResult {
    let (mut doc, _ds, mut gs) = simple_xy_doc()?;
    let asset = encode_solid_png_rgba_asset(4096, 4096, 96)?;
    let asset_id = asset.asset_id.clone();
    doc.upsert_image_asset(asset)?;

    // 5 identical 4096x4096 references inside one GraphSheet -> 4 fit MAX_IMAGE_PIXELS, 5th hits budget.
    for i in 0..5 {
        gs.spec.annotations.push(GraphAnnotation::EmbeddedImage {
            asset_id: asset_id.clone(),
            bounds_pt: DocRectPt::new(20.0 + (i as f64) * 30.0, 20.0, 24.0, 24.0),
            rotation_deg: 0.0,
            lock_aspect_ratio: true,
            crop: CropInsetsPt::default(),
            border: None,
        });
    }
    let scene = compile_graph(&gs, &doc)?;
    assert!(
        scene.warnings.iter().any(|w| w.code == "embedded_image_budget_exceeded"),
        "expected embedded_image_budget_exceeded warning, got {:?}",
        scene.warnings
    );
    let rasters: Vec<_> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::RasterImage(img) => Some(img),
            _ => None,
        })
        .collect();
    assert_eq!(rasters.len(), 4, "expected 4 materialized 4096x4096 rasters");
    let total_pixels: u64 = rasters.iter().map(|r| u64::from(r.pixel_size.0) * u64::from(r.pixel_size.1)).sum();
    assert!(total_pixels <= MAX_IMAGE_PIXELS);
    let total_rgba: usize = rasters.iter().map(|r| r.rgba.len()).sum();
    assert!(total_rgba <= (MAX_IMAGE_PIXELS as usize) * 4);

    // Panel cloning amplification guard in compile_layout:
    // Each graph has 1 4096x4096 image; 5 LiveGraph panels would materialize 5 * 16M > MAX_IMAGE_PIXELS.
    gs.spec.annotations.truncate(1);
    if let Some(slot) = doc.graph_sheet_mut(&gs.id) {
        *slot = gs.clone();
    }

    let mut layout = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    for idx in 0..5 {
        layout.items.push(LayoutItem::LiveGraph {
            id: format!("panel-{idx}"),
            graph_sheet_id: gs.id.clone(),
            bounds_pt: DocRectPt::new(10.0 + (idx as f64) * 80.0, 10.0, 75.0, 75.0),
            scale_percent: 100.0,
            badge_override: None,
        });
    }
    let layout_sheet = LayoutSheet::new(SheetId::new("lay-1"), "Budget Layout", layout)?;
    let layout_scene = compile_layout(&layout_sheet, &doc)?;
    assert!(
        layout_scene.warnings.iter().any(|w| w.code == "embedded_image_budget_exceeded"),
        "expected embedded_image_budget_exceeded on multi-panel layout, got {:?}",
        layout_scene.warnings
    );
    let layout_rasters: Vec<_> = layout_scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::RasterImage(img) => Some(img),
            _ => None,
        })
        .collect();
    assert_eq!(layout_rasters.len(), 4, "panel clones must cap total layout rasters at 4");
    let layout_rgba_bytes: usize = layout_rasters.iter().map(|r| r.rgba.len()).sum();
    assert!(layout_rgba_bytes <= 256 * 1024 * 1024);

    // Multiple LayoutItem::EmbeddedImage items must likewise enforce MAX_IMAGE_PIXELS.
    let mut img_layout = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    for idx in 0..5 {
        img_layout.items.push(LayoutItem::EmbeddedImage {
            id: format!("img-{idx}"),
            asset_id: asset_id.clone(),
            bounds_pt: DocRectPt::new(10.0 + (idx as f64) * 80.0, 10.0, 60.0, 60.0),
            rotation_deg: 0.0,
            lock_aspect_ratio: true,
            crop: CropInsetsPt::default(),
            border: None,
            badge_override: None,
        });
    }
    let img_layout_sheet = LayoutSheet::new(SheetId::new("lay-img"), "Image Layout", img_layout)?;
    let img_layout_scene = compile_layout(&img_layout_sheet, &doc)?;
    assert!(img_layout_scene.warnings.iter().any(|w| w.code == "embedded_image_budget_exceeded"));
    assert_eq!(img_layout_scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::RasterImage(_))).count(), 4);
    Ok(())
}

#[test]
fn fa_sec09_12_budgets_finite_guards_rounded_rect_and_curve_segments() -> TestResult {
    let (mut doc, ds, mut gs) = simple_xy_doc()?;

    // 1. Huge 10,000-row result tab inside a small 120x45pt EmbeddedResultTable box must succeed
    // (only visible fitted rows count toward cell budget, not raw tab height).
    let mut big_res =
        ResultSheet::new(AnalysisSpec::new(SheetId::new("res-big"), ds.id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    big_res.status = ResultStatus::UpToDate;
    big_res.tabs.push(ResultTab {
        id: String::from("main"),
        title: String::from("Main"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("A"), String::from("B"), String::from("C"), String::from("D")],
        row_labels: (0..10_000).map(|i| format!("R{i}")).collect(),
        rows: vec![
            vec![
                ResultCell::Number { value: 1.0, prefix: None, units: None },
                ResultCell::Number { value: 2.0, prefix: None, units: None },
                ResultCell::Number { value: 3.0, prefix: None, units: None },
                ResultCell::Number { value: 4.0, prefix: None, units: None },
            ];
            10_000
        ],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(big_res)?;

    let mut fit_res = ResultSheet::new(AnalysisSpec::new(
        SheetId::new("res-fit"),
        ds.id.clone(),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear"))),
    )?)?;
    fit_res.status = ResultStatus::UpToDate;
    fit_res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: (0..=20)
            .map(|i| {
                let x = 1.0 + (i as f64) * 0.35;
                CurveSamplePoint { x, y: 2.0 * x, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }
            })
            .collect(),
    });
    doc.add_result_sheet(fit_res)?;

    gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-fit"),
        sample_segments: 900,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    gs.spec.legend.position_pt = Some((f64::INFINITY, 20.0));
    gs.spec.annotations = vec![
        GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("res-big"),
            tab_id: None,
            bounds_pt: DocRectPt::new(260.0, 20.0, 120.0, 45.0),
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        },
        GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("missing-res"),
            tab_id: None,
            bounds_pt: DocRectPt::new(260.0, 80.0, 90.0, 40.0),
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        },
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::RoundedRectangle,
            bounds_pt: DocRectPt::new(40.0, 40.0, 50.0, 30.0),
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: 1.0,
            dash: LineDashStyle::Solid,
            fill_color: None,
        },
        GraphAnnotation::LineOrArrow {
            start_pt: (f64::NAN, 15.0),
            end_pt: (50.0, 50.0),
            arrowhead: true,
            dash: LineDashStyle::Solid,
            color: Rgba8::BLACK,
            width_pt: None,
        },
    ];

    let scene = compile_graph(&gs, &doc)?;
    assert!(all_points_finite(&scene), "non-finite coords leaked into scene");
    assert!(scene.warnings.iter().any(|w| w.code == "non_finite_annotation"));
    assert!(scene.warnings.iter().any(|w| w.code == "non_finite_legend_position"));

    let is_quad =
        |p: &ScenePrimitive| matches!(p, ScenePrimitive::Path { path, .. } if path.commands.iter().any(|c| matches!(c, PathCmd::QuadTo { .. })));
    assert!(scene.primitives.iter().any(is_quad), "RoundedRectangle annotation should emit QuadTo rounded corners");

    let is_ph = |p: &ScenePrimitive| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } if path.commands.len() == 5 && matches!(path.commands.first(), Some(PathCmd::MoveTo(pt)) if (pt.x - 260.0).abs() < 1e-6 && (pt.y - 80.0).abs() < 1e-6));
    assert!(scene.primitives.iter().any(is_ph), "missing embedded table should draw placeholder rect at bounds_pt");

    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) } if (st.width_pt - 1.75).abs() < 1e-6 && (2..900).contains(&path.commands.len()))), "modern sample_segments=900 overlay should compress");
    gs.spec.figure_style.profile = curvebook_doc::FigureStyleProfile::LegacyV1;
    assert!(
        compile_graph(&gs, &doc)?
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() == 900)),
        "legacy_v1 should emit 900-vertex polyline"
    );

    // Cumulative table cell budget across multiple large tables returns ChartError::ResourceLimit cleanly without OOM.
    let mut gs_many = GraphSheet::new_uninitialized_for_data(SheetId::new("g-many"), &ds)?;
    for idx in 0..12 {
        gs_many.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("res-big"),
            tab_id: None,
            bounds_pt: DocRectPt::new(10.0 + (idx as f64) * 5.0, 10.0, 400.0, 200_000.0),
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        });
    }
    let res_many = compile_graph(&gs_many, &doc);
    assert!(
        matches!(res_many, Err(curvebook_chart::ChartError::ResourceLimit { .. })),
        "cumulative table budget over MAX_LAYOUT_PRIMITIVES must return ResourceLimit, got {res_many:?}"
    );
    Ok(())
}

#[test]
fn fa_sec09_06_failed_results_and_strict_template_hooks() -> TestResult {
    let (mut doc, ds, mut gs) = simple_xy_doc()?;

    // 1. Failed result sheet blocked from XY regression overlay, EmbeddedResultTable, and scalar hooks.
    let mut failed_fit = ResultSheet::new(AnalysisSpec::new(
        SheetId::new("res-fail"),
        ds.id.clone(),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear"))),
    )?)?;
    failed_fit.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("convergence failed") };
    failed_fit.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: false,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 1.0, y: 2.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 8.0, y: 16.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    failed_fit.scalars.push(ResultScalarEntry { key: String::from("IC50"), data_set_index: Some(0), value: 99.0, units: None });
    failed_fit.tabs.push(ResultTab {
        id: String::from("main"),
        title: String::from("Main"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Val")],
        row_labels: vec![String::from("Stale")],
        rows: vec![vec![ResultCell::Text(String::from("STALE_VALUE"))]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(failed_fit)?;

    // 2. UpToDate result with scalar ONLY on dataset 1 must NOT match dataset 0 hook {{result:res-ds1:0:IC50}}.
    let mut res_ds1 =
        ResultSheet::new(AnalysisSpec::new(SheetId::new("res-ds1"), ds.id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    res_ds1.status = ResultStatus::UpToDate;
    res_ds1.scalars.push(ResultScalarEntry { key: String::from("IC50"), data_set_index: Some(1), value: 42.0, units: None });
    doc.add_result_sheet(res_ds1)?;

    // 3. Dirty result with matching dataset 0 scalar must NOT resolve.
    let mut res_dirty =
        ResultSheet::new(AnalysisSpec::new(SheetId::new("res-dirty"), ds.id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    res_dirty.status = ResultStatus::Dirty;
    res_dirty.scalars.push(ResultScalarEntry { key: String::from("IC50"), data_set_index: Some(0), value: 77.0, units: None });
    doc.add_result_sheet(res_dirty)?;

    gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-fail"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    gs.spec.title = String::from("{{result:res-dirty:0:IC50}} | {{result:res-ds1:0:IC50}}");
    gs.spec.annotations = vec![GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-fail"),
        tab_id: None,
        bounds_pt: DocRectPt::new(220.0, 20.0, 100.0, 50.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    }];

    let scene = compile_graph(&gs, &doc)?;
    assert!(scene.warnings.iter().any(|w| w.code == "failed_regression_result"));
    assert!(scene.warnings.iter().any(|w| w.code == "failed_embedded_result_table"));
    let texts = scene_texts(&scene);
    assert!(!texts.iter().any(|t| t.contains("STALE_VALUE")), "failed table data leaked into scene: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("77") || t.contains("42")), "dirty or wrong-dataset scalar resolved: {texts:?}");
    assert!(texts.iter().any(|t| t.contains("{{result:res-dirty:0:IC50}}")));
    assert!(texts.iter().any(|t| t.contains("{{result:res-ds1:0:IC50}}")));

    // 4. Failed survival result as primary source emits failed_result_sheet and plots zero curves.
    let mut failed_km = ResultSheet::new(AnalysisSpec::new(
        SheetId::new("km-fail"),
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
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    )?)?;
    failed_km.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("failed km") };
    failed_km.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("km"),
        converged: false,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 0.0, y: 1.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 10.0, y: 0.5, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    doc.add_result_sheet(failed_km)?;
    let mut g_km = GraphSheet::new_uninitialized_for_data(SheetId::new("g-km-fail"), &ds)?;
    g_km.spec.kind = GraphKind::Survival;
    g_km.spec.primary_source_sheet_id = SheetId::new("km-fail");
    let km_scene = compile_graph(&g_km, &doc)?;
    assert!(km_scene.warnings.iter().any(|w| w.code == "failed_result_sheet"));

    // 5. Failed diagnostic results (Volcano, ROC, BlandAltman) emit failed_result_sheet and no plotted points.
    for (rid, dkind, akind) in [
        ("res-volc-fail", DiagnosticPlotKind::Volcano, AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())),
        ("res-roc-fail", DiagnosticPlotKind::RocCurve, AnalysisKind::RocCurve(RocSpec::default())),
        ("res-ba-fail", DiagnosticPlotKind::BlandAltman, AnalysisKind::BlandAltman(BlandAltmanSpec::default())),
    ] {
        let mut r = ResultSheet::new(AnalysisSpec::new(SheetId::new(rid), ds.id.clone(), akind)?)?;
        r.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("failed diag") };
        doc.add_result_sheet(r)?;
        let mut g = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{rid}")), &ds)?;
        g.spec.kind = GraphKind::Diagnostic(dkind);
        g.spec.primary_source_sheet_id = SheetId::new(rid);
        let d_scene = compile_graph(&g, &doc)?;
        assert!(
            d_scene.warnings.iter().any(|w| w.code == "failed_result_sheet"),
            "missing failed_result_sheet warning for {dkind:?}: {:?}",
            d_scene.warnings
        );
    }
    Ok(())
}

pub(crate) fn filled_marker_centers(scene: &ChartScene) -> Vec<PointPt> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } => {
                let mut xs = Vec::new();
                let mut ys = Vec::new();
                for cmd in &path.commands {
                    match *cmd {
                        PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => {
                            xs.push(pt.x);
                            ys.push(pt.y);
                        }
                        PathCmd::CubicTo { c1, c2, to } => {
                            xs.extend([c1.x, c2.x, to.x]);
                            ys.extend([c1.y, c2.y, to.y]);
                        }
                        PathCmd::QuadTo { control, to } => {
                            xs.extend([control.x, to.x]);
                            ys.extend([control.y, to.y]);
                        }
                        PathCmd::Close => {}
                    }
                }
                if xs.is_empty() {
                    return None;
                }
                let x_mid = 0.5 * (xs.iter().copied().fold(f64::INFINITY, f64::min) + xs.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                let y_mid = 0.5 * (ys.iter().copied().fold(f64::INFINITY, f64::min) + ys.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                Some(PointPt::new(x_mid, y_mid))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn r2_s08_03_bubble_and_diagnostic_plots_honor_point_overrides_brushing_and_subcol_helper() -> TestResult {
    // 1. Bubble Scatter (`y_column = 2`): PointStyleOverride must match `series_index = 2`, NOT `0`.
    let mut mv = MultipleVariablesTable::new(4, 4)?;
    for (r, (x, unused, y, sz)) in
        [(1.0, 99.0, 10.0, 5.0), (2.0, 88.0, 20.0, 8.0), (3.0, 77.0, 30.0, 12.0), (4.0, 66.0, 40.0, 15.0)].into_iter().enumerate()
    {
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(unused);
        mv.variables[2].cells[r] = Cell::number(y);
        mv.variables[3].cells[r] = Cell::number(sz);
    }
    let ds_mv = DataSheet::new(SheetId::new("mv-bubble"), "Bubble", TableArchetype::MultipleVariables(mv))?;
    let mut doc_bubble = ProjectDocument::default();
    doc_bubble.add_data_sheet(ds_mv.clone())?;
    let mut g_bubble = GraphSheet::new_uninitialized_for_data(SheetId::new("g-bubble"), &ds_mv)?;
    g_bubble.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 2,
        color: ColorChannelMapping::Constant(Rgba8::rgb(40, 120, 200)),
        size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 3.0, max_radius_pt: 8.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    // Series 0 override must NOT affect y_column=2; Series 2 row 1 override MUST hide row 1.
    g_bubble.spec.point_overrides = vec![
        PointStyleOverride { series_index: 0, point_index: 0, hidden: true, ..Default::default() },
        PointStyleOverride { series_index: 2, point_index: 1, hidden: true, ..Default::default() },
    ];
    let sc_bubble = compile_graph(&g_bubble, &doc_bubble)?;
    assert_eq!(sc_bubble.plotted_points.len(), 3, "expected 3 visible bubbles after hiding (col=2, row=1)");
    assert!(sc_bubble.plotted_points.iter().all(|p| p.source_cell.col == 2));
    assert!(!sc_bubble.plotted_points.iter().any(|p| p.source_cell.row == 1));
    assert!(sc_bubble.plotted_points.iter().any(|p| p.source_cell.row == 0));

    // 2. Normal Q-Q Plot: sorting + blank row `1` in dataset `1` must preserve true `(col=1, row)` provenance.
    let mut qq_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?;
    qq_col.data_sets[0].title = String::from("Ctrl");
    qq_col.data_sets[1].title = String::from("Treated");
    for (r, v) in [(0, Some(40.0)), (1, None), (2, Some(10.0)), (3, Some(20.0))] {
        qq_col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        if let Some(val) = v {
            qq_col.data_sets[1].cells[r][0] = Cell::number(val);
        }
    }
    let ds_qq = DataSheet::new(SheetId::new("qq-col"), "QQ", TableArchetype::Column(qq_col))?;
    let mut doc_qq = ProjectDocument::default();
    doc_qq.add_data_sheet(ds_qq.clone())?;
    let mut g_qq = GraphSheet::new_uninitialized_for_data(SheetId::new("g-qq"), &ds_qq)?;
    g_qq.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
    g_qq.spec.series = vec![g_qq.spec.series[1].clone()];
    let sc_qq_all = compile_graph(&g_qq, &doc_qq)?;
    assert_eq!(sc_qq_all.plotted_points.len(), 3);
    // Smallest Y (10.0) came from row 2 -> highest pixel Y on screen!
    let lowest_y_pt = sc_qq_all.plotted_points.iter().max_by(|a, b| a.center_pt.y.total_cmp(&b.center_pt.y)).ok_or("missing qq min point")?;
    assert_eq!(lowest_y_pt.source_cell, SourceCellId { sheet_id: SheetId::new("qq-col"), row: 2, col: 1, subcol: 0 });
    assert_eq!(
        sc_qq_all.hit_test_point(lowest_y_pt.center_pt, 2.0).map(|m| &m.source_cell),
        Some(&lowest_y_pt.source_cell),
        "Normal Q-Q hit_test_point must resolve brushed cell"
    );

    // Hiding (spec.series[0] backed by data_set=1, row=2) hides ONLY the y=10.0 point (`lowest_y_pt`), NOT row=0 or rank=2!
    let mut g_qq_hide = g_qq;
    g_qq_hide.spec.point_overrides.push(PointStyleOverride { series_index: 0, point_index: 2, hidden: true, ..Default::default() });
    let sc_qq_hide = compile_graph(&g_qq_hide, &doc_qq)?;
    assert_eq!(sc_qq_hide.plotted_points.len(), 2);
    assert!(!sc_qq_hide.plotted_points.iter().any(|p| p.source_cell.row == 2));

    // 3. ResidualPlot with blank row `1` keeps true uncompacted row `2` and populates `plotted_points`.
    let mut xy_res = XyTable::new(SubcolumnMode::Single, 1, 4)?;
    for (r, opt) in [(0, Some((1.0, 2.0))), (1, None), (2, Some((3.0, 8.0))), (3, Some((4.0, 9.0)))] {
        if let Some((x, y)) = opt {
            xy_res.set_x_cell(r, Cell::number(x))?;
            xy_res.data_sets[0].cells[r][0] = Cell::number(y);
        }
    }
    let ds_res = DataSheet::new(SheetId::new("xy-res"), "Res", TableArchetype::Xy(xy_res))?;
    let mut doc_res = ProjectDocument::default();
    doc_res.add_data_sheet(ds_res.clone())?;
    let mut g_res = GraphSheet::new_uninitialized_for_data(SheetId::new("g-res"), &ds_res)?;
    g_res.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot);
    g_res.spec.point_overrides.push(PointStyleOverride { series_index: 0, point_index: 2, hidden: true, ..Default::default() });
    let sc_res = compile_graph(&g_res, &doc_res)?;
    assert_eq!(sc_res.plotted_points.len(), 2);
    assert!(!sc_res.plotted_points.iter().any(|p| p.source_cell.row == 2));
    assert!(sc_res.plotted_points.iter().any(|p| p.source_cell.row == 3));

    // 4. BlandAltman (`column_a=1`, `column_b=2`) with missing row `0` populates `plotted_points` and respects `(col=1, row=2)`.
    let mut col_ba = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4)?;
    for (r, vals) in [(1, (10.0, 11.0)), (2, (20.0, 22.0)), (3, (30.0, 31.0))] {
        col_ba.data_sets[1].cells[r][0] = Cell::number(vals.0);
        col_ba.data_sets[2].cells[r][0] = Cell::number(vals.1);
    }
    let ds_ba = DataSheet::new(SheetId::new("ba-col-src"), "BA", TableArchetype::Column(col_ba))?;
    let ba_spec = BlandAltmanSpec { column_a: 1, column_b: 2, percent_difference: false, ..BlandAltmanSpec::default() };
    let an_ba = AnalysisSpec::new(SheetId::new("res-ba"), ds_ba.id.clone(), AnalysisKind::BlandAltman(ba_spec))?;
    let res_ba = run_bland_altman_analysis(&ds_ba, &an_ba, &ba_spec)?;
    let mut doc_ba = ProjectDocument::default();
    doc_ba.add_data_sheet(ds_ba.clone())?;
    doc_ba.add_result_sheet(res_ba.clone())?;
    let mut g_ba = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ba-diag"), &ds_ba)?;
    g_ba.spec.primary_source_sheet_id = res_ba.id;
    g_ba.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    g_ba.spec.point_overrides.push(PointStyleOverride { series_index: 1, point_index: 2, hidden: true, ..Default::default() });
    let sc_ba = compile_graph(&g_ba, &doc_ba)?;
    assert_eq!(sc_ba.plotted_points.len(), 2);
    assert!(!sc_ba.plotted_points.iter().any(|p| p.source_cell.row == 2));
    assert!(sc_ba.plotted_points.iter().all(|p| p.source_cell.col == 1));

    // 5. Volcano from MultipleRowTTests where row `1` was skipped keeps `rec.group_a` row `2`.
    let mut grp_vol = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3)?;
    grp_vol.row_titles = vec![String::from("G0"), String::from("GSkipped"), String::from("G2")];
    for (r, a_vals, b_vals) in [(0, (1.0, 2.0), (5.0, 6.0)), (2, (2.0, 3.0), (9.0, 10.0))] {
        grp_vol.data_sets[0].cells[r][0] = Cell::number(a_vals.0);
        grp_vol.data_sets[0].cells[r][1] = Cell::number(a_vals.1);
        grp_vol.data_sets[1].cells[r][0] = Cell::number(b_vals.0);
        grp_vol.data_sets[1].cells[r][1] = Cell::number(b_vals.1);
    }
    let ds_vol = DataSheet::new(SheetId::new("vol-ds"), "Vol", TableArchetype::Grouped(grp_vol))?;
    let mr_spec = MultipleRowTestsSpec {
        paired: false,
        nonparametric: false,
        assume_equal_sd: false,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::BenjaminiHochbergFdr,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
        ..Default::default()
    };
    let an_mr = AnalysisSpec::new(SheetId::new("res-mr"), ds_vol.id.clone(), AnalysisKind::MultipleRowTTests(mr_spec.clone()))?;
    let res_mr = run_multiple_row_t_tests_analysis(&ds_vol, &an_mr, &mr_spec)?;
    let mut doc_vol = ProjectDocument::default();
    doc_vol.add_data_sheet(ds_vol.clone())?;
    doc_vol.add_result_sheet(res_mr.clone())?;
    let mut g_vol = GraphSheet::new_uninitialized_for_data(SheetId::new("g-vol"), &ds_vol)?;
    g_vol.spec.primary_source_sheet_id = res_mr.id;
    g_vol.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    g_vol.spec.point_overrides.push(PointStyleOverride { series_index: 0, point_index: 2, hidden: true, ..Default::default() });
    let sc_vol = compile_graph(&g_vol, &doc_vol)?;
    assert_eq!(sc_vol.plotted_points.len(), 1);
    assert_eq!(sc_vol.plotted_points[0].source_cell.row, 0);

    // 6. `select_point_override` multi-replicate subcol lookup prefers exact subcol match and falls back to None.
    let overrides = [
        PointStyleOverride { series_index: 0, point_index: 1, hidden: false, color: Some(Rgba8::rgb(0, 0, 255)), ..Default::default() },
        PointStyleOverride { series_index: 0, point_index: 1, hidden: true, ..Default::default() },
    ];
    let subcol_tags = [None, Some(2)];
    let sub_of =
        |ov: &PointStyleOverride| -> Option<usize> { overrides.iter().position(|item| std::ptr::eq(item, ov)).and_then(|idx| subcol_tags[idx]) };
    let rep2 = select_point_override(&overrides, 0, 1, Some(2), sub_of).ok_or("expected exact subcol=2 match")?;
    assert!(rep2.hidden, "replicate subcol=2 must match subcol-scoped override");
    let rep0 = select_point_override(&overrides, 0, 1, Some(0), sub_of).ok_or("expected wildcard fallback for subcol=0")?;
    assert!(!rep0.hidden && rep0.color == Some(Rgba8::rgb(0, 0, 255)), "sibling subcol=0 must fall back to row wildcard, never subcol=2");
    Ok(())
}

#[test]
fn r2_s08_06_preflight_checks_clipped_text_and_sub_5pt_scripts() {
    // 1. Clean 10 pt with Superscript (effective 7.0 pt >= 5.0 pt) well within canvas -> 0 issues.
    let mut clean = ChartScene::new("clean", "Clean", 300.0, 200.0, Some(Rgba8::WHITE));
    clean.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![
            RichSpan::plain("10"),
            RichSpan {
                text: String::from("-3"),
                script: SpanScript::Superscript,
                weight: SpanWeight::Regular,
                slope: SpanSlope::Upright,
                underline: false,
                color: None,
                font_family: None,
                scale: 0.7,
            },
        ]),
        anchor_pt: PointPt::new(120.0, 80.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    assert!(preflight_check_scene(&clean).is_empty(), "clean scene issues: {:?}", preflight_check_scene(&clean));

    // 2. Anchor inside canvas (285, 80) yet long text extends past right edge (300 pt) -> `text_outside_canvas`.
    let mut canvas_overflow = clean.clone();
    canvas_overflow.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Long overflow label past right canvas edge"),
        anchor_pt: PointPt::new(285.0, 80.0),
        anchor: TextAnchor::Start,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let overflow_issues = preflight_check_scene(&canvas_overflow);
    assert!(overflow_issues.iter().any(|i| i.code == "text_outside_canvas"), "expected text_outside_canvas, got {overflow_issues:?}");

    // 3. Text overflowing an active PushClip box -> `text_outside_canvas`.
    let mut box_clipped = clean.clone();
    box_clipped.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(40.0, 40.0, 30.0, 20.0) });
    box_clipped.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Clipped inside tight box"),
        anchor_pt: PointPt::new(44.0, 54.0),
        anchor: TextAnchor::Start,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    box_clipped.primitives.push(ScenePrimitive::PopClip);
    let clip_issues = preflight_check_scene(&box_clipped);
    assert!(clip_issues.iter().any(|i| i.code == "text_outside_canvas"), "expected clipped run issue, got {clip_issues:?}");

    // 4. Scaled/scripted span < 5.0 pt (base 6.0 pt * script 0.7 = 4.2 pt, or explicit scale 0.4 * 10 = 4.0 pt) -> `min_font_size`.
    let mut small_script = clean;
    small_script.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![
            RichSpan::plain("EC"),
            RichSpan {
                text: String::from("50"),
                script: SpanScript::Subscript,
                weight: SpanWeight::Regular,
                slope: SpanSlope::Upright,
                underline: false,
                color: None,
                font_family: None,
                scale: 1.0, // effective 0.7 * 6.0 = 4.2 pt
            },
        ]),
        anchor_pt: PointPt::new(120.0, 120.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 6.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let font_issues = preflight_check_scene(&small_script);
    assert!(font_issues.iter().any(|i| i.code == "min_font_size"), "expected min_font_size for 4.2pt subscript, got {font_issues:?}");
}

#[test]
fn r2_s08_03_point_override_subcol_targets_single_replicate() -> TestResult {
    // 1. XY raw replicates (k = 3): override on (series=0, point=1, subcol=Some(1)) hides ONLY replicate 1,
    // and override on (series=0, point=1, subcol=Some(2)) restyles ONLY replicate 2.
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 2)?;
    xy.x_mode = curvebook_doc::XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single };
    xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    xy.data_sets[0].cells =
        vec![vec![Cell::number(10.0), Cell::number(11.0), Cell::number(12.0)], vec![Cell::number(20.0), Cell::number(25.0), Cell::number(30.0)]]
            .into();
    let xy_ds = DataSheet::new(SheetId::new("xy_rep"), "XYRep", TableArchetype::Xy(xy))?;
    let mut xy_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_xy_rep"), &xy_ds)?;
    let highlight = Rgba8::rgb(213, 94, 0);
    xy_gs.spec.series[0].y_error_bars = None;
    xy_gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 6.0,
            fill_color: Rgba8::rgb(0, 114, 178),
            stroke_color: Rgba8::rgb(0, 114, 178),
            stroke_width_pt: 0.5,
        }),
        line: None,
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::default(),
    };
    xy_gs.spec.point_overrides = vec![
        PointStyleOverride { series_index: 0, point_index: 1, subcol: Some(1), hidden: true, ..PointStyleOverride::default() },
        PointStyleOverride {
            series_index: 0,
            point_index: 1,
            subcol: Some(2),
            color: Some(highlight),
            size_pt: Some(12.0),
            ..PointStyleOverride::default()
        },
    ];

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(xy_ds)?;
    doc.add_graph_sheet(xy_gs.clone())?;
    let xy_scene = compile_graph(&xy_gs, &doc)?;

    assert_eq!(xy_scene.plotted_points.len(), 5, "only row=1 subcol=1 should be hidden (6 - 1 = 5)");
    assert!(!xy_scene.plotted_points.iter().any(|p| p.source_cell.row == 1 && p.source_cell.subcol == 1));
    let subcol0 = xy_scene.plotted_points.iter().find(|p| p.source_cell.row == 1 && p.source_cell.subcol == 0).expect("subcol 0");
    let subcol2 = xy_scene.plotted_points.iter().find(|p| p.source_cell.row == 1 && p.source_cell.subcol == 2).expect("subcol 2");
    assert!((subcol0.radius_pt - 3.0).abs() < 1e-6, "subcol 0 must keep base radius 3.0 pt");
    assert!((subcol2.radius_pt - 6.0).abs() < 1e-6, "subcol 2 must receive size_pt=12 -> radius 6.0 pt");
    assert!(xy_scene.primitives.iter().any(|prim| matches!(prim, ScenePrimitive::Path { fill: Some(f), .. } if f.color == highlight)));

    // 2. Grouped replicates (k = 3) with AlignedDotPlot: hiding subcol=Some(0) on (series=0, point=0) hides only replicate 0.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 1, 1)?;
    grp.data_sets[0].cells = vec![vec![Cell::number(5.0), Cell::number(8.0), Cell::number(11.0)]].into();
    let grp_ds = DataSheet::new(SheetId::new("grp_rep"), "GrpRep", TableArchetype::Grouped(grp))?;
    let mut grp_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_grp_rep"), &grp_ds)?;
    grp_gs.spec.series[0].gdo =
        GraphicalDataObject::AlignedDotPlot { summary: curvebook_doc::SummaryMeasure::Mean, marker: MarkerStyle::default(), show_crossbar: false };
    grp_gs.spec.point_overrides =
        vec![PointStyleOverride { series_index: 0, point_index: 0, subcol: Some(0), hidden: true, ..PointStyleOverride::default() }];
    doc.add_data_sheet(grp_ds)?;
    doc.add_graph_sheet(grp_gs.clone())?;
    let grp_scene = compile_graph(&grp_gs, &doc)?;
    assert_eq!(grp_scene.plotted_points.len(), 2, "only subcol=0 of grouped replicates should be hidden");
    assert!(!grp_scene.plotted_points.iter().any(|p| p.source_cell.row == 0 && p.source_cell.subcol == 0));
    Ok(())
}

#[test]
fn embedded_result_table_and_live_table_unified_features() {
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).expect("col");
    let ds = DataSheet::new(SheetId::new("d-1"), "Data", TableArchetype::Column(col)).expect("ds");
    let mut res =
        ResultSheet::new(AnalysisSpec::new("r-1", "d-1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec")).expect("res");
    res.analysis.show_significance_stars = true;
    res.status = ResultStatus::UpToDate;
    res.tabs = vec![ResultTab {
        id: String::from("anova"),
        title: String::from("ANOVA Table"),
        kind: ResultTabKind::AnovaTable,
        column_headers: vec![String::from("SS"), String::from("DF"), String::from("P value")],
        row_labels: vec![String::from("Between"), String::from("Residual"), String::from("Total")],
        rows: vec![
            vec![
                ResultCell::Number { value: 42.5, prefix: None, units: None },
                ResultCell::Number { value: 2.0, prefix: None, units: None },
                ResultCell::PValue { raw: 0.0008, formatted: String::from("0.0008"), stars: String::from("***") },
            ],
            vec![
                ResultCell::Number { value: 11.0, prefix: None, units: None },
                ResultCell::Number { value: 12.0, prefix: None, units: None },
                ResultCell::Empty,
            ],
            vec![
                ResultCell::Number { value: 53.5, prefix: None, units: None },
                ResultCell::Number { value: 14.0, prefix: None, units: None },
                ResultCell::Empty,
            ],
        ],
        footnotes: Vec::new(),
    }]
    .into();

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1"), &ds).expect("gs");
    gs.initialized = true;
    gs.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("r-1"),
        tab_id: Some(String::from("anova")),
        bounds_pt: DocRectPt::new(80.0, 40.0, 260.0, 120.0),
        selected_rows: Some(vec![0, 2]),
        selected_cols: Some(vec![0, 2]),
        style: EmbeddedTableStyle {
            transpose: true,
            show_column_titles: true,
            show_row_titles: true,
            bold_headers: true,
            font_size_pt: 8.0,
            outer_border_width_pt: 1.0,
            gridline_width_pt: 0.5,
            border_color: Rgba8::BLACK,
            fill_color: Some(Rgba8::WHITE),
        },
    });

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add data");
    doc.add_result_sheet(res.clone()).expect("add res");
    doc.add_graph_sheet(gs.clone()).expect("add graph");

    let g_scene = compile_graph(&gs, &doc).expect("compile graph w/ transposed table");
    let g_texts = scene_texts(&g_scene);
    assert!(g_texts.iter().any(|t| t == "SS") && g_texts.iter().any(|t| t == "P value"), "selected cols expected: {g_texts:?}");
    assert!(!g_texts.iter().any(|t| t == "DF") && !g_texts.iter().any(|t| t == "Residual"), "unselected slice should be excluded");
    assert!(g_texts.iter().any(|t| t.contains("0.0008 ***")), "multi-column cell + p stars must render: {g_texts:?}");

    // Transposed layout: "P value" row appears below "SS" row (`y_pval > y_ss`)
    let y_ss = g_scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "SS" => Some(t.anchor_pt.y),
            _ => None,
        })
        .unwrap();
    let y_p = g_scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "P value" => Some(t.anchor_pt.y),
            _ => None,
        })
        .unwrap();
    assert!(y_p > y_ss, "transposed columns become table rows: SS y={y_ss}, P value y={y_p}");

    // Layout LiveTable mirrors same rendering pipeline
    let mut l_spec = LayoutSpec::default();
    l_spec
        .add_item(LayoutItem::LiveTable {
            id: String::from("tbl-1"),
            source_sheet_id: SheetId::new("r-1"),
            tab_id: Some(String::from("anova")),
            bounds_pt: DocRectPt::new(30.0, 30.0, 280.0, 120.0),
            selected_rows: Some(vec![0]),
            selected_cols: Some(vec![0, 1, 2]),
            style: EmbeddedTableStyle::default(),
        })
        .expect("add live table");
    let layout = LayoutSheet::new(SheetId::new("lay-1"), "Layout", l_spec).expect("layout");
    let l_scene = compile_layout(&layout, &doc).expect("compile layout live table");
    assert!(scene_texts(&l_scene).iter().any(|t| t == "42.5" || t.contains("42.5")));

    // Missing tab emits warning; ResultStatus::Failed omits cell text safely without panic
    let mut gs_missing_tab = gs.clone();
    if let GraphAnnotation::EmbeddedResultTable { tab_id, .. } = &mut gs_missing_tab.spec.annotations[0] {
        *tab_id = Some(String::from("nonexistent-tab"));
    }
    let s_miss = compile_graph(&gs_missing_tab, &doc).expect("compile missing tab");
    assert!(s_miss.warnings.iter().any(|w| w.code == "missing_result_tab"));

    doc.result_sheet_mut(&SheetId::new("r-1")).unwrap().status =
        ResultStatus::Failed { code: curvebook_doc::ErrorCode::SolverFailed, message: String::from("simulated failure") };
    let s_fail = compile_graph(&gs, &doc).expect("compile failed res");
    assert!(!scene_texts(&s_fail).iter().any(|t| t.contains("0.0008")), "failed result must render zero table text");
}

#[test]
fn cb_062_cb_123_cb_127_missing_tab_omission_orientation_and_literal_underscores() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, PageOrientation,
        ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, TableArchetype, TwoGroupSpec,
    };

    // CB-062: Missing explicit tab omits both Graph EmbeddedResultTable and Layout LiveTable (no substitute first-tab cells!).
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    col.data_sets[0].title = String::from("Ctrl_24h");
    col.data_sets[1].title = String::from("WT_KO_ratio");
    for r in 0..3 {
        col.data_sets[0].cells[r][0] = Cell::number(1.0 + (r as f64));
        col.data_sets[1].cells[r][0] = Cell::number(5.0 + (r as f64));
    }
    let ds = DataSheet::new(SheetId::new("ds-62"), "Underscore Data", TableArchetype::Column(col)).unwrap();
    let tg_spec =
        AnalysisSpec::new(SheetId::new("res-62"), SheetId::new("ds-62"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    let mut res = ResultSheet::new(tg_spec).unwrap();
    res.status = ResultStatus::UpToDate;
    res.tabs = vec![ResultTab {
        id: String::from("summary"),
        title: String::from("Unpaired t test"),
        column_headers: vec![String::from("Metric"), String::from("Value")],
        row_labels: vec![String::from("P value")],
        rows: vec![vec![ResultCell::Text(String::from("P value")), ResultCell::Text(String::from("0.3240 ns"))]],
        footnotes: Vec::new(),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
    }]
    .into();
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-62"), &ds).unwrap();
    gs.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-62"),
        tab_id: Some(String::from("bootstrap-ci")),
        bounds_pt: DocRectPt::new(80.0, 60.0, 180.0, 70.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();
    doc.add_result_sheet(res).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();

    let sc_g = compile_graph(&gs, &doc).expect("compile graph missing tab");
    assert!(sc_g.warnings.iter().any(|w| w.code == "missing_result_tab"));
    let texts_g = scene_texts(&sc_g);
    assert!(!texts_g.iter().any(|t| t.contains("0.3240")), "must not substitute ordinary t-test table: {texts_g:?}");

    // CB-127: Column titles `Ctrl_24h` and `WT_KO_ratio` render literally without losing underscores.
    assert!(texts_g.iter().any(|t| t == "Ctrl_24h"), "expected literal Ctrl_24h in {texts_g:?}");
    assert!(texts_g.iter().any(|t| t == "WT_KO_ratio"), "expected literal WT_KO_ratio in {texts_g:?}");

    // CB-062 Layout LiveTable + CB-123 LayoutSpec orientation flips page_size_pt & compiled layout canvas.
    let mut lspec = LayoutSpec::from_preset(JournalWidthPreset::A4Portrait);
    lspec.orientation = PageOrientation::Landscape;
    let lpage = lspec.page_size_pt();
    assert!(lpage.width > lpage.height && (lpage.width - 841.89).abs() < 0.2, "expected landscape A4 pt, got {lpage:?}");
    lspec
        .add_item(LayoutItem::LiveTable {
            id: String::from("tbl-boot"),
            source_sheet_id: SheetId::new("res-62"),
            tab_id: Some(String::from("bootstrap-ci")),
            bounds_pt: DocRectPt::new(30.0, 30.0, 260.0, 120.0),
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        })
        .unwrap();
    let layout = LayoutSheet::new(SheetId::new("lay-62"), "Layout", lspec).unwrap();
    let sc_l = compile_layout(&layout, &doc).expect("compile layout");
    assert!(sc_l.width_pt > sc_l.height_pt && (sc_l.width_pt - 841.89).abs() < 0.2);
    assert!(sc_l.warnings.iter().any(|w| w.code == "missing_result_tab"));
    let texts_l = scene_texts(&sc_l);
    assert!(!texts_l.iter().any(|t| t.contains("0.3240")), "layout must not substitute summary table: {texts_l:?}");
}

#[test]
fn cb_122_layout_out_of_bounds_emits_warning_and_preflight_issue() {
    use curvebook_doc::{LayoutItem, LayoutSheet, LayoutSpec};

    let mut lspec = LayoutSpec::default();
    let page = lspec.page_size_pt();
    lspec
        .add_item(LayoutItem::TextCallout {
            id: String::from("oob-note"),
            markdown: String::from("Past page edge"),
            bounds_pt: DocRectPt::new(10.0, page.height - 20.0, 120.0, 100.0),
            font_size_pt: 10.0,
        })
        .unwrap();
    let layout = LayoutSheet::new(SheetId::new("lay-oob"), "OOB Layout", lspec).unwrap();
    let doc = ProjectDocument::default();
    let sc = compile_layout(&layout, &doc).expect("compile OOB layout");
    assert!(sc.warnings.iter().any(|w| w.code == "layout_item_out_of_bounds"), "expected layout_item_out_of_bounds: {:?}", sc.warnings);
    let issues = preflight_check_scene(&sc);
    assert!(issues.iter().any(|i| i.code == "layout_item_out_of_bounds"), "expected preflight issue: {issues:?}");
}

#[test]
fn compiled_graph_records_one_primitive_span_per_rendered_annotation() -> Result<(), Box<dyn std::error::Error>> {
    let (doc, mut graph) = build_sparse_dose_response_4pl()?;
    graph.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: DocRectPt::new(60.0, 40.0, 200.0, 40.0),
        markdown: String::from("Drag me"),
        bordered: true,
    });
    graph.spec.annotations.push(GraphAnnotation::Shape {
        kind: AnnotationShapeKind::Rectangle,
        bounds_pt: DocRectPt::new(40.0, 90.0, 80.0, 20.0),
        stroke_color: Rgba8::BLACK,
        stroke_width_pt: 1.0,
        dash: LineDashStyle::Solid,
        fill_color: None,
    });
    graph.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: DocRectPt::new(60.0, 120.0, 200.0, 40.0),
        markdown: String::from("Second box"),
        bordered: false,
    });

    let scene = compile_graph(&graph, &doc)?;
    let indices: Vec<usize> = scene.annotation_spans.iter().map(|s| s.annotation_index).collect();
    assert_eq!(indices, vec![0, 1, 2], "one span per annotation, in order: {:?}", scene.annotation_spans);

    let span_texts = |index: usize| -> Vec<String> {
        scene
            .annotation_spans
            .iter()
            .filter(|s| s.annotation_index == index)
            .filter_map(|s| scene.primitives.get(s.primitives.clone()))
            .flatten()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(span_texts(0), vec![String::from("Drag me")]);
    assert!(span_texts(1).is_empty(), "shape span holds no text");
    assert_eq!(span_texts(2), vec![String::from("Second box")]);

    // Spans are disjoint and in bounds, so removing one leaves every other primitive intact.
    let mut prev_end = 0;
    for span in &scene.annotation_spans {
        assert!(span.primitives.start >= prev_end && span.primitives.end <= scene.primitives.len(), "bad span {span:?}");
        prev_end = span.primitives.end;
    }
    let outside_drag_me = scene.primitives.iter().enumerate().any(|(i, p)| {
        !scene.annotation_spans.iter().any(|s| s.primitives.contains(&i)) && matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "Drag me")
    });
    assert!(!outside_drag_me, "annotation text must live inside its span");
    Ok(())
}

#[test]
fn multiline_textbox_annotation_and_layout_callout_preserve_inline_formatting_across_lines() -> Result<(), Box<dyn std::error::Error>> {
    let (doc, mut graph) = build_sparse_dose_response_4pl()?;
    graph.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: DocRectPt::new(60.0, 40.0, 200.0, 80.0),
        markdown: String::from("<u><b>First line\nSecond line</b></u>"),
        bordered: true,
    });
    graph.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: DocRectPt::new(60.0, 130.0, 200.0, 80.0),
        markdown: String::from("<i>Italic line 1\nItalic line 2</i>"),
        bordered: false,
    });

    let graph_scene = compile_graph(&graph, &doc)?;
    fn find_text<'a>(scene: &'a ChartScene, needle: &str) -> Option<&'a PositionedText> {
        scene.primitives.iter().find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == needle => Some(t),
            _ => None,
        })
    }

    let line1 = find_text(&graph_scene, "First line").ok_or("missing First line in TextBox annotation")?;
    let line2 = find_text(&graph_scene, "Second line").ok_or("missing Second line in TextBox annotation")?;
    assert!(line2.anchor_pt.y > line1.anchor_pt.y, "Second line must render below First line");
    assert!(
        line1.rich.spans.iter().all(|s| s.underline && s.weight == SpanWeight::Bold),
        "First line spans must be underlined and bold: {:?}",
        line1.rich.spans
    );
    assert!(
        line2.rich.spans.iter().all(|s| s.underline && s.weight == SpanWeight::Bold),
        "Second line spans must preserve underline and bold across newline: {:?}",
        line2.rich.spans
    );

    let ital1 = find_text(&graph_scene, "Italic line 1").ok_or("missing Italic line 1")?;
    let ital2 = find_text(&graph_scene, "Italic line 2").ok_or("missing Italic line 2")?;
    assert!(ital1.rich.spans.iter().all(|s| s.slope == SpanSlope::Italic));
    assert!(ital2.rich.spans.iter().all(|s| s.slope == SpanSlope::Italic), "Second line must preserve italic: {:?}", ital2.rich.spans);

    // Same multiline styled path for LayoutItem::TextCallout.
    let mut lspec = LayoutSpec::default();
    lspec.add_item(LayoutItem::TextCallout {
        id: String::from("multiline-callout"),
        markdown: String::from("<u><i>Callout top\nCallout bottom</i></u>"),
        bounds_pt: DocRectPt::new(24.0, 24.0, 180.0, 80.0),
        font_size_pt: 10.0,
    })?;
    let layout = LayoutSheet::new(SheetId::new("lay-multiline"), "Multiline Callout Layout", lspec)?;
    let layout_scene = compile_layout(&layout, &doc)?;

    let c1 = find_text(&layout_scene, "Callout top").ok_or("missing Callout top in layout")?;
    let c2 = find_text(&layout_scene, "Callout bottom").ok_or("missing Callout bottom in layout")?;
    assert!(c2.anchor_pt.y > c1.anchor_pt.y, "Callout bottom must render below Callout top");
    assert!(
        c1.rich.spans.iter().all(|s| s.underline && s.slope == SpanSlope::Italic),
        "Callout top must be underlined and italic: {:?}",
        c1.rich.spans
    );
    assert!(
        c2.rich.spans.iter().all(|s| s.underline && s.slope == SpanSlope::Italic),
        "Callout bottom must preserve underline and italic across newline: {:?}",
        c2.rich.spans
    );
    Ok(())
}

#[test]
fn cb_785_long_bottom_legend_label_wraps_without_quadratic_slowdown() -> TestResult {
    let mut doc = ProjectDocument::new("CB-785")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3)?;
    for r in 0..3 {
        xy.set_x_cell(r, Cell::number((r + 1) as f64))?;
        for c in 0..2 {
            if let Some(cell) = xy.data_sets.get_mut(c).and_then(|ds| ds.cells.get_mut(r)).and_then(|row| row.first_mut()) {
                *cell = Cell::number(((r + 1) * (c + 1)) as f64);
            }
        }
    }
    if let Some(ds0) = xy.data_sets.first_mut() {
        ds0.title = (0..120).map(|i| format!("token{i}")).collect::<Vec<_>>().join(" ");
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("xy-785"), "XY", TableArchetype::Xy(xy))?)?;
    let ds_ref = doc.data_sheet(&SheetId::new("xy-785")).ok_or("missing xy-785")?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-785"), ds_ref)?;
    gs.spec.legend.visible = true;
    gs.spec.legend.position_pt = None;
    let scene = compile_graph(&gs, &doc)?;
    assert!(all_points_finite(&scene));
    Ok(())
}
