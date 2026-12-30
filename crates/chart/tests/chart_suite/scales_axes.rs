use crate::annotations_and_layout::TestResult;
use crate::common::{
    SceneMatrixCase, all_points_finite, assert_all_primitives_finite, assert_warning_codes, col_sheet, compile_guarded, doc_with_sheets,
    run_scene_matrix, scene_texts,
};
use crate::diagnostics_and_distributions::path_segments;
use crate::xy_col::make_doc;
use curvebook_chart::scales::{
    AxisMapping, AxisOrientation, CategoricalTick, LOG_POSITIVE_FLOOR_DEFAULT, LegendEntry, MAX_TICKS_PER_SEGMENT, ResolvedAxis, ScaleDiagnostics,
    TickComputeConfig, TickKind, compute_axis_ticks, compute_axis_ticks_with_warnings, format_tick_rich, legend_entries_from_graph_spec,
    render_annotations, render_legend, resolve_template_hooks, scale_inverse, scale_transform, split_polyline_across_segments,
};
use curvebook_chart::scene::preflight_check_scene;
use curvebook_chart::{ChartScene, FillPaint, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, TextAnchor, compile_graph};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AnnotationShapeKind, AxisSegment, AxisSpec, AxisThreshold, BreakOrnament, CategoricalTickSource, Cell, CiBound,
    ColumnDesignHint, ColumnTable, ConstantValue, DataSheet, DescriptiveSpec, EquationDisplayMode, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec,
    FramePreset, GraphAnnotation, GraphKind, GraphSheet, GraphSpec, GroupedArrangement, GroupedTable, InfoSheet, LegendSpec, LogitDomain,
    NonlinearFitSpec, ProjectDocument, RectPt as DocRectPt, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
    SheetId, SizePt, SubcolumnMode, SurvivalTable, TableArchetype, TickDirection, TickLabelFormat, XyTable,
};
use curvebook_math::AxisScale;
use curvebook_math::dist::norm_ppf;
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, PaletteId, Rgba8};
use curvebook_text::{LocaleNumberPolicy, SpanScript};
use proptest::prelude::*;

#[allow(clippy::expect_used)]
fn build_sample_doc_and_graph() -> (ProjectDocument, GraphSheet) {
    let mut doc = ProjectDocument::default();
    let mut info = InfoSheet::new_preseeded(SheetId::new("info-1"), "Assay Info").expect("info sheet");
    info.set_constant("Experiment ID", ConstantValue::Text(String::from("EXP-42")), None).expect("set constant");
    let mut data =
        DataSheet::new(SheetId::new("data-1"), "Dose Response", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(3), 2, 6).expect("xy")))
            .expect("data");
    data.info_sheet_id = Some(info.id.clone());

    let mut result = ResultSheet::new(
        AnalysisSpec::new(SheetId::new("fit-1"), data.id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("analysis"),
    )
    .expect("result");
    result.analysis.show_significance_stars = true;
    result.status = ResultStatus::UpToDate;
    result.scalars.push(ResultScalarEntry { key: String::from("IC50"), data_set_index: Some(0), value: 2.5, units: Some(String::from("nM")) });
    result.tabs.push(ResultTab {
        id: String::from("main"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Estimate"), String::from("95% CI"), String::from("P Value")],
        row_labels: vec![String::from("IC50"), String::from("Hill")],
        rows: vec![
            vec![
                ResultCell::Number { value: 2.5, prefix: None, units: Some(String::from("nM")) },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.8), upper: CiBound::Finite(3.4) },
                ResultCell::PValue { raw: 0.0004, formatted: String::from("0.0004"), stars: String::from("***") },
            ],
            vec![
                ResultCell::Text(String::from("1.12")),
                ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.0) },
                ResultCell::Boolean(true),
            ],
        ],
        footnotes: Vec::new(),
    });

    let graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &data).expect("graph");
    doc.add_info_sheet(info).expect("add info");
    doc.add_data_sheet(data).expect("add data");
    doc.add_result_sheet(result).expect("add result");
    doc.add_graph_sheet(graph.clone()).expect("add graph");
    (doc, graph)
}

fn line_count_in_scene(scene: &ChartScene) -> usize {
    scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { path, stroke: Some(_), .. } if path.commands.len() >= 2)).count()
}

#[test]
fn forward_and_inverse_mapping_roundtrip_all_seven_scales() {
    let cases = [
        (AxisScale::Linear, -25.0, 75.0, 12.5),
        (AxisScale::Log10, 1e-4, 1e4, 0.25),
        (AxisScale::Log2, 0.25, 64.0, 8.0),
        (AxisScale::Ln, 0.1, 100.0, std::f64::consts::E),
        (AxisScale::Logit(LogitDomain::Proportion), 0.02, 0.98, 0.25),
        (AxisScale::Logit(LogitDomain::Percent), 2.0, 98.0, 75.0),
        (AxisScale::Probit, 0.5, 99.5, 84.1344746068543),
        (AxisScale::Reciprocal, 1.0, 10.0, 2.5),
    ];

    for (scale, min, max, sample) in cases {
        let mapping = AxisMapping { min, max, scale };
        // Horizontal span (left -> right)
        let x_pt = mapping.map_value(sample, 40.0, 340.0).expect("valid horizontal map");
        let x_back = mapping.unmap_coord(x_pt, 40.0, 340.0).expect("valid horizontal unmap");
        assert!((x_back - sample).abs() < 1e-8, "{scale:?} horizontal roundtrip: {sample} -> {x_pt} -> {x_back}");

        // Vertical span (bottom -> top)
        let y_pt = mapping.map_value(sample, 220.0, 20.0).expect("valid vertical map");
        let y_back = mapping.unmap_coord(y_pt, 220.0, 20.0).expect("valid vertical unmap");
        assert!((y_back - sample).abs() < 1e-8, "{scale:?} vertical roundtrip: {sample} -> {y_pt} -> {y_back}");
    }

    // Probit explicitly uses curvebook_math inverse normal CDF (Phi^{-1}(0.5) == 0, Phi^{-1}(0.841345) ~ +1)
    let probit_map = AxisMapping { min: 5.0, max: 95.0, scale: AxisScale::Probit };
    let mid_pt = probit_map.map_value(50.0, 0.0, 100.0).expect("probit 50%");
    assert!((mid_pt - 50.0).abs() < 1e-12);
    let expected_z = norm_ppf(0.841344746068543).expect("norm_ppf");
    assert!((scale_transform(AxisScale::Probit, 84.1344746068543).expect("probit") - expected_z).abs() < 1e-12);
    assert!((scale_inverse(AxisScale::Probit, 0.0).expect("probit inv") - 50.0).abs() < 1e-12);

    // Non-finite inputs never produce NaN/Inf
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let m = AxisMapping { min: 0.0, max: 10.0, scale: AxisScale::Linear };
        assert!(m.map_value(bad, 0.0, 100.0).is_none());
        assert!(m.unmap_coord(bad, 0.0, 100.0).is_none());
    }
}

#[test]
fn log_scales_emit_warnings_on_non_positive_and_clamp_error_bars_to_floor() {
    for scale in [AxisScale::Log10, AxisScale::Log2, AxisScale::Ln] {
        let mapping = AxisMapping { min: 0.1, max: 100.0, scale };
        let mut warnings = Vec::new();

        assert!(mapping.map_value_checked(0.0, 200.0, 20.0, "Y", &mut warnings).is_none());
        assert!(mapping.map_value_checked(-5.0, 200.0, 20.0, "Y", &mut warnings).is_none());
        assert_eq!(warnings.iter().filter(|w| w.code == "non_positive_on_log_axis").count(), 2);

        let mut eb_warnings = Vec::new();
        let eb = mapping.map_error_bar_checked(5.0, -3.0, 15.0, (200.0, 20.0), "Y", &mut eb_warnings).expect("clamped error bar");
        assert!(eb.lower_clipped);
        assert!(!eb.upper_clipped);
        assert!((eb.lower_pt - 200.0).abs() < 1e-9, "lower error bar must clamp to floor span_start=200.0");
        assert!(eb.upper_pt < eb.center_pt && eb.center_pt < eb.lower_pt);
        assert!(eb_warnings.iter().any(|w| w.code == "log_error_bar_clamped"));
    }

    // Fallback floor when mapping itself had invalid non-positive min
    let bad_min = AxisMapping { min: -1.0, max: 10.0, scale: AxisScale::Log10 };
    assert_eq!(bad_min.positive_floor(), 10.0);
    let both_bad = AxisMapping { min: -1.0, max: 0.0, scale: AxisScale::Log10 };
    assert_eq!(both_bad.positive_floor(), LOG_POSITIVE_FLOOR_DEFAULT);
}

#[test]
fn logit_probit_and_reciprocal_domain_guards_emit_structured_warnings() {
    let mut warnings = Vec::new();
    let logit_prop = AxisMapping { min: 0.05, max: 0.95, scale: AxisScale::Logit(LogitDomain::Proportion) };
    assert!(logit_prop.map_value_checked(0.0, 0.0, 100.0, "X", &mut warnings).is_none());
    assert!(logit_prop.map_value_checked(1.0, 0.0, 100.0, "X", &mut warnings).is_none());
    assert!(logit_prop.map_value_checked(1.2, 0.0, 100.0, "X", &mut warnings).is_none());
    assert_eq!(warnings.iter().filter(|w| w.code == "out_of_domain_logit").count(), 3);

    let eb_logit = logit_prop.map_error_bar_checked(0.1, -0.2, 1.2, (0.0, 100.0), "X", &mut warnings).expect("clamped logit eb");
    assert!(eb_logit.lower_clipped && eb_logit.upper_clipped);
    assert!(eb_logit.lower_pt.is_finite() && eb_logit.upper_pt.is_finite());

    let probit = AxisMapping { min: 1.0, max: 99.0, scale: AxisScale::Probit };
    assert!(probit.map_value_checked(0.0, 0.0, 100.0, "Y", &mut warnings).is_none());
    assert!(probit.map_value_checked(100.0, 0.0, 100.0, "Y", &mut warnings).is_none());
    assert_eq!(warnings.iter().filter(|w| w.code == "out_of_domain_probit").count(), 2);

    let recip = AxisMapping { min: 1.0, max: 10.0, scale: AxisScale::Reciprocal };
    assert!(recip.map_value_checked(0.0, 0.0, 100.0, "X", &mut warnings).is_none());
    assert!(warnings.iter().any(|w| w.code == "zero_on_reciprocal_axis"));
    let eb_recip = recip.map_error_bar_checked(2.0, -1.0, 4.0, (0.0, 100.0), "X", &mut warnings).expect("guarded reciprocal eb");
    assert!(eb_recip.lower_clipped);
}

