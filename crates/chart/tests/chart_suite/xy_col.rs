use crate::annotations_and_layout::TestResult;
use crate::common::{all_points_finite, col_sheet, scene_texts, scene_texts as find_texts};
use crate::diagnostics_and_distributions::mv_encoding;
use crate::scales_axes::{extract_y_tick_numbers, log10_axis};
use curvebook_chart::{ChartScene, PathCmd, PointPt, ScenePrimitive, compile_graph};
use curvebook_doc::{
    AdditionalTick, AnalysisKind, AnalysisSpec, AnnotationShapeKind, AreaFillSpec, AxisSegment, AxisThreshold, BracketLabelMode, BracketStyle,
    BreakOrnament, CartesianOrientation, CategoricalTickSource, Cell, ColumnDesignHint, ColumnTable, CompactLetterDisplaySpec, ConnectingLineStyle,
    ConstantValue, CurveSamplePoint, DataSheet, DemingErrorSpec, EquationDisplayMode, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec,
    FittedCurveOverlay, FramePreset, GraphAnnotation, GraphKind, GraphSheet, GraphSpec, GraphicalDataObject, GroupedArrangement, GroupedTable,
    InfoConstant, InfoSheet, LineConnectionKind, LinearRegressionSpec, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec,
    MultivariatePlotMode, NestedTable, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod, PairwiseBracketSpec, PairwiseComparisonRecord,
    PairwiseDisplayMode, PointStyleOverride, ProjectDocument, RectPt, RectPt as DocRectPt, RegressionOverlaySpec, ReplicateLineMode,
    ReplicateOverlayStyle, ResultScalarEntry, ResultSheet, ResultStatus, SeriesOffsetSpec, SheetId, SubcolumnMode, SummaryMeasure, TableArchetype,
    TickLabelFormat, VariableRole, WhiskerMethod, XColumnMode, XyTable, result::ErrorCode,
};
use curvebook_fit::{HookContext, execute_analysis};
use curvebook_math::{AxisScale, ConfidenceLevel, PValueFormat};
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, PaletteId, Rgba8};
use std::{error::Error, time::Instant};

fn legend_white_box_x_bounds(scene: &ChartScene) -> Option<(f64, f64)> {
    scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Path { path, fill: Some(fill), stroke: Some(_), clip: None } if fill.color == Rgba8::rgba(255, 255, 255, 235) => {
            let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
            for cmd in &path.commands {
                if let PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) = *cmd {
                    min_x = min_x.min(pt.x);
                    max_x = max_x.max(pt.x);
                }
            }
            (min_x.is_finite() && max_x.is_finite()).then_some((min_x, max_x))
        }
        _ => None,
    })
}

fn assert_legend_outside_plot(scene: &ChartScene, min_gap_pt: f64, label: &str) {
    let (bx0, bx1) = legend_white_box_x_bounds(scene).unwrap_or_else(|| panic!("{label}: expected bordered legend rect"));
    assert!(
        bx0 > scene.plot_rect_pt.right() + min_gap_pt - 1e-6,
        "{label} legend overlapped plot: legend=[{bx0:.1}, {bx1:.1}], plot_right={:.1}",
        scene.plot_rect_pt.right()
    );
    assert!(bx1 <= scene.width_pt, "{label} legend overflowed canvas: bx1={bx1:.1}, width={:.1}", scene.width_pt);
}

#[test]
fn slice_0_xy_dose_response_replicates_and_4pl_overlay() {
    let mut doc = ProjectDocument::new("Slice 0 Assay").unwrap();
    // Paired InfoSheet with constant for template hook resolution
    let mut info = InfoSheet::new_preseeded("info-1", "Assay Info").unwrap();
    info.constants.push(InfoConstant::new("Compound", ConstantValue::Text(String::from("LC-401")), None).unwrap());
    doc.add_info_sheet(info).unwrap();
    // XY Table with RawReplicates(3), agonist concentration & 4PL Hill curve
    let concs = [1e-9, 1e-8, 1e-7, 1e-6, 1e-5, 1e-4];
    let true_y = |x: f64| -> f64 { 10.0 + (100.0 - 10.0) / (1.0 + (1e-6 / x).powf(1.0)) };
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, concs.len()).unwrap();
    xy.x_title = String::from("Agonist (M)");
    xy.data_sets[0].title = String::from("Response (%)");
    for (r, &c) in concs.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(c)).unwrap();
        let base = true_y(c);
        xy.data_sets[0].cells[r][0] = Cell::number(base - 1.8);
        xy.data_sets[0].cells[r][1] = Cell::number(base + 0.4);
        xy.data_sets[0].cells[r][2] = Cell::number(base + 1.4);
    }
    // Exclude one extreme corrupted replicate on row 2 to confirm non-destructive masking
    xy.data_sets[0].cells[2].push(Cell::excluded_number(9999.0));
    xy.y_subcolumn_mode = SubcolumnMode::RawReplicates(4);
    for (r, row) in xy.data_sets[0].cells.iter_mut().enumerate() {
        if r != 2 {
            row.push(Cell::empty());
        }
    }

    let mut data_sheet = DataSheet::new("data-1", "Dose Response", TableArchetype::Xy(xy)).unwrap();
    data_sheet.info_sheet_id = Some(SheetId::new("info-1"));
    doc.add_data_sheet(data_sheet).unwrap();

    // Run 4PL nonlinear fit producing FittedCurveOverlay with CI and prediction bands
    let mut nl = NonlinearFitSpec::new("agonist_vs_response_4pl");
    nl.confidence_bands = true;
    nl.prediction_bands = true;
    let fit_spec = AnalysisSpec::new("fit-1", "data-1", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    let fit_res = curvebook_fit::execute_analysis(&fit_spec, doc.data_sheet(&SheetId::new("data-1")).unwrap(), &HookContext::default()).unwrap();
    assert!(!fit_res.fitted_curves.is_empty());
    doc.add_result_sheet(fit_res).unwrap();

    let mut spec = GraphSpec::default_for_data_sheet(doc.data_sheet(&SheetId::new("data-1")).unwrap());
    spec.title = String::from("Dose Response Curve");
    spec.x_axis.segments[0].scale = AxisScale::Log10;
    spec.x_axis.tick_format = TickLabelFormat::PowerOfTenSuperscript;
    spec.y_axis.title = String::from("Activity ({{info:Compound}}, %)");
    spec.series[0].y_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::ConfidenceInterval95,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.0),
        cap_width_pt: Some(5.0),
        small_n: Default::default(),
        ..ErrorBarSpec::default()
    });
    spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-1"),
        sample_segments: 384,
        show_confidence_band: true,
        show_prediction_band: true,
        shaded_ribbon: true,
    });

    let mut graph = GraphSheet::new_uninitialized_for_data("graph-1", doc.data_sheet(&SheetId::new("data-1")).unwrap()).unwrap();
    graph.initialized = true;
    graph.spec = spec;

    let scene = compile_graph(&graph, &doc).unwrap();
    assert!(all_points_finite(&scene));

    // Verify modern regression curve fitting emits compact native CubicTo segments
    let curve_path = scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(s), .. } if s.width_pt >= 1.7 => Some(path),
            _ => None,
        })
        .expect("expected fitted 4PL curve path");
    assert!(
        curve_path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. })) && (2..=128).contains(&curve_path.commands.len()),
        "expected compact cubic-fitted 4PL curve, got {}",
        curve_path.commands.len()
    );

    // Verify shaded CI and prediction ribbons emitted closed filled paths
    let shaded_bands = scene
        .primitives
        .iter()
        .filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), stroke: None, .. } if f.color.a > 0 && f.color.a < 255))
        .count();
    assert!(shaded_bands >= 2, "expected CI + prediction shaded polygons");

    // Check expanded InfoSheet template hook & PowerOfTenSuperscript markup
    let texts = find_texts(&scene);
    assert!(texts.iter().any(|t| t == "Activity (LC-401, %)"), "template hook not expanded in {texts:?}");
    let has_superscript = scene.primitives.iter().any(|p| match p {
        ScenePrimitive::Text(t) => t.rich.spans.iter().any(|sp| sp.script == curvebook_text::SpanScript::Superscript),
        _ => false,
    });
    assert!(has_superscript, "expected 10^k superscript spans on log X ticks");
}

#[test]
fn xy_summary_error_bars_student_t_explicit_horizontal_and_directions() {
    let mut doc = ProjectDocument::new("Error Bar Matrix").unwrap();
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN }, SubcolumnMode::RawReplicates(3), 3, 3).unwrap();

    // Row 0..3
    for r in 0..3 {
        let x = (r + 1) as f64 * 10.0;
        xy.set_x_subcell(r, 0, Cell::number(x)).unwrap();
        xy.set_x_subcell(r, 1, Cell::number(1.5)).unwrap();
        xy.set_x_subcell(r, 2, Cell::number(4.0)).unwrap();

        // Series 0 (95% CI, Both), Series 1 (SD, UpperOnly, Dashed), Series 2 (Range, LowerOnly, Dotted)
        for ds in &mut xy.data_sets {
            ds.cells[r][0] = Cell::number(20.0 + (r as f64) * 5.0 - 2.0);
            ds.cells[r][1] = Cell::number(20.0 + (r as f64) * 5.0);
            ds.cells[r][2] = Cell::number(20.0 + (r as f64) * 5.0 + 4.0);
        }
    }

    doc.add_data_sheet(DataSheet::new("data-eb", "EB", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let mut graph = GraphSheet::new_uninitialized_for_data("g-eb", doc.data_sheet(&SheetId::new("data-eb")).unwrap()).unwrap();
    graph.initialized = true;
    graph.spec.y_axis.segments[0].min = Some(0.0);
    graph.spec.y_axis.segments[0].max = Some(50.0);
    graph.spec.series[0].x_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::Sem,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.0),
        cap_width_pt: Some(4.0),
        ..ErrorBarSpec::default()
    });
    graph.spec.series[0].y_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::ConfidenceInterval95,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.1),
        cap_width_pt: Some(6.0),
        small_n: Default::default(),
        ..ErrorBarSpec::default()
    });
    graph.spec.series[1].y_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::Sd,
        direction: ErrorBarDirection::UpperOnly,
        dash_style: Some(LineDashStyle::Dashed),
        stroke_width_pt: Some(1.1),
        cap_width_pt: Some(5.0),
        ..ErrorBarSpec::default()
    });
    graph.spec.series[2].y_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::InterquartileRange,
        direction: ErrorBarDirection::LowerOnly,
        dash_style: Some(LineDashStyle::Dotted),
        stroke_width_pt: Some(1.1),
        cap_width_pt: Some(4.0),
        ..ErrorBarSpec::default()
    });

    let scene = compile_graph(&graph, &doc).unwrap();
    assert!(all_points_finite(&scene));

    // Verify dashed & dotted error bar paths exist
    let has_dashed = scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(s), .. } if s.dash == LineDashStyle::Dashed));
    let has_dotted = scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(s), .. } if s.dash == LineDashStyle::Dotted));
    assert!(has_dashed && has_dotted);

    // Explicit subcolumn MeanLowHigh test
    let mut exp_doc = ProjectDocument::new("Explicit").unwrap();
    let mut exp_xy = XyTable::new(SubcolumnMode::MeanLowHigh, 1, 2).unwrap();
    exp_xy.set_x_cell(0, Cell::number(1.0)).unwrap();
    exp_xy.data_sets[0].cells[0] = vec![Cell::number(50.0), Cell::number(5.0), Cell::number(15.0)];
    exp_xy.set_x_cell(1, Cell::number(2.0)).unwrap();
    exp_xy.data_sets[0].cells[1] = vec![Cell::number(60.0), Cell::number(10.0), Cell::number(20.0)];
    exp_doc.add_data_sheet(DataSheet::new("d-exp", "Explicit EB", TableArchetype::Xy(exp_xy)).unwrap()).unwrap();
    let mut g_exp = GraphSheet::new_uninitialized_for_data("g-exp", exp_doc.data_sheet(&SheetId::new("d-exp")).unwrap()).unwrap();
    g_exp.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ExplicitSubcolumns, ..ErrorBarSpec::default() });
    let exp_scene = compile_graph(&g_exp, &exp_doc).unwrap();
    assert!(all_points_finite(&exp_scene));
    assert!(exp_scene.primitives.len() > 10);
}

#[test]
fn xy_all_markers_splines_area_fill_and_okabe_ito() {
    let shapes = [
        MarkerShape::Circle,
        MarkerShape::Square,
        MarkerShape::TriangleUp,
        MarkerShape::TriangleDown,
        MarkerShape::Diamond,
        MarkerShape::Cross,
        MarkerShape::Plus,
        MarkerShape::Star,
        MarkerShape::Hexagon,
        MarkerShape::HorizontalBar,
        MarkerShape::VerticalBar,
    ];
    let fill_modes = [
        MarkerFillMode::Filled,
        MarkerFillMode::Open,
        MarkerFillMode::SemiFilledTop,
        MarkerFillMode::SemiFilledBottom,
        MarkerFillMode::SemiFilledLeft,
        MarkerFillMode::SemiFilledRight,
    ];
    let line_kinds =
        [LineConnectionKind::PointToPoint, LineConnectionKind::Staircase, LineConnectionKind::MonotonicCubicSpline, LineConnectionKind::AkimaSpline];

    let mut doc = ProjectDocument::new("Shapes & Splines").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, shapes.len(), 5).unwrap();
    for r in 0..5 {
        xy.set_x_cell(r, Cell::number((r + 1) as f64)).unwrap();
        for (c, ds) in xy.data_sets.iter_mut().enumerate() {
            ds.cells[r][0] = Cell::number(10.0 + (c as f64) * 3.0 + ((r as f64) * 0.9).sin() * 4.0);
        }
    }
    doc.add_data_sheet(DataSheet::new("d-shapes", "Markers", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut graph = GraphSheet::new_uninitialized_for_data("g-shapes", doc.data_sheet(&SheetId::new("d-shapes")).unwrap()).unwrap();
    graph.spec.palette = PaletteId::OkabeIto;
    for (idx, s) in graph.spec.series.iter_mut().enumerate() {
        let color = PaletteId::OkabeIto.color_at(idx);
        s.gdo = GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle {
                shape: shapes[idx],
                fill_mode: fill_modes[idx % fill_modes.len()],
                size_pt: 6.0,
                fill_color: color,
                stroke_color: color,
                stroke_width_pt: 1.0,
            }),
            line: Some(ConnectingLineStyle {
                kind: line_kinds[idx % line_kinds.len()],
                dash_style: LineDashStyle::Solid,
                stroke_width_pt: 1.2,
                color,
            }),
            area_fill: (idx == 0).then_some(AreaFillSpec { baseline_y: 0.0, fill_color: color.with_alpha(55) }),
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
    }

    let scene = compile_graph(&graph, &doc).unwrap();
    assert!(all_points_finite(&scene));

    // Must contain CubicTo commands from MonotonicCubicSpline, AkimaSpline, and Circle markers
    let cubic_count = scene
        .primitives
        .iter()
        .filter(|p| matches!(p, ScenePrimitive::Path { path, .. } if path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. }))))
        .count();
    assert!(cubic_count >= 4, "expected spline and circular Bezier paths, got {cubic_count}");

    // Must contain Okabe-Ito primary blue & area fill
    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), .. } if f.color.a == 55)));
}

#[test]
fn xy_broken_axes_split_curves_and_emit_log_warnings() {
    let mut doc = ProjectDocument::new("Broken & Log").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 7).unwrap();
    let xs = [1.5, 2.0, 5.0, 8.0, 120.0, 150.0, 180.0];
    let ys = [-3.0, 4.0, 8.0, 10.0, 14.0, 16.0, 18.0];
    for (r, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        if r == 0 {
            // Negative mean (-3.0) inside first X segment triggers non_positive_on_log_axis on log Y
            xy.data_sets[0].cells[r][0] = Cell::number(-5.0);
            xy.data_sets[0].cells[r][1] = Cell::number(-1.0);
        } else {
            // Large spread on r == 1 (mean +4.0, lower error bar < 0) triggers log_axis_floor_clip
            xy.data_sets[0].cells[r][0] = Cell::number(y - 7.0);
            xy.data_sets[0].cells[r][1] = Cell::number(y + 7.0);
        }
    }
    doc.add_data_sheet(DataSheet::new("d-brk", "Broken", TableArchetype::Xy(xy)).unwrap()).unwrap();

    // Add fitted curve overlay spanning both broken segments [1..=10] and [100..=200]
    let fit_spec =
        AnalysisSpec::new("fit-brk", "d-brk", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("michaelis_menten")))).unwrap();
    let mut fit_res = curvebook_doc::ResultSheet::new(fit_spec).unwrap();
    let pts = (1..=200)
        .map(|i| {
            let x = i as f64;
            curvebook_doc::CurveSamplePoint {
                x,
                y: 2.0 + 0.1 * x,
                ci_lower: Some(1.0 + 0.1 * x),
                ci_upper: Some(3.0 + 0.1 * x),
                pred_lower: None,
                pred_upper: None,
            }
        })
        .collect();
    fit_res.fitted_curves.push(curvebook_doc::FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: pts,
    });
    doc.add_result_sheet(fit_res).unwrap();

    let mut graph = GraphSheet::new_uninitialized_for_data("g-brk", doc.data_sheet(&SheetId::new("d-brk")).unwrap()).unwrap();
    graph.spec.x_axis.break_ornament = BreakOrnament::Zigzag;
    graph.spec.x_axis.segments = vec![
        AxisSegment {
            min: Some(1.0),
            max: Some(10.0),
            scale: AxisScale::Linear,
            length_share: 0.5,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
        AxisSegment {
            min: Some(100.0),
            max: Some(200.0),
            scale: AxisScale::Linear,
            length_share: 0.5,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
    ];
    graph.spec.y_axis.segments = vec![AxisSegment {
        min: Some(0.5),
        max: Some(100.0),
        scale: AxisScale::Log10,
        length_share: 1.0,
        major_tick_interval: None,
        minor_ticks_per_interval: 1,
        ..AxisSegment::default()
    }];
    graph.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle::default()),
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.2,
            color: Rgba8::BLACK,
        }),
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::default(),
    };
    graph.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-brk"),
        sample_segments: 280,
        show_confidence_band: true,
        show_prediction_band: false,
        shaded_ribbon: true,
    });

    let scene = compile_graph(&graph, &doc).unwrap();
    assert!(all_points_finite(&scene));

    let codes: Vec<&str> = scene.warnings.iter().map(|w| w.code.as_str()).collect();
    assert!(codes.contains(&"non_positive_on_log_axis"), "expected log omission warning for negative Y replicate/mean, got {codes:?}");
    assert!(codes.contains(&"log_axis_floor_clip"), "expected log floor clip warning for lower error bar <= 0, got {codes:?}");

    // Ensure connecting line / fitted curve paths NEVER span across the X axis break gap midpoint
    let r = scene.plot_rect_pt;
    let gap_mid_x = r.x + 0.5 * r.width;
    let crosses_gap = scene.primitives.iter().any(|p| match p {
        ScenePrimitive::Path { path, fill: None, stroke: Some(s), .. } if s.width_pt >= 1.15 => {
            let xs: Vec<f64> = path
                .commands
                .iter()
                .filter_map(|c| match *c {
                    PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.x),
                    _ => None,
                })
                .collect();
            xs.len() >= 2 && xs.iter().any(|&x| x < gap_mid_x - 2.0) && xs.iter().any(|&x| x > gap_mid_x + 2.0)
        }
        _ => false,
    });
    assert!(!crosses_gap, "fitted curve or connecting line illegally bridged discontinuous axis gap");
}

#[test]
fn column_grouped_and_nested_all_gdos_and_arrangements() {
    // 1. Column table across BoxAndWhisker (with Tukey outlier), Violin (full & half), Bar+Beeswarm, AlignedDotPlot, FloatingBar
    let mut doc = ProjectDocument::new("Column & Violin").unwrap();
    let col_ds = col_sheet(
        "d-col",
        "Column",
        &[
            ("G1", &[10.0, 12.0, 11.0, 13.0, 12.5, 11.5, 10.5, 42.0]), // Box Tukey outlier at 42.0
            ("G2", &[18.0, 20.0, 19.0, 22.0, 21.0, 23.0, 20.5, 19.5]), // Violin full
            ("G3", &[24.0, 25.0, 26.0, 28.0, 30.0, 27.0, 25.5, 29.0]), // Half violin + points
            ("G4", &[15.0, 16.0, 14.0, 17.0, 15.5, 16.5, 15.2, 16.8]), // Bar + DeterministicBeeswarm
            ("G5", &[30.0, 32.0, 31.0, 33.0, 29.0, 34.0, 31.5, 32.5]), // AlignedDotPlot + FloatingBar check
        ],
    )
    .unwrap();
    doc.add_data_sheet(col_ds).unwrap();
    let mut g_col = GraphSheet::new_uninitialized_for_data("g-col", doc.data_sheet(&SheetId::new("d-col")).unwrap()).unwrap();
    let palette = PaletteId::OkabeIto;
    g_col.spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        fill_color: palette.color_at(0).with_alpha(120),
        stroke_color: palette.color_at(0),
        show_outliers: true,
        show_all_points: false,
    };
    g_col.spec.series[1].gdo = GraphicalDataObject::Violin {
        fill_color: palette.color_at(1).with_alpha(120),
        stroke_color: palette.color_at(1),
        clip_to_observed_range: true,
        show_median_and_quartiles: true,
        half_violin_with_points: false,
    };
    g_col.spec.series[2].gdo = GraphicalDataObject::Violin {
        fill_color: palette.color_at(2).with_alpha(120),
        stroke_color: palette.color_at(2),
        clip_to_observed_range: false,
        show_median_and_quartiles: true,
        half_violin_with_points: true,
    };
    g_col.spec.series[3].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::GeometricMean,
        fill_color: palette.color_at(3).with_alpha(180),
        border_color: palette.color_at(3),
        border_width_pt: 1.0,
        replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
    };
    g_col.spec.series[4].gdo = GraphicalDataObject::FloatingBar {
        summary: Some(SummaryMeasure::Median),
        fill_color: palette.color_at(4).with_alpha(180),
        border_color: palette.color_at(4),
        border_width_pt: 1.0,
    };

    let scene1 = compile_graph(&g_col, &doc).unwrap();
    let scene2 = compile_graph(&g_col, &doc).unwrap();
    assert_eq!(scene1.primitives, scene2.primitives, "deterministic beeswarm and KDE violin must compile identically");
    assert!(all_points_finite(&scene1));

    // Verify Paired BeforeAfterLines + AlignedDotPlot + Nested table
    let mut paired = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 4).unwrap();
    for r in 0..4 {
        paired.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
        paired.data_sets[1].cells[r][0] = Cell::number(18.0 + (r as f64) * 1.5);
    }
    doc.add_data_sheet(DataSheet::new("d-paired", "Paired", TableArchetype::Column(paired)).unwrap()).unwrap();
    let g_paired = GraphSheet::new_uninitialized_for_data("g-paired", doc.data_sheet(&SheetId::new("d-paired")).unwrap()).unwrap();
    let s_paired = compile_graph(&g_paired, &doc).unwrap();
    assert!(all_points_finite(&s_paired));

    let mut nested = NestedTable::new(2, 3, 3).unwrap();
    for (g, group) in nested.groups.iter_mut().enumerate() {
        for (r, row) in group.cells.iter_mut().enumerate() {
            for (b, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(20.0 + (g * 15 + b * 2 + r) as f64);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("d-nested", "Nested", TableArchetype::Nested(nested)).unwrap()).unwrap();
    let mut g_nested = GraphSheet::new_uninitialized_for_data("g-nested", doc.data_sheet(&SheetId::new("d-nested")).unwrap()).unwrap();
    g_nested.spec.series[0].gdo =
        GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Median, marker: MarkerStyle::default(), show_crossbar: true };
    let s_nested = compile_graph(&g_nested, &doc).unwrap();
    assert!(all_points_finite(&s_nested));

    // Grouped arrangements: Interleaved, Separated, Stacked
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
    grp.row_titles = vec![String::from("Day 1"), String::from("Day 7")];
    grp.data_sets[0].title = String::from("Control");
    grp.data_sets[1].title = String::from("Drug");
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            *row = vec![Cell::number(10.0 + (c * 12 + r * 5) as f64), Cell::number(12.0 + (c * 12 + r * 5) as f64)];
        }
    }
    doc.add_data_sheet(DataSheet::new("d-grp", "Grouped", TableArchetype::Grouped(grp)).unwrap()).unwrap();
    let mut g_grp = GraphSheet::new_uninitialized_for_data("g-grp", doc.data_sheet(&SheetId::new("d-grp")).unwrap()).unwrap();
    g_grp.spec.grouped_arrangement = GroupedArrangement::Interleaved;
    let s_int = compile_graph(&g_grp, &doc).unwrap();
    g_grp.spec.grouped_arrangement = GroupedArrangement::Separated;
    let s_sep = compile_graph(&g_grp, &doc).unwrap();
    g_grp.spec.grouped_arrangement = GroupedArrangement::Stacked;
    let s_stk = compile_graph(&g_grp, &doc).unwrap();
    assert!(all_points_finite(&s_int) && all_points_finite(&s_sep) && all_points_finite(&s_stk));
    assert_ne!(s_int.primitives, s_sep.primitives);
    assert_ne!(s_int.primitives, s_stk.primitives);
}

#[test]
fn live_pairwise_brackets_auto_stacked_and_formatted_from_anova_results() {
    let mut doc = ProjectDocument::new("Brackets").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 5).unwrap();
    let groups = [
        [10.0, 11.0, 10.5, 9.8, 10.2],  // group 0
        [10.3, 10.8, 10.4, 10.1, 10.5], // group 1 (not significant vs 0)
        [18.0, 19.2, 17.8, 18.6, 18.9], // group 2 (highly significant vs 0)
        [27.0, 28.5, 26.8, 27.9, 28.1], // group 3 (highly significant vs 0 and 2)
    ];
    for (c, vals) in groups.iter().enumerate() {
        col.data_sets[c].title = format!("Arm {}", c + 1);
        for (r, &v) in vals.iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    doc.add_data_sheet(DataSheet::new("d-anova", "Arms", TableArchetype::Column(col)).unwrap()).unwrap();

    let mut anova_spec = AnalysisSpec::new(
        "res-anova",
        "d-anova",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::TukeyHsd,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    anova_spec.p_value_format = PValueFormat::Apa;
    anova_spec.confidence_level = ConfidenceLevel::DEFAULT_95;

    let anova_res = curvebook_stats::run_analysis(doc.data_sheet(&SheetId::new("d-anova")).unwrap(), &anova_spec).unwrap();
    assert!(!anova_res.pairwise_comparisons.is_empty());
    doc.add_result_sheet(anova_res).unwrap();

    let mut graph = GraphSheet::new_uninitialized_for_data("g-anova", doc.data_sheet(&SheetId::new("d-anova")).unwrap()).unwrap();
    graph.spec.frame_preset = FramePreset::OpenL;
    let bracket = |group_a, group_b, style, label_mode| PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-anova"),
        group_a,
        group_b,
        style,
        label_mode,
        hide_if_non_significant: true,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: Some(14.0),
        cells: None,
    };
    let overall = bracket(0, 3, BracketStyle::CurlyBrace, BracketLabelMode::Custom(String::from("Overall **")));
    graph.spec.comparisons = vec![
        // ns pair with hide_if_non_significant = true (should be omitted!)
        bracket(0, 1, BracketStyle::FlatLine, BracketLabelMode::SummaryStars),
        // Significant overlapping comparisons spanning [0..2], [2..3], and outer [0..3]
        bracket(0, 2, BracketStyle::Square, BracketLabelMode::NumericPOrQ),
        bracket(2, 3, BracketStyle::HalfTick, BracketLabelMode::SummaryStars),
        PairwiseBracketSpec { hide_if_non_significant: false, stroke_width_pt: 1.1, ..overall },
    ];
    graph.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: curvebook_doc::RectPt::new(60.0, 38.0, 90.0, 20.0),
        markdown: String::from("<b>Tukey</b> HSD"),
        bordered: true,
    });

    let scene = compile_graph(&graph, &doc).unwrap();
    assert!(all_points_finite(&scene));

    // Hidden ns bracket should NOT emit "ns"
    let texts: Vec<(String, f64)> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some((t.rich.plain_text(), t.anchor_pt.y)),
            _ => None,
        })
        .collect();
    assert!(!texts.iter().any(|(s, _)| s == "ns"), "non-significant bracket should have been hidden: {texts:?}");

    // Outer span [0..3] ("Overall **") must be stacked strictly higher (smaller y_pt) than inner [0..2] & [2..3]
    let y_0_2 = texts.iter().find(|(s, _)| s.starts_with("P ")).map(|(_, y)| *y).expect("expected APA P-value bracket label");
    let y_0_3 = texts.iter().find(|(s, _)| s == "Overall **").map(|(_, y)| *y).expect("expected Overall ** bracket label");
    assert!(y_0_3 < y_0_2 - 8.0, "outer bracket [0..3] (y={y_0_3}) must stack above overlapping bracket [0..2] (y={y_0_2})");
}

#[test]
fn frames_thresholds_dual_y2_tick_formats_and_annotations() {
    let mut doc = ProjectDocument::new("Chrome").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4).unwrap();
    for r in 0..4 {
        xy.set_x_cell(r, Cell::number(-2.0 + r as f64)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(1000.0 * (r + 1) as f64);
        xy.data_sets[1].cells[r][0] = Cell::number(0.15 * (r + 1) as f64);
    }
    doc.add_data_sheet(DataSheet::new("d-ch", "Chrome Data", TableArchetype::Xy(xy)).unwrap()).unwrap();

    for preset in [FramePreset::PlainBoxed, FramePreset::OffsetRangeTufte, FramePreset::DualYSecondaryRight, FramePreset::OriginCrossing] {
        let mut g = GraphSheet::new_uninitialized_for_data("g-ch", doc.data_sheet(&SheetId::new("d-ch")).unwrap()).unwrap();
        g.spec.frame_preset = preset;
        g.spec.x_axis.tick_format = TickLabelFormat::Antilog;
        g.spec.y_axis.tick_format = TickLabelFormat::EngineeringSi;
        g.spec.y_axis.thresholds.push(AxisThreshold {
            value: 2000.0,
            shade_to: Some(3000.0),
            color: Rgba8::rgb(200, 50, 50),
            dash_style: LineDashStyle::Dashed,
            stroke_width_pt: 1.0,
            label: Some(String::from("Cutoff")),
        });
        g.spec.series[1].bind_to_right_y2 = true;
        g.spec.annotations = vec![
            GraphAnnotation::Shape {
                kind: AnnotationShapeKind::RoundedRectangle,
                bounds_pt: curvebook_doc::RectPt::new(80.0, 50.0, 40.0, 20.0),
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: 0.8,
                dash: LineDashStyle::Solid,
                fill_color: None,
            },
            GraphAnnotation::LineOrArrow {
                start_pt: (90.0, 70.0),
                end_pt: (120.0, 95.0),
                arrowhead: true,
                dash: LineDashStyle::Solid,
                color: Rgba8::BLACK,
                width_pt: None,
            },
        ];
        let scene = compile_graph(&g, &doc).unwrap();
        assert!(all_points_finite(&scene));
    }

    // Verify RowNumbers tick source on Column graph & ScientificE Y format
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    for (c, ds) in col.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number(5.0 + (c * 3 + r) as f64);
        }
    }
    doc.add_data_sheet(DataSheet::new("d-rn", "RowNums", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut g_rn = GraphSheet::new_uninitialized_for_data("g-rn", doc.data_sheet(&SheetId::new("d-rn")).unwrap()).unwrap();
    g_rn.spec.x_axis.tick_format = TickLabelFormat::Categorical(CategoricalTickSource::RowNumbers);
    g_rn.spec.y_axis.tick_format = TickLabelFormat::ScientificE;
    let s_rn = compile_graph(&g_rn, &doc).unwrap();
    let texts = find_texts(&s_rn);
    assert!(texts.iter().any(|t| t == "1") && texts.iter().any(|t| t == "2"), "expected RowNumbers ticks 1, 2 in {texts:?}");
}

#[test]
fn model_equation_box_live_refresh_across_xy_and_column_graphs() {
    let mut doc = ProjectDocument::new("LiveEq").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    for (r, (x, y)) in [(-8.0, 8.0), (-7.0, 20.0), (-6.0, 52.0), (-5.0, 84.0), (-4.0, 96.0), (-3.0, 99.0)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let xy_ds = DataSheet::new("ds-xy", "Dose", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(xy_ds.clone()).unwrap();

    let nl_spec =
        AnalysisSpec::new("res-nl", "ds-xy", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))
            .unwrap();
    let nl_res = execute_analysis(&nl_spec, &xy_ds, &HookContext::default()).unwrap();
    assert_eq!(nl_res.status, ResultStatus::UpToDate);
    doc.add_result_sheet(nl_res).unwrap();

    let lin_spec = AnalysisSpec::new("res-lin", "ds-xy", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    let mut lin_res = ResultSheet::new(lin_spec).unwrap();
    lin_res.status = ResultStatus::UpToDate;
    lin_res.scalars = vec![
        ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: 14.5, units: None },
        ResultScalarEntry { key: String::from("YIntercept"), data_set_index: Some(0), value: 3.25, units: None },
    ];
    doc.add_result_sheet(lin_res).unwrap();

    let mut g = GraphSheet::new_uninitialized_for_data("g-eq", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    g.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-nl"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(90.0, 40.0, 230.0, 54.0),
        font_size_pt: 9.0,
        bordered: true,
    });
    g.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-lin"),
        data_set_index: 0,
        mode: EquationDisplayMode::Symbolic,
        bounds_pt: DocRectPt::new(90.0, 105.0, 160.0, 24.0),
        font_size_pt: 8.5,
        bordered: false,
    });

    let scene_before = compile_graph(&g, &doc).unwrap();
    assert!(all_points_finite(&scene_before));
    let texts_before = find_texts(&scene_before).join(" | ");
    assert!(texts_before.contains("Slope") && texts_before.contains("Intercept"), "symbolic linear missing: {texts_before}");
    assert!(!texts_before.contains("777"), "sentinel should not exist before mutation: {texts_before}");

    // Mutate Top scalar directly without touching GraphSpec and re-compile -> live refresh!
    let top_entry =
        doc.result_sheets.iter_mut().find(|r| r.id == SheetId::new("res-nl")).unwrap().scalars.iter_mut().find(|s| s.key == "Top").unwrap();
    top_entry.value = 777.0;

    let scene_after = compile_graph(&g, &doc).unwrap();
    assert!(all_points_finite(&scene_after));
    let texts_after = find_texts(&scene_after).join(" | ");
    assert!(texts_after.contains("777"), "live scalar refresh failed: {texts_after}");

    // Column family also compiles ModelEquation annotations via xy::render_legend_and_annotations.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    for (c, ds) in col.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number((c * 3 + r + 1) as f64);
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-col", "Groups", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut g_col = GraphSheet::new_uninitialized_for_data("g-col", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
    g_col.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-lin"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(80.0, 40.0, 160.0, 26.0),
        font_size_pt: 9.0,
        bordered: true,
    });
    let col_scene = compile_graph(&g_col, &doc).unwrap();
    assert!(all_points_finite(&col_scene));
    let col_texts = find_texts(&col_scene).join(" | ");
    assert!(col_texts.contains("14.5"), "col_texts={col_texts}");
    assert!(col_texts.contains("3.25"), "col_texts={col_texts}");
}

#[test]
fn auto_legend_stays_outside_plot_rect_for_dose_response_and_column_labels() {
    // 1. XY dose-response curve with realistic series titles (>8 chars) on default 360x260 canvas.
    let mut xy = XyTable::new(SubcolumnMode::Single, 3, 5).unwrap();
    for (i, t) in ["Wild-Type", "Variant R1", "Compound A (10 uM)"].into_iter().enumerate() {
        xy.data_sets[i].title = String::from(t);
    }
    for (row, x) in [-9.0, -8.0, -7.0, -6.0, -5.0].into_iter().enumerate() {
        xy.x_cells[row] = vec![Cell::number(x)];
        xy.data_sets[0].cells[row] = vec![Cell::number(10.0 + (row as f64) * 20.0)];
        xy.data_sets[1].cells[row] = vec![Cell::number(12.0 + (row as f64) * 16.0)];
        xy.data_sets[2].cells[row] = vec![Cell::number(8.0 + (row as f64) * 12.0)];
    }
    let ds = DataSheet::new("ds-dose", "Dose-Response", TableArchetype::Xy(xy)).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();
    let mut graph = GraphSheet::new_uninitialized_for_data("g-dose", &ds).unwrap();
    graph.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    graph.spec.legend = curvebook_doc::LegendSpec { visible: true, position_pt: None, bordered: true, ..curvebook_doc::LegendSpec::default() };

    let scene = compile_graph(&graph, &doc).unwrap();
    assert_legend_outside_plot(&scene, 0.0, "XY dose-response");
    for expected in ["Wild-Type", "Variant R1", "Compound A (10 uM)"] {
        let label_x = scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Text(t) if t.rich.plain_text() == expected => Some(t.anchor_pt.x),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing legend label {expected}"));
        assert!(label_x > scene.plot_rect_pt.right(), "legend label {expected} overlapped plot: x={label_x:.1}");
    }

    // 2. Very long label still scales gently to stay outside-right without overlapping or truncating.
    let long_label = "Compound A + 100 nM Inhibitor B";
    graph.spec.series[2].legend_label = Some(String::from(long_label));
    let long_scene = compile_graph(&graph, &doc).unwrap();
    assert_legend_outside_plot(&long_scene, 0.0, "long");
    assert!(find_texts(&long_scene).iter().any(|t| t == long_label), "long legend label must not be truncated");

    // 3. Column graph with multi-word group titles also keeps auto legend outside-right.
    let ds_col = col_sheet("ds-col-leg", "Groups", &[("Vehicle Control", &[5.0, 6.0, 7.0]), ("Inhibitor 100 nM", &[15.0, 16.0, 17.0])]).unwrap();
    doc.add_data_sheet(ds_col.clone()).unwrap();
    let mut g_col = GraphSheet::new_uninitialized_for_data("g-col-leg", &ds_col).unwrap();
    g_col.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    g_col.spec.legend = curvebook_doc::LegendSpec { visible: true, position_pt: None, bordered: true, ..curvebook_doc::LegendSpec::default() };
    assert_legend_outside_plot(&compile_graph(&g_col, &doc).unwrap(), 0.0, "column");
}

#[test]
fn auto_legend_respects_parts_of_whole_horizontal_overlays_grouped_and_y2() {
    use curvebook_doc::PartsOfWholeTable;

    let mut doc = ProjectDocument::default();
    let bordered_legend = curvebook_doc::LegendSpec { visible: true, position_pt: None, bordered: true, ..curvebook_doc::LegendSpec::default() };

    // 1. Parts-of-Whole: formatted "Name (XX.X%)" legend must fit outside-right at full font size.
    let mut pow = PartsOfWholeTable::new(1, 2).unwrap();
    pow.slice_labels = vec![String::from("Responder"), String::from("Non-responder")];
    pow.data_sets[0].cells = vec![vec![Cell::number(65.0)], vec![Cell::number(35.0)]].into();
    let ds_pow = DataSheet::new("ds-pow", "Response", TableArchetype::PartsOfWhole(pow)).unwrap();
    doc.add_data_sheet(ds_pow.clone()).unwrap();
    let mut g_pow = GraphSheet::new_uninitialized_for_data("g-pow", &ds_pow).unwrap();
    g_pow.spec.legend = bordered_legend;
    assert_legend_outside_plot(&compile_graph(&g_pow, &doc).unwrap(), 0.0, "PoW");

    // 2. Grouped table with empty `spec.series` still reserves right margin for auto-built legend items.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 2).unwrap();
    grp.data_sets[0].title = String::from("Wild-Type");
    grp.data_sets[1].title = String::from("Mutant K1");
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number((c * 5 + r + 10) as f64);
        }
    }
    let ds_grp = DataSheet::new("ds-grp-empty-series", "Grouped", TableArchetype::Grouped(grp)).unwrap();
    doc.add_data_sheet(ds_grp.clone()).unwrap();
    let mut g_grp = GraphSheet::new_uninitialized_for_data("g-grp-empty-series", &ds_grp).unwrap();
    g_grp.spec.series.clear();
    g_grp.spec.legend = bordered_legend;
    assert_legend_outside_plot(&compile_graph(&g_grp, &doc).unwrap(), 0.0, "grouped");

    // 3. Horizontal grouped chart with brackets/CLD offsets auto legend past the overlay band.
    let mut g_horiz = GraphSheet::new_uninitialized_for_data("g-grp-horiz", &ds_grp).unwrap();
    g_horiz.spec.orientation = CartesianOrientation::Horizontal;
    g_horiz.spec.legend = bordered_legend;
    assert_legend_outside_plot(&compile_graph(&g_horiz, &doc).unwrap(), 0.0, "horizontal");

    // 4. Dual-Y2 XY chart places auto legend outside-right past the Y2 axis band.
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
    xy.data_sets[0].title = String::from("Signal A");
    xy.data_sets[1].title = String::from("Signal B");
    for r in 0..3 {
        xy.x_cells[r] = vec![Cell::number((r + 1) as f64)];
        xy.data_sets[0].cells[r] = vec![Cell::number((r + 1) as f64 * 10.0)];
        xy.data_sets[1].cells[r] = vec![Cell::number((r + 1) as f64 * 2.0)];
    }
    let ds_y2 = DataSheet::new("ds-y2-leg", "Dual Y2", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(ds_y2.clone()).unwrap();
    let mut g_y2 = GraphSheet::new_uninitialized_for_data("g-y2-leg", &ds_y2).unwrap();
    g_y2.spec.y2_axis = Some(curvebook_doc::AxisSpec::linear("Y2"));
    g_y2.spec.series[1].bind_to_right_y2 = true;
    g_y2.spec.legend = bordered_legend;
    assert_legend_outside_plot(&compile_graph(&g_y2, &doc).unwrap(), 48.0, "dual-Y2");
}