#[test]
fn discontinuous_two_and_three_segment_axes_and_gap_geometry() {
    let mut x_spec = AxisSpec::linear("Time (h)");
    x_spec.gap_width_pt = 12.0;
    x_spec.segments = vec![
        AxisSegment {
            min: Some(0.0),
            max: Some(10.0),
            scale: AxisScale::Linear,
            length_share: 1.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
        AxisSegment {
            min: Some(50.0),
            max: Some(100.0),
            scale: AxisScale::Linear,
            length_share: 3.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
    ];
    let plot = RectPt::new(50.0, 30.0, 212.0, 160.0);
    let mut warnings = Vec::new();
    let x_ax = ResolvedAxis::resolve(&x_spec, AxisOrientation::Horizontal, plot, None, &mut warnings);
    assert!(warnings.is_empty());
    assert_eq!(x_ax.segments.len(), 2);
    assert_eq!(x_ax.breaks.len(), 1);
    assert!((x_ax.segments[0].length_fraction - 0.25).abs() < 1e-12);
    assert!((x_ax.segments[1].length_fraction - 0.75).abs() < 1e-12);
    // Usable width = 212 - 12 = 200 -> seg0 = 50pt [50..100], gap [100..112], seg1 = 150pt [112..262]
    assert!((x_ax.segments[0].span_start_pt - 50.0).abs() < 1e-9);
    assert!((x_ax.segments[0].span_end_pt - 100.0).abs() < 1e-9);
    assert!((x_ax.breaks[0].gap_start_pt - 100.0).abs() < 1e-9);
    assert!((x_ax.breaks[0].gap_end_pt - 112.0).abs() < 1e-9);
    assert!((x_ax.segments[1].span_start_pt - 112.0).abs() < 1e-9);
    assert!((x_ax.segments[1].span_end_pt - 262.0).abs() < 1e-9);

    assert_eq!(x_ax.map_value(5.0).map(|m| (m.segment_index, m.coord_pt)), Some((0, 75.0)));
    assert!(x_ax.map_value(30.0).is_none()); // Inside break domain!
    assert_eq!(x_ax.map_value(75.0).map(|m| (m.segment_index, m.coord_pt)), Some((1, 187.0)));
    assert!(x_ax.unmap_coord(106.0).is_none()); // Inside physical gap!
    assert!((x_ax.unmap_coord(187.0).expect("seg1 unmap") - 75.0).abs() < 1e-9);

    // 3-segment vertical axis with mixed scales (Linear + Log10 + Linear)
    let mut y_spec = AxisSpec::linear("Response");
    y_spec.gap_width_pt = 10.0;
    y_spec.segments = vec![
        AxisSegment {
            min: Some(0.0),
            max: Some(10.0),
            scale: AxisScale::Linear,
            length_share: 1.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
        AxisSegment {
            min: Some(10.0),
            max: Some(1000.0),
            scale: AxisScale::Log10,
            length_share: 2.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
        AxisSegment {
            min: Some(2000.0),
            max: Some(4000.0),
            scale: AxisScale::Linear,
            length_share: 1.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
    ];
    let y_ax = ResolvedAxis::resolve(&y_spec, AxisOrientation::Vertical, RectPt::new(40.0, 20.0, 200.0, 180.0), None, &mut warnings);
    assert_eq!(y_ax.segments.len(), 3);
    assert_eq!(y_ax.breaks.len(), 2);
    // Usable height = 180 - 20 = 160 -> [40pt, 80pt, 40pt] going bottom->top (200 -> 160, gap 160->150, 150 -> 70, gap 70->60, 60 -> 20)
    assert!((y_ax.segments[0].span_start_pt - 200.0).abs() < 1e-9);
    assert!((y_ax.segments[0].span_end_pt - 160.0).abs() < 1e-9);
    assert!((y_ax.segments[1].span_start_pt - 150.0).abs() < 1e-9);
    assert!((y_ax.segments[1].span_end_pt - 70.0).abs() < 1e-9);
    assert!((y_ax.segments[2].span_start_pt - 60.0).abs() < 1e-9);
    assert!((y_ax.segments[2].span_end_pt - 20.0).abs() < 1e-9);
    // 100 in Log10 [10, 1000] is at midpoint 110.0
    assert!((y_ax.map_value(100.0).expect("log seg1").coord_pt - 110.0).abs() < 1e-9);

    // Invalid 0 or >3 segment specs degrade safely with warnings
    let mut bad_empty = AxisSpec::linear("Empty");
    bad_empty.segments.clear();
    let mut w2 = Vec::new();
    let ax_empty = ResolvedAxis::resolve(&bad_empty, AxisOrientation::Horizontal, plot, None, &mut w2);
    assert_eq!(ax_empty.segments.len(), 1);
    assert!(w2.iter().any(|w| w.code == "empty_axis_segments"));

    let mut bad_many = AxisSpec::linear("Many");
    bad_many.segments = vec![AxisSegment::default(); 5];
    let mut w3 = Vec::new();
    let ax_many = ResolvedAxis::resolve(&bad_many, AxisOrientation::Horizontal, plot, None, &mut w3);
    assert_eq!(ax_many.segments.len(), 3);
    assert!(w3.iter().any(|w| w.code == "too_many_axis_segments"));
}

#[test]
#[allow(clippy::expect_used)]
fn break_ornaments_emit_double_slash_zigzag_and_blank_gap() {
    let (doc, mut graph) = build_sample_doc_and_graph();
    graph.spec.x_axis.segments = vec![
        AxisSegment {
            min: Some(0.0),
            max: Some(10.0),
            scale: AxisScale::Linear,
            length_share: 1.0,
            major_tick_interval: Some(5.0),
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
        AxisSegment {
            min: Some(50.0),
            max: Some(100.0),
            scale: AxisScale::Linear,
            length_share: 1.0,
            major_tick_interval: Some(25.0),
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
    ];
    graph.spec.x_axis.gap_width_pt = 10.0;

    graph.spec.x_axis.break_ornament = BreakOrnament::BlankGap;
    let s_blank = compile_graph(&graph, &doc).expect("compile blank gap");

    graph.spec.x_axis.break_ornament = BreakOrnament::DoubleSlash;
    let s_slash = compile_graph(&graph, &doc).expect("compile double slash");

    graph.spec.x_axis.break_ornament = BreakOrnament::Zigzag;
    let s_zig = compile_graph(&graph, &doc).expect("compile zigzag");

    let blank_lines = line_count_in_scene(&s_blank);
    let slash_lines = line_count_in_scene(&s_slash);
    let zig_lines = line_count_in_scene(&s_zig);

    assert_eq!(slash_lines, blank_lines + 2, "DoubleSlash should add 2 diagonal slash strokes");
    assert_eq!(zig_lines, blank_lines + 1, "Zigzag should add 1 multi-segment zigzag path");
    let has_zigzag_cmd = s_zig.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { path, .. } if path.commands.len() == 5));
    assert!(has_zigzag_cmd);
}

#[test]
fn segment_aware_polyline_and_interval_splitting_clips_cleanly_at_gaps() {
    let mut x_spec = AxisSpec::linear("X");
    x_spec.gap_width_pt = 12.0;
    x_spec.segments = vec![
        AxisSegment {
            min: Some(0.0),
            max: Some(10.0),
            scale: AxisScale::Linear,
            length_share: 1.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
        AxisSegment {
            min: Some(50.0),
            max: Some(100.0),
            scale: AxisScale::Linear,
            length_share: 1.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
    ];
    let mut y_spec = AxisSpec::linear("Y");
    y_spec.gap_width_pt = 10.0;
    y_spec.segments = vec![
        AxisSegment {
            min: Some(0.0),
            max: Some(10.0),
            scale: AxisScale::Linear,
            length_share: 1.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
        AxisSegment {
            min: Some(50.0),
            max: Some(100.0),
            scale: AxisScale::Linear,
            length_share: 1.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        },
    ];

    let plot = RectPt::new(40.0, 20.0, 212.0, 170.0);
    let mut warnings = Vec::new();
    let x_ax = ResolvedAxis::resolve(&x_spec, AxisOrientation::Horizontal, plot, None, &mut warnings);
    let y_ax = ResolvedAxis::resolve(&y_spec, AxisOrientation::Vertical, plot, None, &mut warnings);

    let mut diag = ScaleDiagnostics::default();
    let clipped = split_polyline_across_segments(&[(2.0, 2.0), (8.0, 8.0), (60.0, 60.0), (90.0, 90.0)], &x_ax, &y_ax, &mut diag);
    assert!(diag.is_clean());
    assert_eq!(clipped.len(), 2, "diagonal polyline should split cleanly into (0,0) and (1,1) cells");
    assert_eq!((clipped[0].x_segment_index, clipped[0].y_segment_index), (0, 0));
    assert_eq!((clipped[1].x_segment_index, clipped[1].y_segment_index), (1, 1));

    let x_gap_lo = x_ax.breaks[0].gap_start_pt;
    let x_gap_hi = x_ax.breaks[0].gap_end_pt;
    for cell in &clipped {
        for cmd in &cell.path.commands {
            let pt = match *cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => p,
                _ => continue,
            };
            assert!(pt.x <= x_gap_lo + 1e-6 || pt.x >= x_gap_hi - 1e-6, "coordinate {} entered X break gap [{x_gap_lo}, {x_gap_hi}]", pt.x);
        }
    }

    // Bar / interval split across Y break
    let bar_spans = y_ax.map_interval(0.0, 80.0);
    assert_eq!(bar_spans.len(), 2);
    assert!(!bar_spans[0].clipped_start && bar_spans[0].clipped_end);
    assert!(bar_spans[1].clipped_start && !bar_spans[1].clipped_end);
}

#[test]
fn auto_nice_ticks_and_log10_minor_cadence_2_to_9() {
    let plot = RectPt::new(40.0, 20.0, 280.0, 200.0);
    let policy = LocaleNumberPolicy::publication();
    let mut warnings = Vec::new();

    // Linear nice ticks + interior minor ticks
    let mut lin_spec = AxisSpec::linear("Linear");
    lin_spec.segments[0].min = Some(0.0);
    lin_spec.segments[0].max = Some(10.0);
    lin_spec.segments[0].minor_ticks_per_interval = 1;
    let lin_ax = ResolvedAxis::resolve(&lin_spec, AxisOrientation::Horizontal, plot, None, &mut warnings);
    let lin_ticks = compute_axis_ticks(
        &lin_ax,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None },
    );
    let lin_majors: Vec<f64> = lin_ticks.iter().filter(|t| t.kind == TickKind::Major).map(|t| t.value).collect();
    let lin_minors: Vec<f64> = lin_ticks.iter().filter(|t| t.kind == TickKind::Minor).map(|t| t.value).collect();
    assert_eq!(lin_majors, vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
    assert_eq!(lin_minors, vec![1.0, 3.0, 5.0, 7.0, 9.0]);

    // Log10 major powers of 10 + 2..9 * 10^k minor ticks across 3 decades [0.1, 100.0]
    let mut log10_spec = AxisSpec::linear("Conc");
    log10_spec.segments[0] = AxisSegment {
        min: Some(0.1),
        max: Some(100.0),
        scale: AxisScale::Log10,
        length_share: 1.0,
        major_tick_interval: None,
        minor_ticks_per_interval: 0,
        ..AxisSegment::default()
    };
    let log10_ax = ResolvedAxis::resolve(&log10_spec, AxisOrientation::Horizontal, plot, None, &mut warnings);
    let log10_ticks = compute_axis_ticks(
        &log10_ax,
        TickComputeConfig {
            tick_format: TickLabelFormat::PowerOfTenSuperscript,
            policy: &policy,
            auto_log_minor_ticks: true,
            categorical_ticks: None,
        },
    );
    let log10_majors: Vec<f64> = log10_ticks.iter().filter(|t| t.kind == TickKind::Major).map(|t| t.value).collect();
    let log10_minors: Vec<f64> = log10_ticks.iter().filter(|t| t.kind == TickKind::Minor).map(|t| t.value).collect();
    assert_eq!(log10_majors.len(), 4); // 0.1, 1, 10, 100
    assert_eq!(log10_minors.len(), 24); // 3 decades * 8 minor ticks (2..=9)
    assert!((log10_minors[0] - 0.2).abs() < 1e-12);
    assert!((log10_minors[8] - 2.0).abs() < 1e-12);
    assert!((log10_minors[23] - 90.0).abs() < 1e-12);

    // Log2, Probit, Logit, Reciprocal ticks
    let mut log2_spec = AxisSpec::linear("Log2");
    log2_spec.segments[0] = AxisSegment {
        min: Some(1.0),
        max: Some(16.0),
        scale: AxisScale::Log2,
        length_share: 1.0,
        major_tick_interval: None,
        minor_ticks_per_interval: 0,
        ..AxisSegment::default()
    };
    let log2_ax = ResolvedAxis::resolve(&log2_spec, AxisOrientation::Horizontal, plot, None, &mut warnings);
    let log2_ticks = compute_axis_ticks(
        &log2_ax,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None },
    );
    assert_eq!(log2_ticks.iter().map(|t| t.value).collect::<Vec<_>>(), vec![1.0, 2.0, 4.0, 8.0, 16.0]);

    let mut probit_spec = AxisSpec::linear("Probability (%)");
    probit_spec.segments[0] = AxisSegment {
        min: Some(1.0),
        max: Some(99.0),
        scale: AxisScale::Probit,
        length_share: 1.0,
        major_tick_interval: None,
        minor_ticks_per_interval: 0,
        ..AxisSegment::default()
    };
    let probit_ax = ResolvedAxis::resolve(&probit_spec, AxisOrientation::Vertical, plot, None, &mut warnings);
    let probit_ticks = compute_axis_ticks(
        &probit_ax,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None },
    );
    assert!(probit_ticks.iter().any(|t| (t.value - 50.0).abs() < 1e-12));
    assert!(probit_ticks.iter().any(|t| (t.value - 95.0).abs() < 1e-12));

    let mut recip_spec = AxisSpec::linear("1/S");
    recip_spec.segments[0] = AxisSegment {
        min: Some(1.0),
        max: Some(10.0),
        scale: AxisScale::Reciprocal,
        length_share: 1.0,
        major_tick_interval: None,
        minor_ticks_per_interval: 0,
        ..AxisSegment::default()
    };
    let recip_ax = ResolvedAxis::resolve(&recip_spec, AxisOrientation::Horizontal, plot, None, &mut warnings);
    let recip_ticks = compute_axis_ticks(
        &recip_ax,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None },
    );
    assert!(recip_ticks.len() >= 3);

    // Adversarial tiny major_tick_interval caps safely
    let mut adv_spec = AxisSpec::linear("Tiny Step");
    adv_spec.segments[0] = AxisSegment {
        min: Some(0.0),
        max: Some(1000.0),
        scale: AxisScale::Linear,
        length_share: 1.0,
        major_tick_interval: Some(1e-12),
        minor_ticks_per_interval: 5,
        ..AxisSegment::default()
    };
    let adv_ax = ResolvedAxis::resolve(&adv_spec, AxisOrientation::Horizontal, plot, None, &mut warnings);
    let adv_ticks = compute_axis_ticks(
        &adv_ax,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: false, categorical_ticks: None },
    );
    assert!(adv_ticks.len() <= MAX_TICKS_PER_SEGMENT * 2);
}

#[test]
#[allow(clippy::expect_used)]
fn tick_formatting_modes_and_rotated_labels_use_curvebook_text() {
    let policy = LocaleNumberPolicy::publication();
    let sup = format_tick_rich(1e-6, AxisScale::Log10, TickLabelFormat::PowerOfTenSuperscript, &policy);
    assert_eq!(sup.spans.len(), 2);
    assert_eq!(sup.spans[0].text, "10");
    assert_eq!(sup.spans[1].script, SpanScript::Superscript);
    assert_eq!(sup.spans[1].text, "\u{2212}6");

    let sci = format_tick_rich(0.0025, AxisScale::Linear, TickLabelFormat::ScientificE, &policy);
    assert_eq!(sci.plain_text(), "2.5e\u{2212}3");

    let antilog = format_tick_rich(-2.0, AxisScale::Linear, TickLabelFormat::Antilog, &policy);
    assert_eq!(antilog.plain_text(), "0.01");

    let si_micro = format_tick_rich(1e-6, AxisScale::Linear, TickLabelFormat::EngineeringSi, &policy);
    assert_eq!(si_micro.plain_text(), "1 \u{00B5}");
    let si_kilo = format_tick_rich(1500.0, AxisScale::Linear, TickLabelFormat::EngineeringSi, &policy);
    assert_eq!(si_kilo.plain_text(), "1.5 k");

    // Rotated categorical labels expand plot bottom margin and attach rotation_deg + TextAnchor
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2).expect("col table");
    for (idx, title) in ["Vehicle Control", "Low Dose", "High Dose"].into_iter().enumerate() {
        col.data_sets[idx].title = String::from(title);
        col.data_sets[idx].cells[0][0] = Cell::number((idx + 1) as f64 * 10.0);
        col.data_sets[idx].cells[1][0] = Cell::number((idx + 1) as f64 * 12.0);
    }
    let col_ds = DataSheet::new(SheetId::new("col-rot"), "Groups", TableArchetype::Column(col)).expect("col ds");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(col_ds.clone()).expect("add col ds");
    let mut graph_flat = GraphSheet::new_uninitialized_for_data(SheetId::new("g-flat"), &col_ds).expect("flat graph");
    graph_flat.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    graph_flat.spec.x_axis.tick_angle_deg = 0.0;
    let mut graph_rot = graph_flat.clone();
    graph_rot.spec.x_axis.tick_angle_deg = 45.0;

    let scene_flat = compile_graph(&graph_flat, &doc).expect("compile flat");
    let scene_rot = compile_graph(&graph_rot, &doc).expect("compile rot");
    assert!(scene_rot.plot_rect_pt.height < scene_flat.plot_rect_pt.height, "45-deg rotated labels should reserve taller bottom margin");
    let rot_texts: Vec<&curvebook_chart::PositionedText> = scene_rot
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if (t.rotation_deg - 45.0).abs() < 1e-6 => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(rot_texts.len(), 3);
    assert_eq!(rot_texts[0].anchor, TextAnchor::End);

    // CategoricalTick::from_labels still drives compute_axis_ticks directly
    let cats = CategoricalTick::from_labels(&[String::from("Vehicle Control"), String::from("Low Dose"), String::from("High Dose")]);
    let mut cat_spec = AxisSpec::linear("Groups");
    cat_spec.segments[0].min = Some(-0.5);
    cat_spec.segments[0].max = Some(2.5);
    let mut cat_warnings = Vec::new();
    let cat_ax = ResolvedAxis::resolve(&cat_spec, AxisOrientation::Horizontal, RectPt::new(40.0, 20.0, 280.0, 180.0), None, &mut cat_warnings);
    let cat_ticks = compute_axis_ticks(
        &cat_ax,
        TickComputeConfig {
            tick_format: TickLabelFormat::Categorical(curvebook_doc::CategoricalTickSource::ColumnTitles),
            policy: &policy,
            auto_log_minor_ticks: false,
            categorical_ticks: Some(&cats),
        },
    );
    assert_eq!(cat_ticks.len(), 3);
}

#[test]
#[allow(clippy::expect_used)]
fn all_frame_presets_render_expected_spines_ticks_and_origin_warnings() {
    let (doc, mut base) = build_sample_doc_and_graph();
    base.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    base.spec.x_axis.segments[0].min = Some(-5.0);
    base.spec.x_axis.segments[0].max = Some(5.0);
    base.spec.y_axis.segments[0].min = Some(-10.0);
    base.spec.y_axis.segments[0].max = Some(10.0);

    // OpenL vs PlainBoxed
    let s_open = compile_graph(&base, &doc).expect("open");
    let mut boxed = base.clone();
    boxed.spec.frame_preset = FramePreset::PlainBoxed;
    let s_box = compile_graph(&boxed, &doc).expect("box");
    assert_eq!(line_count_in_scene(&s_box), line_count_in_scene(&s_open) + 2);

    // Declarative scene matrix for remaining frame presets and origin-outside warning
    let cases: [SceneMatrixCase; 4] = [
        ("offset", |s| s.frame_preset = FramePreset::OffsetRangeTufte, |sc| assert!(line_count_in_scene(sc) > 2)),
        (
            "dual-y2",
            |s| {
                s.frame_preset = FramePreset::DualYSecondaryRight;
                let mut y2 = AxisSpec::linear("Secondary Y2");
                y2.segments[0].min = Some(0.0);
                y2.segments[0].max = Some(100.0);
                s.y2_axis = Some(y2);
            },
            |sc| assert!(sc.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "Secondary Y2"))),
        ),
        (
            "origin-inside",
            |s| s.frame_preset = FramePreset::OriginCrossing,
            |sc| {
                assert!(sc.warnings.is_empty());
                let expected_ox = sc.plot_rect_pt.x + 0.5 * sc.plot_rect_pt.width;
                assert!(sc.primitives.iter().any(|p| matches!(
                    p,
                    ScenePrimitive::Path { path, .. }
                        if path.commands.first() == Some(&PathCmd::MoveTo(PointPt::new(expected_ox, sc.plot_rect_pt.bottom())))
                )));
            },
        ),
        (
            "origin-outside",
            |s| {
                s.frame_preset = FramePreset::OriginCrossing;
                s.x_axis.segments[0].min = Some(1.0);
                s.x_axis.segments[0].max = Some(5.0);
            },
            |sc| assert_warning_codes(sc, &["origin_outside_x_domain"], "origin outside"),
        ),
    ];
    run_scene_matrix(&doc, &base, false, &cases).expect("frame preset matrix");
}