#[test]
fn partial_unconverged_xy_graph_omits_bad_curve_tags_legend_summary_and_equation() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_chart::{CompileOptions, FitSummarySpec, compile_graph_with_options};

    let xs = [0.0_f64, 1.0, 2.0, 4.0, 8.0, 12.0];
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, xs.len())?;
    xy.data_sets[0].title = String::from("ConvergedCurve");
    xy.data_sets[1].title = String::from("BrokenCurve");
    for (r, &x) in xs.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x))?;
        xy.data_sets[0].cells[r][0] = Cell::number(10.0 + 90.0 * (-0.35 * x).exp());
        if r < 2 {
            xy.data_sets[1].cells[r][0] = Cell::number(40.0 + 5.0 * x);
        }
    }
    let ds = DataSheet::new(SheetId::new("xy-partial"), "PartialXY", TableArchetype::Xy(xy))?;
    let nl_spec = NonlinearFitSpec { profile_likelihood_ci: false, ..NonlinearFitSpec::new("one_phase_decay") };
    let an_spec = AnalysisSpec::new(SheetId::new("fit-partial"), ds.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl_spec)))?;
    let res = execute_analysis(&an_spec, &ds, &HookContext::default())?;
    assert_eq!(res.status, ResultStatus::UpToDate);
    assert!(res.fitted_curves[0].converged && !res.fitted_curves[1].converged && res.fitted_curves[1].points.is_empty());

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-partial"), &ds)?;
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    for s in &mut gs.spec.series {
        s.show_raw_data = true;
        s.gdo = GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle::default()),
            line: None,
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
        s.regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: res.id.clone(),
            sample_segments: 256,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: true,
        });
    }
    gs.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: res.id.clone(),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(80.0, 30.0, 220.0, 36.0),
        font_size_pt: 8.5,
        bordered: false,
    });
    gs.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: res.id.clone(),
        data_set_index: 1,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(80.0, 74.0, 220.0, 36.0),
        font_size_pt: 8.5,
        bordered: false,
    });

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds)?;
    doc.add_result_sheet(res.clone())?;
    doc.add_graph_sheet(gs.clone())?;

    let options = CompileOptions { fit_summary: FitSummarySpec { enabled: true, ..FitSummarySpec::default() } };
    let scene = compile_graph_with_options(&gs, &doc, &options)?;
    assert!(scene.warnings.iter().any(|w| w.code == "unconverged_fitted_curve"), "expected unconverged warning: {:?}", scene.warnings);
    // Raw data markers must remain visible for both datasets (6 points + 2 points = 8).
    assert_eq!(scene.plotted_points.iter().filter(|p| p.source_cell.col == 0).count(), 6);
    assert_eq!(scene.plotted_points.iter().filter(|p| p.source_cell.col == 1).count(), 2);

    // Legend tags unconverged series with `[Not converged]` and leaves converged label clean.
    let texts = super::common::scene_texts(&scene);
    assert!(texts.iter().any(|t| t == "ConvergedCurve"), "expected clean converged legend label in {texts:?}");
    assert!(texts.iter().any(|t| t == "BrokenCurve [Not converged]"), "expected [Not converged] legend label in {texts:?}");
    assert!(texts.iter().any(|t| t.contains("Did not converge")), "expected Fit Summary 'Did not converge' in {texts:?}");
    assert!(texts.iter().any(|t| t.contains("(Fit did not converge)")), "expected Equation Box placeholder in {texts:?}");

    // Fit summary entries must NOT leak pooled R² onto the failed series.
    let summary_entries = curvebook_chart::fit_summary::extract_fit_summary_entries(&gs, &doc, 4);
    assert_eq!(summary_entries.len(), 2);
    assert!(summary_entries[0].converged && !summary_entries[0].metrics.is_empty());
    assert!(!summary_entries[1].converged && summary_entries[1].metrics.is_empty(), "failed entry leaked metrics: {:?}", summary_entries[1].metrics);

    // Equation resolution returns Some(TeX) for converged DS0 and None for unconverged DS1.
    assert!(curvebook_chart::equation_box::resolve_model_equation_tex(&doc, &res.id, 0, EquationDisplayMode::Substituted).is_some());
    assert!(curvebook_chart::equation_box::resolve_model_equation_tex(&doc, &res.id, 1, EquationDisplayMode::Substituted).is_none());
    Ok(())
}

#[test]
fn fa_sec09_07_horizontal_column_and_grouped_before_after() -> TestResult {
    // 1. Horizontal ColumnTable with BoxAndWhisker, Violin, BeforeAfterLines, CLD labels, brackets, and Y2 warning.
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 5)?;
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Treated");
    for r in 0..5 {
        col.data_sets[0].cells[r][0] = Cell::number(10.0 + (r as f64) * 2.0);
        col.data_sets[1].cells[r][0] = Cell::number(20.0 + (r as f64) * 2.5);
    }
    let ds = DataSheet::new(SheetId::new("col-h"), "HCol", TableArchetype::Column(col))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    let mut anova_res =
        ResultSheet::new(AnalysisSpec::new(SheetId::new("res-anova"), ds.id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))?)?;
    anova_res.status = ResultStatus::UpToDate;
    anova_res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("Ctrl"),
        label_b: String::from("Treated"),
        estimate_diff: Some(-10.0),
        raw_p_or_q: 0.002,
        is_fdr_q: false,
        significant: true,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    doc.add_result_sheet(anova_res.clone())?;

    for (gdo, expect_y2_warn) in [
        (
            GraphicalDataObject::BoxAndWhisker {
                whiskers: WhiskerMethod::MinToMax,
                fill_color: Rgba8::rgb(100, 150, 200),
                stroke_color: Rgba8::BLACK,
                show_outliers: true,
                show_all_points: false,
            },
            true,
        ),
        (
            GraphicalDataObject::Violin {
                fill_color: Rgba8::rgb(100, 200, 150),
                stroke_color: Rgba8::BLACK,
                clip_to_observed_range: false,
                show_median_and_quartiles: true,
                half_violin_with_points: false,
            },
            false,
        ),
        (
            GraphicalDataObject::BeforeAfterLines {
                marker: Some(MarkerStyle {
                    shape: MarkerShape::Circle,
                    size_pt: 5.0,
                    fill_mode: MarkerFillMode::Filled,
                    fill_color: Rgba8::BLACK,
                    stroke_color: Rgba8::WHITE,
                    stroke_width_pt: 0.75,
                }),
                line_color: Rgba8::BLACK,
                stroke_width_pt: 1.0,
            },
            false,
        ),
    ] {
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-h"), &ds)?;
        gs.spec.orientation = curvebook_doc::CartesianOrientation::Horizontal;
        gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(anova_res.id.clone()));
        gs.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsAndCompactLetterDisplay;
        gs.spec.comparisons = vec![PairwiseBracketSpec {
            result_sheet_id: anova_res.id.clone(),
            group_a: 0,
            group_b: 1,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::Custom(String::from("*")),
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 9.0,
            bracket_step_pt: Some(14.0),
            cells: None,
        }];
        for (idx, s) in gs.spec.series.iter_mut().enumerate() {
            s.gdo = gdo.clone();
            if expect_y2_warn && idx == 1 {
                s.bind_to_right_y2 = true;
            }
        }
        let scene = compile_graph(&gs, &doc)?;
        assert!(all_points_finite(&scene));
        assert!(
            scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { clip: Some(_), .. })),
            "horizontal {gdo:?} produced no clipped geometry"
        );
        let texts = scene_texts(&scene);
        assert!(texts.iter().any(|t| t == "*"), "horizontal bracket label missing: {texts:?}");
        assert!(texts.iter().any(|t| t == "a") && texts.iter().any(|t| t == "b"), "horizontal CLD labels missing: {texts:?}");
        if expect_y2_warn {
            assert!(scene.warnings.iter().any(|w| w.code == "horizontal_y2_unsupported"));
        }
    }

    // 2. Grouped BeforeAfterLines across Interleaved & Separated (Vertical & Horizontal), plus invalid Nested warning.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2)?;
    grp.row_titles = vec![String::from("Week 1"), String::from("Week 2")];
    grp.data_sets[0].title = String::from("Vehicle");
    grp.data_sets[1].title = String::from("Drug");
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (k, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r * 10 + c * 5 + k) as f64);
            }
        }
    }
    let grp_ds = DataSheet::new(SheetId::new("grp-ba"), "Grouped BA", TableArchetype::Grouped(grp))?;
    doc.add_data_sheet(grp_ds.clone())?;

    for arr in [GroupedArrangement::Interleaved, GroupedArrangement::Separated] {
        for orient in [curvebook_doc::CartesianOrientation::Vertical, curvebook_doc::CartesianOrientation::Horizontal] {
            let mut g_ba = GraphSheet::new_uninitialized_for_data(SheetId::new("g-gba"), &grp_ds)?;
            g_ba.spec.grouped_arrangement = arr;
            g_ba.spec.orientation = orient;
            for s in &mut g_ba.spec.series {
                s.gdo = GraphicalDataObject::BeforeAfterLines { marker: None, line_color: Rgba8::BLACK, stroke_width_pt: 1.2 };
            }
            let scene = compile_graph(&g_ba, &doc)?;
            let connector_lines = scene
                .primitives
                .iter()
                .filter(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() == 2))
                .count();
            assert!(connector_lines >= 3, "expected before-after lines for {arr:?}/{orient:?}, got {connector_lines}");
        }
    }

    let mut nested = NestedTable::new(2, 2, 2)?;
    for (g, group) in nested.groups.iter_mut().enumerate() {
        for (r, row) in group.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(5.0 + (g * 4 + s * 2 + r) as f64);
            }
        }
    }
    let nest_ds = DataSheet::new(SheetId::new("nest-ba"), "Nested BA", TableArchetype::Nested(nested))?;
    doc.add_data_sheet(nest_ds.clone())?;
    let mut g_nest = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nest"), &nest_ds)?;
    for s in &mut g_nest.spec.series {
        s.gdo = GraphicalDataObject::BeforeAfterLines { marker: None, line_color: Rgba8::BLACK, stroke_width_pt: 1.0 };
    }
    let nest_scene = compile_graph(&g_nest, &doc)?;
    assert!(
        nest_scene.warnings.iter().any(|w| w.code == "unsupported_before_after_pairing"),
        "expected unsupported_before_after_pairing for Nested table, got {:?}",
        nest_scene.warnings
    );
    Ok(())
}

#[test]
fn fa_sec09_08_presummarized_bounds_hinges_log_clip_and_reversed_violin() -> TestResult {
    // 1. Pre-summarized BoxAndWhisker, Violin, FloatingBar with y_error_bars: None AND swapped [upper, center, lower].
    let mut grp = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 2, 1)?;
    grp.row_titles = vec![String::from("Group1")];
    // Series 0: normal [center=30, lower=10, upper=50]
    grp.data_sets[0].cells[0] = vec![Cell::number(30.0), Cell::number(10.0), Cell::number(50.0)];
    // Series 1: swapped [center=30, upper=50, lower=10] — must sort bounds without degenerate/inverted box
    grp.data_sets[1].cells[0] = vec![Cell::number(30.0), Cell::number(50.0), Cell::number(10.0)];
    let ds = DataSheet::new(SheetId::new("grp-pre"), "PreSum", TableArchetype::Grouped(grp))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    for gdo in [
        GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::MinToMax,
            fill_color: Rgba8::rgb(120, 120, 220),
            stroke_color: Rgba8::BLACK,
            show_outliers: false,
            show_all_points: false,
        },
        GraphicalDataObject::Violin {
            fill_color: Rgba8::rgb(120, 220, 120),
            stroke_color: Rgba8::BLACK,
            clip_to_observed_range: false,
            show_median_and_quartiles: true,
            half_violin_with_points: false,
        },
        GraphicalDataObject::FloatingBar {
            summary: Some(SummaryMeasure::Mean),
            fill_color: Rgba8::rgb(220, 140, 120),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
        },
    ] {
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-pre"), &ds)?;
        for s in &mut gs.spec.series {
            s.gdo = gdo.clone();
            s.y_error_bars = None;
        }
        let scene = compile_graph(&gs, &doc)?;
        // Boxes / violins / floating bars must span measurable Y height (> 20pt), not 0pt line!
        let max_poly_height = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } => {
                    let ys: Vec<f64> = path
                        .commands
                        .iter()
                        .filter_map(|c| match c {
                            PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                            _ => None,
                        })
                        .collect();
                    let min_y = ys.iter().copied().fold(f64::INFINITY, f64::min);
                    let max_y = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    Some((max_y - min_y).max(0.0))
                }
                _ => None,
            })
            .fold(0.0_f64, f64::max);
        assert!(max_poly_height > 20.0, "pre-summarized bounds collapsed to height={max_poly_height} for {gdo:?}");
    }

    // 2. Log10 BoxAndWhisker & FloatingBar with non-positive lower bound emit log_axis_floor_clip.
    let mut neg_grp = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 1)?;
    neg_grp.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(-2.0), Cell::number(50.0)];
    let neg_ds = DataSheet::new(SheetId::new("grp-neg"), "NegBounds", TableArchetype::Grouped(neg_grp))?;
    doc.add_data_sheet(neg_ds.clone())?;
    for gdo in [
        GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::MinToMax,
            fill_color: Rgba8::rgb(80, 120, 200),
            stroke_color: Rgba8::BLACK,
            show_outliers: false,
            show_all_points: false,
        },
        GraphicalDataObject::FloatingBar {
            summary: Some(SummaryMeasure::Mean),
            fill_color: Rgba8::rgb(80, 120, 200),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
        },
    ] {
        let mut gs_log = GraphSheet::new_uninitialized_for_data(SheetId::new("g-log-clip"), &neg_ds)?;
        gs_log.spec.y_axis.segments[0].scale = AxisScale::Log10;
        gs_log.spec.y_axis.segments[0].min = Some(1.0);
        gs_log.spec.y_axis.segments[0].max = Some(100.0);
        gs_log.spec.series[0].gdo = gdo;
        gs_log.spec.series[0].y_error_bars = None;
        let scene = compile_graph(&gs_log, &doc)?;
        assert!(scene.warnings.iter().any(|w| w.code == "log_axis_floor_clip"), "expected log_axis_floor_clip warning, got {:?}", scene.warnings);
    }

    // 3. Reversed Y-axis Violin renders full KDE polygon (Closed path with > 10 vertices), on both Linear & Log10.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 6)?;
    for (r, v) in [2.0, 5.0, 10.0, 20.0, 40.0, 80.0].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let col_ds = DataSheet::new(SheetId::new("col-vio"), "ViolinRev", TableArchetype::Column(col))?;
    doc.add_data_sheet(col_ds.clone())?;
    for (scale, min_v, max_v) in [(AxisScale::Linear, 100.0, 0.0), (AxisScale::Log10, 100.0, 1.0)] {
        let mut gs_rev = GraphSheet::new_uninitialized_for_data(SheetId::new("g-rev"), &col_ds)?;
        gs_rev.spec.y_axis.segments[0].scale = scale;
        gs_rev.spec.y_axis.segments[0].min = Some(min_v);
        gs_rev.spec.y_axis.segments[0].max = Some(max_v);
        gs_rev.spec.series[0].gdo = GraphicalDataObject::Violin {
            fill_color: Rgba8::rgb(0, 158, 115),
            stroke_color: Rgba8::BLACK,
            clip_to_observed_range: false,
            show_median_and_quartiles: true,
            half_violin_with_points: false,
        };
        let scene = compile_graph(&gs_rev, &doc)?;
        let has_kde_polygon = scene.primitives.iter().any(|p| {
            matches!(
                p,
                ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. }
                    if path.commands.len() > 10 && matches!(path.commands.last(), Some(PathCmd::Close))
            )
        });
        assert!(has_kde_polygon, "reversed {scale:?} violin failed to emit multi-vertex closed KDE contour");
    }
    Ok(())
}

pub(crate) type TestRes<T = ()> = Result<T, Box<dyn Error>>;

pub(crate) fn make_doc(name: &str) -> TestRes<ProjectDocument> {
    Ok(ProjectDocument::new(name)?)
}

pub(crate) fn find_label_y(scene: &ChartScene, label: &str) -> Option<f64> {
    scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Text(t) if t.rich.plain_text() == label => Some(t.anchor_pt.y),
        _ => None,
    })
}

pub(crate) fn solid_fill_path_count(scene: &ChartScene) -> usize {
    scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), .. })).count()
}

fn compile_beeswarm_n(n: usize, uniform_val: Option<f64>) -> TestRes<ChartScene> {
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, n)?;
    table.data_sets[0].title = String::from("Group A");
    table.data_sets[1].title = String::from("Group B");
    for r in 0..n {
        let va = uniform_val.unwrap_or(10.0 + ((r % 37) as f64) * 0.4 + ((r % 7) as f64) * 0.05);
        let vb = uniform_val.unwrap_or(25.0 + ((r % 29) as f64) * 0.3);
        table.data_sets[0].cells[r][0] = Cell::number(va);
        table.data_sets[1].cells[r][0] = Cell::number(vb);
    }

    let ds = DataSheet::new(SheetId::new("col_bs"), "Beeswarm", TableArchetype::Column(table))?;
    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g_bs"), &ds)?;
    graph.initialized = true;
    graph.spec.kind = GraphKind::Column;
    let mut doc = make_doc("Beeswarm")?;
    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(graph.clone())?;
    Ok(compile_graph(&graph, &doc)?)
}

#[test]
fn r1_s08_03_beeswarm_scaling_is_subquadratic_and_bounded() -> TestRes {
    let _warm = compile_beeswarm_n(120, None)?;

    let t0 = Instant::now();
    for _ in 0..3 {
        let s = compile_beeswarm_n(500, None)?;
        assert_eq!(s.plotted_points.len(), 1000);
    }
    let dt_500 = t0.elapsed().as_secs_f64();

    let t1 = Instant::now();
    for _ in 0..3 {
        let s = compile_beeswarm_n(2000, None)?;
        assert_eq!(s.plotted_points.len(), 4000);
    }
    let dt_2000 = t1.elapsed().as_secs_f64();

    // 4x input scaling under quadratic O(N^2) yields ~16x runtime; sweep-line must stay < 8x.
    let ratio = dt_2000 / dt_500.max(1e-4);
    assert!(ratio < 8.0, "expected subquadratic scaling for beeswarm (dt_500={dt_500:.4}s, dt_2000={dt_2000:.4}s, ratio={ratio:.2})");

    // Dense identical-Y points exceeding marker cap must complete quickly, warn, and stay deterministic.
    let t2 = Instant::now();
    let capped_a = compile_beeswarm_n(10_000, Some(42.0))?;
    let elapsed_capped = t2.elapsed().as_secs_f64();
    let capped_b = compile_beeswarm_n(10_000, Some(42.0))?;
    assert!(elapsed_capped < 2.0, "capped beeswarm took too long: {elapsed_capped:.3}s");
    assert_eq!(capped_a.primitives, capped_b.primitives, "beeswarm layout must remain deterministic");
    assert_eq!(capped_a.plotted_points.len(), 4_096 * 2, "each group should be bounded cleanly to MAX_REPLICATE_MARKERS");
    assert_eq!(
        capped_a.warnings.iter().filter(|w| w.code == "replicate_markers_capped").count(),
        1,
        "replicate_markers_capped warning should be emitted once"
    );
    Ok(())
}

fn build_three_group_bracket_doc(status: ResultStatus) -> TestRes<(ProjectDocument, GraphSheet)> {
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    table.data_sets[0].title = String::from("Control");
    table.data_sets[1].title = String::from("Low Dose");
    table.data_sets[2].title = String::from("High Dose");
    let vals = [[10.0, 11.0, 9.5, 10.5], [14.0, 15.0, 13.5, 14.5], [22.0, 23.0, 21.5, 22.5]];
    for (c, col_vals) in vals.iter().enumerate() {
        for (r, &v) in col_vals.iter().enumerate() {
            table.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("col_1"), "Arms", TableArchetype::Column(table))?;
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.kind = GraphKind::Column;

    let anova_spec = AnalysisSpec::new(
        SheetId::new("res_anova"),
        SheetId::new("col_1"),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec::default(),
            ..OneWayAnovaSpec::default()
        }),
    )?;
    let mut res = ResultSheet::new(anova_spec)?;
    res.status = status;
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 2,
        label_a: String::from("Control"),
        label_b: String::from("High Dose"),
        estimate_diff: Some(-12.0),
        raw_p_or_q: 0.002,
        is_fdr_q: false,
        significant: true,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });

    spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res_anova"),
        group_a: 0,
        group_b: 2,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::NumericPOrQ,
        hide_if_non_significant: true,
        stroke_width_pt: 1.0,
        font_size_pt: 8.0,
        bracket_step_pt: Some(14.0),
        cells: None,
    });

    let mut doc = make_doc("Brackets")?;
    doc.add_data_sheet(ds)?;
    doc.add_result_sheet(res)?;
    let graph = GraphSheet {
        id: SheetId::new("g_1"),
        title: String::from("Arms"),
        initialized: true,
        spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.add_graph_sheet(graph.clone())?;
    Ok((doc, graph))
}

#[test]
fn r1_s08_07_missing_comparison_group_warns_and_skips_instead_of_misattaching() -> TestRes {
    let (doc, mut graph) = build_three_group_bracket_doc(ResultStatus::UpToDate)?;
    let visible_scene = compile_graph(&graph, &doc)?;
    let visible_texts = scene_texts(&visible_scene);
    assert!(visible_texts.iter().any(|t| t.contains("0.002")), "expected p-value bracket label when both groups are plotted: {visible_texts:?}");
    assert!(!visible_scene.warnings.iter().any(|w| w.code == "missing_comparison_group"));

    // Hide the first group ("Control", X position 1.0) so group 0 is missing from plotted bounds.
    graph.spec.x_axis.segments[0].min = Some(1.5);
    graph.spec.x_axis.segments[0].max = Some(3.5);
    let hidden_scene = compile_graph(&graph, &doc)?;
    let hidden_texts = scene_texts(&hidden_scene);
    assert!(!hidden_texts.iter().any(|t| t.contains("0.002")), "bracket referencing hidden Control must not attach to Low Dose: {hidden_texts:?}");
    assert!(
        hidden_scene.warnings.iter().any(|w| w.code == "missing_comparison_group"),
        "expected missing_comparison_group warning, got {:?}",
        hidden_scene.warnings
    );

    // Hide ALL groups -> still warns cleanly without panicking.
    graph.spec.x_axis.segments[0].min = Some(10.0);
    graph.spec.x_axis.segments[0].max = Some(12.0);
    let all_hidden_scene = compile_graph(&graph, &doc)?;
    assert!(all_hidden_scene.warnings.iter().any(|w| w.code == "missing_comparison_group"));
    Ok(())
}

#[test]
fn r1_s08_07_failed_result_sheet_skips_stale_brackets_and_warns() -> TestRes {
    let (doc_failed, mut graph_failed) =
        build_three_group_bracket_doc(ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("singular design matrix") })?;

    // NumericPOrQ with hide_if_non_significant=true must skip stale record & warn.
    let scene_num = compile_graph(&graph_failed, &doc_failed)?;
    assert!(!scene_texts(&scene_num).iter().any(|t| t.contains("0.002")), "failed result sheet must not plot stale p-value bracket");
    assert!(
        scene_num.warnings.iter().any(|w| w.code == "failed_comparison_result"),
        "expected failed_comparison_result warning, got {:?}",
        scene_num.warnings
    );

    // Custom label with hide_if_non_significant=false must also skip stale failed sheet & warn.
    graph_failed.spec.comparisons[0].hide_if_non_significant = false;
    graph_failed.spec.comparisons[0].label_mode = BracketLabelMode::Custom(String::from("STALE_BRACKET"));
    let scene_custom = compile_graph(&graph_failed, &doc_failed)?;
    assert!(!scene_texts(&scene_custom).iter().any(|t| t == "STALE_BRACKET"));
    assert!(scene_custom.warnings.iter().any(|w| w.code == "failed_comparison_result"));

    // Dirty result sheet (normal post-load state) still renders bracket cleanly.
    let (doc_dirty, graph_dirty) = build_three_group_bracket_doc(ResultStatus::Dirty)?;
    let scene_dirty = compile_graph(&graph_dirty, &doc_dirty)?;
    assert!(scene_texts(&scene_dirty).iter().any(|t| t.contains("0.002")));
    assert!(!scene_dirty.warnings.iter().any(|w| w.code == "failed_comparison_result"));
    Ok(())
}

#[test]
fn r1_s08_06_blank_sd_and_missing_n_pre_summarized_rules() {
    // 1. Blank SD with no error bars must preserve the mean point with zero warnings.
    let mut doc = ProjectDocument::new("S08-06 Blank SD").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::MeanSdN, 1, 3).unwrap();
    let rows = [(1.0, 50.0, Some(10.0), Some(100.0)), (2.0, 60.0, Some(10.0), Some(100.0)), (3.0, 70.0, None, Some(100.0))];
    for (r, (x, m, sd_opt, n_opt)) in rows.into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(m);
        xy.data_sets[0].cells[r][1] = sd_opt.map_or(Cell::empty(), Cell::number);
        xy.data_sets[0].cells[r][2] = n_opt.map_or(Cell::empty(), Cell::number);
    }
    let ds = DataSheet::new("d-s06", "Summary", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();
    let mut g = GraphSheet::new_uninitialized_for_data("g-s06", &ds).unwrap();
    g.spec.series[0].y_error_bars = None;
    g.spec.y_axis.segments[0].min = Some(0.0);
    g.spec.y_axis.segments[0].max = Some(100.0);
    let scene_no_eb = compile_graph(&g, &doc).unwrap();
    assert!(all_points_finite(&scene_no_eb));
    assert_eq!(scene_no_eb.plotted_points.len(), 3, "blank SD row with no error bars must still draw mean point");
    assert!(scene_no_eb.warnings.is_empty(), "warnings={:?}", scene_no_eb.warnings);

    // 2. Missing N on Mean/SD/N with SEM or CI95 must NEVER substitute +/-SD.
    let mut doc_n = ProjectDocument::new("S08-06 Missing N").unwrap();
    let mut xy_n = XyTable::new(SubcolumnMode::MeanSdN, 1, 2).unwrap();
    xy_n.set_x_cell(0, Cell::number(1.0)).unwrap();
    xy_n.data_sets[0].cells[0] = vec![Cell::number(50.0), Cell::number(15.0), Cell::empty()];
    xy_n.set_x_cell(1, Cell::number(2.0)).unwrap();
    xy_n.data_sets[0].cells[1] = vec![Cell::number(60.0), Cell::number(-5.0), Cell::number(10.0)]; // negative SD
    let ds_n = DataSheet::new("d-n", "Missing N", TableArchetype::Xy(xy_n)).unwrap();
    doc_n.add_data_sheet(ds_n.clone()).unwrap();

    let mut g_base = GraphSheet::new_uninitialized_for_data("g-base", &ds_n).unwrap();
    g_base.spec.y_axis.segments[0].min = Some(0.0);
    g_base.spec.y_axis.segments[0].max = Some(100.0);
    g_base.spec.series[0].y_error_bars = None;
    let scene_base = compile_graph(&g_base, &doc_n).unwrap();
    assert_eq!(scene_base.plotted_points.len(), 2);

    for metric in [ErrorBarMetric::Sem, ErrorBarMetric::ConfidenceInterval95] {
        let mut g_m = g_base.clone();
        g_m.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric, ..ErrorBarSpec::default() });
        let scene_m = compile_graph(&g_m, &doc_n).unwrap();
        assert!(all_points_finite(&scene_m));
        assert_eq!(scene_m.plotted_points.len(), 2, "mean points remain plotted when error bar cannot be reconstructed");
        assert!(
            scene_m.warnings.iter().any(|w| w.code == "invalid_pre_summarized_point"),
            "expected invalid_pre_summarized_point warning for {metric:?}, got {:?}",
            scene_m.warnings
        );
        assert_eq!(
            scene_m.primitives, scene_base.primitives,
            "missing N (and negative SD) with {metric:?} must emit NO error bar stems/caps (+/-SD fallback forbidden)"
        );
    }

    // 3. MeanSemN with missing N and ErrorBarMetric::Sd must NEVER substitute +/-SEM as +/-SD.
    let mut doc_sem = ProjectDocument::new("MeanSemN").unwrap();
    let mut xy_sem = XyTable::new(SubcolumnMode::MeanSemN, 1, 1).unwrap();
    xy_sem.set_x_cell(0, Cell::number(1.0)).unwrap();
    xy_sem.data_sets[0].cells[0] = vec![Cell::number(50.0), Cell::number(5.0), Cell::empty()];
    let ds_sem = DataSheet::new("d-sem", "MeanSemN", TableArchetype::Xy(xy_sem)).unwrap();
    doc_sem.add_data_sheet(ds_sem.clone()).unwrap();
    let mut g_sem_none = GraphSheet::new_uninitialized_for_data("g-sem", &ds_sem).unwrap();
    g_sem_none.spec.y_axis.segments[0].min = Some(0.0);
    g_sem_none.spec.y_axis.segments[0].max = Some(100.0);
    g_sem_none.spec.series[0].y_error_bars = None;
    let scene_sem_none = compile_graph(&g_sem_none, &doc_sem).unwrap();
    let mut g_sem_sd = g_sem_none.clone();
    g_sem_sd.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    let scene_sem_sd = compile_graph(&g_sem_sd, &doc_sem).unwrap();
    assert_eq!(scene_sem_sd.primitives, scene_sem_none.primitives, "MeanSemN missing N must not draw +/-SEM when Sd is requested");
    assert!(scene_sem_sd.warnings.iter().any(|w| w.code == "invalid_pre_summarized_point"));

    // 4. MeanSdN with N=1 and ConfidenceInterval95 warns cleanly without error bar.
    let mut doc_ci = ProjectDocument::new("N=1 CI").unwrap();
    let mut xy_ci = XyTable::new(SubcolumnMode::MeanSdN, 1, 1).unwrap();
    xy_ci.set_x_cell(0, Cell::number(1.0)).unwrap();
    xy_ci.data_sets[0].cells[0] = vec![Cell::number(50.0), Cell::number(10.0), Cell::number(1.0)];
    let ds_ci = DataSheet::new("d-ci", "CI", TableArchetype::Xy(xy_ci)).unwrap();
    doc_ci.add_data_sheet(ds_ci.clone()).unwrap();
    let mut g_ci = GraphSheet::new_uninitialized_for_data("g-ci", &ds_ci).unwrap();
    g_ci.spec.y_axis.segments[0].min = Some(0.0);
    g_ci.spec.y_axis.segments[0].max = Some(100.0);
    g_ci.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, ..ErrorBarSpec::default() });
    let scene_ci = compile_graph(&g_ci, &doc_ci).unwrap();
    assert!(scene_ci.warnings.iter().any(|w| w.code == "insufficient_sample_size_for_ci"));
}

#[test]
fn r1_x2_06_fitted_overlay_never_borrows_wrong_dataset_or_failed_result() {
    let mut doc = ProjectDocument::new("Overlay Match").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4).unwrap();
    for (r, (x, y0, y1)) in [(1.0, 10.0, 90.0), (2.0, 20.0, 80.0), (3.0, 30.0, 70.0), (4.0, 40.0, 60.0)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y0);
        xy.data_sets[1].cells[r][0] = Cell::number(y1);
    }
    let ds = DataSheet::new("d-ov", "Two Sets", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();

    // Result sheet containing ONLY a fitted curve for data_set_index = 0 (up to date).
    let fit_spec = AnalysisSpec::new("res-only-0", "d-ov", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear")))).unwrap();
    let mut res = ResultSheet::new(fit_spec.clone()).unwrap();
    res.status = ResultStatus::UpToDate;
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 1.0, y: 10.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 4.0, y: 40.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    doc.add_result_sheet(res).unwrap();

    let mut g_none = GraphSheet::new_uninitialized_for_data("g-ov", &ds).unwrap();
    g_none.spec.series[0].regression_overlay = None;
    g_none.spec.series[1].regression_overlay = None;
    let scene_none = compile_graph(&g_none, &doc).unwrap();

    // Attach res-only-0 overlay to series[1] (data_set_index = 1): must NOT borrow curve 0!
    let mut g_wrong = g_none.clone();
    g_wrong.spec.series[1].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-only-0"),
        sample_segments: 50,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let scene_wrong = compile_graph(&g_wrong, &doc).unwrap();
    assert!(all_points_finite(&scene_wrong));
    assert!(
        scene_wrong.warnings.iter().any(|w| w.code == "missing_fitted_curve"),
        "expected missing_fitted_curve warning, got {:?}",
        scene_wrong.warnings
    );
    assert_eq!(scene_wrong.primitives, scene_none.primitives, "unfitted data set must NOT draw dataset 0's curve or legend line");

    // Failed ResultSheet must NEVER draw overlay even if data_set_index matches.
    let mut failed_res = ResultSheet::new(AnalysisSpec::new("res-fail", "d-ov", fit_spec.kind).unwrap()).unwrap();
    failed_res.status = ResultStatus::Failed { code: curvebook_doc::ErrorCode::SolverFailed, message: String::from("failed") };
    failed_res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 1.0, y: 10.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 4.0, y: 40.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    doc.add_result_sheet(failed_res).unwrap();

    let mut g_fail = g_none.clone();
    g_fail.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-fail"),
        sample_segments: 50,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let scene_fail = compile_graph(&g_fail, &doc).unwrap();
    assert!(scene_fail.warnings.iter().any(|w| w.code == "failed_regression_result"));
    assert_eq!(scene_fail.primitives, scene_none.primitives, "failed result must not render stale fitted curves");
}

#[test]
fn default_model_ii_deming_overlay_renders_cleanly() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8).expect("xy");
    xy.data_sets[0].title = String::from("Method B");
    for (r, (x, y)) in [(1.0, 2.2), (2.0, 4.1), (3.0, 5.9), (4.0, 8.3), (5.0, 10.0), (6.0, 12.1), (7.0, 13.8), (8.0, 16.2)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).expect("x");
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new("xy-deming", "Method Comparison", TableArchetype::Xy(xy)).expect("ds");

    for (tag, err_spec) in [
        ("equal", DemingErrorSpec::EqualError),
        ("sds", DemingErrorSpec::StandardDeviations { sd_x: 0.4, sd_y: 0.8 }),
        ("ratio", DemingErrorSpec::VarianceRatio { lambda: 2.0 }),
    ] {
        let lin_spec = LinearRegressionSpec { deming_model_ii: true, deming_error: err_spec, ..LinearRegressionSpec::default() };
        let res_id = SheetId::new(format!("res-deming-{tag}"));
        let res = execute_analysis(
            &AnalysisSpec::new(res_id.clone(), "xy-deming", AnalysisKind::LinearRegression(lin_spec)).expect("spec"),
            &ds,
            &HookContext::default(),
        )
        .expect("deming execute");
        assert_eq!(res.status, ResultStatus::UpToDate);
        assert_eq!(res.fitted_curves.len(), 1, "expected default Deming overlay for {tag}");

        let mut doc = ProjectDocument::new("DemingOverlay").expect("doc");
        doc.add_data_sheet(ds.clone()).expect("add ds");
        doc.add_result_sheet(res).expect("add res");

        let mut graph = GraphSheet::new_uninitialized_for_data(format!("g-deming-{tag}"), &ds).expect("graph");
        graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: res_id.clone(),
            sample_segments: 256,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: true,
        });
        graph.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: res_id,
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(80.0, 30.0, 0.0, 0.0),
            font_size_pt: 10.0,
            bordered: true,
        });

        let scene = compile_graph(&graph, &doc).expect("compile deming chart");
        assert!(scene.warnings.is_empty(), "warnings for {tag}: {:?}", scene.warnings);
        let overlay_strokes = scene
            .primitives
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) }
                        if (st.width_pt - 1.75).abs() < 1e-6 && path.commands.len() >= 2
                )
            })
            .count();
        assert!(overlay_strokes >= 1, "expected rendered Deming fitted curve path for {tag}");
    }
}

#[test]
fn r2_s08_02_superimposed_before_after_connectors_never_swap_columns() -> TestResult {
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 2)?;
    col.data_sets[0].title = String::from("Before");
    col.data_sets[1].title = String::from("After");
    // Before has tiny values (~2..4); After has large values (~50..60) so z-footprint sorting puts After before Before!
    for (r, (b, a)) in [(2.0, 50.0), (4.0, 60.0)].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(b);
        col.data_sets[1].cells[r][0] = Cell::number(a);
    }
    let ds = DataSheet::new(SheetId::new("ba-col"), "BeforeAfter", TableArchetype::Column(col))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ba"), &ds)?;
    graph.spec.grouped_arrangement = GroupedArrangement::Superimposed;
    for (c, s) in graph.spec.series.iter_mut().enumerate() {
        s.gdo = GraphicalDataObject::BeforeAfterLines {
            line_color: Rgba8::BLACK,
            stroke_width_pt: 1.0,
            marker: Some(MarkerStyle {
                shape: MarkerShape::Circle,
                size_pt: 6.0,
                fill_mode: MarkerFillMode::Filled,
                fill_color: graph.spec.palette.color_at(c),
                stroke_color: Rgba8::WHITE,
                stroke_width_pt: 0.5,
            }),
        };
    }

    let scene = compile_graph(&graph, &doc)?;
    // Verify two connector lines connect left-to-right going UPWARD (Before small value -> lower pixel Y in Y-down -> py_before > py_after).
    let connectors: Vec<(PointPt, PointPt)> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() == 2 => {
                match (path.commands[0], path.commands[1]) {
                    (PathCmd::MoveTo(p0), PathCmd::LineTo(p1)) if (p1.x - p0.x).abs() > 10.0 => Some((p0, p1)),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect();
    assert_eq!(connectors.len(), 2, "expected 2 Before-After connector lines: {connectors:?}");
    for (p0, p1) in &connectors {
        assert!(p0.x < p1.x, "connector must start at Before x ({}) < After x ({})", p0.x, p1.x);
        assert!(p0.y > p1.y, "Before (2/4) must sit below After (50/60) in Y-down coords: p0={p0:?}, p1={p1:?}");
    }

    // Verify plotted_points provenance maps lower-value points to col=0 (Before) and higher-value points to col=1 (After).
    let before_pts: Vec<&curvebook_chart::PlottedPointMeta> = scene.plotted_points.iter().filter(|m| m.source_cell.col == 0).collect();
    let after_pts: Vec<&curvebook_chart::PlottedPointMeta> = scene.plotted_points.iter().filter(|m| m.source_cell.col == 1).collect();
    assert_eq!(before_pts.len(), 2);
    assert_eq!(after_pts.len(), 2);
    assert!(before_pts.iter().all(|b| after_pts.iter().all(|a| b.center_pt.y > a.center_pt.y && b.center_pt.x < a.center_pt.x)));

    // Hiding point (series_index=0, point_index=0) must hide ONLY the col=0 row=0 marker (`Before` row 0).
    let mut g_hidden = graph;
    g_hidden.spec.point_overrides.push(PointStyleOverride { series_index: 0, point_index: 0, hidden: true, ..Default::default() });
    let scene_hidden = compile_graph(&g_hidden, &doc)?;
    assert_eq!(scene_hidden.plotted_points.len(), 3);
    assert!(!scene_hidden.plotted_points.iter().any(|m| m.source_cell.col == 0 && m.source_cell.row == 0));
    Ok(())
}

#[test]
fn horizontal_population_pyramid_stacked_abs_ticks_and_labels() {
    let bands = [
        "0-4",
        "5-9",
        "10-14",
        "15-19",
        "20-24",
        "25-29",
        "30-34",
        "35-39",
        "40-44",
        "45-49",
        "50-54",
        "55-59",
        "60-64",
        "65-69",
        "70-74",
        "75-79",
        "80-84",
        "85+ (Elderly)",
    ];
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, bands.len()).expect("pyramid table");
    g.row_titles = bands.iter().map(|s| (*s).to_owned()).collect();
    g.data_sets[0].title = String::from("Group Left");
    g.data_sets[1].title = String::from("Group Right");
    for r in 0..bands.len() {
        let mag = 12.0 - (r as f64) * 0.55;
        g.data_sets[0].cells[r][0] = Cell::number(-mag);
        g.data_sets[1].cells[r][0] = Cell::number(mag - 0.3);
    }

    let ds = DataSheet::new(SheetId::new("pyr-1"), "Age Distribution", TableArchetype::Grouped(g)).expect("ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-pyr"), &ds).expect("gs");
    gs.initialized = true;
    let (left_color, right_color) = (gs.spec.palette.color_at(0).with_alpha(210), gs.spec.palette.color_at(1).with_alpha(210));
    for (s, fill_color) in gs.spec.series.iter_mut().zip([left_color, right_color]) {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color,
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        };
    }
    gs.spec.orientation = CartesianOrientation::Horizontal;
    gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
    gs.spec.x_axis.tick_format = TickLabelFormat::AbsoluteDecimal;
    gs.spec.x_axis.additional_ticks = vec![AdditionalTick { value: 0.0, label: Some(String::from("Mid")), draw_gridline: true }];
    gs.spec.y_axis.title = String::from("Age Cohort");

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add data");
    let scene = compile_graph(&gs, &doc).expect("compile pyramid");
    assert!(all_points_finite(&scene));

    // Filled bar rects should exist on both sides of X = 0.0
    let left_bars = scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), .. } if f.color == left_color)).count();
    let right_bars = scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), .. } if f.color == right_color)).count();
    assert_eq!(left_bars, bands.len() + 1, "18 left bars + 1 legend swatch expected");
    assert_eq!(right_bars, bands.len() + 1, "18 right bars + 1 legend swatch expected");

    // Zero baseline splits negative vs positive bars cleanly: find bar X bounds in plot area
    let mut neg_min_x = f64::INFINITY;
    let mut neg_max_x = f64::NEG_INFINITY;
    let mut pos_min_x = f64::INFINITY;
    let mut pos_max_x = f64::NEG_INFINITY;
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: Some(f), clip: Some(_), .. } = prim
            && (f.color == left_color || f.color == right_color)
        {
            for cmd in &path.commands {
                if let PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) = *cmd {
                    if f.color == left_color {
                        neg_min_x = neg_min_x.min(pt.x);
                        neg_max_x = neg_max_x.max(pt.x);
                    } else {
                        pos_min_x = pos_min_x.min(pt.x);
                        pos_max_x = pos_max_x.max(pt.x);
                    }
                }
            }
        }
    }
    assert!((neg_max_x - pos_min_x).abs() <= 1.0, "negative and positive pyramid bars must meet at X=0 spine: {neg_max_x} vs {pos_min_x}");
    assert!(neg_min_x < neg_max_x - 20.0 && pos_max_x > pos_min_x + 20.0);

    // AbsoluteDecimal X ticks contain no minus signs
    let x_tick_texts: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.anchor_pt.y > scene.plot_rect_pt.bottom() && t.anchor_pt.y < scene.height_pt - 15.0 => {
                Some(t.rich.plain_text())
            }
            _ => None,
        })
        .collect();
    assert!(!x_tick_texts.is_empty());
    assert!(x_tick_texts.iter().all(|s| !s.starts_with('-')), "AbsoluteDecimal ticks must not have leading minus: {x_tick_texts:?}");
    assert!(scene_texts(&scene).iter().any(|s| s == "Mid"), "AdditionalTick label expected");

    // Wide Y label fits cleanly on canvas & bottom band "0-4" is below top band "85+ (Elderly)"
    let t_0_4 = scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "0-4" => Some(t),
            _ => None,
        })
        .expect("0-4 label");
    let t_85 = scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "85+ (Elderly)" => Some(t),
            _ => None,
        })
        .expect("85+ (Elderly) label");
    assert!(t_85.anchor_pt.x > 0.0 && t_85.anchor_pt.x <= scene.plot_rect_pt.x, "wide Y label clipped or misplaced: {:?}", t_85.anchor_pt);
    assert!(t_0_4.anchor_pt.y > t_85.anchor_pt.y, "Row 0 (0-4) should appear near bottom and 85+ near top");
}