#[test]
#[allow(clippy::expect_used)]
fn thresholds_shaded_zones_legends_and_all_graph_annotations_compile() {
    let (doc, mut graph) = build_sample_doc_and_graph();
    graph.spec.x_axis.title = String::from("Dose (EXP: {{info:Experiment ID}})");
    graph.spec.y_axis.title = String::from("IC<sub>50</sub> = {{result:fit-1:0:IC50}} nM");
    graph.spec.x_axis.segments[0].min = Some(0.0);
    graph.spec.x_axis.segments[0].max = Some(10.0);
    graph.spec.y_axis.segments[0].min = Some(0.0);
    graph.spec.y_axis.segments[0].max = Some(100.0);

    // Threshold line + shaded reference zone
    graph.spec.y_axis.thresholds.push(AxisThreshold {
        value: 50.0,
        shade_to: Some(80.0),
        color: Rgba8::rgb(213, 94, 0),
        dash_style: LineDashStyle::Dashed,
        stroke_width_pt: 1.2,
        label: Some(String::from("Target Window")),
    });

    // Legend
    graph.spec.legend = LegendSpec { visible: true, position_pt: None, bordered: true, ..LegendSpec::default() };

    // All GraphAnnotation variants
    graph.spec.annotations = vec![
        GraphAnnotation::TextBox {
            bounds_pt: DocRectPt::new(70.0, 40.0, 120.0, 34.0),
            markdown: String::from("<b>ID:</b> {{info:Experiment ID}}\n<i>IC<sub>50</sub></i> = {{result:fit-1:IC50}}"),
            bordered: true,
        },
        GraphAnnotation::LineOrArrow {
            start_pt: (90.0, 100.0),
            end_pt: (150.0, 75.0),
            arrowhead: true,
            dash: LineDashStyle::Solid,
            color: Rgba8::BLACK,
            width_pt: None,
        },
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::Rectangle,
            bounds_pt: DocRectPt::new(100.0, 120.0, 40.0, 20.0),
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: 1.0,
            dash: LineDashStyle::Dashed,
            fill_color: Some(Rgba8::rgba(0, 114, 178, 60)),
        },
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::RoundedRectangle,
            bounds_pt: DocRectPt::new(150.0, 120.0, 40.0, 20.0),
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: 1.0,
            dash: LineDashStyle::Solid,
            fill_color: None,
        },
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::Ellipse,
            bounds_pt: DocRectPt::new(200.0, 120.0, 40.0, 24.0),
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: 1.0,
            dash: LineDashStyle::Dotted,
            fill_color: Some(Rgba8::rgba(0, 158, 115, 70)),
        },
        GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("fit-1"),
            tab_id: Some(String::from("main")),
            bounds_pt: DocRectPt::new(180.0, 155.0, 145.0, 55.0),
            selected_rows: None,
            selected_cols: None,
            style: curvebook_doc::EmbeddedTableStyle::default(),
        },
    ];

    graph.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    graph.spec.paper_fill = Some(Rgba8::WHITE);
    let scene = compile_graph(&graph, &doc).expect("compile full chrome");

    // Hook expansion check
    assert_eq!(
        resolve_template_hooks("{{info:Experiment ID}} / {{result:fit-1:IC50}}", &doc, Some(&graph.spec.primary_source_sheet_id)),
        "EXP-42 / 2.5"
    );
    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("EXP-42"))));
    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "Target Window")));
    // Shaded zone filled semi-transparently
    assert!(
        scene
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Path { fill: Some(FillPaint { color, .. }), stroke: None, .. } if color.a > 0 && color.a <= 64))
    );
    // Oval/ellipse emits CubicTo commands
    assert!(
        scene
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Path { path, .. } if path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. }))))
    );
    // Embedded result table emits table values
    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("[1.8, 3.4]"))));
    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("***"))));

    // Missing ResultSheet in EmbeddedResultTable + non-finite LineOrArrow emit structured warnings
    let mut bad_scene = ChartScene::new("bad_ann", "Bad Ann", 360.0, 260.0, None);
    render_annotations(
        &[
            GraphAnnotation::LineOrArrow {
                start_pt: (f64::NAN, 0.0),
                end_pt: (10.0, 10.0),
                arrowhead: true,
                dash: LineDashStyle::Solid,
                color: Rgba8::BLACK,
                width_pt: None,
            },
            GraphAnnotation::EmbeddedResultTable {
                result_sheet_id: SheetId::new("missing-fit"),
                tab_id: None,
                bounds_pt: DocRectPt::new(10.0, 10.0, 80.0, 40.0),
                selected_rows: None,
                selected_cols: None,
                style: curvebook_doc::EmbeddedTableStyle::default(),
            },
        ],
        &doc,
        None,
        &mut bad_scene,
    );
    assert!(bad_scene.warnings.iter().any(|w| w.code == "non_finite_annotation"));
    assert!(bad_scene.warnings.iter().any(|w| w.code == "missing_embedded_result_table"));

    // Hidden legend emits nothing
    let entries = legend_entries_from_graph_spec(&graph.spec, &doc);
    assert_eq!(entries.len(), 2);
    let mut s_noleg = ChartScene::new("noleg", "NoLeg", 360.0, 260.0, None);
    render_legend(&LegendSpec { visible: false, position_pt: None, bordered: true, ..LegendSpec::default() }, &entries, &doc, None, &mut s_noleg);
    assert!(s_noleg.primitives.is_empty());

    // Custom LegendEntry variants
    let mut s_leg = ChartScene::new("leg", "Leg", 360.0, 260.0, None);
    let mut leg_entry = LegendEntry::line(String::from("Group A"), Rgba8::rgb(0x00, 0x72, 0xB2), LineDashStyle::Dashed);
    leg_entry.stroke_color = Some(Rgba8::BLACK);
    leg_entry.marker_shape = Some(MarkerShape::Diamond);
    leg_entry.marker_fill_mode = MarkerFillMode::Open;
    render_legend(
        &LegendSpec { visible: true, position_pt: Some((20.0, 20.0)), bordered: true, ..LegendSpec::default() },
        &[leg_entry],
        &doc,
        None,
        &mut s_leg,
    );
    assert!(!s_leg.primitives.is_empty());
}

#[test]
fn render_annotations_supports_model_equation_boxes_with_stacked_fractions() {
    let mut doc = ProjectDocument::default();
    let nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    let mut res =
        ResultSheet::new(AnalysisSpec::new(SheetId::new("fit-eq"), SheetId::new("d1"), AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap())
            .unwrap();
    res.status = ResultStatus::UpToDate;
    res.scalars = vec![
        ResultScalarEntry { key: String::from("Bottom"), data_set_index: Some(0), value: 5.0, units: None },
        ResultScalarEntry { key: String::from("Top"), data_set_index: Some(0), value: 95.0, units: None },
        ResultScalarEntry { key: String::from("LogEC50"), data_set_index: Some(0), value: -7.0, units: None },
        ResultScalarEntry { key: String::from("HillSlope"), data_set_index: Some(0), value: 1.2, units: None },
    ];
    doc.result_sheets.push(res);

    let anns = [GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("fit-eq"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(50.0, 30.0, 240.0, 56.0),
        font_size_pt: 9.5,
        bordered: true,
    }];
    let mut scene = ChartScene::new("s-eq", "Equation Annotation", 400.0, 300.0, Some(Rgba8::WHITE));
    render_annotations(&anns, &doc, None, &mut scene);

    let texts: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    let joined = texts.join(" ");
    assert!(joined.contains("95"), "expected substituted Top=95 in {joined}");
    assert!(joined.contains("1.2"), "expected substituted HillSlope=1.2 in {joined}");

    // Verify at least one horizontal vinculum line path inside the box
    let vinculum_y = scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } if path.commands.len() == 2 => {
            match (path.commands.first(), path.commands.get(1)) {
                (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) if (a.y - b.y).abs() < 1e-6 && b.x > a.x + 5.0 => Some(a.y),
                _ => None,
            }
        }
        _ => None,
    });
    let vin_y = vinculum_y.expect("expected horizontal vinculum rule");
    let has_num_above = scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.anchor_pt.y < vin_y));
    let has_den_below = scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.anchor_pt.y > vin_y));
    assert!(has_num_above && has_den_below, "numerator and denominator must bracket vinculum at y={vin_y}");
}

#[test]
fn log_and_prob_tick_fallbacks_strip_incompatible_major_tick_interval() {
    let policy = LocaleNumberPolicy::publication();
    let plot_rect = RectPt::new(40.0, 20.0, 200.0, 200.0);

    // CUC-10: sub-decade Log10, sub-octave Log2, and out-of-range Probit explicit steps warn
    // `major_tick_interval_ignored`, strip `major_tick_interval`, and emit clean fallback ticks.
    for (label, scale, min, max, step, auto_minor, min_majors) in [
        ("Log10 sub-decade", AxisScale::Log10, 0.02, 0.08, 1.0, true, 3),
        ("Log2 sub-octave", AxisScale::Log2, 2.2, 3.8, 2.0, true, 3),
        ("Probit out-of-range", AxisScale::Probit, 20.0, 30.0, 200.0, false, 2),
    ] {
        let seg = AxisSegment { min: Some(min), max: Some(max), scale, major_tick_interval: Some(step), ..AxisSegment::default() };
        let mut warnings = Vec::new();
        let axis = ResolvedAxis::resolve(
            &AxisSpec { segments: vec![seg], ..AxisSpec::linear("Y") },
            AxisOrientation::Vertical,
            plot_rect,
            None,
            &mut warnings,
        );
        let cfg =
            TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: auto_minor, categorical_ticks: None };
        let ticks = compute_axis_ticks_with_warnings(&axis, cfg, &mut warnings);
        assert!(warnings.iter().any(|w| w.code == "major_tick_interval_ignored"), "{label}: expected ignored warning: {warnings:?}");
        let majors: Vec<f64> = ticks.iter().filter(|t| t.kind == TickKind::Major).map(|t| t.value).collect();
        assert!(majors.len() >= min_majors, "{label}: expected >= {min_majors} clean fallback ticks, got {majors:?}");
    }
}

proptest! {
    #[test]
    fn prop_all_axis_scales_roundtrip_monotonically(u_frac in 0.05f64..0.95) {
        let cases = [
            (AxisScale::Linear, -100.0, 100.0),
            (AxisScale::Log10, 1e-4, 1e4),
            (AxisScale::Log2, 0.25, 256.0),
            (AxisScale::Ln, 0.05, 50.0),
            (AxisScale::Logit(LogitDomain::Proportion), 0.01, 0.99),
            (AxisScale::Logit(LogitDomain::Percent), 1.0, 99.0),
            (AxisScale::Probit, 0.5, 99.5),
            (AxisScale::Reciprocal, 1.0, 50.0),
        ];
        for (scale, min, max) in cases {
            let val = min + u_frac * (max - min);
            let m = AxisMapping { min, max, scale };
            let pt = m.map_value(val, 20.0, 320.0).expect("map finite");
            prop_assert!(pt.is_finite());
            prop_assert!((20.0 - 1e-9..=320.0 + 1e-9).contains(&pt));
            let back = m.unmap_coord(pt, 20.0, 320.0).expect("unmap finite");
            prop_assert!((back - val).abs() <= 1e-7 * val.abs().max(1.0));
        }
    }

    #[test]
    fn prop_auto_three_segment_splits_stay_monotone_and_shares_sum_to_one(
        s0 in 0.001_f64..1000.0,
        s1 in 0.001_f64..1000.0,
        s2 in 0.001_f64..1000.0,
        lo in -500.0_f64..500.0,
        span in 1.0_f64..5000.0,
    ) {
        // Regression for T2D-1: auto 3-segment partitions must remain strictly increasing,
        // non-degenerate, and have normalized length fractions summing to 1.0 regardless of share skew.
        let mut spec = AxisSpec::linear("Y");
        spec.segments = [s0, s1, s2]
            .into_iter()
            .map(|share| AxisSegment { length_share: share, ..AxisSegment::default() })
            .collect();
        let mut warnings = Vec::new();
        let ax = ResolvedAxis::resolve(&spec, AxisOrientation::Vertical, RectPt::new(40.0, 20.0, 200.0, 240.0), Some((lo, lo + span)), &mut warnings);
        prop_assert_eq!(ax.segments.len(), 3);
        let frac_sum: f64 = ax.segments.iter().map(|s| s.length_fraction).sum();
        prop_assert!((frac_sum - 1.0).abs() < 1e-12, "length_fraction sum={frac_sum}");
        for i in 0..3 {
            prop_assert!(
                ax.segments[i].domain_min.is_finite()
                    && ax.segments[i].domain_max.is_finite()
                    && ax.segments[i].domain_min < ax.segments[i].domain_max,
                "segment {i} inverted or degenerate: {:?}",
                ax.segments
            );
        }
        prop_assert!(
            ax.segments[0].domain_max <= ax.segments[1].domain_min && ax.segments[1].domain_max <= ax.segments[2].domain_min,
            "3-segment auto domains must stay strictly non-decreasing: {:?}",
            ax.segments
        );
    }
}

#[test]
fn auto_three_segment_extreme_shares_and_negative_spans_are_monotone_and_repaired() {
    // Regression for T2D-1: [0.02, 0.02, 0.96] previously collapsed both interior splits onto
    // frac=0.05 (or inverted middle segment after linear nice-step snapping).
    for shares in [[0.02, 0.02, 0.96], [0.96, 0.02, 0.02], [0.001, 0.001, 0.998]] {
        let mut spec = AxisSpec::linear("Y");
        spec.segments = shares.into_iter().map(|s| AxisSegment { length_share: s, ..AxisSegment::default() }).collect();
        let mut warnings = Vec::new();
        let ax = ResolvedAxis::resolve(&spec, AxisOrientation::Vertical, RectPt::new(40.0, 20.0, 200.0, 240.0), Some((0.0, 100.0)), &mut warnings);
        assert_eq!(ax.segments.len(), 3);
        let frac_sum: f64 = ax.segments.iter().map(|s| s.length_fraction).sum();
        assert!((frac_sum - 1.0).abs() < 1e-12);
        for i in 0..3 {
            assert!(ax.segments[i].domain_min < ax.segments[i].domain_max, "seg {i} inverted for {shares:?}: {:?}", ax.segments);
        }
        assert!(ax.segments[0].domain_max < ax.segments[1].domain_max && ax.segments[1].domain_min < ax.segments[2].domain_min);
        assert!(ax.segments[0].domain_max <= ax.segments[1].domain_min && ax.segments[1].domain_max <= ax.segments[2].domain_min);
    }

    // Inverted (negative-span) segment inside a partitioned multi-segment axis must be rejected and repaired.
    let mut neg_spec = AxisSpec::linear("NegSpan");
    neg_spec.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(20.0), ..AxisSegment::default() },
        AxisSegment { min: Some(80.0), max: Some(30.0), ..AxisSegment::default() },
        AxisSegment { ..AxisSegment::default() },
    ];
    let mut w_neg = Vec::new();
    let ax_neg = ResolvedAxis::resolve(&neg_spec, AxisOrientation::Vertical, RectPt::new(40.0, 20.0, 200.0, 240.0), Some((0.0, 200.0)), &mut w_neg);
    assert!(w_neg.iter().any(|w| w.code == "invalid_axis_domain"), "expected invalid_axis_domain warning, got {w_neg:?}");
    assert!(ax_neg.segments[1].domain_min < ax_neg.segments[1].domain_max, "negative span must be repaired, got {:?}", ax_neg.segments[1]);
}

fn xy_doc(rows: &[(f64, f64)]) -> (ProjectDocument, GraphSheet) {
    let mut doc = ProjectDocument::new("S3B-XY").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, rows.len()).unwrap();
    for (r, &(x, y)) in rows.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("d", "D", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let ds = doc.data_sheet(&SheetId::new("d")).unwrap();
    let mut g = GraphSheet::new_uninitialized_for_data("g", ds).unwrap();
    g.initialized = true;
    g.spec = GraphSpec::default_for_data_sheet(ds);
    (doc, g)
}

fn column_doc(values: &[f64]) -> (ProjectDocument, GraphSheet) {
    let mut doc = ProjectDocument::new("S3B-COL").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, values.len()).unwrap();
    for (r, &v) in values.iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    doc.add_data_sheet(DataSheet::new("d", "D", TableArchetype::Column(col)).unwrap()).unwrap();
    let ds = doc.data_sheet(&SheetId::new("d")).unwrap();
    let mut g = GraphSheet::new_uninitialized_for_data("g", ds).unwrap();
    g.initialized = true;
    g.spec = GraphSpec::default_for_data_sheet(ds);
    (doc, g)
}

#[test]
fn r1_s08_01_log_axis_near_f64_max_does_not_panic_or_hang() {
    for scale in [AxisScale::Log10, AxisScale::Log2, AxisScale::Ln] {
        for y_max in [1.5e308, f64::MAX] {
            let (doc, mut g) = xy_doc(&[(1.0, 1.0), (2.0, y_max)]);
            g.spec.y_axis.segments[0].scale = scale;
            let scene = compile_guarded(doc, g);
            assert_all_primitives_finite(&scene);
            assert!(scene.primitives.len() < 1000, "unexpectedly large scene for {scale:?}: {}", scene.primitives.len());
            assert_eq!(scene.plotted_points.len(), 2, "both finite positive points should be plotted on {scale:?}");
        }
    }
}

#[test]
fn r1_s08_01_log_axis_tiny_subnormal_values_preserve_points_and_finish() {
    let subnormal_cases = [[(1.0, 5e-324), (2.0, 1.0)], [(1.0, 5e-324), (2.0, 1e-320)], [(1.0, f64::MIN_POSITIVE), (2.0, 1.0)]];
    for scale in [AxisScale::Log10, AxisScale::Log2, AxisScale::Ln] {
        for rows in subnormal_cases {
            let (doc, mut g) = xy_doc(&rows);
            g.spec.y_axis.segments[0].scale = scale;
            let scene = compile_guarded(doc, g);
            assert_all_primitives_finite(&scene);
            assert!(scene.primitives.len() < 1000, "unexpectedly large scene for {scale:?}: {}", scene.primitives.len());
            assert_eq!(scene.plotted_points.len(), 2, "subnormal range {rows:?} dropped points on {scale:?}");
        }
    }
}

#[test]
fn r1_s08_01_log_axis_full_f64_span_on_x_and_y() {
    for scale in [AxisScale::Log10, AxisScale::Log2, AxisScale::Ln] {
        let (doc, mut g) = xy_doc(&[(5e-324, 5e-324), (f64::MAX, f64::MAX)]);
        g.spec.x_axis.segments[0].scale = scale;
        g.spec.y_axis.segments[0].scale = scale;
        let scene = compile_guarded(doc, g);
        assert_all_primitives_finite(&scene);
        assert!(scene.primitives.len() < 1000);
        assert_eq!(scene.plotted_points.len(), 2);
    }
}

#[test]
fn r1_s08_01_single_point_and_explicit_extreme_bounds_and_formats() {
    for scale in [AxisScale::Log10, AxisScale::Log2, AxisScale::Ln] {
        for single in [f64::MAX, 1.0e308, 2.0_f64.powi(1023), 5e-324] {
            let (doc, mut g) = xy_doc(&[(single, single)]);
            g.spec.x_axis.segments[0].scale = scale;
            g.spec.y_axis.segments[0].scale = scale;
            let scene = compile_guarded(doc, g);
            assert_all_primitives_finite(&scene);
            assert!(scene.primitives.len() < 1000);
            assert_eq!(scene.plotted_points.len(), 1);
        }
    }

    let explicit_pairs = [
        (Some(5e-324), Some(f64::MAX)),
        (Some(1e307), Some(f64::MAX)),
        (Some(1e308), Some(1e308)),
        (Some(5e-324), Some(5e-324)),
        (Some(0.0), Some(1.5e308)),
        (Some(f64::NAN), Some(f64::INFINITY)),
    ];
    let formats = [
        TickLabelFormat::Decimal,
        TickLabelFormat::PowerOfTenSuperscript,
        TickLabelFormat::ScientificE,
        TickLabelFormat::Antilog,
        TickLabelFormat::EngineeringSi,
    ];
    for (min_b, max_b) in explicit_pairs {
        for fmt in formats {
            let (doc, mut g) = xy_doc(&[(1.0, 1.0), (2.0, 100.0)]);
            g.spec.y_axis.segments[0].scale = AxisScale::Log10;
            g.spec.y_axis.segments[0].min = min_b;
            g.spec.y_axis.segments[0].max = max_b;
            g.spec.y_axis.tick_format = fmt;
            let scene = compile_guarded(doc, g);
            assert_all_primitives_finite(&scene);
            assert!(scene.primitives.len() < 1000);
        }
    }
}