#[test]
fn xy_offsets_bars_hide_raw_and_spaghetti_trajectories() {
    // 1. Offset + BarWithReplicates + show_raw_data: false keeping regression overlay
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
    xy.data_sets[0].title = String::from("Signal");
    for (r, (x, y)) in [(1.0, 10.0), (2.0, 20.0), (3.0, 30.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds_xy = DataSheet::new(SheetId::new("xy-1"), "XY Base", TableArchetype::Xy(xy)).expect("ds");
    let fit_spec = AnalysisSpec::new("res-lin", "xy-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("spec");
    let fit_res = execute_analysis(&fit_spec, &ds_xy, &HookContext::default()).expect("fit");

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds_xy.clone()).expect("add ds");
    doc.add_result_sheet(fit_res).expect("add fit");

    let mut gs_base = GraphSheet::new_uninitialized_for_data(SheetId::new("g-base"), &ds_xy).expect("gs");
    gs_base.initialized = true;
    gs_base.spec.x_axis.segments[0].min = Some(0.0);
    gs_base.spec.x_axis.segments[0].max = Some(5.0);
    gs_base.spec.y_axis.segments[0].min = Some(0.0);
    gs_base.spec.y_axis.segments[0].max = Some(40.0);
    let scene_base = compile_graph(&gs_base, &doc).expect("compile base");

    let mut gs_off = gs_base.clone();
    gs_off.spec.series[0].offset = SeriesOffsetSpec { x_data: 0.5, x_pt: 12.0, y_pt: -7.0 };
    let scene_off = compile_graph(&gs_off, &doc).expect("compile offset");
    assert_eq!(scene_base.plotted_points.len(), 3);
    assert_eq!(scene_off.plotted_points.len(), 3);
    let dx_expected_data = (0.5 / 5.0) * scene_base.plot_rect_pt.width;
    let dx_total = scene_off.plotted_points[0].center_pt.x - scene_base.plotted_points[0].center_pt.x;
    let dy_total = scene_off.plotted_points[0].center_pt.y - scene_base.plotted_points[0].center_pt.y;
    assert!((dx_total - (dx_expected_data + 12.0)).abs() < 1.0, "expected x shift ~{}, got {dx_total}", dx_expected_data + 12.0);
    // y_pt > 0 shifts upward in plot coords, so y_pt = -7.0 shifts downward (+7.0 screen pt).
    assert!((dy_total - 7.0).abs() < 1e-6, "expected screen y shift +7.0 for y_pt=-7.0, got {dy_total}");

    // BarWithReplicates with explicit bar_width_override_pt: Some(18.0)
    let mut gs_bar = gs_base.clone();
    gs_bar.spec.series[0].bar_width_override_pt = Some(18.0);
    gs_bar.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Mean,
        fill_color: Rgba8::rgb(40, 120, 200),
        border_color: Rgba8::BLACK,
        border_width_pt: 1.0,
        replicate_overlay: None,
    };
    let scene_bar = compile_graph(&gs_bar, &doc).expect("compile xy bar");
    let mut found_18pt_bar = 0_usize;
    for prim in &scene_bar.primitives {
        if let ScenePrimitive::Path { path, fill: Some(f), clip: Some(_), .. } = prim
            && f.color == Rgba8::rgb(40, 120, 200)
        {
            let xs: Vec<f64> = path
                .commands
                .iter()
                .filter_map(|c| match *c {
                    PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(p.x),
                    _ => None,
                })
                .collect();
            let w = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max) - xs.iter().copied().fold(f64::INFINITY, f64::min);
            if (w - 18.0).abs() < 1e-6 {
                found_18pt_bar += 1;
            }
        }
    }
    assert_eq!(found_18pt_bar, 3, "expected 3 XY bars of exact width 18.0 pt");

    // show_raw_data: false hides raw points/lines while preserving regression_overlay
    let mut gs_fit_only = gs_base.clone();
    gs_fit_only.spec.series[0].show_raw_data = false;
    gs_fit_only.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-lin"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let scene_fit_only = compile_graph(&gs_fit_only, &doc).expect("compile fit-only");
    assert!(scene_fit_only.plotted_points.is_empty(), "raw points must be hidden when show_raw_data=false");
    let has_fit_curve = |p: &ScenePrimitive| matches!(p, ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if (st.width_pt - 1.75).abs() < 1e-6 && path.commands.len() >= 2);
    assert!(scene_fit_only.primitives.iter().any(has_fit_curve), "regression overlay must remain visible when show_raw_data=false");

    // 2. Spaghetti IndividualReplicateTrajectories with marker: None and blank middle subcell break
    let mut sp2 = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 5).expect("sp2");
    for (r, x) in [1.0, 2.0, 3.0, 4.0, 5.0].into_iter().enumerate() {
        sp2.x_cells[r][0] = Cell::number(x);
    }
    // Subcol 0 has all 5 values -> 1 contiguous 5-vertex trajectory;
    // Subcol 1 has a gap at row 2 -> 2 disjoint 2-vertex trajectories ([0..=1] and [3..=4]).
    sp2.data_sets[0].cells = vec![
        vec![Cell::number(10.0), Cell::number(20.0)],
        vec![Cell::number(15.0), Cell::number(22.0)],
        vec![Cell::number(18.0), Cell::empty()],
        vec![Cell::number(22.0), Cell::number(28.0)],
        vec![Cell::number(26.0), Cell::number(31.0)],
    ]
    .into();
    let ds_sp = DataSheet::new(SheetId::new("xy-sp"), "Spaghetti", TableArchetype::Xy(sp2)).expect("ds sp");
    let mut doc_sp = ProjectDocument::default();
    doc_sp.add_data_sheet(ds_sp.clone()).expect("add");
    let mut gs_sp = GraphSheet::new_uninitialized_for_data(SheetId::new("g-sp"), &ds_sp).expect("gs sp");
    gs_sp.initialized = true;
    gs_sp.spec.legend.visible = false;
    gs_sp.spec.series[0].y_error_bars = None;
    gs_sp.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: None,
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.5,
            color: Rgba8::rgb(0, 114, 178),
        }),
        area_fill: None,
        replicate_lines: ReplicateLineMode::IndividualReplicateTrajectories,
    };
    let scene_sp = compile_graph(&gs_sp, &doc_sp).expect("compile spaghetti");
    assert_eq!(scene_sp.plotted_points.len(), 9, "9 active replicate vertices must emit PlottedPointMeta even with marker: None");
    let mut traj_lens: Vec<usize> = scene_sp
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if st.color == Rgba8::rgb(0, 114, 178) => Some(path.commands.len()),
            _ => None,
        })
        .collect();
    traj_lens.sort_unstable();
    assert_eq!(
        traj_lens,
        vec![2, 2, 5],
        "subcol 0 emits one 5-point trajectory while gapped subcol 1 splits into two 2-point runs without bridging or zero-coercing"
    );
}

fn line_segments_with_color(scene: &ChartScene, color: Rgba8) -> Vec<(PointPt, PointPt, f64)> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(st), .. } if st.color == color && path.commands.len() >= 2 => {
                if let (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) = (path.commands.first(), path.commands.get(1)) {
                    Some((*a, *b, st.width_pt))
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect()
}

fn path_fill_spans_with_color(scene: &ChartScene, color: Rgba8) -> Vec<(f64, f64)> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), .. } if f.color == color => {
                let mut min_x = f64::INFINITY;
                let mut max_x = f64::NEG_INFINITY;
                let mut min_y = f64::INFINITY;
                let mut max_y = f64::NEG_INFINITY;
                for cmd in &path.commands {
                    if let PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) = cmd {
                        min_x = min_x.min(pt.x);
                        max_x = max_x.max(pt.x);
                        min_y = min_y.min(pt.y);
                        max_y = max_y.max(pt.y);
                    }
                }
                (min_x.is_finite() && min_y.is_finite()).then_some((max_x - min_x, max_y - min_y))
            }
            _ => None,
        })
        .collect()
}

// ============================================================================
// FA-SEC09-02: CategoricalSummary Student-t CI, geometric mean, domain, styling
// ============================================================================

#[test]
fn sec09_02_categorical_summary_student_t_ci_and_insufficient_n_warning() -> TestResult {
    // Small bucket: N=2 ([10.0, 20.0]) -> mean=15.0, SEM=5.0.
    // Exact 95% Student-t CI: df=1 => t_{0.975,1} = 12.706204736... => half-width = 63.531 ([-48.531, 78.531]).
    // Wrong hardcoded 1.96 would give half-width = 9.8 ([5.2, 24.8]).
    let mut mv = MultipleVariablesTable::new(2, 3)?;
    mv.variables[0].title = String::from("Group");
    mv.variables[0].role = VariableRole::Categorical;
    mv.variables[1].title = String::from("Value");
    mv.variables[1].role = VariableRole::Continuous;
    mv.variables[0].cells[0] = Cell::text("Pair");
    mv.variables[1].cells[0] = Cell::number(10.0);
    mv.variables[0].cells[1] = Cell::text("Pair");
    mv.variables[1].cells[1] = Cell::number(20.0);
    mv.variables[0].cells[2] = Cell::text("Solo");
    mv.variables[1].cells[2] = Cell::number(15.0);

    let ds = DataSheet::new(SheetId::new("mv-ci"), "CI Data", TableArchetype::MultipleVariables(mv))?;
    let mut doc = make_doc("CatCI")?;
    doc.add_data_sheet(ds.clone())?;

    let eb_color = Rgba8::rgb(12, 34, 56);
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cat-ci"), &ds)?;
    gs.initialized = true;
    gs.spec.kind = GraphKind::MultipleVariables;
    gs.spec.multivariate = Some(mv_encoding(
        MultivariatePlotMode::CategoricalSummary {
            gdo: GraphicalDataObject::AlignedDotPlot {
                summary: SummaryMeasure::Mean,
                marker: MarkerStyle {
                    shape: MarkerShape::Circle,
                    fill_mode: MarkerFillMode::Filled,
                    size_pt: 4.5,
                    fill_color: Rgba8::rgb(40, 80, 120),
                    stroke_color: Rgba8::WHITE,
                    stroke_width_pt: 0.5,
                },
                show_crossbar: true,
            },
            y_error_bars: Some(ErrorBarSpec {
                metric: ErrorBarMetric::ConfidenceInterval95,
                dash_style: Some(LineDashStyle::Solid),
                stroke_width_pt: Some(1.4),
                cap_width_pt: Some(8.0),
                color: Some(eb_color),
                small_n: Default::default(),
                ..ErrorBarSpec::default()
            }),
        },
        0,
        1,
    ));

    let scene = compile_graph(&gs, &doc)?;
    assert!(scene.warnings.iter().any(|w| w.code == "insufficient_sample_size_for_ci"), "expected N=1 CI omission warning, got {:?}", scene.warnings);

    let y_ticks = extract_y_tick_numbers(&scene);
    let y_tick_min = y_ticks.iter().copied().fold(f64::INFINITY, f64::min);
    let y_tick_max = y_ticks.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(
        y_tick_max >= 50.0 && y_tick_min <= -40.0,
        "Student-t 95% CI extents [-48.53, +78.53] must expand axis domain beyond [5.2, 24.8]: ticks={y_ticks:?}"
    );

    let eb_lines = line_segments_with_color(&scene, eb_color);
    let has_tall_stem = eb_lines.iter().any(|(a, b, _)| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() > 0.65 * scene.plot_rect_pt.height);
    assert!(has_tall_stem, "expected vertical Student-t CI stem spanning >65% of plot height: {eb_lines:?}");
    let cap_count = eb_lines.iter().filter(|(a, b, _)| (a.y - b.y).abs() < 1e-6 && (a.x - b.x).abs() > 7.5).count();
    assert_eq!(cap_count, 2, "expected 2 error caps for N=2 group only (omitted for N=1)");
    Ok(())
}

#[test]
fn sec09_02_categorical_summary_geom_mean_capless_log_clamp_before_after_and_overrides() -> TestResult {
    let mv_cat_sheet = |id: &str, title: &str, cat_title: &str, val_title: &str, rows: &[(&str, f64)]| -> TestResult<DataSheet> {
        let mut mv = MultipleVariablesTable::new(2, rows.len())?;
        mv.variables[0].title = String::from(cat_title);
        mv.variables[0].role = VariableRole::Categorical;
        mv.variables[1].title = String::from(val_title);
        mv.variables[1].role = VariableRole::Continuous;
        for (r, &(grp, val)) in rows.iter().enumerate() {
            mv.variables[0].cells[r] = Cell::text(grp);
            mv.variables[1].cells[r] = Cell::number(val);
        }
        Ok(DataSheet::new(SheetId::new(id), title, TableArchetype::MultipleVariables(mv))?)
    };
    let mv_cat_graph = |id: &str, ds: &DataSheet, gdo: GraphicalDataObject, y_error_bars: Option<ErrorBarSpec>| -> TestResult<GraphSheet> {
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(id), ds)?;
        gs.initialized = true;
        gs.spec.kind = GraphKind::MultipleVariables;
        gs.spec.multivariate = Some(mv_encoding(MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars }, 0, 1));
        Ok(gs)
    };

    // 1. GeometricMean warns & omits non-positive group while still rendering positive group.
    let ds = mv_cat_sheet(
        "mv-gm",
        "GeomMean",
        "Arm",
        "Signal",
        &[("ZeroArm", 0.0), ("ZeroArm", 4.0), ("ZeroArm", 8.0), ("PosArm", 2.0), ("PosArm", 8.0)],
    )?;
    let mut doc = make_doc("CatGM")?;
    doc.add_data_sheet(ds.clone())?;

    let bar_border = Rgba8::rgb(11, 22, 33);
    let gs = mv_cat_graph(
        "g-gm",
        &ds,
        GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::GeometricMean,
            fill_color: Rgba8::rgb(100, 140, 180),
            border_color: bar_border,
            border_width_pt: 1.0,
            replicate_overlay: None,
        },
        None,
    )?;
    let scene_gm = compile_graph(&gs, &doc)?;
    assert!(
        scene_gm.warnings.iter().any(|w| w.code == "non_positive_geometric_mean"),
        "expected non_positive_geometric_mean warning, got {:?}",
        scene_gm.warnings
    );
    let filled_bars = scene_gm
        .primitives
        .iter()
        .filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), stroke: Some(st), .. } if st.color == bar_border))
        .count();
    assert_eq!(filled_bars, 1, "only PosArm should emit geometric mean bar; ZeroArm must be omitted (no arithmetic fallback)");

    // 2. Capless error bars (`cap_width_pt = 0.0`) & Log Y clamping when lower bound <= 0.
    // mean=50.5, SD=70.00 -> raw_lo = -19.5 <= 0
    let ds_log = mv_cat_sheet("mv-log", "LogCat", "Arm", "Conc", &[("LogArm", 1.0), ("LogArm", 100.0)])?;
    doc.add_data_sheet(ds_log.clone())?;

    let log_eb_color = Rgba8::rgb(177, 44, 55);
    let mut gs_log = mv_cat_graph(
        "g-log",
        &ds_log,
        GraphicalDataObject::AlignedDotPlot {
            summary: SummaryMeasure::Mean,
            marker: MarkerStyle {
                shape: MarkerShape::Circle,
                fill_mode: MarkerFillMode::Filled,
                size_pt: 4.0,
                fill_color: Rgba8::BLACK,
                stroke_color: Rgba8::WHITE,
                stroke_width_pt: 0.5,
            },
            show_crossbar: true,
        },
        Some(ErrorBarSpec {
            metric: ErrorBarMetric::Sd,
            dash_style: Some(LineDashStyle::Solid),
            stroke_width_pt: Some(1.5),
            cap_width_pt: Some(0.0),
            color: Some(log_eb_color),
            ..ErrorBarSpec::default()
        }),
    )?;
    gs_log.spec.y_axis = log10_axis("Conc");
    let scene_log = compile_graph(&gs_log, &doc)?;
    let log_eb_lines = line_segments_with_color(&scene_log, log_eb_color);
    let vertical_stems = log_eb_lines.iter().filter(|(a, b, _)| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() > 2.0).count();
    let horizontal_caps = log_eb_lines.iter().filter(|(a, b, _)| (a.y - b.y).abs() < 1e-6 && (a.x - b.x).abs() > 1.0).count();
    assert_eq!(vertical_stems, 1, "log lower bound <= 0 should clamp & still render vertical stem: {log_eb_lines:?}");
    assert_eq!(horizontal_caps, 0, "cap_width_pt = 0.0 should emit capless stem with zero caps");

    // 3. BeforeAfterLines connecting stroke, custom marker, per-cell PointStyleOverride, hit_test_point, plus ScatterAndLine styling.
    let ds_ba = mv_cat_sheet("mv-ba", "BeforeAfter", "Stage", "Measure", &[("Pre", 10.0), ("Pre", 12.0), ("Post", 20.0), ("Post", 24.0)])?;
    doc.add_data_sheet(ds_ba.clone())?;

    let conn_color = Rgba8::rgb(200, 10, 20);
    let override_color = Rgba8::rgb(0, 220, 110);
    let mut gs_ba = mv_cat_graph(
        "g-ba",
        &ds_ba,
        GraphicalDataObject::BeforeAfterLines {
            marker: Some(MarkerStyle {
                shape: MarkerShape::Square,
                fill_mode: MarkerFillMode::Filled,
                size_pt: 5.0,
                fill_color: Rgba8::rgb(50, 60, 70),
                stroke_color: Rgba8::WHITE,
                stroke_width_pt: 0.6,
            }),
            line_color: conn_color,
            stroke_width_pt: 2.5,
        },
        None,
    )?;
    gs_ba.spec.point_overrides = vec![PointStyleOverride {
        series_index: 1,
        point_index: 2, // row 2 -> Post 20.0
        subcol: None,
        color: Some(override_color),
        symbol: Some(MarkerShape::Diamond),
        size_pt: Some(12.0),
        border_width_pt: None,
        fill_color: Some(override_color),
        fill_mode: Some(MarkerFillMode::Filled),
        hidden: false,
    }];
    let scene_ba = compile_graph(&gs_ba, &doc)?;
    let conn_lines = line_segments_with_color(&scene_ba, conn_color);
    assert!(
        conn_lines.iter().any(|(a, b, w)| (b.x - a.x).abs() > 10.0 && (*w - 2.5).abs() < 1e-6),
        "BeforeAfterLines must honor line_color and stroke_width_pt: {conn_lines:?}"
    );
    assert_eq!(scene_ba.plotted_points.len(), 4, "plotted_points must record all 4 observations for hit testing");
    let row2_pt = scene_ba.plotted_points.iter().find(|p| p.source_cell.row == 2).expect("row 2 in plotted_points");
    let hit = scene_ba.hit_test_point(row2_pt.center_pt, 2.0).expect("hit_test_point should find overridden point");
    assert_eq!(hit.source_cell.row, 2);
    let override_spans = path_fill_spans_with_color(&scene_ba, override_color);
    let expected_diamond_span =
        2.0 * curvebook_chart::marker_effective_radius(6.0, MarkerShape::Diamond, curvebook_chart::MarkerSizingMode::EqualArea);
    assert!(
        override_spans.iter().any(|&(w, h)| (w - expected_diamond_span).abs() < 0.5 && (h - expected_diamond_span).abs() < 0.5),
        "per-cell point override on row 2 must apply custom size_pt=12.0 (equal-area diamond span {expected_diamond_span:.2} pt) & fill_color: {override_spans:?}"
    );

    // ScatterAndLine custom stroke and marker color honoring
    let sl_line_color = Rgba8::rgb(14, 150, 210);
    let sl_marker_color = Rgba8::rgb(220, 120, 15);
    let gs_sl = mv_cat_graph(
        "g-sl",
        &ds_ba,
        GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle {
                shape: MarkerShape::Circle,
                fill_mode: MarkerFillMode::Filled,
                size_pt: 6.0,
                fill_color: sl_marker_color,
                stroke_color: Rgba8::WHITE,
                stroke_width_pt: 0.5,
            }),
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: LineDashStyle::Solid,
                stroke_width_pt: 2.2,
                color: sl_line_color,
            }),
            area_fill: None,
            replicate_lines: ReplicateLineMode::default(),
        },
        None,
    )?;
    let scene_sl = compile_graph(&gs_sl, &doc)?;
    let sl_lines = line_segments_with_color(&scene_sl, sl_line_color);
    assert!(
        sl_lines.iter().any(|(a, b, w)| (b.x - a.x).abs() > 10.0 && (*w - 2.2).abs() < 1e-6),
        "ScatterAndLine must honor connecting line stroke: {sl_lines:?}"
    );
    assert!(!path_fill_spans_with_color(&scene_sl, sl_marker_color).is_empty(), "ScatterAndLine must honor custom marker fill_color");
    Ok(())
}

#[test]
fn xy_hidden_point_override_omits_marker_error_bars_and_line_vertex() -> TestResult {
    // 1. Pre-summarized XY series with markers, connecting line, Y error bars + caps, and upstream regression.
    let mut xy = XyTable::new(SubcolumnMode::MeanSdN, 1, 3)?;
    xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)]].into();
    xy.data_sets[0].cells = vec![
        vec![Cell::number(10.0), Cell::number(2.0), Cell::number(3.0)],
        vec![Cell::number(30.0), Cell::number(4.0), Cell::number(3.0)],
        vec![Cell::number(50.0), Cell::number(3.0), Cell::number(3.0)],
    ]
    .into();
    let ds = DataSheet::new("xy-hide-ds", "XY Hide", TableArchetype::Xy(xy))?;

    let mut reg_spec = AnalysisSpec::new("res-hide-reg", "xy-hide-ds", AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
    reg_spec.selected_data_sets = vec![0];
    let res = execute_analysis(&reg_spec, &ds, &HookContext::default())?;
    let baseline_slope = res.scalars.iter().find(|s| s.key == "Slope").map(|s| s.value).ok_or("missing Slope")?;
    assert!((baseline_slope - 20.0).abs() < 1e-9);

    let line_color = Rgba8::rgb(20, 110, 200);
    let eb_color = Rgba8::rgb(190, 40, 40);
    let marker_color = Rgba8::rgb(30, 150, 70);

    let mut gs = GraphSheet::new_uninitialized_for_data("g-xy-hide", &ds)?;
    gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 6.0,
            fill_color: marker_color,
            stroke_color: marker_color,
            stroke_width_pt: 0.5,
        }),
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.8,
            color: line_color,
        }),
        area_fill: None,
        replicate_lines: ReplicateLineMode::default(),
    };
    gs.spec.series[0].y_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::Sd,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.2),
        cap_width_pt: Some(8.0),
        color: Some(eb_color),
        ..ErrorBarSpec::default()
    });

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res)?;
    doc.add_graph_sheet(gs.clone())?;

    let plotted_line_segments = |scene: &ChartScene, color: Rgba8| -> Vec<(PointPt, PointPt)> {
        let mut out = Vec::new();
        for prim in &scene.primitives {
            let ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(c) } = prim else {
                continue;
            };
            if st.color != color || *c != scene.plot_rect_pt {
                continue;
            }
            let mut cur: Option<PointPt> = None;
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
        }
        out
    };

    let visible_scene = compile_graph(&gs, &doc)?;
    assert_eq!(visible_scene.plotted_points.len(), 3);
    let p1 = visible_scene.plotted_points.iter().find(|p| p.source_cell.row == 1).ok_or("missing visible row 1")?.center_pt;
    assert_eq!(plotted_line_segments(&visible_scene, line_color).len(), 2, "unhidden 3-point series must have 2 connecting segments");
    let visible_eb = plotted_line_segments(&visible_scene, eb_color);
    let visible_stems = visible_eb.iter().filter(|(a, b)| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() > 2.0).count();
    let visible_caps = visible_eb.iter().filter(|(a, b)| (a.y - b.y).abs() < 1e-6 && (a.x - b.x).abs() > 2.0).count();
    assert_eq!((visible_stems, visible_caps), (3, 6), "expected 3 error-bar stems and 6 caps before hiding");
    let count_plotted_marker_fills = |scene: &ChartScene| -> usize {
        scene
            .primitives
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    ScenePrimitive::Path { fill: Some(f), clip: Some(c), .. } if f.color == marker_color && *c == scene.plot_rect_pt
                )
            })
            .count()
    };
    assert_eq!(count_plotted_marker_fills(&visible_scene), 3);

    // Hide middle observation (series=0, point=1).
    gs.spec.point_overrides.push(PointStyleOverride { series_index: 0, point_index: 1, hidden: true, ..PointStyleOverride::default() });
    let hidden_scene = compile_graph(&gs, &doc)?;

    assert_eq!(hidden_scene.plotted_points.len(), 2, "hidden point must be omitted from plotted_points");
    assert!(!hidden_scene.plotted_points.iter().any(|p| p.source_cell.row == 1));
    assert_eq!(count_plotted_marker_fills(&hidden_scene), 2, "hidden point marker fill must be omitted");

    let hidden_eb = plotted_line_segments(&hidden_scene, eb_color);
    let hidden_stems = hidden_eb.iter().filter(|(a, b)| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() > 2.0).count();
    let hidden_caps = hidden_eb.iter().filter(|(a, b)| (a.y - b.y).abs() < 1e-6 && (a.x - b.x).abs() > 2.0).count();
    assert_eq!((hidden_stems, hidden_caps), (2, 4), "hidden point error bar stem and caps must be omitted: {hidden_eb:?}");
    assert!(
        !hidden_eb.iter().any(|(a, b)| (0.5 * (a.x + b.x) - p1.x).abs() < 0.5),
        "no error bar or cap may remain near hidden x={}: {hidden_eb:?}",
        p1.x
    );

    let hidden_lines = plotted_line_segments(&hidden_scene, line_color);
    assert_eq!(
        hidden_lines.len(),
        0,
        "UnifiedV1 connecting line must break at hidden middle vertex rather than bridging across it (F4.9): {hidden_lines:?}"
    );
    let mut gs_legacy = gs.clone();
    gs_legacy.spec.figure_style.profile = curvebook_doc::FigureStyleProfile::LegacyV1;
    let legacy_hidden_scene = compile_graph(&gs_legacy, &doc)?;
    let legacy_hidden_lines = plotted_line_segments(&legacy_hidden_scene, line_color);
    assert_eq!(legacy_hidden_lines.len(), 1, "LegacyV1 must preserve legacy bridging across hidden middle vertex (F2.11): {legacy_hidden_lines:?}");
    assert!(
        !legacy_hidden_lines.iter().any(|(a, b)| (a.x - p1.x).abs() < 0.5 || (b.x - p1.x).abs() < 0.5),
        "connecting line must not contain a vertex at hidden point x={}: {legacy_hidden_lines:?}",
        p1.x
    );

    // Re-running analysis confirms hiding a graph point never excludes it from statistical analysis.
    let res_after = execute_analysis(&reg_spec, &ds, &HookContext::default())?;
    let slope_after = res_after.scalars.iter().find(|s| s.key == "Slope").map(|s| s.value).ok_or("missing Slope after")?;
    assert!((slope_after - baseline_slope).abs() < 1e-12);

    // 2. Spaghetti replicate trajectory: hiding (row=1, subcol=0) omits vertex & breaks only subcol=0's trajectory.
    let mut xy_rep = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 3)?;
    xy_rep.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)]].into();
    xy_rep.data_sets[0].cells = vec![
        vec![Cell::number(10.0), Cell::number(20.0)],
        vec![Cell::number(25.0), Cell::number(35.0)],
        vec![Cell::number(40.0), Cell::number(50.0)],
    ]
    .into();
    let ds_rep = DataSheet::new("xy-spag-ds", "XY Spag", TableArchetype::Xy(xy_rep))?;
    let spag_line_color = Rgba8::rgb(130, 50, 170);
    let mut gs_spag = GraphSheet::new_uninitialized_for_data("g-xy-spag", &ds_rep)?;
    gs_spag.spec.series[0].y_error_bars = None;
    gs_spag.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle::default()),
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.5,
            color: spag_line_color,
        }),
        area_fill: None,
        replicate_lines: ReplicateLineMode::IndividualReplicateTrajectories,
    };
    gs_spag.spec.point_overrides = vec![PointStyleOverride { series_index: 0, point_index: 1, subcol: Some(0), hidden: true, ..Default::default() }];
    doc.add_data_sheet(ds_rep)?;
    doc.add_graph_sheet(gs_spag.clone())?;
    let spag_scene = compile_graph(&gs_spag, &doc)?;
    assert_eq!(spag_scene.plotted_points.len(), 5, "only row=1 subcol=0 replicate marker should be hidden");
    assert!(!spag_scene.plotted_points.iter().any(|p| p.source_cell.row == 1 && p.source_cell.subcol == 0));
    // Replicate 0 is broken around row 1 (leaving singletons -> 0 segments); Replicate 1 stays intact (2 segments).
    let spag_segs = plotted_line_segments(&spag_scene, spag_line_color);
    assert_eq!(spag_segs.len(), 2, "only unhidden replicate trajectory 1 should keep its 2 segments: {spag_segs:?}");
    Ok(())
}

#[test]
fn cb_061_fit_summary_skips_retargeted_overlay_from_other_data_sheet() -> TestResult {
    use curvebook_chart::fit_summary::{FitSummarySpec, extract_fit_summary_entries};
    use curvebook_chart::{CompileOptions, compile_graph_with_options};

    // Two distinct XY data sheets: fit overlay belongs to `ds_other`, while `gs` plots `ds_primary`.
    let mut xy1 = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    let mut xy2 = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    for i in 0..3 {
        xy1.set_x_cell(i, Cell::number((i + 1) as f64))?;
        xy1.data_sets[0].cells[i][0] = Cell::number(2.0 * ((i + 1) as f64));
        xy2.set_x_cell(i, Cell::number((i + 1) as f64))?;
        xy2.data_sets[0].cells[i][0] = Cell::number(10.0 * ((i + 1) as f64));
    }
    xy1.data_sets[0].title = String::from("PrimaryY");
    xy2.data_sets[0].title = String::from("PrimaryY");
    let ds1 = DataSheet::new("ds-p", "Primary", TableArchetype::Xy(xy1))?;
    let ds2 = DataSheet::new("ds-o", "Other", TableArchetype::Xy(xy2))?;

    let reg_spec = AnalysisSpec::new("res-other", "ds-o", AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
    let rs_other = execute_analysis(&reg_spec, &ds2, &HookContext::default())?;

    let mut gs = GraphSheet::new_uninitialized_for_data("g-fit-sum", &ds1)?;
    gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-other"),
        sample_segments: 64,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds1)?;
    doc.add_data_sheet(ds2)?;
    doc.add_result_sheet(rs_other)?;
    doc.add_graph_sheet(gs.clone())?;

    let opts = CompileOptions { fit_summary: FitSummarySpec { enabled: true, ..FitSummarySpec::default() } };
    let scene = compile_graph_with_options(&gs, &doc, &opts)?;
    assert!(scene.warnings.iter().any(|w| w.code == "mismatched_fitted_curve_source"), "warnings: {:?}", scene.warnings);
    assert!(extract_fit_summary_entries(&gs, &doc, 4).is_empty(), "fit summary entries must omit retargeted/mismatched overlay");
    Ok(())
}

#[test]
fn cb_108_geometric_mean_sd_and_median_ci_error_bars() -> TestResult {
    // 1. Geometric mean + SD on [1, 10, 100]: ln = [0, ln(10), 2*ln(10)] -> mu_ln = ln(10), sd_ln = ln(10)
    //    Bounds = [exp(0), exp(2*ln(10))] = [1.0, 100.0] (symmetric on log/ratio, NOT 10 +/- 54.6).
    let mut col_geo = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3)?;
    for (r, v) in [1.0, 10.0, 100.0].into_iter().enumerate() {
        col_geo.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let ds_geo = DataSheet::new("col-geo-err", "Geo", TableArchetype::Column(col_geo))?;
    let mut gs_geo = GraphSheet::new_uninitialized_for_data("g-geo-err", &ds_geo)?;
    gs_geo.spec.y_axis.segments[0].scale = AxisScale::Log10;
    gs_geo.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::GeometricMean,
        fill_color: Rgba8::rgb(120, 160, 210),
        border_color: Rgba8::rgb(40, 60, 80),
        border_width_pt: 1.0,
        replicate_overlay: None,
    };
    gs_geo.spec.series[0].y_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::Sd,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.5),
        cap_width_pt: Some(6.0),
        color: Some(Rgba8::rgb(20, 20, 20)),
        ..ErrorBarSpec::default()
    });
    let mut doc_geo = ProjectDocument::default();
    doc_geo.add_data_sheet(ds_geo)?;
    doc_geo.add_graph_sheet(gs_geo.clone())?;
    let sc_geo = compile_graph(&gs_geo, &doc_geo)?;
    let err_warnings: Vec<_> = sc_geo.warnings.iter().filter(|w| w.severity == curvebook_chart::ChartWarningSeverity::Error).collect();
    assert!(err_warnings.is_empty(), "unexpected error warnings: {err_warnings:?}");
    // Log10 axis ticks let us check vertical whisker spans symmetric distances around y=10!
    let mut cap_ys: Vec<f64> = sc_geo
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if st.color == Rgba8::rgb(20, 20, 20) => {
                if let [PathCmd::MoveTo(a), PathCmd::LineTo(b)] = path.commands.as_slice()
                    && (a.y - b.y).abs() < 1e-6
                    && (a.x - b.x).abs() > 2.0
                {
                    Some(a.y)
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect();
    cap_ys.sort_by(f64::total_cmp);
    assert_eq!(cap_ys.len(), 2, "expected upper and lower error caps for geometric SD: {cap_ys:?}");
    let cap_top_y = cap_ys[0];
    let cap_bot_y = cap_ys[1];
    // Find bar top (y=10) from the bar fill rect.
    let bar_top_y = sc_geo
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), clip: Some(_), .. } if f.color == Rgba8::rgb(120, 160, 210) => path
                .commands
                .iter()
                .filter_map(|c| match c {
                    PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                    _ => None,
                })
                .reduce(f64::min),
            _ => None,
        })
        .expect("bar top");
    assert!(
        ((bar_top_y - cap_top_y) - (cap_bot_y - bar_top_y)).abs() < 1e-4,
        "geometric SD on log10 scale must be symmetric around geometric mean 10: top_dist={}, bot_dist={}",
        bar_top_y - cap_top_y,
        cap_bot_y - bar_top_y
    );

    // 2. Median + ConfidenceInterval95 uses exact binomial CI [1, 100]; Median + Sd emits warning & omits whisker.
    let mut col_med = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5)?;
    for (r, v) in [1.0, 2.0, 3.0, 4.0, 100.0].into_iter().enumerate() {
        col_med.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let ds_med = DataSheet::new("col-med-err", "Med", TableArchetype::Column(col_med))?;
    let mut gs_ci = GraphSheet::new_uninitialized_for_data("g-med-ci", &ds_med)?;
    gs_ci.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Median,
        fill_color: Rgba8::rgb(120, 160, 210),
        border_color: Rgba8::rgb(40, 60, 80),
        border_width_pt: 1.0,
        replicate_overlay: None,
    };
    gs_ci.spec.series[0].y_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::ConfidenceInterval95,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.5),
        cap_width_pt: Some(6.0),
        color: Some(Rgba8::rgb(25, 25, 25)),
        ..ErrorBarSpec::default()
    });
    let mut doc_med = ProjectDocument::default();
    doc_med.add_data_sheet(ds_med)?;
    doc_med.add_graph_sheet(gs_ci.clone())?;
    let sc_ci = compile_graph(&gs_ci, &doc_med)?;
    assert!(sc_ci.warnings.is_empty(), "median 95% CI should not warn: {:?}", sc_ci.warnings);
    let has_ci_caps = sc_ci
        .primitives
        .iter()
        .any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(st), clip: Some(_), .. } if st.color == Rgba8::rgb(25, 25, 25)));
    assert!(has_ci_caps, "Median + 95% CI must render exact binomial CI whisker");

    gs_ci.spec.series[0].y_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::Sd,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.5),
        cap_width_pt: Some(6.0),
        color: Some(Rgba8::rgb(25, 25, 25)),
        ..ErrorBarSpec::default()
    });
    let sc_incompat = compile_graph(&gs_ci, &doc_med)?;
    assert!(sc_incompat.warnings.iter().any(|w| w.code == "incompatible_summary_error_bar"));
    let has_sd_caps = sc_incompat
        .primitives
        .iter()
        .any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(st), clip: Some(_), .. } if st.color == Rgba8::rgb(25, 25, 25)));
    assert!(!has_sd_caps, "Median + SD must omit arithmetic SD whisker");
    Ok(())
}

#[test]
fn cb_160_significance_stars_respect_analysis_confidence_level() -> TestResult {
    let ds = col_sheet("col-cb160", "Confidence Stars", &[("A", &[1.0, 2.0, 3.0]), ("B", &[5.0, 6.0, 7.0])])?;
    let make_res = |confidence: ConfidenceLevel, significant: bool| -> ResultSheet {
        let mut spec = AnalysisSpec::new("res-cb160", "col-cb160", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
        spec.confidence_level = confidence;
        let mut res = ResultSheet::new(spec).unwrap();
        res.status = ResultStatus::UpToDate;
        res.pairwise_comparisons.push(PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("A"),
            label_b: String::from("B"),
            estimate_diff: Some(-4.0),
            raw_p_or_q: 0.03,
            is_fdr_q: false,
            significant,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        });
        res
    };

    let mut gs = GraphSheet::new_uninitialized_for_data("g-cb160", &ds)?;
    gs.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsOnly;
    gs.spec.comparisons = vec![PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-cb160"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::SummaryStars,
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: Some(14.0),
        cells: None,
    }];

    // At 95% confidence (alpha = 0.05), p = 0.03 -> "*".
    let mut doc95 = ProjectDocument::default();
    doc95.add_data_sheet(ds.clone())?;
    doc95.add_result_sheet(make_res(ConfidenceLevel::DEFAULT_95, true))?;
    doc95.add_graph_sheet(gs.clone())?;
    let sc95 = compile_graph(&gs, &doc95)?;
    assert!(scene_texts(&sc95).iter().any(|t| t == "*"), "95% confidence should render '*': {:?}", scene_texts(&sc95));

    // At 99% confidence (alpha = 0.01), p = 0.03 -> "ns" (not "*").
    let mut doc99 = ProjectDocument::default();
    doc99.add_data_sheet(ds)?;
    doc99.add_result_sheet(make_res(ConfidenceLevel::new(0.99)?, false))?;
    doc99.add_graph_sheet(gs.clone())?;
    let sc99 = compile_graph(&gs, &doc99)?;
    let texts99 = scene_texts(&sc99);
    assert!(texts99.iter().any(|t| t == "ns"), "99% confidence must render 'ns' for p=0.03: {texts99:?}");
    assert!(!texts99.iter().any(|t| t == "*"), "99% confidence must not render '*' for p=0.03: {texts99:?}");
    Ok(())
}

#[test]
fn cb_109_presummarized_parametric_iqr_range_and_summary_warnings() -> TestResult {
    // Mean/SD/N column with (20, 4, 5): requesting IQR or Range error bars or Median summary emits
    // explicit warnings and never fabricates IQR/Range whiskers from +/-SD.
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::MeanSdN, 1, 1)?;
    col.data_sets[0].cells[0] = vec![Cell::number(20.0), Cell::number(4.0), Cell::number(5.0)];
    let ds = DataSheet::new("col-presum-iqr", "Presum", TableArchetype::Column(col))?;
    let mut gs = GraphSheet::new_uninitialized_for_data("g-presum-iqr", &ds)?;
    gs.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Median,
        fill_color: Rgba8::rgb(100, 140, 200),
        border_color: Rgba8::rgb(30, 50, 80),
        border_width_pt: 1.0,
        replicate_overlay: None,
    };
    gs.spec.series[0].y_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::InterquartileRange,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.5),
        cap_width_pt: Some(6.0),
        color: Some(Rgba8::rgb(22, 22, 22)),
        ..ErrorBarSpec::default()
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(gs.clone())?;
    let sc_iqr = compile_graph(&gs, &doc)?;
    assert!(
        sc_iqr.warnings.iter().any(|w| w.code == "incompatible_summary_error_bar"),
        "expected incompatible_summary_error_bar for IQR on MeanSdN: {:?}",
        sc_iqr.warnings
    );
    assert!(
        sc_iqr.warnings.iter().any(|w| w.code == "incompatible_presummarized_summary"),
        "expected incompatible_presummarized_summary for Median on MeanSdN: {:?}",
        sc_iqr.warnings
    );
    assert!(
        !sc_iqr
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(st), clip: Some(_), .. } if st.color == Rgba8::rgb(22, 22, 22))),
        "IQR whisker must be omitted on MeanSdN"
    );
    Ok(())
}