#[test]
fn r1_s08_01_mixed_invalid_cells_and_column_log_axis() {
    let (doc, mut g) = xy_doc(&[(1.0, 0.0), (2.0, -5.0), (3.0, f64::NAN), (4.0, f64::INFINITY), (5.0, 1.5e308)]);
    g.spec.y_axis.segments[0].scale = AxisScale::Log10;
    let scene = compile_guarded(doc, g);
    assert_all_primitives_finite(&scene);
    assert!(scene.primitives.len() < 1000);
    assert_eq!(scene.plotted_points.len(), 1);

    for values in [[1.0, 1.5e308], [5e-324, 1.0], [5e-324, f64::MAX]] {
        let (doc, mut g) = column_doc(&values);
        g.spec.y_axis.segments[0].scale = AxisScale::Log10;
        let scene = compile_guarded(doc, g);
        assert_all_primitives_finite(&scene);
        assert!(scene.primitives.len() < 1000);
    }
}

#[test]
fn fa_sec09_11_and_13_axes_frames_broken_segments_and_cat_tick_sources() -> TestResult {
    // 1. XY OriginCrossing ticks + OffsetRangeTufte + broken multi-segment is_out_of_axis_domain
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2)?;
    xy.x_cells[0][0] = Cell::number(2.0);
    xy.data_sets[0].cells[0][0] = Cell::number(2.0);
    xy.x_cells[1][0] = Cell::number(150.0);
    xy.data_sets[0].cells[1][0] = Cell::number(8.0);
    let xy_ds = DataSheet::new(SheetId::new("xy-axes"), "Axes", TableArchetype::Xy(xy))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(xy_ds.clone())?;

    let mut g_orig = GraphSheet::new_uninitialized_for_data(SheetId::new("g-orig"), &xy_ds)?;
    g_orig.spec.frame_preset = FramePreset::OriginCrossing;
    g_orig.spec.x_axis.segments[0].min = Some(1.0);
    g_orig.spec.x_axis.segments[0].max = Some(10.0);
    g_orig.spec.y_axis.segments[0].min = Some(1.0);
    g_orig.spec.y_axis.segments[0].max = Some(10.0);
    let orig_scene = compile_graph(&g_orig, &doc)?;
    assert!(orig_scene.warnings.iter().any(|w| w.code == "origin_outside_x_domain"));
    assert!(orig_scene.warnings.iter().any(|w| w.code == "origin_outside_y_domain"));

    // Multi-segment broken X axis [0..10, 100..200]: x=150 is inside segments[1] -> no out_of_axis_domain!
    let mut g_brk = GraphSheet::new_uninitialized_for_data(SheetId::new("g-brk"), &xy_ds)?;
    g_brk.spec.x_axis.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(10.0), scale: AxisScale::Linear, ..AxisSegment::default() },
        AxisSegment { min: Some(100.0), max: Some(200.0), scale: AxisScale::Linear, ..AxisSegment::default() },
    ];
    let brk_scene = compile_graph(&g_brk, &doc)?;
    assert!(
        !brk_scene.warnings.iter().any(|w| w.code == "out_of_axis_domain"),
        "point in segments[1] flagged out_of_axis_domain: {:?}",
        brk_scene.warnings
    );

    // 2. Survival chart with 2-segment broken X axis + OffsetRangeTufte + rotated Y tick angle
    let mut surv = SurvivalTable::new(1, 4)?;
    for (r, (t, st)) in [(2.0, 1.0), (5.0, 0.0), (120.0, 1.0), (180.0, 1.0)].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(st);
    }
    let s_ds = DataSheet::new(SheetId::new("surv-brk"), "SurvBrk", TableArchetype::Survival(surv))?;
    doc.add_data_sheet(s_ds.clone())?;
    let mut g_surv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-sbrk"), &s_ds)?;
    g_surv.spec.frame_preset = FramePreset::OffsetRangeTufte;
    g_surv.spec.y_axis.tick_angle_deg = 45.0;
    g_surv.spec.x_axis.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(10.0), scale: AxisScale::Linear, ..AxisSegment::default() },
        AxisSegment { min: Some(100.0), max: Some(200.0), scale: AxisScale::Linear, ..AxisSegment::default() },
    ];
    let s_scene = compile_graph(&g_surv, &doc)?;
    assert!(all_points_finite(&s_scene));
    assert!(
        s_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if (t.rotation_deg - 45.0).abs() < 1e-6)),
        "expected rotated Y tick label in survival_cat"
    );

    // 3. CategoricalTickSource across Grouped arrangements
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 2)?;
    grp.row_titles = vec![String::from("Day0"), String::from("Day7")];
    grp.data_sets[0].title = String::from("Placebo");
    grp.data_sets[1].title = String::from("Active");
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number(10.0 + (r + c) as f64);
        }
    }
    let grp_ds = DataSheet::new(SheetId::new("grp-cat"), "GrpCat", TableArchetype::Grouped(grp))?;
    doc.add_data_sheet(grp_ds.clone())?;

    for (src, arr, expected) in [
        (CategoricalTickSource::RowTitles, GroupedArrangement::Interleaved, "Day0"),
        (CategoricalTickSource::ColumnTitles, GroupedArrangement::Interleaved, "Placebo"),
        (CategoricalTickSource::RowNumbers, GroupedArrangement::Stacked, "2"),
        (CategoricalTickSource::ColumnTitles, GroupedArrangement::Separated, "Active"),
        (CategoricalTickSource::RowTitles, GroupedArrangement::Superimposed, "Day7"),
    ] {
        let mut g_cat = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cat"), &grp_ds)?;
        g_cat.spec.grouped_arrangement = arr;
        g_cat.spec.x_axis.tick_format = TickLabelFormat::Categorical(src);
        let c_scene = compile_graph(&g_cat, &doc)?;
        let texts = scene_texts(&c_scene);
        assert!(texts.iter().any(|t| t == expected), "missing `{expected}` for {src:?}/{arr:?}: {texts:?}");
    }
    Ok(())
}

fn filled_marker_centers(scene: &ChartScene) -> Vec<PointPt> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } => match path.commands.first() {
                Some(PathCmd::MoveTo(pt)) if pt.x < 250.0 && (pt.x - 180.0).abs() > 1.0 => Some(*pt),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn numeric_tick_texts(scene: &ChartScene) -> Vec<(f64, PointPt)> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => t.rich.plain_text().trim().parse::<f64>().ok().map(|v| (v, t.anchor_pt)),
            _ => None,
        })
        .collect()
}

fn y_axis_tick_texts(scene: &ChartScene) -> Vec<(f64, PointPt)> {
    numeric_tick_texts(scene).into_iter().filter(|(_, p)| p.x < scene.plot_rect_pt.x && p.y <= scene.plot_rect_pt.bottom() + 6.0).collect()
}

fn x_axis_tick_texts(scene: &ChartScene) -> Vec<(f64, PointPt)> {
    numeric_tick_texts(scene)
        .into_iter()
        .filter(|(_, p)| p.x >= scene.plot_rect_pt.x - 10.0 && p.y > scene.plot_rect_pt.bottom() && p.y <= scene.plot_rect_pt.bottom() + 18.0)
        .collect()
}

fn surv_single_doc(id: &str, obs: &[(f64, f64)]) -> (ProjectDocument, GraphSheet) {
    let mut surv = SurvivalTable::new(1, obs.len()).unwrap();
    for (r, &(t, st)) in obs.iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(st);
    }
    let ds = DataSheet::new(id, "Survival", TableArchetype::Survival(surv)).unwrap();
    let doc = doc_with_sheets(vec![ds.clone()], vec![]).unwrap();
    let mut g = GraphSheet::new_uninitialized_for_data(format!("g-{id}"), &ds).unwrap();
    g.initialized = true;
    (doc, g)
}

fn build_xy_single_graph(points: &[(f64, f64)], x_scale: AxisScale, y_scale: AxisScale) -> (ProjectDocument, GraphSheet) {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, points.len()).unwrap();
    for (r, &(x, y)) in points.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new("d-xy", "XY", TableArchetype::Xy(xy)).unwrap();
    let doc = doc_with_sheets(vec![ds.clone()], vec![]).unwrap();
    let mut graph = GraphSheet::new_uninitialized_for_data("g-xy", &ds).unwrap();
    graph.initialized = true;
    graph.spec.x_axis.segments = vec![AxisSegment { scale: x_scale, ..AxisSegment::default() }];
    graph.spec.y_axis.segments = vec![AxisSegment { scale: y_scale, ..AxisSegment::default() }];
    (doc, graph)
}

#[test]
fn r1_s08_04_probit_and_logit_extremes_not_silently_dropped() {
    for scale in [AxisScale::Probit, AxisScale::Logit(LogitDomain::Percent)] {
        let (doc, graph) = build_xy_single_graph(
            &[(1.0, 0.005), (2.0, 0.05), (3.0, 20.0), (4.0, 50.0), (5.0, 80.0), (6.0, 99.95), (7.0, 99.995)],
            AxisScale::Linear,
            scale,
        );
        let scene = compile_graph(&graph, &doc).unwrap();
        assert!(all_points_finite(&scene), "{scale:?} scene must have finite coordinates");
        assert_eq!(scene.plotted_points.len(), 7, "all 7 extreme interior {scale:?} points must plot: {:?}", scene.warnings);
        assert!(filled_marker_centers(&scene).len() >= 7, "expected >= 7 marker primitives for {scale:?}");
        assert!(scene.warnings.is_empty(), "unexpected warnings for valid {scale:?} interior points: {:?}", scene.warnings);
        let ticks = numeric_tick_texts(&scene);
        assert!(ticks.iter().any(|(v, _)| *v < 0.1), "expected tail tick < 0.1 for {scale:?}: {ticks:?}");
        assert!(ticks.iter().any(|(v, _)| *v > 99.9), "expected upper tail tick > 99.9 for {scale:?}: {ticks:?}");
    }

    let (doc_prop, graph_prop) = build_xy_single_graph(
        &[(1.0, 0.0005), (2.0, 0.2), (3.0, 0.5), (4.0, 0.8), (5.0, 0.9995)],
        AxisScale::Linear,
        AxisScale::Logit(LogitDomain::Proportion),
    );
    let scene_prop = compile_graph(&graph_prop, &doc_prop).unwrap();
    assert!(all_points_finite(&scene_prop));
    assert_eq!(scene_prop.plotted_points.len(), 5, "all 5 Logit(Proportion) interior points must plot");
    assert!(scene_prop.warnings.is_empty(), "warnings={:?}", scene_prop.warnings);

    // Zoomed-in Probit window `[30, 70]` still emits >= 2 Y ticks via transformed-space fallback.
    let (doc_zoom, mut graph_zoom) = build_xy_single_graph(&[(1.0, 35.0), (2.0, 65.0)], AxisScale::Linear, AxisScale::Probit);
    graph_zoom.spec.y_axis.segments[0].min = Some(30.0);
    graph_zoom.spec.y_axis.segments[0].max = Some(70.0);
    let scene_zoom = compile_graph(&graph_zoom, &doc_zoom).unwrap();
    assert!(all_points_finite(&scene_zoom));
    assert_eq!(scene_zoom.plotted_points.len(), 2);
    let y_ticks_zoom: Vec<f64> = y_axis_tick_texts(&scene_zoom).into_iter().map(|(v, _)| v).collect();
    assert!(y_ticks_zoom.len() >= 2, "expected zoomed Probit Y ticks: {y_ticks_zoom:?}");

    // Survival chart with Probit Y axis repairs 0%/100% poles to valid interior bounds & draws curves cleanly.
    let (doc_surv, mut g_surv) = surv_single_doc("d-surv", &[(2.0, 1.0), (4.0, 0.0), (6.0, 1.0), (10.0, 1.0)]);
    g_surv.spec.y_axis.segments[0].scale = AxisScale::Probit;
    let scene_surv = compile_graph(&g_surv, &doc_surv).unwrap();
    assert!(all_points_finite(&scene_surv));
    assert!(!scene_surv.plotted_points.is_empty(), "survival Probit chart should plot KM events/censors");
}

#[test]
fn r1_s08_04b_reciprocal_mixed_sign_and_out_of_domain_warnings() {
    // Mixed signs on single Reciprocal segment must warn rather than dropping all 4 points silently.
    let (doc_mix, graph_mix) = build_xy_single_graph(&[(1.0, -2.0), (2.0, -1.0), (3.0, 1.0), (4.0, 5.0)], AxisScale::Linear, AxisScale::Reciprocal);
    let scene_mix = compile_graph(&graph_mix, &doc_mix).unwrap();
    assert!(all_points_finite(&scene_mix));
    assert!(
        scene_mix.warnings.iter().any(|w| w.code == "reciprocal_domain_crosses_zero"),
        "expected reciprocal_domain_crosses_zero warning, got {:?}",
        scene_mix.warnings
    );
    assert_eq!(scene_mix.plotted_points.len(), 2, "positive reciprocal points (1, 5) should still plot");

    // Broken Reciprocal axis with negative and positive segments plots all 4 points cleanly.
    let (doc_brk, mut graph_brk) =
        build_xy_single_graph(&[(1.0, -2.0), (2.0, -1.0), (3.0, 1.0), (4.0, 5.0)], AxisScale::Linear, AxisScale::Reciprocal);
    graph_brk.spec.y_axis.segments = vec![
        AxisSegment { min: Some(-5.0), max: Some(-0.5), scale: AxisScale::Reciprocal, length_share: 0.5, ..AxisSegment::default() },
        AxisSegment { min: Some(0.5), max: Some(10.0), scale: AxisScale::Reciprocal, length_share: 0.5, ..AxisSegment::default() },
    ];
    let scene_brk = compile_graph(&graph_brk, &doc_brk).unwrap();
    assert!(all_points_finite(&scene_brk));
    assert_eq!(scene_brk.plotted_points.len(), 4, "broken reciprocal segments must plot all 4 mixed-sign points");

    // All-negative single-point Reciprocal expands cleanly (`dmin < dmax < 0`) with zero warnings.
    let (doc_neg, graph_neg) = build_xy_single_graph(&[(1.0, -2.0)], AxisScale::Linear, AxisScale::Reciprocal);
    let scene_neg = compile_graph(&graph_neg, &doc_neg).unwrap();
    assert!(all_points_finite(&scene_neg));
    assert_eq!(scene_neg.plotted_points.len(), 1);
    assert!(scene_neg.warnings.is_empty(), "warnings={:?}", scene_neg.warnings);

    // Non-domain points emit scale-specific omission warning codes (`zero_on_reciprocal_axis`, `out_of_domain_probit`, `out_of_domain_logit`).
    for (scale, bad_y, expected_code) in [
        (AxisScale::Reciprocal, 0.0, "zero_on_reciprocal_axis"),
        (AxisScale::Probit, 100.0, "out_of_domain_probit"),
        (AxisScale::Logit(LogitDomain::Proportion), 0.0, "out_of_domain_logit"),
    ] {
        let valid_y = if matches!(scale, AxisScale::Logit(LogitDomain::Proportion)) { 0.5 } else { 50.0 };
        let (doc_bad, graph_bad) = build_xy_single_graph(&[(1.0, valid_y), (2.0, bad_y)], AxisScale::Linear, scale);
        let scene_bad = compile_graph(&graph_bad, &doc_bad).unwrap();
        assert!(all_points_finite(&scene_bad));
        assert!(
            scene_bad.warnings.iter().any(|w| w.code == expected_code),
            "expected {expected_code} for {scale:?} with {bad_y}, got {:?}",
            scene_bad.warnings
        );
    }
}

#[test]
fn r1_s08_05_reversed_axis_ranges_honoured_on_xy_and_survival_cat() {
    // XY linear reversed Y (`min = 100, max = 0`): larger values map lower on screen (larger y_pt).
    let (doc, mut graph) = build_xy_single_graph(&[(1.0, 10.0), (2.0, 30.0), (3.0, 60.0), (4.0, 90.0)], AxisScale::Linear, AxisScale::Linear);
    graph.spec.y_axis.segments[0].min = Some(100.0);
    graph.spec.y_axis.segments[0].max = Some(0.0);
    let scene = compile_graph(&graph, &doc).unwrap();
    assert!(all_points_finite(&scene));
    assert_eq!(scene.plotted_points.len(), 4, "reversed Y must render all 4 points");
    assert!(scene.warnings.is_empty(), "explicit reversed range must not warn invalid: {:?}", scene.warnings);
    for w in scene.plotted_points.windows(2) {
        assert!(
            w[1].center_pt.y > w[0].center_pt.y,
            "on reversed Y [100 -> 0], larger Y values must sit lower on canvas: {:?}",
            scene.plotted_points
        );
    }
    let y_ticks: Vec<(f64, PointPt)> = y_axis_tick_texts(&scene);
    let top_zero = y_ticks.iter().find(|(v, _)| (*v - 0.0).abs() < 1e-6).expect("0 tick missing").1.y;
    let bot_100 = y_ticks.iter().find(|(v, _)| (*v - 100.0).abs() < 1e-6).expect("100 tick missing").1.y;
    assert!(top_zero < bot_100, "0 tick ({top_zero}) must appear above 100 tick ({bot_100}) on reversed [100..0] Y axis");

    // Reversed Log10 X (`min = 1000, max = 1`) + Reciprocal reversed Y (`min = 10, max = 1`).
    let (doc_lr, mut graph_lr) = build_xy_single_graph(&[(10.0, 2.0), (100.0, 5.0), (500.0, 8.0)], AxisScale::Log10, AxisScale::Reciprocal);
    graph_lr.spec.x_axis.segments[0].min = Some(1000.0);
    graph_lr.spec.x_axis.segments[0].max = Some(1.0);
    graph_lr.spec.y_axis.segments[0].min = Some(10.0);
    graph_lr.spec.y_axis.segments[0].max = Some(1.0);
    let scene_lr = compile_graph(&graph_lr, &doc_lr).unwrap();
    assert!(all_points_finite(&scene_lr));
    assert_eq!(scene_lr.plotted_points.len(), 3);
    assert!(scene_lr.warnings.is_empty(), "warnings={:?}", scene_lr.warnings);
    assert!(scene_lr.plotted_points[0].center_pt.x > scene_lr.plotted_points[2].center_pt.x, "reversed Log10 X order must invert left-to-right");

    // Survival chart reversed Y (`min = 100, max = 0`): 100% survival maps below 0%.
    let (doc_surv, mut g_surv) = surv_single_doc("d-surv-rev", &[(2.0, 1.0), (5.0, 1.0), (8.0, 1.0)]);
    g_surv.spec.y_axis.title = String::from("Survival (%)");
    g_surv.spec.y_axis.segments[0].min = Some(100.0);
    g_surv.spec.y_axis.segments[0].max = Some(0.0);
    let s_surv = compile_graph(&g_surv, &doc_surv).unwrap();
    assert!(all_points_finite(&s_surv));
    assert_eq!(s_surv.plotted_points.len(), 3);
    let surv_y_ticks: Vec<(f64, PointPt)> = y_axis_tick_texts(&s_surv);
    let s_zero = surv_y_ticks.iter().find(|(v, _)| (*v - 0.0).abs() < 1e-6).expect("0 tick").1.y;
    let s_100 = surv_y_ticks.iter().find(|(v, _)| (*v - 100.0).abs() < 1e-6).expect("100 tick").1.y;
    assert!(s_zero < s_100, "reversed survival Y must put 0% above 100%");
}

#[test]
fn r1_s08_08_major_tick_interval_covers_full_span_and_handles_tiny_steps() {
    // 101 ticks (`0..=1000` step `10`) must NOT truncate at 64 (640).
    let (doc, mut graph) = build_xy_single_graph(&[(1.0, 0.0), (2.0, 1000.0)], AxisScale::Linear, AxisScale::Linear);
    graph.spec.y_axis.segments[0].min = Some(0.0);
    graph.spec.y_axis.segments[0].max = Some(1000.0);
    graph.spec.y_axis.segments[0].major_tick_interval = Some(10.0);
    let scene = compile_graph(&graph, &doc).unwrap();
    assert!(all_points_finite(&scene));
    assert!(scene.warnings.is_empty(), "101 ticks is below 256 cap; unexpected warning {:?}", scene.warnings);
    let y_ticks: Vec<f64> = y_axis_tick_texts(&scene).into_iter().map(|(v, _)| v).collect();
    assert_eq!(y_ticks.len(), 101, "expected all 101 Y ticks [0, 10, ..., 1000], got {}", y_ticks.len());
    let max_tick = y_ticks.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!((max_tick - 1000.0).abs() < 1e-6, "max Y tick was {max_tick}, expected 1000");

    // Dense interval > 256 (`0..=1000` step `1.0`) must stride across entire axis and emit warning.
    graph.spec.y_axis.segments[0].major_tick_interval = Some(1.0);
    let scene_dense = compile_graph(&graph, &doc).unwrap();
    assert!(all_points_finite(&scene_dense));
    assert_warning_codes(&scene_dense, &["major_tick_interval_capped"], "dense interval");
    let y_dense: Vec<f64> = y_axis_tick_texts(&scene_dense).into_iter().map(|(v, _)| v).collect();
    let max_dense = y_dense.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!((max_dense - 1000.0).abs() < 1e-6, "strided ticks must still reach 1000, got {max_dense}");

    // Tiny adversarial interval `1e-300` over `[-10, 10]` must not panic on i64 overflow.
    let (doc_tiny, mut graph_tiny) = build_xy_single_graph(&[(1.0, -10.0), (2.0, 10.0)], AxisScale::Linear, AxisScale::Linear);
    graph_tiny.spec.y_axis.segments[0].min = Some(-10.0);
    graph_tiny.spec.y_axis.segments[0].max = Some(10.0);
    graph_tiny.spec.y_axis.segments[0].major_tick_interval = Some(1e-300);
    graph_tiny.spec.y_axis.segments[0].minor_ticks_per_interval = 2;
    let scene_tiny = compile_graph(&graph_tiny, &doc_tiny).unwrap();
    assert!(all_points_finite(&scene_tiny));
    assert_warning_codes(&scene_tiny, &["major_tick_interval_capped"], "tiny interval");

    // Survival chart `0..=1000` step `20` (51 ticks > old cap 32) covers full 1000 without silent stop at 640.
    let (doc_s, mut g_s) = surv_single_doc("d-surv-t", &[(500.0, 1.0), (900.0, 1.0)]);
    g_s.spec.x_axis.segments[0].min = Some(0.0);
    g_s.spec.x_axis.segments[0].max = Some(1000.0);
    g_s.spec.x_axis.segments[0].major_tick_interval = Some(20.0);
    let scene_s = compile_graph(&g_s, &doc_s).unwrap();
    assert!(all_points_finite(&scene_s));
    let surv_x_max = x_axis_tick_texts(&scene_s).into_iter().map(|(v, _)| v).fold(f64::NEG_INFINITY, f64::max);
    assert!((surv_x_max - 1000.0).abs() < 1e-6, "survival X ticks stopped at {surv_x_max}, expected 1000");
}

fn xy_doc_with_points(points: &[(f64, f64)]) -> (ProjectDocument, GraphSheet) {
    build_xy_single_graph(points, AxisScale::Linear, AxisScale::Linear)
}

#[test]
fn r1_s08_09_scales_and_compile_graph_share_guards_and_tick_engine() {
    let policy = LocaleNumberPolicy::publication();
    let plot_rect = RectPt::new(50.0, 24.0, 300.0, 200.0);

    // 1. Extreme log ranges (5e-324..=f64::MAX) through `ResolvedAxis`, `compute_axis_ticks_with_warnings`, and `compile_graph`.
    for scale in [AxisScale::Log10, AxisScale::Log2, AxisScale::Ln] {
        let mut spec = AxisSpec::linear("Extreme Log");
        spec.segments = vec![AxisSegment { scale, ..AxisSegment::default() }];
        let mut warnings = Vec::new();
        let resolved = ResolvedAxis::resolve(&spec, AxisOrientation::Vertical, plot_rect, Some((5e-324, f64::MAX)), &mut warnings);
        let ticks = compute_axis_ticks_with_warnings(
            &resolved,
            TickComputeConfig { tick_format: spec.tick_format, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None },
            &mut warnings,
        );
        assert!(ticks.len() <= MAX_TICKS_PER_SEGMENT * 2, "{scale:?} emitted too many ticks: {}", ticks.len());
        assert!(ticks.iter().all(|t| t.value.is_finite() && t.value > 0.0 && t.coord_pt.is_finite()));

        let (doc, mut graph) = xy_doc_with_points(&[(1.0, 5e-324), (2.0, f64::MAX)]);
        graph.spec.y_axis = spec;
        let compiled = compile_guarded(doc, graph);
        assert_all_primitives_finite(&compiled);
    }

    // 2. Tiny `major_tick_interval` emits `major_tick_interval_capped` across BOTH `compute_axis_ticks_with_warnings` AND `compile_graph` (XY, Column, Survival).
    let mut capped_y_spec = AxisSpec::linear("Y Capped");
    capped_y_spec.segments = vec![AxisSegment { min: Some(0.0), max: Some(100.0), major_tick_interval: Some(1e-12), ..AxisSegment::default() }];

    let mut scales_warnings = Vec::new();
    let capped_resolved = ResolvedAxis::resolve(&capped_y_spec, AxisOrientation::Vertical, plot_rect, None, &mut scales_warnings);
    let scales_y_ticks = compute_axis_ticks_with_warnings(
        &capped_resolved,
        TickComputeConfig { tick_format: capped_y_spec.tick_format, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None },
        &mut scales_warnings,
    );
    assert!(
        scales_warnings.iter().any(|w| w.code == "major_tick_interval_capped"),
        "scales::compute_axis_ticks_with_warnings must warn on tiny major_tick_interval: {scales_warnings:?}",
    );
    let scales_y_majors: Vec<f64> = scales_y_ticks.iter().filter(|t| t.kind == TickKind::Major).map(|t| t.value).collect();
    assert!(!scales_y_majors.is_empty() && scales_y_majors.len() <= MAX_TICKS_PER_SEGMENT);

    let (xy_doc, mut xy_graph) = xy_doc_with_points(&[(1.0, 10.0), (2.0, 90.0)]);
    xy_graph.spec.y_axis = capped_y_spec.clone();
    let xy_scene = compile_guarded(xy_doc, xy_graph);
    assert_warning_codes(&xy_scene, &["major_tick_interval_capped"], "XY capped");
    assert_all_primitives_finite(&xy_scene);

    let col_ds = col_sheet("d-col", "Col", &[("A", &[10.0, 50.0, 90.0])]).unwrap();
    let col_doc = doc_with_sheets(vec![col_ds.clone()], vec![]).unwrap();
    let mut col_graph = GraphSheet::new_uninitialized_for_data("g-col", &col_ds).unwrap();
    col_graph.initialized = true;
    col_graph.spec.y_axis = capped_y_spec.clone();
    let col_scene = compile_guarded(col_doc, col_graph);
    assert_warning_codes(&col_scene, &["major_tick_interval_capped"], "Column capped");
    assert_all_primitives_finite(&col_scene);

    let (surv_doc, mut surv_graph) = surv_single_doc("d-surv", &[(2.0, 1.0), (5.0, 1.0), (10.0, 1.0)]);
    surv_graph.spec.y_axis = capped_y_spec;
    let surv_scene = compile_guarded(surv_doc, surv_graph);
    assert_warning_codes(&surv_scene, &["major_tick_interval_capped"], "Survival capped");
    assert_all_primitives_finite(&surv_scene);

    // 3. Reversed explicit range `[100.0, 0.0]` preserved on `ResolvedAxis::resolve` and `compile_graph`.
    let mut rev_spec = AxisSpec::linear("Reversed X");
    rev_spec.segments = vec![AxisSegment { min: Some(100.0), max: Some(0.0), ..AxisSegment::default() }];
    let mut rev_warnings = Vec::new();
    let rev_resolved = ResolvedAxis::resolve(&rev_spec, AxisOrientation::Horizontal, plot_rect, None, &mut rev_warnings);
    assert!((rev_resolved.segments[0].domain_min - 100.0).abs() < 1e-12);
    assert!((rev_resolved.segments[0].domain_max - 0.0).abs() < 1e-12);
    let rev_pt_high = rev_resolved.map_value(100.0).unwrap().coord_pt;
    let rev_pt_low = rev_resolved.map_value(0.0).unwrap().coord_pt;
    assert!(rev_pt_high < rev_pt_low, "reversed horizontal axis must map 100.0 left of 0.0");

    // 4. Extreme Probit/Logit tails & mixed-sign Reciprocal guards through `ResolvedAxis::resolve` + `compute_axis_ticks_with_warnings`.
    for prob_scale in [AxisScale::Probit, AxisScale::Logit(LogitDomain::Percent)] {
        let mut pspec = AxisSpec::linear("Prob");
        pspec.segments = vec![AxisSegment { scale: prob_scale, ..AxisSegment::default() }];
        let mut pwarn = Vec::new();
        let pr = ResolvedAxis::resolve(&pspec, AxisOrientation::Vertical, plot_rect, Some((0.005, 99.995)), &mut pwarn);
        assert!(pr.map_value(0.005).is_some() && pr.map_value(99.995).is_some(), "{prob_scale:?} extreme tail points must stay in resolved domain");
        let pticks = compute_axis_ticks_with_warnings(
            &pr,
            TickComputeConfig { tick_format: pspec.tick_format, policy: &policy, auto_log_minor_ticks: false, categorical_ticks: None },
            &mut pwarn,
        );
        assert!(pticks.len() >= 2 && pticks.iter().all(|t| t.coord_pt.is_finite()));
    }

    let mut recip_spec = AxisSpec::linear("Recip Mixed");
    recip_spec.segments = vec![AxisSegment { scale: AxisScale::Reciprocal, min: Some(-5.0), max: Some(5.0), ..AxisSegment::default() }];
    let mut rwarn = Vec::new();
    let rr = ResolvedAxis::resolve(&recip_spec, AxisOrientation::Vertical, plot_rect, None, &mut rwarn);
    assert!(rwarn.iter().any(|w| w.code == "invalid_axis_domain"), "expected invalid_axis_domain for mixed-sign reciprocal: {rwarn:?}");
    let seg = &rr.segments[0];
    assert!(seg.domain_min != 0.0 && seg.domain_max != 0.0 && seg.domain_min.signum() == seg.domain_max.signum());

    // 5. Oversized `gap_width_pt` on multi-segment axis capped at 25% in BOTH `scales::ResolvedAxis::resolve` and `compile_graph`.
    let mut gap_spec = AxisSpec::linear("Broken Gap");
    gap_spec.gap_width_pt = 999.0;
    gap_spec.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(10.0), length_share: 1.0, ..AxisSegment::default() },
        AxisSegment { min: Some(50.0), max: Some(100.0), length_share: 1.0, ..AxisSegment::default() },
    ];
    let mut gwarn = Vec::new();
    let gr = ResolvedAxis::resolve(&gap_spec, AxisOrientation::Horizontal, RectPt::new(40.0, 20.0, 200.0, 120.0), None, &mut gwarn);
    let gap_pt = (gr.breaks[0].gap_end_pt - gr.breaks[0].gap_start_pt).abs();
    assert!(gap_pt <= 50.0 + 1e-9, "gap width must be capped at 25% of span (50pt), got {gap_pt}");
    assert!(gr.segments.iter().all(|s| (s.span_end_pt - s.span_start_pt).abs() > 10.0));

    let (gap_doc, mut gap_graph) = xy_doc_with_points(&[(2.0, 1.0), (80.0, 2.0)]);
    gap_graph.spec.x_axis = gap_spec;
    let gap_scene = compile_guarded(gap_doc, gap_graph);
    assert_all_primitives_finite(&gap_scene);
    assert_eq!(gap_scene.plotted_points.len(), 2);
}