#[test]
fn cb_110_unclipped_violin_expands_auto_range_and_warns_when_clamped() -> TestResult {
    let ds = col_sheet("col-cb110", "ViolinAuto", &[("G", &[0.0, 1.0, 2.0, 3.0, 10.0])])?;
    let mut gs = GraphSheet::new_uninitialized_for_data("g-cb110", &ds)?;
    gs.spec.series[0].gdo = GraphicalDataObject::Violin {
        fill_color: Rgba8::rgb(120, 175, 220),
        stroke_color: Rgba8::rgb(20, 40, 80),
        clip_to_observed_range: false,
        show_median_and_quartiles: true,
        half_violin_with_points: false,
    };
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(gs.clone())?;

    let sc_auto = compile_graph(&gs, &doc)?;
    assert!(!sc_auto.warnings.iter().any(|w| w.code == "violin_tails_clamped"), "auto-range should fit unclipped tails: {:?}", sc_auto.warnings);
    // Violin polygon must stay strictly inside the plot rect (not touching clipped top/bottom edge flatly!).
    let poly_ys: Vec<f64> = sc_auto
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), clip: Some(_), .. } if f.color == Rgba8::rgb(120, 175, 220) => Some(
                path.commands
                    .iter()
                    .filter_map(|c| match c {
                        PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(!poly_ys.is_empty(), "expected violin polygon");
    let min_py = poly_ys.iter().copied().reduce(f64::min).unwrap();
    let max_py = poly_ys.iter().copied().reduce(f64::max).unwrap();
    assert!(
        min_py > sc_auto.plot_rect_pt.y + 1.0 && max_py < sc_auto.plot_rect_pt.bottom() - 1.0,
        "auto-ranged violin tails should not hit plot edge flatly: {min_py}..{max_py} vs {:?}",
        sc_auto.plot_rect_pt
    );

    // Explicit tight range [0, 10] clamps KDE tails and emits violin_tails_clamped warning.
    gs.spec.y_axis.segments[0].min = Some(0.0);
    gs.spec.y_axis.segments[0].max = Some(10.0);
    let sc_clamped = compile_graph(&gs, &doc)?;
    assert!(sc_clamped.warnings.iter().any(|w| w.code == "violin_tails_clamped"), "expected violin_tails_clamped warning: {:?}", sc_clamped.warnings);
    Ok(())
}

#[test]
fn cb_133_twelve_long_legend_series_never_overlap_plot_and_skip_hidden_empty() -> TestResult {
    use curvebook_chart::preflight_check_scene;

    let mut xy = XyTable::new(SubcolumnMode::Single, 12, 4).unwrap();
    for (i, ds) in xy.data_sets.iter_mut().enumerate() {
        ds.title = format!("Treatment {} with a fairly long descriptive name (n=6)", i + 1);
    }
    for (r, x_row) in xy.x_cells.iter_mut().enumerate() {
        x_row[0] = Cell::number((r + 1) as f64);
        for (c, ds) in xy.data_sets.iter_mut().enumerate() {
            ds.cells[r][0] = Cell::number(((c + 1) * (r + 1)) as f64);
        }
    }
    let ds = DataSheet::new("ds-12-leg", "Long Legend", TableArchetype::Xy(xy)).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-12-leg", &ds).unwrap();
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    gs.spec.legend = curvebook_doc::LegendSpec { visible: true, position_pt: None, bordered: true, ..curvebook_doc::LegendSpec::default() };

    let sc = compile_graph(&gs, &doc)?;
    let (bx, by, bw, bh) = sc
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: Some(_), clip: None } if f.color == Rgba8::rgba(255, 255, 255, 235) => {
                let mut xs = Vec::new();
                let mut ys = Vec::new();
                for cmd in &path.commands {
                    if let PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) = cmd {
                        xs.push(pt.x);
                        ys.push(pt.y);
                    }
                }
                let x0 = xs.iter().copied().reduce(f64::min)?;
                let x1 = xs.iter().copied().reduce(f64::max)?;
                let y0 = ys.iter().copied().reduce(f64::min)?;
                let y1 = ys.iter().copied().reduce(f64::max)?;
                Some((x0, y0, x1 - x0, y1 - y0))
            }
            _ => None,
        })
        .expect("expected bordered legend rectangle");
    let pr = sc.plot_rect_pt;
    let intersects_plot = bx < pr.right() - 0.5 && (bx + bw) > pr.x + 0.5 && by < pr.bottom() - 0.5 && (by + bh) > pr.y + 0.5;
    assert!(!intersects_plot, "12-series legend ({bx:.1},{by:.1},{bw:.1}x{bh:.1}) must NOT intersect plot {pr:?}");
    assert!(bx >= 0.0 && bx + bw <= sc.width_pt + 0.5 && by + bh <= sc.height_pt + 0.5, "legend overflowed 360x260 canvas");

    // Series with show_raw_data: false (no overlay) and empty legend_label must produce no legend entries.
    let mut xy_small = XyTable::new(SubcolumnMode::Single, 3, 3).unwrap();
    xy_small.data_sets[0].title = String::from("Visible Series");
    xy_small.data_sets[1].title = String::from("Hidden Raw Series");
    xy_small.data_sets[2].title = String::from("Unnamed Blank Label");
    for (r, x_row) in xy_small.x_cells.iter_mut().enumerate() {
        x_row[0] = Cell::number((r + 1) as f64);
        for (c, ds) in xy_small.data_sets.iter_mut().enumerate() {
            ds.cells[r][0] = Cell::number((r + c + 1) as f64);
        }
    }
    let ds_sm = DataSheet::new("ds-hide-leg", "Hidden Legend", TableArchetype::Xy(xy_small)).unwrap();
    let mut doc_sm = ProjectDocument::default();
    doc_sm.add_data_sheet(ds_sm.clone()).unwrap();
    let mut gs_sm = GraphSheet::new_uninitialized_for_data("g-hide-leg", &ds_sm).unwrap();
    gs_sm.spec.legend = curvebook_doc::LegendSpec { visible: true, position_pt: None, bordered: true, ..curvebook_doc::LegendSpec::default() };
    gs_sm.spec.series[1].show_raw_data = false;
    gs_sm.spec.series[2].legend_label = Some(String::new());
    let sc_sm = compile_graph(&gs_sm, &doc_sm)?;
    let texts_sm = find_texts(&sc_sm);
    assert!(texts_sm.iter().any(|t| t == "Visible Series"));
    assert!(!texts_sm.iter().any(|t| t.contains("Hidden Raw")), "non-drawing series must omit legend: {texts_sm:?}");

    // Tiny canvas forcing legend shrink / overlap surfaces both export warning and preflight issue.
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(140.0, 90.0);
    let sc_tiny = compile_graph(&gs, &doc)?;
    assert!(
        sc_tiny.warnings.iter().any(|w| w.code == "legend_text_shrunk" || w.code == "legend_overlaps_plot"),
        "expected legend warning on tiny canvas: {:?}",
        sc_tiny.warnings
    );
    let issues = preflight_check_scene(&sc_tiny);
    assert!(
        issues.iter().any(|i| i.code == "legend_text_shrunk" || i.code == "legend_overlaps_plot"),
        "expected legend preflight issue on tiny canvas: {issues:?}"
    );
    Ok(())
}

#[test]
fn cb_188_analytic_off_scale_xy_clipping_preserves_slopes_and_warns() -> TestResult {
    use curvebook_chart::preflight_check_scene;

    let line_color = Rgba8::rgb(18, 92, 168);
    let marker_color = Rgba8::rgb(204, 68, 34);

    let build_scene = |ys: [f64; 4], kind: LineConnectionKind| -> Result<ChartScene, Box<dyn std::error::Error>> {
        let mut doc = ProjectDocument::new("CB-188 Clip").unwrap();
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
        xy.data_sets[0].title = String::from("Signal");
        for (r, (xv, yv)) in [(1.0, ys[0]), (2.0, ys[1]), (3.0, ys[2]), (4.0, ys[3])].into_iter().enumerate() {
            xy.x_cells[r][0] = Cell::number(xv);
            xy.data_sets[0].cells[r][0] = Cell::number(yv);
        }
        let ds = DataSheet::new("d-clip", "Clip Data", TableArchetype::Xy(xy)).unwrap();
        let mut gs = GraphSheet::new_uninitialized_for_data("g-clip", &ds).unwrap();
        gs.spec.x_axis.segments[0].min = Some(0.0);
        gs.spec.x_axis.segments[0].max = Some(5.0);
        gs.spec.y_axis.segments[0].min = Some(0.0);
        gs.spec.y_axis.segments[0].max = Some(10.0);
        gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle { fill_color: marker_color, stroke_color: marker_color, ..MarkerStyle::default() }),
            line: Some(ConnectingLineStyle { kind, dash_style: LineDashStyle::Solid, stroke_width_pt: 1.8, color: line_color }),
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
        doc.add_data_sheet(ds).unwrap();
        doc.add_graph_sheet(gs.clone()).unwrap();
        Ok(compile_graph(&gs, &doc)?)
    };

    // 1. Canonical CB-188 case: Y = [1, 15, 5, 8] on manual Y=[0, 10], X=[0, 5].
    let scene = build_scene([1.0, 15.0, 5.0, 8.0], LineConnectionKind::PointToPoint)?;
    assert!(all_points_finite(&scene));
    assert_eq!(scene.plotted_points.len(), 3, "off-scale point Y=15 must be suppressed from plotted_points");
    assert!(!scene.plotted_points.iter().any(|p| p.source_cell.row == 1), "row 1 marker must be suppressed");

    assert!(
        scene.warnings.iter().any(|w| w.code == "axis_segment_out_of_range" && w.message.contains("1 off-scale point")),
        "expected structured hidden-point warning with count=1: {:?}",
        scene.warnings
    );
    let preflight = preflight_check_scene(&scene);
    assert!(
        preflight.iter().any(|i| i.code == "axis_segment_out_of_range" && i.message.contains("1 off-scale point")),
        "expected preflight issue reporting 1 hidden point: {preflight:?}"
    );

    // Collect every line segment of our series stroke.
    let segs: Vec<(PointPt, PointPt)> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) } if st.color == line_color => Some(path),
            _ => None,
        })
        .flat_map(|path| {
            let mut out = Vec::new();
            let mut cur: Option<PointPt> = None;
            for cmd in &path.commands {
                match *cmd {
                    PathCmd::MoveTo(pt) => cur = Some(pt),
                    PathCmd::LineTo(pt) => {
                        if let Some(prev) = cur {
                            out.push((prev, pt));
                        }
                        cur = Some(pt);
                    }
                    _ => {}
                }
            }
            out
        })
        .collect();
    assert_eq!(segs.len(), 3, "expected 3 analytic clipped segments (1->top, top->3, 3->4), got: {segs:?}");

    let r = scene.plot_rect_pt;
    let map_x = |x: f64| r.x + (x / 5.0) * r.width;
    let map_y = |y: f64| r.bottom() - (y / 10.0) * r.height;

    // Exact analytic intersections at y = 10:
    // Segment 1->2: (1, 1) -> (2, 15) hits y=10 at x = 1 + 9/14 = 1.642857...
    // Segment 2->3: (2, 15) -> (3, 5) hits y=10 at x = 2.5
    let expected_exit_x = map_x(1.0 + 9.0 / 14.0);
    let expected_reentry_x = map_x(2.5);
    assert!((segs[0].0.x - map_x(1.0)).abs() < 1e-3 && (segs[0].0.y - map_y(1.0)).abs() < 1e-3, "seg0 start: {:?}", segs[0]);
    assert!(
        (segs[0].1.x - expected_exit_x).abs() < 1e-3 && (segs[0].1.y - r.y).abs() < 1e-3,
        "seg0 must hit top border analytically (not clamped x=2): {:?}",
        segs[0]
    );
    assert!((segs[1].0.x - expected_reentry_x).abs() < 1e-3 && (segs[1].0.y - r.y).abs() < 1e-3, "seg1 must re-enter at x=2.5: {:?}", segs[1]);
    assert!((segs[1].1.x - map_x(3.0)).abs() < 1e-3 && (segs[1].1.y - map_y(5.0)).abs() < 1e-3, "seg1 end: {:?}", segs[1]);
    assert!((segs[2].0.x - map_x(3.0)).abs() < 1e-3 && (segs[2].1.x - map_x(4.0)).abs() < 1e-3, "seg2: {:?}", segs[2]);

    // Every clipped coordinate must lie strictly within plot_rect_pt.
    for &(a, b) in &segs {
        for p in [a, b] {
            assert!(
                p.x >= r.x - 1e-4 && p.x <= r.right() + 1e-4 && p.y >= r.y - 1e-4 && p.y <= r.bottom() + 1e-4,
                "clipped point {p:?} escaped plot_rect {r:?}"
            );
        }
    }

    // 2. Staircase and MonotonicCubicSpline also clip cleanly within plot_rect_pt.
    for kind in [LineConnectionKind::Staircase, LineConnectionKind::MonotonicCubicSpline] {
        let sc_kind = build_scene([1.0, 15.0, 5.0, 8.0], kind)?;
        assert!(all_points_finite(&sc_kind));
        let has_top_border_hit = sc_kind.primitives.iter().any(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) } if st.color == line_color => {
                path.commands.iter().any(|c| match *c {
                    PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => (pt.y - sc_kind.plot_rect_pt.y).abs() < 0.5,
                    _ => false,
                })
            }
            _ => false,
        });
        assert!(has_top_border_hit, "{kind:?} should clip cleanly to the top plot border");
    }

    // 3. Extreme outliers (1e30, 1e300, and opposing -1e308/+1e308) produce strictly bounded finite coordinates
    //    and preserve both entry and exit segments without catastrophic cancellation.
    for ys in [[1.0, 1e30, 5.0, 8.0], [1.0, 1e300, 5.0, 8.0], [1.0, -1e308, 1e308, 8.0]] {
        let sc_ext = build_scene(ys, LineConnectionKind::PointToPoint)?;
        assert!(all_points_finite(&sc_ext));
        let ext_r = sc_ext.plot_rect_pt;
        let mut seg_count = 0usize;
        for prim in &sc_ext.primitives {
            if let ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) } = prim
                && st.color == line_color
            {
                for cmd in &path.commands {
                    if let PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) = *cmd {
                        assert!(
                            pt.x.is_finite()
                                && pt.y.is_finite()
                                && pt.x >= ext_r.x - 1e-4
                                && pt.x <= ext_r.right() + 1e-4
                                && pt.y >= ext_r.y - 1e-4
                                && pt.y <= ext_r.bottom() + 1e-4,
                            "extreme outlier {ys:?} produced out-of-bounds coord {pt:?} vs {ext_r:?}"
                        );
                    }
                    if matches!(cmd, PathCmd::LineTo(_)) {
                        seg_count += 1;
                    }
                }
            }
        }
        assert!(seg_count >= 3, "extreme outlier {ys:?} must preserve clipped connecting segments, got {seg_count}");
        assert!(sc_ext.warnings.iter().any(|w| w.code == "axis_segment_out_of_range"), "expected hidden-point warning for {ys:?}");
    }
    Ok(())
}

#[test]
fn cb_188_broken_axis_and_log_axis_analytic_clipping_and_warnings() -> TestResult {
    use curvebook_chart::{Path2D, preflight_check_scene};

    let line_color = Rgba8::rgb(24, 110, 80);

    // 1. Broken Y axis [0, 12] + [990, 1110] with Y=500 in the break gap:
    //    marker suppressed, axis_break_gap_skipped warning + preflight, clipped lines in both segments, zero ink in gap.
    let mut xy_brk = XyTable::new(SubcolumnMode::Single, 1, 5)?;
    for (r, (xv, yv)) in [(1.0, 2.0), (2.0, 5.0), (3.0, 500.0), (4.0, 8.0), (5.0, 1050.0)].into_iter().enumerate() {
        xy_brk.x_cells[r][0] = Cell::number(xv);
        xy_brk.data_sets[0].cells[r][0] = Cell::number(yv);
    }
    let ds_brk = DataSheet::new("d-cb188-brk", "Broken Clip", TableArchetype::Xy(xy_brk))?;
    let mut gs_brk = GraphSheet::new_uninitialized_for_data("g-cb188-brk", &ds_brk)?;
    gs_brk.spec.y_axis.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(12.0), ..AxisSegment::default() },
        AxisSegment { min: Some(990.0), max: Some(1110.0), ..AxisSegment::default() },
    ];
    gs_brk.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle::default()),
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.6,
            color: line_color,
        }),
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::default(),
    };
    let mut doc_brk = ProjectDocument::default();
    doc_brk.add_data_sheet(ds_brk)?;
    doc_brk.add_graph_sheet(gs_brk.clone())?;
    let sc_brk = compile_graph(&gs_brk, &doc_brk)?;
    assert!(all_points_finite(&sc_brk));
    assert_eq!(sc_brk.plotted_points.len(), 4, "gap point Y=500 marker must be suppressed");
    assert!(sc_brk.warnings.iter().any(|w| w.code == "axis_break_gap_skipped" && w.message.contains("1 point")));
    assert!(preflight_check_scene(&sc_brk).iter().any(|i| i.code == "axis_break_gap_skipped"));

    let brk_paths: Vec<&Path2D> = sc_brk
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) } if st.color == line_color => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(brk_paths.len(), 2, "expected clipped line paths in both Y segments (none bridging the break gap): {brk_paths:?}");
    let gap_mid_y = sc_brk.plot_rect_pt.y + 0.5 * sc_brk.plot_rect_pt.height;
    for path in &brk_paths {
        let ys: Vec<f64> = path
            .commands
            .iter()
            .filter_map(|c| match *c {
                PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                _ => None,
            })
            .collect();
        assert!(
            !(ys.iter().any(|&y| y < gap_mid_y - 2.0) && ys.iter().any(|&y| y > gap_mid_y + 2.0)),
            "single broken-axis line path must never cross the Y break gap: {ys:?}"
        );
    }

    // 2. Log10 Y axis [1, 100] with off-scale positive Y=1000 (clipped analytically in log10 space)
    //    and non-positive Y=-5 (breaks line, emits non_positive_on_log_axis, zero NaN/Inf).
    let mut xy_log = XyTable::new(SubcolumnMode::Single, 1, 5)?;
    for (r, (xv, yv)) in [(1.0, 10.0), (2.0, 1000.0), (3.0, 10.0), (4.0, -5.0), (5.0, 10.0)].into_iter().enumerate() {
        xy_log.x_cells[r][0] = Cell::number(xv);
        xy_log.data_sets[0].cells[r][0] = Cell::number(yv);
    }
    let ds_log = DataSheet::new("d-cb188-log", "Log Clip", TableArchetype::Xy(xy_log))?;
    let mut gs_log = GraphSheet::new_uninitialized_for_data("g-cb188-log", &ds_log)?;
    gs_log.spec.x_axis.segments[0].min = Some(0.0);
    gs_log.spec.x_axis.segments[0].max = Some(6.0);
    gs_log.spec.y_axis.segments = vec![AxisSegment { min: Some(1.0), max: Some(100.0), scale: AxisScale::Log10, ..AxisSegment::default() }];
    gs_log.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle::default()),
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.6,
            color: line_color,
        }),
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::default(),
    };
    let mut doc_log = ProjectDocument::default();
    doc_log.add_data_sheet(ds_log)?;
    doc_log.add_graph_sheet(gs_log.clone())?;
    let sc_log = compile_graph(&gs_log, &doc_log)?;
    assert!(all_points_finite(&sc_log));
    assert_eq!(sc_log.plotted_points.len(), 3, "Y=1000 and Y=-5 markers must both be suppressed");
    assert!(sc_log.warnings.iter().any(|w| w.code == "axis_segment_out_of_range"), "expected off-scale warning for Y=1000: {:?}", sc_log.warnings);
    assert!(sc_log.warnings.iter().any(|w| w.code == "non_positive_on_log_axis"), "expected log domain warning for Y=-5: {:?}", sc_log.warnings);

    let log_segs: Vec<(PointPt, PointPt)> = sc_log
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) } if st.color == line_color => Some(path),
            _ => None,
        })
        .flat_map(|path| {
            let mut out = Vec::new();
            let mut cur: Option<PointPt> = None;
            for cmd in &path.commands {
                match *cmd {
                    PathCmd::MoveTo(pt) => cur = Some(pt),
                    PathCmd::LineTo(pt) => {
                        if let Some(prev) = cur {
                            out.push((prev, pt));
                        }
                        cur = Some(pt);
                    }
                    _ => {}
                }
            }
            out
        })
        .collect();
    assert_eq!(log_segs.len(), 2, "expected exactly 2 clipped segments (1->1.5 top, 2.5 top->3) and none touching x=4: {log_segs:?}");
    let lr = sc_log.plot_rect_pt;
    let map_lx = |x: f64| lr.x + (x / 6.0) * lr.width;
    // In log10 space: log10(10)=1, log10(100)=2, log10(1000)=3 => hits y=100 at x=1.5 and x=2.5!
    assert!((log_segs[0].1.x - map_lx(1.5)).abs() < 1e-3 && (log_segs[0].1.y - lr.y).abs() < 1e-3, "log10 clip exit: {:?}", log_segs[0]);
    assert!((log_segs[1].0.x - map_lx(2.5)).abs() < 1e-3 && (log_segs[1].0.y - lr.y).abs() < 1e-3, "log10 clip entry: {:?}", log_segs[1]);
    Ok(())
}

#[test]
fn broken_axis_spline_with_offset_clips_per_segment_without_duplicate_traces() -> TestResult {
    let line_color = Rgba8::rgb(24, 112, 196);
    let fill_color = Rgba8::rgba(24, 112, 196, 80);

    for kind in [LineConnectionKind::MonotonicCubicSpline, LineConnectionKind::AkimaSpline] {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5)?;
        xy.data_sets[0].title = String::from("Spline");
        for (r, &(x, y)) in [(1.0, 2.0), (2.0, 3.0), (3.0, 5.0), (4.0, 6.0), (5.0, 8.0)].iter().enumerate() {
            xy.x_cells[r][0] = Cell::number(x);
            xy.data_sets[0].cells[r][0] = Cell::number(y);
        }
        let ds = DataSheet::new(SheetId::new("xy-broken-spline"), "BrokenSpline", TableArchetype::Xy(xy))?;
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-broken-spline"), &ds)?;
        gs.spec.kind = GraphKind::Xy;
        gs.spec.x_axis.segments = vec![
            curvebook_doc::AxisSegment { min: Some(0.0), max: Some(2.0), length_share: 1.0, ..Default::default() },
            curvebook_doc::AxisSegment { min: Some(4.0), max: Some(6.0), length_share: 1.0, ..Default::default() },
        ];
        gs.spec.y_axis.segments[0].min = Some(0.0);
        gs.spec.y_axis.segments[0].max = Some(10.0);
        gs.spec.series[0].offset.x_pt = 4.0;
        gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
            marker: None,
            line: Some(curvebook_doc::ConnectingLineStyle { kind, dash_style: LineDashStyle::Solid, stroke_width_pt: 1.5, color: line_color }),
            area_fill: Some(curvebook_doc::AreaFillSpec { fill_color, baseline_y: 0.0 }),
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds)?;
        doc.add_graph_sheet(gs.clone())?;

        let scene = compile_graph(&gs, &doc)?;
        assert!(all_points_finite(&scene));

        let stroke_paths: Vec<&curvebook_chart::Path2D> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(st), .. } if st.color == line_color => Some(path),
                _ => None,
            })
            .collect();
        assert_eq!(stroke_paths.len(), 2, "{kind:?} should emit exactly two disjoint cell traces, got {}", stroke_paths.len());

        let x_bounds = |path: &curvebook_chart::Path2D| -> (f64, f64) {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for cmd in &path.commands {
                match *cmd {
                    PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                        lo = lo.min(p.x);
                        hi = hi.max(p.x);
                    }
                    PathCmd::QuadTo { control, to } => {
                        lo = lo.min(control.x).min(to.x);
                        hi = hi.max(control.x).max(to.x);
                    }
                    PathCmd::CubicTo { c1, c2, to } => {
                        lo = lo.min(c1.x).min(c2.x).min(to.x);
                        hi = hi.max(c1.x).max(c2.x).max(to.x);
                    }
                    PathCmd::Close => {}
                }
            }
            (lo, hi)
        };
        let (l_min, l_max) = x_bounds(stroke_paths[0]);
        let (r_min, r_max) = x_bounds(stroke_paths[1]);
        assert!(
            l_max + 2.0 < r_min,
            "{kind:?} left cell trace [{l_min:.2}, {l_max:.2}] and right cell trace [{r_min:.2}, {r_max:.2}] must stay disjoint across the broken-axis gap"
        );

        let fill_paths: Vec<&curvebook_chart::Path2D> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: Some(f), stroke: None, .. } if f.color == fill_color => Some(path),
                _ => None,
            })
            .collect();
        assert_eq!(fill_paths.len(), 2, "{kind:?} should emit two disjoint area fills");
        let (fl_min, fl_max) = x_bounds(fill_paths[0]);
        let (fr_min, fr_max) = x_bounds(fill_paths[1]);
        assert!(
            fl_max + 2.0 < fr_min,
            "{kind:?} area fills [{fl_min:.2}, {fl_max:.2}] and [{fr_min:.2}, {fr_max:.2}] must not overlap across the gap"
        );
    }
    Ok(())
}