#[test]
fn r1_s08_10_negative_reciprocal_error_bar_bounds_stay_in_domain() {
    // Forward negative Reciprocal mapping [-10.0, -1.0]: zero-crossing upper error bound (+1.0 / 0.0) must clamp to -1.0, NOT +1e-12 (~1e14 pt outlier).
    let neg_map = AxisMapping { min: -10.0, max: -1.0, scale: AxisScale::Reciprocal };
    for upper in [0.0, 1.0, 25.0] {
        let mut diag = ScaleDiagnostics::default();
        let mapped = neg_map.map_error_bar(-5.0, -9.0, upper, 0.0, 300.0, &mut diag).expect("valid negative reciprocal center");
        assert!(mapped.upper_clipped, "zero-crossing upper={upper} must report upper_clipped");
        assert!(!mapped.lower_clipped, "in-domain lower=-9.0 should not be clipped");
        assert_eq!(diag.log_error_bars_clamped, 0);
        assert!(diag.boundary_clamped >= 1);
        assert!(
            mapped.center_pt.is_finite()
                && mapped.lower_pt.is_finite()
                && mapped.upper_pt.is_finite()
                && mapped.lower_pt >= 0.0
                && mapped.upper_pt <= 300.0 + 1e-9,
            "negative reciprocal mapped pts must stay inside [0, 300], got {mapped:?}"
        );
        assert!((mapped.upper_pt - 300.0).abs() < 1e-6, "expected clamp to -1.0 boundary at 300pt, got {}", mapped.upper_pt);
    }

    // Reversed negative Reciprocal domain [-1.0, -10.0] also clamps to -1.0 boundary cleanly.
    let rev_neg_map = AxisMapping { min: -1.0, max: -10.0, scale: AxisScale::Reciprocal };
    let mut rev_diag = ScaleDiagnostics::default();
    let rev_mapped = rev_neg_map.map_error_bar(-5.0, -9.0, 2.0, 0.0, 300.0, &mut rev_diag).expect("reversed negative reciprocal");
    assert!(rev_mapped.upper_clipped);
    assert!((rev_mapped.upper_pt - 0.0).abs() < 1e-6, "reversed negative reciprocal must clamp -1.0 to 0pt, got {}", rev_mapped.upper_pt);

    // Positive Reciprocal [1.0, 10.0] crossing into non-positive clamps cleanly to min=1.0, NOT positive_floor=1e-12.
    let pos_map = AxisMapping { min: 1.0, max: 10.0, scale: AxisScale::Reciprocal };
    let mut pos_diag = ScaleDiagnostics::default();
    let pos_mapped = pos_map.map_error_bar(5.0, -2.0, 8.0, 0.0, 300.0, &mut pos_diag).expect("positive reciprocal");
    assert!(pos_mapped.lower_clipped);
    assert!((pos_mapped.lower_pt - 0.0).abs() < 1e-6, "positive reciprocal must clamp to domain bound 1.0 at 0pt, got {}", pos_mapped.lower_pt);

    // Segmented `ResolvedAxis::map_error_bar` on negative Reciprocal [-10.0, -1.0] must keep spans finite and inside plot span.
    let mut ax_spec = AxisSpec::linear("Negative 1/Y");
    ax_spec.segments = vec![AxisSegment { scale: AxisScale::Reciprocal, min: Some(-10.0), max: Some(-1.0), ..AxisSegment::default() }];
    let mut warnings = Vec::new();
    let resolved = ResolvedAxis::resolve(&ax_spec, AxisOrientation::Vertical, RectPt::new(40.0, 20.0, 240.0, 200.0), None, &mut warnings);
    let mut seg_diag = ScaleDiagnostics::default();
    let seg_eb = resolved.map_error_bar(-5.0, -9.0, 3.0, &mut seg_diag).expect("segmented negative reciprocal error bar");
    assert!(seg_eb.upper_clipped && seg_eb.spans.len() == 1);
    let sp = seg_eb.spans[0];
    assert!(sp.start_pt.is_finite() && sp.end_pt.is_finite() && sp.start_pt >= 20.0 && sp.end_pt <= 220.0 && sp.start_pt <= 220.0);

    // End-to-end XY compilation with negative pre-summarized point & zero-crossing SD on negative Reciprocal Y axis.
    let mut doc = ProjectDocument::new("S4B-NegRecip").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::MeanSdN, 1, 2).unwrap();
    xy.set_x_cell(0, Cell::number(1.0)).unwrap();
    xy.data_sets[0].cells[0] = vec![Cell::number(-5.0), Cell::number(7.0), Cell::number(4.0)];
    xy.set_x_cell(1, Cell::number(2.0)).unwrap();
    xy.data_sets[0].cells[1] = vec![Cell::number(-8.0), Cell::number(1.0), Cell::number(4.0)];
    let ds = DataSheet::new("d-nr", "NegRecip", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-nr", &ds).unwrap();
    gs.initialized = true;
    gs.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, direction: ErrorBarDirection::Both, ..ErrorBarSpec::default() });
    gs.spec.y_axis.segments = vec![AxisSegment { scale: AxisScale::Reciprocal, min: Some(-10.0), max: Some(-1.0), ..AxisSegment::default() }];
    let scene = compile_guarded(doc, gs);
    assert_all_primitives_finite(&scene);
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, .. } = prim {
            for cmd in &path.commands {
                if let PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) = cmd {
                    assert!(pt.x.abs() < 5000.0 && pt.y.abs() < 5000.0, "huge outlier coordinate on negative reciprocal error bar: {pt:?}");
                }
            }
        }
    }
}

#[test]
fn axis_tick_directions_labels_and_transparent_paper_fill() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
    for (r, (x, y)) in [(0.0, 0.0), (5.0, 5.0), (10.0, 10.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("xy-t"), "Ticks", TableArchetype::Xy(xy)).expect("ds");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add");

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ticks"), &ds).expect("gs");
    gs.initialized = true;
    gs.spec.paper_fill = None;
    gs.spec.x_axis.show_tick_labels = false;
    gs.spec.x_axis.tick_direction = TickDirection::None;
    gs.spec.y_axis.tick_direction = TickDirection::Inside;

    let s_inside_none = compile_graph(&gs, &doc).expect("compile");
    assert_eq!(s_inside_none.background, None, "transparent paper_fill: None must set scene.background = None");

    // X tick_direction: None & show_tick_labels: false -> zero short vertical tick stubs and zero X numbers below plot_rect_pt.bottom()
    let x_bottom = s_inside_none.plot_rect_pt.bottom();
    let x_ticks = s_inside_none
        .primitives
        .iter()
        .filter(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(_), clip: None, .. } => path_segments(path)
                .into_iter()
                .any(|(a, b)| (a.x - b.x).abs() < 0.1 && (a.y - b.y).abs() <= 8.0 && (a.y.min(b.y) - x_bottom).abs() <= 5.0),
            _ => false,
        })
        .count();
    assert_eq!(x_ticks, 0, "TickDirection::None must suppress X ticks");
    let (plot_x, max_y) = (s_inside_none.plot_rect_pt.x - 1.0, s_inside_none.height_pt - 15.0);
    let x_nums: Vec<String> = s_inside_none
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.anchor_pt.x >= plot_x && t.anchor_pt.y > x_bottom && t.anchor_pt.y < max_y => {
                let s = t.rich.plain_text();
                (s != "X").then_some(s)
            }
            _ => None,
        })
        .collect();
    assert!(x_nums.is_empty(), "show_tick_labels=false must suppress X tick numbers: {x_nums:?}");

    // Y Inside ticks lie strictly to the right of plot_rect_pt.x (x >= plot_rect_pt.x)
    let y_spine_x = s_inside_none.plot_rect_pt.x;
    let y_tick_segs: Vec<(PointPt, PointPt)> = s_inside_none
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(_), clip: None, .. } => Some(path_segments(path)),
            _ => None,
        })
        .flatten()
        .filter(|(a, b)| {
            (a.y - b.y).abs() < 0.1 && (a.x - b.x).abs() > 0.5 && (a.x - b.x).abs() <= 8.0 && a.y >= s_inside_none.plot_rect_pt.y && a.y <= x_bottom
        })
        .collect();
    assert!(!y_tick_segs.is_empty(), "expected Y Inside tick marks");
    assert!(
        y_tick_segs.iter().all(|(a, b)| a.x.min(b.x) >= y_spine_x - 0.5 && a.x.max(b.x) > y_spine_x + 1.0),
        "Y Inside ticks must point rightward into plot frame: {y_tick_segs:?}"
    );

    // TickDirection::Both spans across spine on both sides
    gs.spec.x_axis.tick_direction = TickDirection::Both;
    let s_both = compile_graph(&gs, &doc).expect("compile both");
    let bot = s_both.plot_rect_pt.bottom();
    let x_both_segs: Vec<(PointPt, PointPt)> = s_both
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(_), clip: None, .. } => Some(path_segments(path)),
            _ => None,
        })
        .flatten()
        .filter(|(a, b)| {
            (a.x - b.x).abs() < 0.1
                && (a.y - b.y).abs() > 2.0
                && (a.y - b.y).abs() <= 12.0
                && a.x > s_both.plot_rect_pt.x
                && a.x < s_both.plot_rect_pt.right()
        })
        .collect();
    assert!(!x_both_segs.is_empty());
    assert!(x_both_segs.iter().any(|(a, b)| a.y.min(b.y) < bot - 1.0 && a.y.max(b.y) > bot + 1.0), "Both ticks must cross X spine");
}

pub(crate) fn log10_axis(title: &str) -> AxisSpec {
    let mut axis = AxisSpec::linear(title);
    axis.segments[0].scale = AxisScale::Log10;
    axis
}

pub(crate) fn extract_y_tick_numbers(scene: &ChartScene) -> Vec<f64> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => {
                let s = t.rich.plain_text().replace('\u{2212}', "-");
                if t.anchor_pt.x < scene.plot_rect_pt.x + 2.0
                    && t.anchor_pt.y >= scene.plot_rect_pt.y - 10.0
                    && t.anchor_pt.y <= scene.plot_rect_pt.bottom() + 10.0
                {
                    s.parse::<f64>().ok()
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect()
}

// ============================================================================
// FA-SEC09-03: Sub-picomolar log10 and extreme [-1e308, 1e308] XY scenes
// ============================================================================

#[test]
fn sec09_03_xy_chart_subpicomolar_log_and_extreme_linear_domains() -> TestResult {
    // 1. Sub-picomolar log10 XY chart
    let mut xy_sub = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    for (r, (xv, yv)) in [(1e-14, 2e-14), (1e-13, 3e-13), (1e-12, 5e-12)].into_iter().enumerate() {
        xy_sub.x_cells[r][0] = Cell::number(xv);
        xy_sub.data_sets[0].cells[r][0] = Cell::number(yv);
    }
    let ds_sub = DataSheet::new(SheetId::new("xy-sub"), "SubpM", TableArchetype::Xy(xy_sub))?;
    let mut doc = make_doc("ScalesXY")?;
    doc.add_data_sheet(ds_sub.clone())?;

    let mut gs_sub = GraphSheet::new_uninitialized_for_data(SheetId::new("g-sub"), &ds_sub)?;
    gs_sub.initialized = true;
    gs_sub.spec.kind = GraphKind::Xy;
    gs_sub.spec.x_axis = log10_axis("Conc X (M)");
    gs_sub.spec.y_axis = log10_axis("Conc Y (M)");
    let scene_sub = compile_graph(&gs_sub, &doc)?;
    assert!(
        !scene_sub.warnings.iter().any(|w| w.code == "degenerate_domain_fallback"),
        "sub-picomolar log domain triggered bogus fallback: {:?}",
        scene_sub.warnings
    );
    assert_eq!(scene_sub.plotted_points.len(), 3, "expected 3 rendered markers for sub-picomolar log XY");
    assert!(
        (scene_sub.plotted_points[2].center_pt.x - scene_sub.plotted_points[0].center_pt.x).abs() > 20.0,
        "sub-picomolar markers must span plot width: {:?}",
        scene_sub.plotted_points
    );

    // 2. Extreme [-1e308, 1e308] linear XY chart
    let mut xy_ext = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    for (r, (xv, yv)) in [(-1e308, -1e308), (0.0, 0.0), (1e308, 1e308)].into_iter().enumerate() {
        xy_ext.x_cells[r][0] = Cell::number(xv);
        xy_ext.data_sets[0].cells[r][0] = Cell::number(yv);
    }
    let ds_ext = DataSheet::new(SheetId::new("xy-ext"), "Extreme", TableArchetype::Xy(xy_ext))?;
    doc.add_data_sheet(ds_ext.clone())?;

    let mut gs_ext = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ext"), &ds_ext)?;
    gs_ext.initialized = true;
    gs_ext.spec.kind = GraphKind::Xy;
    let scene_ext = compile_graph(&gs_ext, &doc)?;
    let issues = preflight_check_scene(&scene_ext);
    assert!(issues.is_empty(), "extreme range produced preflight issues: {issues:?}");
    assert_eq!(scene_ext.plotted_points.len(), 3, "expected 3 finite markers on [-1e308, 1e308] XY plot");
    assert!(
        (scene_ext.plotted_points[2].center_pt.x - scene_ext.plotted_points[0].center_pt.x).abs() > 50.0,
        "extreme markers collapsed: {:?}",
        scene_ext.plotted_points
    );
    Ok(())
}

#[test]
fn cb_131_broken_axis_validation_and_gap_point_warnings() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::DocError;

    // 1. Reversed [990, 1110] -> [0, 12] and overlapping [0, 12] -> [10, 20] segments fail validation naming both segments.
    for (seg0, seg1) in [((990.0, 1110.0), (0.0, 12.0)), ((0.0, 12.0), (10.0, 20.0))] {
        let s0 = AxisSegment { min: Some(seg0.0), max: Some(seg0.1), ..AxisSegment::default() };
        let s1 = AxisSegment { min: Some(seg1.0), max: Some(seg1.1), ..AxisSegment::default() };
        let mut ax = AxisSpec::linear("Y");
        ax.segments = vec![s0, s1];
        let err = ax.validate_geometry_and_bounds().expect_err("invalid broken segment order must fail");
        assert!(matches!(err, DocError::InvalidAxisSegmentOrder { first_index: 0, second_index: 1 }), "unexpected err: {err:?}");
        assert!(err.to_string().contains("segment 0") && err.to_string().contains("segment 1"));
    }

    // 2. Valid broken Y axis [0, 12] + [990, 1110] skips Y=500 in the gap WITH an explicit warning and preflight issue.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5)?;
    for (r, (xv, yv)) in [(1.0, 2.0), (2.0, 5.0), (3.0, 500.0), (4.0, 8.0), (5.0, 1050.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(xv);
        xy.data_sets[0].cells[r][0] = Cell::number(yv);
    }
    let ds = DataSheet::new(SheetId::new("xy-brk"), "Broken Gap", TableArchetype::Xy(xy))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-brk"), &ds)?;
    let seg0 = AxisSegment { min: Some(0.0), max: Some(12.0), ..AxisSegment::default() };
    let seg1 = AxisSegment { min: Some(990.0), max: Some(1110.0), ..AxisSegment::default() };
    gs.spec.y_axis.segments = vec![seg0, seg1];
    gs.spec.validate()?;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(gs.clone())?;
    let scene = compile_graph(&gs, &doc)?;
    assert_eq!(scene.plotted_points.len(), 4, "gap point Y=500 must be omitted");
    assert!(scene.warnings.iter().any(|w| w.code == "axis_break_gap_skipped"), "expected axis_break_gap_skipped: {:?}", scene.warnings);
    let preflight = preflight_check_scene(&scene);
    assert!(preflight.iter().any(|i| i.code == "axis_break_gap_skipped"), "expected preflight issue: {preflight:?}");
    Ok(())
}

#[test]
fn cb_083_axis_ticks_use_uniform_decimals_and_single_notation() {
    use curvebook_chart::scales::format_tick_series_rich;

    let policy = LocaleNumberPolicy::publication();

    // 1. Linear [0, 0.5, 1, 1.5, 2] -> uniform 1 decimal place on every label.
    let small_step: Vec<String> = format_tick_series_rich(&[0.0, 0.5, 1.0, 1.5, 2.0], AxisScale::Linear, TickLabelFormat::Decimal, &policy)
        .into_iter()
        .map(|r| r.plain_text())
        .collect();
    assert_eq!(small_step, vec!["0.0", "0.5", "1.0", "1.5", "2.0"]);

    // 2. Linear [0..2_000_000] step 500_000 -> single ScientificE notation with uniform 1 mantissa decimal.
    let big_step: Vec<String> =
        format_tick_series_rich(&[0.0, 500_000.0, 1_000_000.0, 1_500_000.0, 2_000_000.0], AxisScale::Linear, TickLabelFormat::Decimal, &policy)
            .into_iter()
            .map(|r| r.plain_text())
            .collect();
    assert_eq!(big_step, vec!["0", "5.0e5", "1.0e6", "1.5e6", "2.0e6"]);
    assert!(big_step.iter().skip(1).all(|s| s.contains('e')), "must not mix decimal and e-notation: {big_step:?}");

    // 3. Linear [0..0.00015] step 0.00005 -> single ScientificE notation with uniform 1 mantissa decimal.
    let tiny_step: Vec<String> = format_tick_series_rich(&[0.0, 0.00005, 0.00010, 0.00015], AxisScale::Linear, TickLabelFormat::Decimal, &policy)
        .into_iter()
        .map(|r| r.plain_text())
        .collect();
    assert_eq!(tiny_step, vec!["0", "5.0e\u{2212}5", "1.0e\u{2212}4", "1.5e\u{2212}4"]);
    assert!(tiny_step.iter().skip(1).all(|s| s.contains('e')), "must not mix e-notation and decimal: {tiny_step:?}");

    // 4. Log10 [1e-9..1e-3] -> every tick uses PowerOfTenSuperscript (`10^-3`, NOT `0.001`).
    let log_ticks = format_tick_series_rich(&[1e-9, 1e-8, 1e-7, 1e-6, 1e-5, 1e-4, 1e-3], AxisScale::Log10, TickLabelFormat::Decimal, &policy);
    assert!(log_ticks.iter().all(|r| r.spans.len() == 2 && r.spans[0].text == "10"), "expected uniform 10^k powers: {log_ticks:?}");
    let log_texts: Vec<String> = log_ticks.into_iter().map(|r| r.plain_text()).collect();
    assert!(!log_texts.iter().any(|s| s == "0.001"), "1e-3 must stay power-of-ten on 1e-9..1e-3 axis: {log_texts:?}");
}

#[test]
fn cb_124_ln_and_reciprocal_axes_are_compact_and_non_overlapping() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_text::measure_text_pt;

    let x_pts = [0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, x_pts.len())?;
    for (r, &xv) in x_pts.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(xv);
        xy.data_sets[0].cells[r][0] = Cell::number((r as f64) + 1.0);
    }
    let ds = DataSheet::new(SheetId::new("xy-cb124"), "Kinetics", TableArchetype::Xy(xy))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    type LabelBoxes = Result<Vec<(String, f64, f64)>, Box<dyn std::error::Error>>;
    let x_label_boxes = |scale: AxisScale| -> LabelBoxes {
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cb124"), &ds)?;
        gs.spec.x_axis.segments[0].scale = scale;
        let sc = compile_graph(&gs, &doc)?;
        let y_tick = sc.plot_rect_pt.bottom() + 13.0;
        let mut boxes = Vec::new();
        for prim in &sc.primitives {
            if let curvebook_chart::ScenePrimitive::Text(t) = prim
                && (t.anchor_pt.y - y_tick).abs() < 0.5
            {
                let w = measure_text_pt(&t.rich, t.font_size_pt).width_pt;
                let (x0, x1) = match t.anchor {
                    curvebook_chart::TextAnchor::Middle => (t.anchor_pt.x - 0.5 * w, t.anchor_pt.x + 0.5 * w),
                    curvebook_chart::TextAnchor::Start => (t.anchor_pt.x, t.anchor_pt.x + w),
                    curvebook_chart::TextAnchor::End => (t.anchor_pt.x - w, t.anchor_pt.x),
                };
                boxes.push((t.rich.plain_text(), x0, x1));
            }
        }
        boxes.sort_by(|a, b| a.1.total_cmp(&b.1));
        Ok(boxes)
    };

    // 1. Natural log: compact `e`-power labels (<= 4 chars, no 10-digit 2.718281828) and zero overlap.
    let ln_boxes = x_label_boxes(AxisScale::Ln)?;
    assert!(ln_boxes.len() >= 3, "expected >=3 Ln ticks: {ln_boxes:?}");
    for (lbl, _, _) in &ln_boxes {
        assert!(lbl.len() <= 4 && !lbl.contains("2.718"), "Ln tick too long/unreadable: '{lbl}'");
    }
    for win in ln_boxes.windows(2) {
        assert!(win[0].2 + 1.0 <= win[1].1, "overlapping Ln ticks: {:?} vs {:?}", win[0], win[1]);
    }

    // 2. Reciprocal: 1-2-5 data ticks span into high-x range, <= 4 significant digits each, zero overlap.
    let rec_boxes = x_label_boxes(AxisScale::Reciprocal)?;
    assert!(rec_boxes.len() >= 4, "expected >=4 Reciprocal ticks: {rec_boxes:?}");
    let vals: Vec<f64> = rec_boxes.iter().filter_map(|(s, _, _)| s.parse::<f64>().ok()).collect();
    assert!(vals.iter().any(|&v| v <= 1.0) && vals.iter().any(|&v| v >= 20.0), "Reciprocal ticks must span data up to >=20: {rec_boxes:?}");
    for (lbl, _, _) in &rec_boxes {
        let sig_digits = lbl.chars().filter(|c| c.is_ascii_digit()).count();
        assert!(sig_digits <= 4 && !lbl.contains("0.666"), "Reciprocal tick exceeds 4 sig digits: '{lbl}'");
    }
    for win in rec_boxes.windows(2) {
        assert!(win[0].2 + 1.0 <= win[1].1, "overlapping Reciprocal ticks: {:?} vs {:?}", win[0], win[1]);
    }
    Ok(())
}

fn decimal_place_count(label: &str) -> usize {
    let clean = label.replace('\u{2212}', "-");
    match clean.split_once('.') {
        Some((_, frac)) => frac.chars().filter(char::is_ascii_digit).count(),
        None => 0,
    }
}

fn text_primitive_box(t: &curvebook_chart::PositionedText) -> Option<RectPt> {
    let lines = curvebook_text::metrics::split_rich_text_lines(&t.rich);
    let line_step = t.font_size_pt * 1.20;
    let rad = t.rotation_deg.to_radians();
    let (sin_a, cos_a) = rad.sin_cos();
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (line_idx, line) in lines.iter().enumerate() {
        if line.plain_text().trim().is_empty() {
            continue;
        }
        let m = curvebook_text::measure_text_pt(line, t.font_size_pt);
        let anchor_dx = match t.anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => -0.5 * m.width_pt,
            TextAnchor::End => -m.width_pt,
        };
        let baseline_y = (line_idx as f64) * line_step;
        for lx in [anchor_dx, anchor_dx + m.width_pt] {
            for ly in [baseline_y - m.ascent_pt, baseline_y + m.descent_pt] {
                let wx = t.anchor_pt.x + lx * cos_a - ly * sin_a;
                let wy = t.anchor_pt.y + lx * sin_a + ly * cos_a;
                min_x = min_x.min(wx);
                max_x = max_x.max(wx);
                min_y = min_y.min(wy);
                max_y = max_y.max(wy);
            }
        }
    }
    (min_x.is_finite() && min_y.is_finite()).then(|| RectPt::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

#[test]
fn reciprocal_and_broken_axes_produce_round_ticks_with_equal_segment_decimals() -> TestResult {
    let policy = LocaleNumberPolicy::publication();
    let plot = RectPt::new(60.0, 20.0, 260.0, 200.0);

    // 1. Reciprocal [0.1, 1.0]: round data-space values including 0.1, 0.2, 0.25, 0.5, 1.0, equal decimals.
    let mut rec_spec = AxisSpec::linear("1 / Conc");
    rec_spec.segments[0] = AxisSegment { min: Some(0.1), max: Some(1.0), scale: AxisScale::Reciprocal, ..AxisSegment::default() };
    let mut w = Vec::new();
    let rec_ax = ResolvedAxis::resolve(&rec_spec, AxisOrientation::Vertical, plot, None, &mut w);
    let rec_ticks = compute_axis_ticks(
        &rec_ax,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: false, categorical_ticks: None },
    );
    let rec_majors: Vec<_> = rec_ticks.iter().filter(|t| t.kind == TickKind::Major).collect();
    assert!(rec_majors.len() >= 4, "expected >=4 round reciprocal ticks: {rec_majors:?}");
    for expected in [0.1, 0.2, 0.25, 0.5, 1.0] {
        assert!(rec_majors.iter().any(|t| (t.value - expected).abs() < 1e-12), "expected round data-space tick {expected} in {rec_majors:?}");
    }
    let rec_labels: Vec<String> = rec_majors.iter().filter_map(|t| t.label.as_ref().map(|r| r.plain_text())).collect();
    let rec_dp = decimal_place_count(&rec_labels[0]);
    assert_eq!(rec_dp, 2, "0.25 vs 0.2 requires 2 decimals and no more: {rec_labels:?}");
    assert!(rec_labels.iter().all(|l| decimal_place_count(l) == rec_dp), "equal decimals required: {rec_labels:?}");
    assert!(rec_labels.iter().all(|l| !l.starts_with('.')), "must never omit leading 0: {rec_labels:?}");

    // 2. Reciprocal [0.06, 0.5]: no 10-digit inverses like 0.3333333333 or 0.2857142857.
    let mut rec_bug_spec = AxisSpec::linear("1 / Rate");
    rec_bug_spec.segments[0] = AxisSegment { min: Some(0.06), max: Some(0.5), scale: AxisScale::Reciprocal, ..AxisSegment::default() };
    let rec_bug_ax = ResolvedAxis::resolve(&rec_bug_spec, AxisOrientation::Vertical, plot, None, &mut w);
    let rec_bug_ticks = compute_axis_ticks(
        &rec_bug_ax,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: false, categorical_ticks: None },
    );
    let rec_bug_labels: Vec<String> =
        rec_bug_ticks.iter().filter(|t| t.kind == TickKind::Major).filter_map(|t| t.label.as_ref().map(|r| r.plain_text())).collect();
    let bug_dp = decimal_place_count(&rec_bug_labels[0]);
    assert!(bug_dp <= 2, "expected <=2 decimals on [0.06, 0.5], got {rec_bug_labels:?}");
    assert!(rec_bug_labels.iter().all(|l| decimal_place_count(l) == bug_dp), "unequal decimals: {rec_bug_labels:?}");

    // 3. Broken reciprocal axis spanning negative & positive segments: true minus sign + equal per-segment decimals.
    let mut brk_rec_spec = AxisSpec::linear("Broken Recip");
    brk_rec_spec.segments = vec![
        AxisSegment { min: Some(-1.0), max: Some(-0.1), scale: AxisScale::Reciprocal, ..AxisSegment::default() },
        AxisSegment { min: Some(0.2), max: Some(1.0), scale: AxisScale::Reciprocal, ..AxisSegment::default() },
    ];
    let brk_rec_ax = ResolvedAxis::resolve(&brk_rec_spec, AxisOrientation::Vertical, plot, None, &mut w);
    let brk_rec_ticks = compute_axis_ticks(
        &brk_rec_ax,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: false, categorical_ticks: None },
    );
    for seg_idx in [0_usize, 1] {
        let seg_labels: Vec<String> = brk_rec_ticks
            .iter()
            .filter(|t| t.kind == TickKind::Major && t.segment_index == seg_idx)
            .filter_map(|t| t.label.as_ref().map(|r| r.plain_text()))
            .collect();
        assert!(seg_labels.len() >= 3, "segment {seg_idx} missing ticks: {seg_labels:?}");
        let dp = decimal_place_count(&seg_labels[0]);
        assert!(dp <= 2, "segment {seg_idx} has excess decimals: {seg_labels:?}");
        assert!(seg_labels.iter().all(|l| decimal_place_count(l) == dp), "segment {seg_idx} decimals differ: {seg_labels:?}");
        if seg_idx == 0 {
            assert!(seg_labels.iter().all(|l| l.starts_with('\u{2212}')), "negative ticks must keep V10.4 minus: {seg_labels:?}");
        }
    }

    // 4. Broken linear axis with different steps on each side of the break: 0.05 (2 dp) vs 0.2 (1 dp).
    let mut brk_lin_spec = AxisSpec::linear("Broken Linear");
    brk_lin_spec.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(0.2), scale: AxisScale::Linear, major_tick_interval: Some(0.05), ..AxisSegment::default() },
        AxisSegment { min: Some(1.0), max: Some(2.0), scale: AxisScale::Linear, major_tick_interval: Some(0.2), ..AxisSegment::default() },
    ];
    let brk_lin_ax = ResolvedAxis::resolve(&brk_lin_spec, AxisOrientation::Vertical, plot, None, &mut w);
    let brk_lin_ticks = compute_axis_ticks(
        &brk_lin_ax,
        TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: false, categorical_ticks: None },
    );
    let seg0_lbls: Vec<String> = brk_lin_ticks
        .iter()
        .filter(|t| t.kind == TickKind::Major && t.segment_index == 0)
        .filter_map(|t| t.label.as_ref().map(|r| r.plain_text()))
        .collect();
    let seg1_lbls: Vec<String> = brk_lin_ticks
        .iter()
        .filter(|t| t.kind == TickKind::Major && t.segment_index == 1)
        .filter_map(|t| t.label.as_ref().map(|r| r.plain_text()))
        .collect();
    assert_eq!(seg0_lbls, vec!["0.00", "0.05", "0.10", "0.15", "0.20"]);
    assert_eq!(seg1_lbls, vec!["1.0", "1.2", "1.4", "1.6", "1.8", "2.0"]);
    Ok(())
}

#[test]
fn xy_tick_label_boxes_never_cross_page_edges_or_y_title_box() -> TestResult {
    type LayoutFitCase<'a> = (&'a str, Vec<AxisSegment>, &'a str, FramePreset, f64, &'a [(f64, f64)]);
    let cases: [LayoutFitCase<'_>; 5] = [
        (
            "recip-bug-domain",
            vec![AxisSegment { min: Some(0.06), max: Some(0.5), scale: AxisScale::Reciprocal, ..AxisSegment::default() }],
            "1 / Rate (s)",
            FramePreset::OpenL,
            0.0,
            &[(1.0, 0.08), (2.0, 0.25), (3.0, 0.45)],
        ),
        (
            "tiny-step-decimals",
            vec![AxisSegment {
                min: Some(0.0),
                max: Some(0.0002),
                scale: AxisScale::Linear,
                major_tick_interval: Some(0.00005),
                ..AxisSegment::default()
            }],
            "Concentration (M)",
            FramePreset::OpenL,
            0.0,
            &[(1.0, 0.00005), (2.0, 0.00015)],
        ),
        (
            "multiline-title-tufte",
            vec![AxisSegment { min: Some(-12_500.0), max: Some(12_500.0), scale: AxisScale::Linear, ..AxisSegment::default() }],
            "Measured Signal\n(arbitrary units)",
            FramePreset::OffsetRangeTufte,
            0.0,
            &[(1.0, -10_000.0), (2.0, 10_000.0)],
        ),
        (
            "rotated-y-ticks",
            vec![AxisSegment {
                min: Some(0.0),
                max: Some(0.25),
                scale: AxisScale::Linear,
                major_tick_interval: Some(0.05),
                ..AxisSegment::default()
            }],
            "Signal",
            FramePreset::PlainBoxed,
            45.0,
            &[(1.0, 0.05), (2.0, 0.20)],
        ),
        (
            "broken-recip-y",
            vec![
                AxisSegment { min: Some(0.05), max: Some(0.2), scale: AxisScale::Reciprocal, ..AxisSegment::default() },
                AxisSegment { min: Some(1.0), max: Some(10.0), scale: AxisScale::Reciprocal, ..AxisSegment::default() },
            ],
            "Reciprocal Y",
            FramePreset::OpenL,
            0.0,
            &[(1.0, 0.1), (2.0, 5.0)],
        ),
    ];

    for (name, y_segs, y_title, preset, y_angle, pts) in cases {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, pts.len())?;
        for (r, &(x, y)) in pts.iter().enumerate() {
            xy.set_x_cell(r, Cell::number(x))?;
            xy.data_sets[0].cells[r][0] = Cell::number(y);
        }
        let ds = DataSheet::new(SheetId::new(format!("ds-{name}")), name, TableArchetype::Xy(xy))?;
        let mut doc = make_doc("PageFit")?;
        doc.add_data_sheet(ds.clone())?;
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{name}")), &ds)?;
        gs.initialized = true;
        gs.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
        gs.spec.frame_preset = preset;
        gs.spec.y_axis.title = String::from(y_title);
        gs.spec.y_axis.segments = y_segs;
        gs.spec.y_axis.tick_angle_deg = y_angle;

        let scene = compile_graph(&gs, &doc)?;
        assert!(preflight_check_scene(&scene).is_empty(), "{name}: preflight issues: {:?}", preflight_check_scene(&scene));

        let mut y_title_box: Option<RectPt> = None;
        let mut y_tick_boxes = Vec::new();
        for prim in &scene.primitives {
            if let ScenePrimitive::Text(t) = prim
                && let Some(bx) = text_primitive_box(t)
            {
                assert!(
                    bx.x >= 0.0 && bx.y >= 0.0 && bx.right() <= scene.width_pt && bx.bottom() <= scene.height_pt,
                    "{name}: label {:?} box {bx:?} crossed page {}x{}",
                    t.rich.plain_text(),
                    scene.width_pt,
                    scene.height_pt
                );
                if t.rich.plain_text() == y_title && (t.rotation_deg - (-90.0)).abs() < 1e-6 {
                    y_title_box = Some(bx);
                } else if t.anchor_pt.x < scene.plot_rect_pt.x
                    && t.anchor_pt.y >= scene.plot_rect_pt.y - 8.0
                    && t.anchor_pt.y <= scene.plot_rect_pt.bottom() + 8.0
                {
                    y_tick_boxes.push((t.rich.plain_text(), bx));
                }
            }
        }
        let title_bx = y_title_box.ok_or_else(|| format!("{name}: missing y-title box"))?;
        assert!(!y_tick_boxes.is_empty(), "{name}: expected y tick labels");
        for (lbl, tick_bx) in y_tick_boxes {
            assert!(tick_bx.x >= title_bx.right() + 1.0, "{name}: Y tick '{lbl}' {tick_bx:?} overlapped or crossed Y title {title_bx:?}");
        }
    }
    Ok(())
}

#[test]
fn additional_xy_y_tick_fits_when_ordinary_labels_are_hidden() -> TestResult {
    let (doc, mut graph) = build_xy_single_graph(&[(0.0, 0.0), (1.0, 1.0)], AxisScale::Linear, AxisScale::Linear);
    let label = "Long response threshold label";
    graph.spec.y_axis.show_tick_labels = false;
    graph.spec.y_axis.additional_ticks.push(curvebook_doc::AdditionalTick { value: 0.5, label: Some(label.to_owned()), draw_gridline: false });
    let scene = compile_graph(&graph, &doc)?;
    let bounds = scene
        .primitives
        .iter()
        .find_map(|primitive| match primitive {
            ScenePrimitive::Text(text) if text.rich.plain_text() == label => text_primitive_box(text),
            _ => None,
        })
        .ok_or("missing additional label")?;
    assert!(bounds.x >= 0.0 && bounds.right() < scene.plot_rect_pt.x, "additional label crossed the page: {bounds:?}");
    Ok(())
}

#[test]
fn sub_decade_log10_fallback_keeps_configured_minor_ticks() {
    let seg = curvebook_chart::scales::ResolvedSegment {
        segment_index: 0,
        domain_min: 2.2,
        domain_max: 8.7,
        scale: AxisScale::Log10,
        length_fraction: 1.0,
        span_start_pt: 0.0,
        span_end_pt: 220.0,
        major_tick_interval: None,
        minor_ticks_per_interval: 3,
        auto_log_minor_ticks: true,
        zero_dose_anchor: false,
        legacy_v1_axis_mode: false,
    };
    let policy = LocaleNumberPolicy::default();
    let cfg = TickComputeConfig { tick_format: TickLabelFormat::Decimal, policy: &policy, auto_log_minor_ticks: true, categorical_ticks: None };
    let ticks = curvebook_chart::scales::compute_segment_ticks(&seg, cfg);
    let minors: Vec<_> = ticks.iter().filter(|tick| tick.kind == TickKind::Minor).map(|tick| tick.value).collect();
    assert_eq!(minors, vec![3.25, 5.5, 7.75]);
}