#[test]
fn off_scale_line_above_y_max_preserves_visible_area_fill_underneath() -> TestResult {
    let fill_color = Rgba8::rgba(46, 134, 171, 110);
    let line_color = Rgba8::rgb(46, 134, 171);

    for kind in [LineConnectionKind::PointToPoint, LineConnectionKind::Staircase, LineConnectionKind::MonotonicCubicSpline] {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2)?;
        xy.data_sets[0].title = String::from("High");
        xy.x_cells[0][0] = Cell::number(1.0);
        xy.x_cells[1][0] = Cell::number(2.0);
        xy.data_sets[0].cells[0][0] = Cell::number(11.0);
        xy.data_sets[0].cells[1][0] = Cell::number(12.0);
        let ds = DataSheet::new(SheetId::new("xy-offscale-area"), "OffscaleArea", TableArchetype::Xy(xy))?;
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-offscale-area"), &ds)?;
        gs.spec.kind = GraphKind::Xy;
        gs.spec.x_axis.segments[0].min = Some(0.0);
        gs.spec.x_axis.segments[0].max = Some(3.0);
        gs.spec.y_axis.segments[0].min = Some(0.0);
        gs.spec.y_axis.segments[0].max = Some(10.0);
        gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
            marker: None,
            line: Some(curvebook_doc::ConnectingLineStyle { kind, dash_style: LineDashStyle::Solid, stroke_width_pt: 1.5, color: line_color }),
            area_fill: Some(curvebook_doc::AreaFillSpec { fill_color, baseline_y: 0.0 }),
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds)?;
        doc.add_graph_sheet(gs.clone())?;

        let scene = compile_graph(&gs, &doc)?;
        assert!(all_points_finite(&scene));

        let fills: Vec<&curvebook_chart::Path2D> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: Some(f), stroke: None, .. } if f.color == fill_color => Some(path),
                _ => None,
            })
            .collect();
        assert_eq!(fills.len(), 1, "{kind:?}: entirely off-scale upper curve must still emit visible area fill");

        let r = scene.plot_rect_pt;
        let expected_x1 = r.x + (1.0 / 3.0) * r.width;
        let expected_x2 = r.x + (2.0 / 3.0) * r.width;
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for cmd in &fills[0].commands {
            if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) = *cmd {
                min_x = min_x.min(p.x);
                max_x = max_x.max(p.x);
                min_y = min_y.min(p.y);
                max_y = max_y.max(p.y);
            }
        }
        assert!((min_x - expected_x1).abs() < 1e-3 && (max_x - expected_x2).abs() < 1e-3, "{kind:?} X span [{min_x}, {max_x}]");
        assert!((min_y - r.y).abs() < 1e-3 && (max_y - r.bottom()).abs() < 1e-3, "{kind:?} Y span [{min_y}, {max_y}] vs [{}, {}]", r.y, r.bottom());
    }
    Ok(())
}

fn build_nested_table_with_unit_counts(group_specs: &[(&str, &[&[f64]])]) -> TestResult<NestedTable> {
    let max_units = group_specs.iter().map(|(_, units)| units.len()).max().unwrap_or(1);
    let max_rows = group_specs.iter().flat_map(|(_, units)| units.iter().map(|u| u.len())).max().unwrap_or(1);
    let mut table = NestedTable::new(group_specs.len(), max_units, max_rows)?;
    for (g_idx, (title, units)) in group_specs.iter().enumerate() {
        table.groups[g_idx].title = (*title).to_owned();
        for (b_idx, tech_vals) in units.iter().enumerate() {
            for (r_idx, &v) in tech_vals.iter().enumerate() {
                table.groups[g_idx].cells[r_idx][b_idx] = Cell::number(v);
            }
        }
    }
    Ok(table)
}

#[test]
fn nested_bar_suppresses_inferential_error_bars_for_single_unit() -> TestResult {
    // OneUnit: 1 experimental unit with 4 widely spread technical replicates (mean 40, tech SD ~25.8).
    // TwoUnits: 2 experimental units with means 30 and 50 (grand mean 40, unit SEM 10).
    // FiveUnits: 5 experimental units with means 20, 30, 40, 50, 60 (grand mean 40, unit SEM ~7.071).
    let nested = build_nested_table_with_unit_counts(&[
        ("OneUnit", &[&[10.0, 30.0, 50.0, 70.0]]),
        ("TwoUnits", &[&[28.0, 30.0, 32.0, 30.0], &[48.0, 50.0, 52.0, 50.0]]),
        (
            "FiveUnits",
            &[&[19.0, 20.0, 21.0, 20.0], &[29.0, 30.0, 31.0, 30.0], &[39.0, 40.0, 41.0, 40.0], &[49.0, 50.0, 51.0, 50.0], &[59.0, 60.0, 61.0, 60.0]],
        ),
    ])?;

    let err_color = Rgba8::rgba(0xC0, 0x11, 0x22, 0xFF);
    for metric in [ErrorBarMetric::Sem, ErrorBarMetric::ConfidenceInterval95] {
        let mut doc = ProjectDocument::default();
        let ds = DataSheet::new(SheetId::new("d-nested-bar"), "NestedBar", TableArchetype::Nested(nested.clone()))?;
        doc.add_data_sheet(ds.clone())?;
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nested-bar"), &ds)?;
        gs.spec.y_axis.segments[0].min = Some(-100.0);
        gs.spec.y_axis.segments[0].max = Some(200.0);
        for s in &mut gs.spec.series {
            s.gdo = GraphicalDataObject::BarWithReplicates {
                summary: SummaryMeasure::Mean,
                fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
                border_color: Rgba8::BLACK,
                border_width_pt: 1.0,
                replicate_overlay: None,
            };
            s.y_error_bars = Some(ErrorBarSpec {
                metric,
                direction: ErrorBarDirection::Both,
                cap_width_pt: Some(6.0),
                stroke_width_pt: Some(1.25),
                color: Some(err_color),
                ..ErrorBarSpec::default()
            });
        }

        let scene = compile_graph(&gs, &doc)?;
        assert!(all_points_finite(&scene));

        assert!(
            scene.warnings.iter().any(|w| w.code == "nested_single_unit_no_inferential_bar" && w.message.contains("OneUnit")),
            "{metric:?}: expected nested_single_unit_no_inferential_bar warning for OneUnit, got {:?}",
            scene.warnings
        );

        let plot = scene.plot_rect_pt;
        let slot_w = plot.width / 3.0;
        let mut slot_err_counts = [0usize; 3];
        for prim in &scene.primitives {
            if let ScenePrimitive::Path { path, stroke: Some(st), .. } = prim
                && st.color == err_color
            {
                let mut sum_x = 0.0;
                let mut cnt = 0usize;
                for cmd in &path.commands {
                    if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) = *cmd {
                        sum_x += p.x;
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    let mean_x = sum_x / (cnt as f64);
                    let slot = if mean_x < plot.x + slot_w {
                        0
                    } else if mean_x < plot.x + 2.0 * slot_w {
                        1
                    } else {
                        2
                    };
                    slot_err_counts[slot] += 1;
                }
            }
        }
        assert_eq!(slot_err_counts[0], 0, "{metric:?}: n = 1 unit group must draw zero inferential error bars, got {slot_err_counts:?}");
        assert!(slot_err_counts[1] > 0, "{metric:?}: n = 2 unit group must draw between-unit error bar, got {slot_err_counts:?}");
        assert!(slot_err_counts[2] > 0, "{metric:?}: n = 5 unit group must draw between-unit error bar, got {slot_err_counts:?}");
    }
    Ok(())
}

#[test]
fn nested_box_and_violin_keep_unit_level_without_mixing_technical_replicates() -> TestResult {
    use curvebook_chart::ChartWarningSeverity::{Error, Notice};
    let mixed = build_nested_table_with_unit_counts(&[
        ("OneUnit", &[&[10.0, 30.0, 50.0, 70.0]]),
        ("TwoUnits", &[&[28.0, 30.0, 32.0, 30.0], &[48.0, 50.0, 52.0, 50.0]]),
        (
            "FiveUnits",
            &[&[19.0, 20.0, 21.0, 20.0], &[29.0, 30.0, 31.0, 30.0], &[39.0, 40.0, 41.0, 40.0], &[49.0, 50.0, 51.0, 50.0], &[59.0, 60.0, 61.0, 60.0]],
        ),
    ])?;

    let all_two = build_nested_table_with_unit_counts(&[
        ("Ctrl", &[&[10.0, 12.0, 14.0, 16.0], &[20.0, 22.0, 24.0, 26.0]]),
        ("Drug", &[&[30.0, 32.0, 34.0, 36.0], &[40.0, 42.0, 44.0, 46.0]]),
    ])?;

    let all_five =
        build_nested_table_with_unit_counts(&[("FiveUnits", &[&[10.0, 12.0], &[20.0, 22.0], &[30.0, 32.0], &[40.0, 42.0], &[50.0, 52.0]])])?;

    let dist_fill = Rgba8::rgba(0x55, 0x88, 0xCC, 0xFF);
    let dist_stroke = Rgba8::rgba(0x11, 0x22, 0x33, 0xFF);
    let dist_gdos = [
        (
            "box",
            GraphicalDataObject::BoxAndWhisker {
                whiskers: WhiskerMethod::Tukey1_5Iqr,
                fill_color: dist_fill,
                stroke_color: dist_stroke,
                show_outliers: true,
                show_all_points: false,
            },
        ),
        (
            "violin",
            GraphicalDataObject::Violin {
                fill_color: dist_fill,
                stroke_color: dist_stroke,
                clip_to_observed_range: true,
                show_median_and_quartiles: true,
                half_violin_with_points: false,
            },
        ),
    ];

    for (label, gdo) in dist_gdos {
        // 1. Mixed table (n = 1, 2, 5): groups < 5 draw raw unit-mean points; n = 5 draws unit-level box/violin.
        let mut doc = ProjectDocument::default();
        let ds = DataSheet::new(SheetId::new("d-nested-mixed"), "NestedMixed", TableArchetype::Nested(mixed.clone()))?;
        doc.add_data_sheet(ds.clone())?;
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nested-mixed"), &ds)?;
        for s in &mut gs.spec.series {
            s.gdo = gdo.clone();
            s.y_error_bars = None;
        }
        let scene = compile_graph(&gs, &doc)?;
        assert!(all_points_finite(&scene), "{label}: mixed scene finite");

        let g0_pts: Vec<&str> = scene.plotted_points.iter().filter(|p| p.source_cell.col == 0).map(|p| p.value_summary.as_str()).collect();
        let g1_pts: Vec<&str> = scene.plotted_points.iter().filter(|p| p.source_cell.col == 1).map(|p| p.value_summary.as_str()).collect();
        assert_eq!(g0_pts.len(), 1, "{label}: n=1 group must plot 1 unit mean (not 4 technical replicates), got {g0_pts:?}");
        assert!(g0_pts[0].contains("40"), "{label}: n=1 unit mean expected 40, got {g0_pts:?}");
        assert_eq!(g1_pts.len(), 2, "{label}: n=2 group must plot 2 unit means (not 8 technical replicates), got {g1_pts:?}");
        assert!(g1_pts.iter().any(|s| s.contains("30")) && g1_pts.iter().any(|s| s.contains("50")), "{label}: n=2 unit means {g1_pts:?}");

        assert!(
            scene.warnings.iter().any(|w| w.code == "nested_single_unit" && w.message.contains("OneUnit")),
            "{label}: expected nested_single_unit warning, got {:?}",
            scene.warnings
        );
        let summary_warn = scene
            .warnings
            .iter()
            .find(|w| w.code == "nested_summary_level")
            .unwrap_or_else(|| panic!("{label}: expected nested_summary_level warning, got {:?}", scene.warnings));
        assert!(
            summary_warn.message.contains("experimental-unit means")
                && summary_warn.message.contains("OneUnit")
                && summary_warn.message.contains("TwoUnits")
                && summary_warn.message.contains("individual-points"),
            "{label}: unexpected nested_summary_level message: {}",
            summary_warn.message
        );

        // 2. Homogeneous n = 2 table (8 technical replicates per group, but only 2 experimental units):
        // cutoff counts experimental units, so both groups plot 2 raw unit-mean points and no box/violin polygon.
        let mut doc2 = ProjectDocument::default();
        let ds2 = DataSheet::new(SheetId::new("d-nested-two"), "NestedTwo", TableArchetype::Nested(all_two.clone()))?;
        doc2.add_data_sheet(ds2.clone())?;
        let mut gs2 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nested-two"), &ds2)?;
        for s in &mut gs2.spec.series {
            s.gdo = gdo.clone();
            s.y_error_bars = None;
        }
        let scene2 = compile_graph(&gs2, &doc2)?;
        assert!(all_points_finite(&scene2), "{label}: n=2 scene finite");
        assert_eq!(scene2.plotted_points.len(), 4, "{label}: 2 groups x 2 experimental units = 4 raw unit-mean points");
        assert!(
            scene2.warnings.iter().any(|w| w.severity == Error && w.code == "nested_summary_level" && w.message.contains("individual-points")),
            "{label}: expected individual-points hint in nested_summary_level warning, got {:?}",
            scene2.warnings
        );

        // 3. Homogeneous n = 5 table: draws unit-level box/violin with summary-level warning and no raw-point fallback.
        let mut doc5 = ProjectDocument::default();
        let ds5 = DataSheet::new(SheetId::new("d-nested-five"), "NestedFive", TableArchetype::Nested(all_five.clone()))?;
        doc5.add_data_sheet(ds5.clone())?;
        let mut gs5 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nested-five"), &ds5)?;
        for s in &mut gs5.spec.series {
            s.gdo = gdo.clone();
            s.y_error_bars = None;
        }
        let scene5 = compile_graph(&gs5, &doc5)?;
        assert!(all_points_finite(&scene5), "{label}: n=5 scene finite");
        assert!(
            scene5.warnings.iter().any(|w| w.severity == Notice && w.code == "nested_summary_level" && !w.message.contains("raw unit-mean points")),
            "{label}: n=5 should draw full unit-level distribution without raw-point fallback, got {:?}",
            scene5.warnings
        );
        assert!(!scene5.warnings.iter().any(|w| w.code == "nested_single_unit"), "{label}: n=5 should not emit nested_single_unit warning");
    }
    Ok(())
}

#[test]
fn cb_737_pre_summarized_no_n_modes_reject_mismatched_error_bar_metrics() -> TestResult {
    for (mode, bad_metric, good_metric) in [
        (SubcolumnMode::MeanSd, ErrorBarMetric::Sem, ErrorBarMetric::Sd),
        (SubcolumnMode::MeanSem, ErrorBarMetric::Sd, ErrorBarMetric::Sem),
        (SubcolumnMode::MedianIqr, ErrorBarMetric::Sd, ErrorBarMetric::InterquartileRange),
    ] {
        let mut doc = ProjectDocument::new("CB-737")?;
        let mut xy = XyTable::new(mode, 1, 3)?;
        for r in 0..3 {
            xy.set_x_cell(r, Cell::number((r + 1) as f64))?;
            if let Some(row) = xy.data_sets.first_mut().and_then(|ds| ds.cells.get_mut(r)) {
                if let Some(c0) = row.get_mut(0) {
                    *c0 = Cell::number(10.0 + (r as f64) * 2.0);
                }
                if let Some(c1) = row.get_mut(1) {
                    *c1 = Cell::number(if mode == SubcolumnMode::MedianIqr { 8.0 + (r as f64) * 2.0 } else { 1.5 });
                }
                if let Some(c2) = row.get_mut(2) {
                    *c2 = Cell::number(12.0 + (r as f64) * 2.0);
                }
            }
        }
        doc.add_data_sheet(DataSheet::new(SheetId::new("xy-737"), "XY", TableArchetype::Xy(xy))?)?;
        let ds_ref = doc.data_sheet(&SheetId::new("xy-737")).ok_or("missing xy-737")?;

        let mut gs_bad = GraphSheet::new_uninitialized_for_data(SheetId::new("g-bad"), ds_ref)?;
        if let Some(s) = gs_bad.spec.series.first_mut() {
            s.y_error_bars = Some(ErrorBarSpec { metric: bad_metric, ..ErrorBarSpec::default() });
        }
        let sc_bad = compile_graph(&gs_bad, &doc)?;
        assert!(
            sc_bad.warnings.iter().any(|w| w.code == "incompatible_summary_error_bar"),
            "({mode:?}, {bad_metric:?}) must emit incompatible_summary_error_bar, got {:?}",
            sc_bad.warnings
        );

        let mut gs_good = GraphSheet::new_uninitialized_for_data(SheetId::new("g-good"), ds_ref)?;
        if let Some(s) = gs_good.spec.series.first_mut() {
            s.y_error_bars = Some(ErrorBarSpec { metric: good_metric, ..ErrorBarSpec::default() });
        }
        let sc_good = compile_graph(&gs_good, &doc)?;
        assert!(
            !sc_good.warnings.iter().any(|w| w.code == "incompatible_summary_error_bar"),
            "({mode:?}, {good_metric:?}) must be accepted without incompatible_summary_error_bar, got {:?}",
            sc_good.warnings
        );
    }
    Ok(())
}

#[test]
fn cb_781_xy_summary_row_hidden_handles_replicates_with_and_without_overrides() -> TestResult {
    let mut doc = ProjectDocument::new("CB-781")?;
    let n_rows = 400;
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, n_rows)?;
    for r in 0..n_rows {
        xy.set_x_cell(r, Cell::number(r as f64))?;
        if let Some(row) = xy.data_sets.first_mut().and_then(|ds| ds.cells.get_mut(r)) {
            for (sc, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number((r as f64) + (sc as f64) * 0.5);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("xy-781"), "XY", TableArchetype::Xy(xy))?)?;
    let ds_ref = doc.data_sheet(&SheetId::new("xy-781")).ok_or("missing xy-781")?;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-781"), ds_ref)?;
    if let Some(s) = gs.spec.series.first_mut() {
        s.y_error_bars = None;
    }
    let sc_none = compile_graph(&gs, &doc)?;
    assert_eq!(sc_none.plotted_points.len(), n_rows * 3);

    // Hide all 3 replicates of row 50 -> binary-search path must hide row 50 only.
    for sc in 0..3 {
        gs.spec.point_overrides.push(curvebook_doc::PointStyleOverride {
            series_index: 0,
            point_index: 50,
            subcol: Some(sc),
            hidden: true,
            ..curvebook_doc::PointStyleOverride::default()
        });
    }
    let sc_hidden = compile_graph(&gs, &doc)?;
    assert_eq!(sc_hidden.plotted_points.len(), (n_rows - 1) * 3);
    assert!(!sc_hidden.plotted_points.iter().any(|p| p.source_cell.row == 50));
    Ok(())
}

#[test]
fn issue_cb922_y2_title_stays_left_of_outside_right_legend() {
    let mut doc = ProjectDocument::default();
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
    xy.data_sets[0].title = String::from("Signal A");
    xy.data_sets[1].title = String::from("Signal B");
    for r in 0..3 {
        xy.x_cells[r] = vec![Cell::number((r + 1) as f64)];
        xy.data_sets[0].cells[r] = vec![Cell::number((r + 1) as f64 * 10.0)];
        xy.data_sets[1].cells[r] = vec![Cell::number((r + 1) as f64 * 2.0)];
    }
    let ds = DataSheet::new("ds-y2-title", "Dual Y2", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();
    let mut g = GraphSheet::new_uninitialized_for_data("g-y2-title", &ds).unwrap();
    g.spec.y2_axis = Some(curvebook_doc::AxisSpec::linear("Y2 unit"));
    g.spec.series[1].bind_to_right_y2 = true;
    g.spec.legend.visible = true;
    let scene = compile_graph(&g, &doc).unwrap();
    let anchor_x = |needle: &str| {
        scene.primitives.iter().find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == needle => Some(t.anchor_pt.x),
            _ => None,
        })
    };
    let title_x = anchor_x("Y2 unit").expect("Y2 title");
    let legend_x = anchor_x("Signal A").expect("legend entry");
    assert!((title_x - (scene.plot_rect_pt.right() + 34.0)).abs() < 1e-9, "Y2 title must be anchored to plot right edge, got {title_x}");
    assert!(title_x < legend_x, "Y2 title x {title_x} must stay left of legend text x {legend_x}");
}