#[test]
fn dose_response_scene_plot_rect_and_paths_match_pre_r29_2_baseline() -> TestResult {
    let mut doc = ProjectDocument::new("DoseGolden")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8)?;
    let pts: [(f64, f64); 8] = [(-9.0, 0.10), (-8.0, 0.14), (-7.0, 0.28), (-6.0, 0.58), (-5.0, 0.86), (-4.0, 0.95), (-3.0, 0.99), (-2.0, 1.00)];
    for (r, (x, y)) in pts.into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x))?;
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new("xy-dr", "Dose Response", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(ds.clone())?;

    let mut gs = GraphSheet::new_uninitialized_for_data("g-dr", &ds)?;
    gs.initialized = true;
    gs.spec.title = String::from("Dose-Response");
    gs.spec.x_axis.title = String::from("log[Agonist] (M)");
    gs.spec.y_axis.title = String::from("Normalized Response");
    gs.spec.y_axis.segments[0].min = Some(0.0);
    gs.spec.y_axis.segments[0].max = Some(1.0);
    gs.spec.y_axis.segments[0].major_tick_interval = Some(0.25);

    let scene = compile_graph(&gs, &doc)?;
    assert!((scene.plot_rect_pt.x - 56.0).abs() < 1e-9);
    assert!((scene.plot_rect_pt.y - 32.0).abs() < 1e-9);
    assert!((scene.plot_rect_pt.bottom() - (scene.height_pt - 44.0)).abs() < 1e-9);
    let y_labels: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.anchor_pt.x < scene.plot_rect_pt.x && t.rotation_deg.abs() < 1.0 => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert_eq!(y_labels, vec!["0.00", "0.25", "0.50", "0.75", "1.00"]);
    Ok(())
}

#[test]
fn cb_739_format_tick_rich_parses_log10_power_of_ten_markup() {
    use curvebook_chart::scales::format_tick_rich;
    use curvebook_doc::TickLabelFormat;
    use curvebook_text::{LocaleNumberPolicy, SpanScript};

    let policy = LocaleNumberPolicy::default();
    for fmt in [TickLabelFormat::Decimal, TickLabelFormat::Antilog] {
        let rich = format_tick_rich(1e6, AxisScale::Log10, fmt, &policy);
        let plain = rich.plain_text();
        assert!(!plain.contains("^{"), "format_tick_rich({fmt:?}) must parse 10^{{6}} markup, got {plain:?}");
        assert!(
            rich.spans.iter().any(|s| s.script == SpanScript::Superscript && s.text == "6"),
            "format_tick_rich({fmt:?}) must emit superscript '6' span, got {:?}",
            rich.spans
        );
    }
}

#[test]
fn cb_743_broken_log_axis_map_error_bar_extends_into_lower_segment() {
    use curvebook_chart::scales::{AxisOrientation, ResolvedAxis, ScaleDiagnostics};

    let mut axis_spec = AxisSpec::linear("Y");
    axis_spec.segments = vec![
        AxisSegment { scale: AxisScale::Log10, min: Some(1.0), max: Some(10.0), length_share: 0.45, ..AxisSegment::default() },
        AxisSegment { scale: AxisScale::Log10, min: Some(100.0), max: Some(1000.0), length_share: 0.45, ..AxisSegment::default() },
    ];
    let mut warnings = Vec::new();
    let resolved =
        ResolvedAxis::resolve(&axis_spec, AxisOrientation::Vertical, RectPt::new(0.0, 0.0, 200.0, 200.0), Some((1.0, 1000.0)), &mut warnings);
    let mut diag = ScaleDiagnostics::default();
    let eb = resolved.map_error_bar(150.0, -5.0, 200.0, &mut diag).expect("error bar should resolve");
    assert!(eb.lower_clipped, "negative lower bound on all-log axis must be marked clipped");
    assert_eq!(eb.spans.len(), 2, "error bar must span both lower [1, 10] and upper [100, 200] segments: {:?}", eb.spans);
    assert_eq!(eb.spans.first().map(|s| s.segment_index), Some(0));
    assert_eq!(eb.spans.get(1).map(|s| s.segment_index), Some(1));
}

fn polygon_shoelace_area(path: &Path2D) -> f64 {
    let mut pts = Vec::new();
    for cmd in &path.commands {
        match cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => pts.push(*p),
            _ => {}
        }
    }
    if pts.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += a.x * b.y - b.x * a.y;
    }
    0.5 * sum.abs()
}

#[test]
fn equal_area_markers_match_circle_area_and_multivariate_omits_star() -> TestResult {
    use curvebook_chart::{MarkerSizingMode, build_marker_path, build_marker_path_with_mode};
    use curvebook_doc::{
        ColorChannelMapping, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode, SizeChannelMapping, VariableRole,
    };

    let r = 5.0_f64;
    let target_area = std::f64::consts::PI * r * r;
    let center = PointPt::new(20.0, 20.0);

    for shape in
        [MarkerShape::Square, MarkerShape::TriangleUp, MarkerShape::TriangleDown, MarkerShape::Diamond, MarkerShape::Hexagon, MarkerShape::Star]
    {
        let path = build_marker_path(center, r, shape);
        let area = polygon_shoelace_area(&path);
        let rel_err = (area - target_area).abs() / target_area;
        assert!(rel_err < 1e-6, "{shape:?}: equal-area mismatch (area={area:.6}, target={target_area:.6}, rel_err={rel_err:.2e})");

        let legacy_path = build_marker_path_with_mode(center, r, shape, MarkerSizingMode::LegacyInscribed);
        let legacy_area = polygon_shoelace_area(&legacy_path);
        assert!((legacy_area - target_area).abs() / target_area > 0.05, "{shape:?}: legacy mode should stay inscribed");
    }

    // Multivariate categorical scatter with 8 groups must not emit a 10-vertex Star polygon (FD20 / F2.5).
    let mut mv = MultipleVariablesTable::new(3, 8)?;
    mv.variables[0].title = String::from("X");
    mv.variables[1].title = String::from("Y");
    mv.variables[2].title = String::from("Group");
    mv.variables[2].role = VariableRole::Categorical;
    for i in 0..8 {
        mv.variables[0].cells[i] = Cell::number((i + 1) as f64);
        mv.variables[1].cells[i] = Cell::number(((i + 1) * 2) as f64);
        mv.variables[2].cells[i] = Cell::text(format!("G{}", i + 1));
    }
    let mut doc = ProjectDocument::new("MvNoStar")?;
    let ds = DataSheet::new("mv-ns", "MV", TableArchetype::MultipleVariables(mv))?;
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data("g-mv-ns", &ds)?;
    gs.initialized = true;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Categorical { column: 2, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Constant { radius_pt: 4.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let scene = compile_graph(&gs, &doc)?;
    let has_star_poly = scene.primitives.iter().any(|p| match p {
        ScenePrimitive::Path { path, fill: Some(_), .. } => {
            path.commands.iter().filter(|c| matches!(c, PathCmd::MoveTo(_) | PathCmd::LineTo(_))).count() == 10
        }
        _ => false,
    });
    assert!(!has_star_poly, "GROUP_SHAPES must not include MarkerShape::Star");
    Ok(())
}

#[test]
fn shared_arrow_routine_scales_head_with_stem_width_and_stops_stem_at_base() -> TestResult {
    use curvebook_chart::scales::draw_arrow;
    use curvebook_doc::FigureStyle;

    // Direct draw_arrow geometry check: head is 5.5 x 4.5 stem widths, min 3 pt, max 60% length,
    // stem uses LineCap::Butt and stops at head base (zero ink past tip).
    for (stem_w, len, exp_head_len) in [(1.0_f64, 100.0_f64, 5.5_f64), (2.0, 100.0, 11.0), (0.4, 100.0, 3.0), (2.0, 10.0, 6.0)] {
        let mut prims = Vec::new();
        draw_arrow(&mut prims, PointPt::new(10.0, 50.0), PointPt::new(10.0 + len, 50.0), Rgba8::BLACK, stem_w, LineDashStyle::Solid, None);
        assert_eq!(prims.len(), 2, "expected stem + head for stem_w={stem_w}, len={len}");
        let ScenePrimitive::Path { path: stem_path, stroke: Some(stem_stroke), .. } = &prims[0] else {
            panic!("first primitive must be stroked stem");
        };
        assert_eq!(stem_stroke.cap, curvebook_chart::LineCap::Butt);
        assert!((stem_stroke.width_pt - stem_w).abs() < 1e-9);
        let [PathCmd::MoveTo(s0), PathCmd::LineTo(s1)] = stem_path.commands.as_slice() else {
            panic!("stem must be a single line segment");
        };
        assert!((s0.x - 10.0).abs() < 1e-9);
        let expected_base_x = 10.0 + len - exp_head_len;
        assert!((s1.x - expected_base_x).abs() < 1e-9, "stem must stop at head base {expected_base_x}, got {}", s1.x);

        let ScenePrimitive::Path { path: head_path, fill: Some(_), stroke: None, .. } = &prims[1] else {
            panic!("second primitive must be filled triangle head");
        };
        let [PathCmd::MoveTo(tip), PathCmd::LineTo(w1), PathCmd::LineTo(w2), PathCmd::Close] = head_path.commands.as_slice() else {
            panic!("head must be closed triangle");
        };
        assert!((tip.x - (10.0 + len)).abs() < 1e-9);
        assert!(((w1.y - w2.y).abs() - 4.5 * stem_w).abs() < 1e-9, "head width must be 4.5 * stem_w");
    }

    // GraphAnnotation::LineOrArrow respects optional width_pt and LegacyV1 fallback (1.25 pt).
    let mut doc = ProjectDocument::new("ArrowAnn")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2)?;
    xy.set_x_cell(0, Cell::number(1.0))?;
    xy.set_x_cell(1, Cell::number(2.0))?;
    xy.data_sets[0].cells[0][0] = Cell::number(1.0);
    xy.data_sets[0].cells[1][0] = Cell::number(2.0);
    let ds = DataSheet::new("xy-arr", "XY", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(ds.clone())?;

    let mut gs_unified = GraphSheet::new_uninitialized_for_data("g-arr-u", &ds)?;
    gs_unified.initialized = true;
    gs_unified.spec.annotations.push(GraphAnnotation::LineOrArrow {
        start_pt: (20.0, 20.0),
        end_pt: (120.0, 20.0),
        arrowhead: true,
        dash: LineDashStyle::Solid,
        color: Rgba8::rgb(200, 10, 10),
        width_pt: Some(2.0),
    });
    let sc_u = compile_graph(&gs_unified, &doc)?;
    let has_2pt_butt = sc_u.primitives.iter().any(|p| match p {
        ScenePrimitive::Path { stroke: Some(s), .. } => {
            s.color == Rgba8::rgb(200, 10, 10) && (s.width_pt - 2.0).abs() < 1e-9 && s.cap == curvebook_chart::LineCap::Butt
        }
        _ => false,
    });
    assert!(has_2pt_butt, "UnifiedV1 arrow annotation with width_pt=2.0 must emit 2.0 pt Butt-capped stem");

    let mut gs_legacy = GraphSheet::new_uninitialized_for_data("g-arr-l", &ds)?;
    gs_legacy.initialized = true;
    gs_legacy.spec.figure_style = FigureStyle::legacy_v1();
    gs_legacy.spec.annotations.push(GraphAnnotation::LineOrArrow {
        start_pt: (20.0, 20.0),
        end_pt: (120.0, 20.0),
        arrowhead: true,
        dash: LineDashStyle::Solid,
        color: Rgba8::rgb(10, 200, 10),
        width_pt: None,
    });
    let sc_l = compile_graph(&gs_legacy, &doc)?;
    let has_legacy_125 = sc_l.primitives.iter().any(|p| match p {
        ScenePrimitive::Path { stroke: Some(s), .. } => s.color == Rgba8::rgb(10, 200, 10) && (s.width_pt - 1.25).abs() < 1e-9,
        _ => false,
    });
    assert!(has_legacy_125, "LegacyV1 arrow annotation with width_pt=None must preserve 1.25 pt width");
    Ok(())
}

#[test]
fn shared_position_adjustments_and_multivariate_repelled_labels_prevent_overlap() -> TestResult {
    use curvebook_chart::scales::position::{deterministic_beeswarm_offsets, dodge_cluster_slots, stack_intervals};
    use curvebook_doc::{
        ColorChannelMapping, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode, SizeChannelMapping, VariableRole,
    };

    // 1. Dodge enforces F2.9 inter-cluster gap >= 2x intra-cluster gap even under tight ratios.
    let slots = dodge_cluster_slots(1.0, 1.0, 3, 0.95, 0.70);
    assert_eq!(slots.len(), 3);
    let intra_gap = (slots[1].center - slots[0].center) - slots[0].width;
    let cluster_span = (slots[2].center + 0.5 * slots[2].width) - (slots[0].center - 0.5 * slots[0].width);
    let inter_gap = 1.0 - cluster_span;
    assert!(inter_gap >= 2.0 * intra_gap - 1e-9, "F2.9 violated: inter_gap={inter_gap:.4} < 2 * intra_gap={:.4}", 2.0 * intra_gap);

    // 2. Stack accumulates positive and negative intervals separately.
    assert_eq!(stack_intervals(&[2.0, 3.0, -1.5, -2.5]), vec![(0.0, 2.0), (2.0, 5.0), (0.0, -1.5), (-1.5, -4.0)]);

    // 3. Beeswarm is deterministic and stays within +-max_half_w.
    let ys = [50.0, 50.0, 50.5, 51.0, 50.2, 80.0];
    let b1 = deterministic_beeswarm_offsets(&ys, 12.0, 2.5);
    let b2 = deterministic_beeswarm_offsets(&ys, 12.0, 2.5);
    assert_eq!(b1, b2);
    assert!(b1.iter().all(|&dx| dx.abs() <= 12.0 + 1e-6));

    // 4. Multivariate scatter/bubble point labels repel without overlapping (F3.7 / FD9).
    let mut mv = MultipleVariablesTable::new(3, 4)?;
    mv.variables[0].title = String::from("X");
    mv.variables[1].title = String::from("Y");
    mv.variables[2].title = String::from("Label");
    mv.variables[2].role = VariableRole::Label;
    let coords = [(5.0, 5.0, "Alpha"), (5.05, 5.02, "Beta"), (5.02, 4.98, "Gamma"), (5.08, 5.04, "Delta")];
    for (i, (x, y, lbl)) in coords.into_iter().enumerate() {
        mv.variables[0].cells[i] = Cell::number(x);
        mv.variables[1].cells[i] = Cell::number(y);
        mv.variables[2].cells[i] = Cell::text(lbl);
    }
    let mut doc = ProjectDocument::new("MvRepel")?;
    let ds = DataSheet::new("mv-repel", "MV", TableArchetype::MultipleVariables(mv))?;
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data("g-mv-repel", &ds)?;
    gs.initialized = true;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Constant(Rgba8::rgb(0, 114, 178)),
        size: SizeChannelMapping::Constant { radius_pt: 4.0 },
        label_column: Some(2),
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let scene = compile_graph(&gs, &doc)?;
    let names = ["Alpha", "Beta", "Gamma", "Delta"];
    let label_boxes: Vec<RectPt> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if names.contains(&t.rich.plain_text().as_str()) => {
                let m =
                    curvebook_text::measure_text_pt_with_typography(&t.rich, t.font_size_pt, curvebook_text::ExportTypography::bundled_only(), None);
                Some(RectPt::new(t.anchor_pt.x, t.anchor_pt.y - m.ascent_pt, m.width_pt, m.ascent_pt + m.descent_pt))
            }
            _ => None,
        })
        .collect();
    assert_eq!(label_boxes.len(), 4, "all 4 point labels must render");
    for i in 0..label_boxes.len() {
        for j in (i + 1)..label_boxes.len() {
            let a = label_boxes[i];
            let b = label_boxes[j];
            let overlaps = a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y;
            assert!(!overlaps, "repelled multivariate point labels {i} and {j} overlap: {a:?} vs {b:?}");
        }
    }
    Ok(())
}

#[test]
fn issue_cb928_km_step_path_breaks_across_y_axis_segments() {
    let obs = [(1.0, 1.0), (2.0, 1.0), (3.0, 1.0), (4.0, 1.0), (5.0, 1.0)];
    let (doc, mut graph) = surv_single_doc("km-broken-y", &obs);
    graph.spec.y_axis.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(0.5), length_share: 1.0, ..AxisSegment::default() },
        AxisSegment { min: Some(0.5), max: Some(1.0), length_share: 1.0, ..AxisSegment::default() },
    ];
    graph.spec.y_axis.gap_width_pt = 20.0;
    let scene = compile_graph(&graph, &doc).unwrap();
    let max_moves = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(_), .. } => {
                Some(path.commands.iter().filter(|c| matches!(c, PathCmd::MoveTo(_))).count())
            }
            _ => None,
        })
        .max()
        .unwrap_or(0);
    assert!(max_moves >= 2, "KM step path must restart across the Y break, got {max_moves} MoveTo in the longest path");
}
