//! Integration parity tests for `AxisSpec::additional_ticks` across all 7 scales & broken
//! axis segments, plus Diagnostic plots (`NormalQqPlot`, `Volcano`, `BlandAltman`, `ResidualPlot`)
//! consuming live `ResultSheet` / `ResultTabKind` outputs.

use curvebook_chart::compile_graph;
use curvebook_chart::scales::{AxisOrientation, ResolvedAxis, compute_additional_ticks};
use curvebook_chart::scene::{ChartScene, PathCmd, ScenePrimitive};
use curvebook_doc::{
    AdditionalTick, AnalysisKind, AnalysisSpec, AxisScale, AxisSegment, AxisSpec, AxisThreshold, BlandAltmanSpec, Cell, ColumnDesignHint,
    ColumnTable, DataSheet, DescriptiveSpec, DiagnosticPlotKind, GraphKind, GraphSheet, GroupedTable, LogitDomain, MultipleRowTestsSpec,
    MultiplicityMethod, MultiplicitySpec, NonlinearFitSpec, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
    SheetId, SizePt, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_fit::execute_analysis as execute_fit_analysis;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_stats::column::run_descriptive_analysis;
use curvebook_stats::two_group::{run_bland_altman_analysis, run_multiple_row_t_tests_analysis};
use curvebook_text::LocaleNumberPolicy;

use super::common::scene_texts as plain_texts;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
type LineSeg = ((f64, f64), (f64, f64), LineDashStyle);
type ScaleCase = (AxisScale, Vec<(f64, f64)>, Vec<AdditionalTick>, Vec<&'static str>, Vec<&'static str>);

fn diag_graph_for_result(id: &str, ds: &DataSheet, res_id: SheetId, kind: DiagnosticPlotKind) -> TestResult<GraphSheet> {
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(id), ds)?;
    gs.spec.primary_source_sheet_id = res_id;
    gs.spec.kind = GraphKind::Diagnostic(kind);
    gs.spec.x_axis.title = String::from("X");
    gs.spec.y_axis.title = String::from("Y");
    Ok(gs)
}

fn line_primitives(scene: &ChartScene) -> Vec<LineSeg> {
    let mut out = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, stroke: Some(st), .. } = prim
            && path.commands.len() == 2
            && let (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) = (path.commands.first(), path.commands.get(1))
        {
            out.push(((a.x, a.y), (b.x, b.y), st.dash));
        }
    }
    out
}

fn filled_circle_centers(scene: &ChartScene) -> Vec<(f64, f64)> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } if path.commands.len() == 6 => {
                if let (Some(PathCmd::MoveTo(top)), Some(PathCmd::CubicTo { to: bottom, .. })) = (path.commands.first(), path.commands.get(2)) {
                    Some((top.x, 0.5 * (top.y + bottom.y)))
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect()
}

fn build_minimal_doc_graph() -> TestResult<(ProjectDocument, GraphSheet)> {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4)?;
    for (r, (x, y)) in [(0.1, 10.0), (1.0, 30.0), (100.0, 60.0), (5000.0, 90.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("xy-1"), "Dose Response", TableArchetype::Xy(xy))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1"), &ds)?;
    Ok((doc, gs))
}

#[test]
fn additional_ticks_map_across_all_scales_broken_segments_and_gridlines() -> TestResult {
    let policy = LocaleNumberPolicy::publication();
    let (doc, mut gs) = build_minimal_doc_graph()?;
    gs.spec.canvas_size_pt = SizePt::new(400.0, 280.0);

    // 1. Broken 3-segment Linear X axis: [0..=10], [50..=100], [500..=1000]
    let mut x_lin_broken = AxisSpec::linear("X Broken");
    x_lin_broken.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(10.0), scale: AxisScale::Linear, length_share: 1.0, ..AxisSegment::default() },
        AxisSegment { min: Some(50.0), max: Some(100.0), scale: AxisScale::Linear, length_share: 1.0, ..AxisSegment::default() },
        AxisSegment { min: Some(500.0), max: Some(1000.0), scale: AxisScale::Linear, length_share: 1.0, ..AxisSegment::default() },
    ];
    x_lin_broken.additional_ticks = vec![
        AdditionalTick { value: -5.0, label: Some(String::from("Before")), draw_gridline: true },
        AdditionalTick { value: 5.0, label: Some(String::from("Cut_{1}")), draw_gridline: false },
        AdditionalTick { value: 25.0, label: Some(String::from("InGap1")), draw_gridline: true },
        AdditionalTick { value: 75.0, label: None, draw_gridline: true },
        AdditionalTick { value: 250.0, label: Some(String::from("InGap2")), draw_gridline: true },
        AdditionalTick { value: 800.0, label: Some(String::from("High")), draw_gridline: false },
        AdditionalTick { value: 1500.0, label: Some(String::from("After")), draw_gridline: true },
        AdditionalTick { value: f64::NAN, label: Some(String::from("NaN")), draw_gridline: true },
        AdditionalTick { value: f64::INFINITY, label: Some(String::from("Inf")), draw_gridline: true },
    ];
    gs.spec.x_axis = x_lin_broken.clone();

    // Also make Y broken (2 segments) so full plot-span gridlines respect perpendicular break gaps.
    gs.spec.y_axis = AxisSpec::linear("Y Broken");
    gs.spec.y_axis.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(40.0), scale: AxisScale::Linear, length_share: 1.0, ..AxisSegment::default() },
        AxisSegment { min: Some(60.0), max: Some(100.0), scale: AxisScale::Linear, length_share: 1.0, ..AxisSegment::default() },
    ];

    let s_chrome = compile_graph(&gs, &doc)?;
    let mut probe_warnings = Vec::new();
    let x_axis = ResolvedAxis::resolve(&gs.spec.x_axis, AxisOrientation::Horizontal, s_chrome.plot_rect_pt, None, &mut probe_warnings);
    let resolved_x = compute_additional_ticks(&x_axis, &gs.spec.x_axis.additional_ticks, gs.spec.x_axis.tick_format, &policy);
    assert_eq!(resolved_x.len(), 3, "only 5, 75, 800 lie inside active segments; got {resolved_x:?}");
    assert_eq!(resolved_x[0].segment_index, 0);
    assert_eq!(resolved_x[0].label.as_ref().map(|r| r.plain_text()), Some(String::from("Cut1")));
    assert_eq!(resolved_x[1].segment_index, 1);
    assert_eq!(resolved_x[1].label.as_ref().map(|r| r.plain_text()), Some(String::from("75")));
    assert_eq!(resolved_x[2].segment_index, 2);
    assert_eq!(resolved_x[2].label.as_ref().map(|r| r.plain_text()), Some(String::from("High")));
    assert!(resolved_x[0].coord_pt < resolved_x[1].coord_pt && resolved_x[1].coord_pt < resolved_x[2].coord_pt);

    let texts = plain_texts(&s_chrome);
    assert!(texts.contains(&String::from("Cut1")));
    assert!(texts.contains(&String::from("75")));
    assert!(texts.contains(&String::from("High")));
    for forbidden in ["Before", "InGap1", "InGap2", "After", "NaN", "Inf"] {
        assert!(!texts.contains(&String::from(forbidden)), "out-of-domain tick '{forbidden}' must be omitted");
    }
    let grid_x_75 = resolved_x[1].coord_pt;
    let lines = line_primitives(&s_chrome);
    let vertical_grid_at_75: Vec<_> = lines
        .iter()
        .filter(|(a, b, dash)| *dash == LineDashStyle::Dotted && (a.0 - grid_x_75).abs() < 1e-3 && (b.0 - grid_x_75).abs() < 1e-3)
        .collect();
    assert_eq!(vertical_grid_at_75.len(), gs.spec.y_axis.segments.len(), "draw_gridline=true emits 1 dotted line per active perpendicular Y segment");

    // 2. Broken Log10, Log2, Ln, Logit(Proportion & Percent), Probit, Reciprocal scales
    let scale_cases: Vec<ScaleCase> = vec![
        (
            AxisScale::Log10,
            vec![(0.1, 10.0), (100.0, 10_000.0)],
            vec![
                AdditionalTick { value: 0.0, label: Some(String::from("ZeroLog")), draw_gridline: true },
                AdditionalTick { value: -2.0, label: Some(String::from("NegLog")), draw_gridline: true },
                AdditionalTick { value: 50.0, label: Some(String::from("GapLog")), draw_gridline: true },
                AdditionalTick { value: 3.0, label: None, draw_gridline: true },
                AdditionalTick { value: 500.0, label: Some(String::from("IC90")), draw_gridline: false },
            ],
            vec!["3", "IC90"],
            vec!["ZeroLog", "NegLog", "GapLog"],
        ),
        (
            AxisScale::Log2,
            vec![(1.0, 64.0)],
            vec![
                AdditionalTick { value: 0.0, label: Some(String::from("BadLog2")), draw_gridline: true },
                AdditionalTick { value: 6.0, label: None, draw_gridline: true },
            ],
            vec!["6"],
            vec!["BadLog2"],
        ),
        (
            AxisScale::Ln,
            vec![(1.0, 50.0)],
            vec![
                AdditionalTick { value: -1.0, label: Some(String::from("BadLn")), draw_gridline: false },
                AdditionalTick { value: 12.0, label: Some(String::from("eFold")), draw_gridline: true },
            ],
            vec!["eFold"],
            vec!["BadLn"],
        ),
        (
            AxisScale::Logit(LogitDomain::Proportion),
            vec![(0.05, 0.95)],
            vec![
                AdditionalTick { value: 0.0, label: Some(String::from("ZeroProp")), draw_gridline: false },
                AdditionalTick { value: 1.0, label: Some(String::from("OneProp")), draw_gridline: false },
                AdditionalTick { value: 0.33, label: None, draw_gridline: true },
            ],
            vec!["0.33"],
            vec!["ZeroProp", "OneProp"],
        ),
        (
            AxisScale::Logit(LogitDomain::Percent),
            vec![(5.0, 95.0)],
            vec![
                AdditionalTick { value: 100.0, label: Some(String::from("Pct100")), draw_gridline: false },
                AdditionalTick { value: 37.5, label: None, draw_gridline: true },
            ],
            vec!["37.5"],
            vec!["Pct100"],
        ),
        (
            AxisScale::Probit,
            vec![(5.0, 95.0)],
            vec![
                AdditionalTick { value: 0.0, label: Some(String::from("Probit0")), draw_gridline: false },
                AdditionalTick { value: 50.0, label: Some(String::from("ED50")), draw_gridline: true },
            ],
            vec!["ED50"],
            vec!["Probit0"],
        ),
        (
            AxisScale::Reciprocal,
            vec![(0.5, 10.0)],
            vec![
                AdditionalTick { value: 0.0, label: Some(String::from("RecipZero")), draw_gridline: true },
                AdditionalTick { value: 2.5, label: None, draw_gridline: true },
            ],
            vec!["2.5"],
            vec!["RecipZero"],
        ),
    ];

    for (scale, segs, add_ticks, expected, omitted) in scale_cases {
        let mut case_gs = gs.clone();
        case_gs.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
        case_gs.spec.x_axis.segments = segs
            .into_iter()
            .map(|(lo, hi)| AxisSegment { min: Some(lo), max: Some(hi), scale, length_share: 1.0, ..AxisSegment::default() })
            .collect();
        case_gs.spec.x_axis.additional_ticks = add_ticks;
        case_gs.spec.y_axis = AxisSpec::linear("Y");
        case_gs.spec.y_axis.segments[0].min = Some(0.0);
        case_gs.spec.y_axis.segments[0].max = Some(100.0);

        let sc = compile_graph(&case_gs, &doc)?;
        let sc_texts = plain_texts(&sc);
        for lbl in expected {
            assert!(sc_texts.contains(&String::from(lbl)), "expected additional tick '{lbl}' on scale {scale:?}; got {sc_texts:?}");
        }
        for bad in omitted {
            assert!(!sc_texts.contains(&String::from(bad)), "unexpected out-of-domain tick '{bad}' on scale {scale:?}");
        }
        let has_grid = sc.primitives.iter().any(
            |p| matches!(p, ScenePrimitive::Path { path, stroke: Some(st), .. } if st.dash == LineDashStyle::Dotted && path.commands.len() == 2),
        );
        assert!(has_grid, "expected draw_gridline=true stroke for scale {scale:?}");
    }

    // 3. Full `compile_graph` end-to-end on XY graph with broken Log10 X axis + custom additional ticks.
    let mut xy_gs = gs;
    xy_gs.spec.x_axis.title = String::from("Concentration");
    xy_gs.spec.x_axis.segments = vec![
        AxisSegment { min: Some(0.1), max: Some(10.0), scale: AxisScale::Log10, length_share: 1.0, ..AxisSegment::default() },
        AxisSegment { min: Some(100.0), max: Some(10_000.0), scale: AxisScale::Log10, length_share: 1.0, ..AxisSegment::default() },
    ];
    xy_gs.spec.x_axis.additional_ticks = vec![
        AdditionalTick { value: 2.5, label: Some(String::from("EC_{50}")), draw_gridline: true },
        AdditionalTick { value: 45.0, label: Some(String::from("InLogGap")), draw_gridline: true },
        AdditionalTick { value: 500.0, label: None, draw_gridline: false },
    ];
    let compiled_xy = compile_graph(&xy_gs, &doc)?;
    let xy_texts = plain_texts(&compiled_xy);
    assert!(xy_texts.contains(&String::from("EC50")));
    assert!(xy_texts.contains(&String::from("500")));
    assert!(!xy_texts.contains(&String::from("InLogGap")));
    let r_xy = compiled_xy.plot_rect_pt;
    let has_full_v_grid = line_primitives(&compiled_xy)
        .iter()
        .any(|(a, b, dash)| *dash == LineDashStyle::Dotted && (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() > 0.25 * r_xy.height);
    assert!(has_full_v_grid, "compile_graph should emit full-span additional tick gridline on broken Log10 XY");
    Ok(())
}

#[test]
fn normal_qq_plot_consumes_normal_qq_tab_and_residuals_tab() -> TestResult {
    // 1. Live DescriptiveStats ResultSheet (`ResultTabKind::NormalQq`) with two datasets.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 8)?;
    col.data_sets[0].title = String::from("Vehicle");
    col.data_sets[1].title = String::from("Treated");
    for (r, (v0, v1)) in
        [(10.2, 50.5), (11.1, 52.1), (9.8, 49.0), (10.6, 53.4), (10.9, 51.8), (11.4, 54.0), (10.0, 50.1), (10.4, 52.7)].into_iter().enumerate()
    {
        col.data_sets[0].cells[r][0] = Cell::number(v0);
        col.data_sets[1].cells[r][0] = Cell::number(v1);
    }
    let ds = DataSheet::new(SheetId::new("col-qq"), "Groups", TableArchetype::Column(col))?;
    let desc_spec = DescriptiveSpec { run_normality_battery: true, ..DescriptiveSpec::default() };
    let mut an_spec = AnalysisSpec::new(SheetId::new("desc-res"), ds.id.clone(), AnalysisKind::DescriptiveStats(desc_spec.clone()))?;
    an_spec.selected_data_sets = vec![0, 1];
    let desc_res = run_descriptive_analysis(&ds, &an_spec, &desc_spec)?;
    assert!(desc_res.tabs.iter().any(|t| t.kind == ResultTabKind::NormalQq));

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(desc_res.clone())?;

    // Graph pointing directly at the ResultSheet, selecting Treated (dataset index 1).
    let mut qq_direct = diag_graph_for_result("g-qq-desc", &ds, desc_res.id, DiagnosticPlotKind::NormalQqPlot)?;
    qq_direct.spec.series = vec![qq_direct.spec.series[1].clone()];
    let scene_treated = compile_graph(&qq_direct, &doc)?;
    assert!(scene_treated.warnings.is_empty(), "warnings={:?}", scene_treated.warnings);
    assert_eq!(filled_circle_centers(&scene_treated).len(), 8);
    assert!(line_primitives(&scene_treated).iter().any(|(_, _, d)| *d == LineDashStyle::Dashed), "expected dashed quartile Q-Q reference line");
    let y_texts_treated = plain_texts(&scene_treated);
    assert!(
        y_texts_treated.iter().any(|t| t == "50" || t == "52" || t == "54"),
        "Dataset 1 Q-Q should plot Treated values (~50..54), got {y_texts_treated:?}"
    );

    // Selecting Dataset 0 should plot Vehicle (~10..11), NOT Treated (~50).
    let mut qq_vehicle = diag_graph_for_result("g-qq-veh", &ds, qq_direct.spec.primary_source_sheet_id.clone(), DiagnosticPlotKind::NormalQqPlot)?;
    qq_vehicle.spec.series.truncate(1);
    let scene_vehicle = compile_graph(&qq_vehicle, &doc)?;
    let y_texts_vehicle = plain_texts(&scene_vehicle);
    assert!(
        y_texts_vehicle.iter().any(|t| t == "10.0" || t == "11.0" || t == "9.5"),
        "Dataset 0 Q-Q should plot Vehicle values (~10..11), got {y_texts_vehicle:?}"
    );

    // 2. Multi-column Residuals tab (X, Y, Predicted Y, Residual) -> Q-Q plots Residuals (~0), NOT Y (~1000..5000).
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6)?;
    for r in 0..6 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(1000.0 * ((r + 1) as f64));
    }
    let fit_ds = DataSheet::new(SheetId::new("fit-ds"), "Fit", TableArchetype::Xy(xy))?;
    let nl_spec = AnalysisSpec::new(
        SheetId::new("fit-res"),
        fit_ds.id.clone(),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("four_pl_log_agonist"))),
    )?;
    let mut fit_res = ResultSheet::new(nl_spec)?;
    fit_res.status = ResultStatus::UpToDate;
    fit_res.tabs.push(ResultTab {
        id: String::from("nl-residuals"),
        title: String::from("Residuals"),
        kind: ResultTabKind::Residuals,
        column_headers: vec![
            String::from("X"),
            String::from("Y"),
            String::from("Predicted Y"),
            String::from("Residual"),
            String::from("Normal Q-Q Expected"),
        ],
        row_labels: (1..=6).map(|i| format!("Row {i}")).collect(),
        rows: vec![
            vec![Cell::number(1.0), Cell::number(1000.0), Cell::number(1000.2), Cell::number(-0.2), Cell::number(-1.38)],
            vec![Cell::number(2.0), Cell::number(2000.0), Cell::number(1999.6), Cell::number(0.4), Cell::number(-0.64)],
            vec![Cell::number(3.0), Cell::number(3000.0), Cell::number(3000.3), Cell::number(-0.3), Cell::number(-0.21)],
            vec![Cell::number(4.0), Cell::number(4000.0), Cell::number(3999.5), Cell::number(0.5), Cell::number(0.21)],
            vec![Cell::number(5.0), Cell::number(5000.0), Cell::number(5000.1), Cell::number(-0.1), Cell::number(0.64)],
            vec![Cell::number(6.0), Cell::number(6000.0), Cell::number(6000.25), Cell::number(-0.25), Cell::number(1.38)],
        ]
        .into_iter()
        .map(|row| row.into_iter().map(|c| ResultCell::Number { value: c.active_number().unwrap_or(0.0), prefix: None, units: None }).collect())
        .collect(),
        footnotes: Vec::new(),
    });
    let mut fit_doc = ProjectDocument::default();
    let mut qq_resid = diag_graph_for_result("g-qq-fit", &fit_ds, fit_res.id.clone(), DiagnosticPlotKind::NormalQqPlot)?;
    fit_doc.add_data_sheet(fit_ds)?;
    fit_doc.add_result_sheet(fit_res)?;
    qq_resid.spec.y_axis.title = String::from("Residual");
    let qq_resid_scene = compile_graph(&qq_resid, &fit_doc)?;
    assert_eq!(filled_circle_centers(&qq_resid_scene).len(), 6);
    let resid_texts = plain_texts(&qq_resid_scene);
    assert!(!resid_texts.iter().any(|t| t == "2000" || t == "4000" || t == "6000"), "must plot residual column, not Y: {resid_texts:?}");
    Ok(())
}

#[test]
fn volcano_plot_consumes_multiple_row_t_tests_result_sheet() -> TestResult {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 5)?;
    grp.data_sets[0].title = String::from("Treated");
    grp.data_sets[1].title = String::from("Control");
    let genes = ["TP53", "ACTB", "EGFR", "BRCA1", "GAPDH"];
    let pairs = [
        ([12.0, 12.2, 11.9], [8.5, 8.6, 8.4]),
        ([10.1, 10.0, 9.9], [10.0, 10.1, 9.8]),
        ([5.1, 5.2, 5.0], [9.5, 9.4, 9.6]),
        ([14.2, 14.1, 14.3], [11.0, 11.1, 10.9]),
        ([7.9, 8.1, 8.0], [7.8, 8.0, 8.1]),
    ];
    for (r, (gene, (ga, gb))) in genes.into_iter().zip(pairs).enumerate() {
        grp.row_titles[r] = String::from(gene);
        for rep in 0..3 {
            grp.data_sets[0].cells[r][rep] = Cell::number(ga[rep]);
            grp.data_sets[1].cells[r][rep] = Cell::number(gb[rep]);
        }
    }
    let ds = DataSheet::new(SheetId::new("mr-ds"), "Transcriptomics", TableArchetype::Grouped(grp))?;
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
    let an_spec = AnalysisSpec::new(SheetId::new("mr-res"), ds.id.clone(), AnalysisKind::MultipleRowTTests(mr_spec.clone()))?;
    let mut mr_res = run_multiple_row_t_tests_analysis(&ds, &an_spec, &mr_spec)?;
    assert_eq!(mr_res.pairwise_comparisons.len(), 5);

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(mr_res.clone())?;

    // 1. Primary source = ResultSheet (uses pairwise_comparisons directly)
    let mut gs_res = diag_graph_for_result("g-vol-res", &ds, mr_res.id.clone(), DiagnosticPlotKind::Volcano)?;
    gs_res.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    gs_res.spec.x_axis.thresholds = vec![
        AxisThreshold { value: -1.0, shade_to: None, color: Rgba8::BLACK, dash_style: LineDashStyle::Dashed, stroke_width_pt: 0.8, label: None },
        AxisThreshold { value: 1.0, shade_to: None, color: Rgba8::BLACK, dash_style: LineDashStyle::Dashed, stroke_width_pt: 0.8, label: None },
    ];
    let sc_res = compile_graph(&gs_res, &doc)?;
    assert!(sc_res.warnings.is_empty());
    assert_eq!(filled_circle_centers(&sc_res).len(), 5);
    let texts = plain_texts(&sc_res);
    assert!(texts.contains(&String::from("TP53")), "significant row label missing: {texts:?}");
    assert!(texts.contains(&String::from("EGFR")), "significant row label missing: {texts:?}");
    assert!(line_primitives(&sc_res).iter().any(|(_, _, d)| *d == LineDashStyle::Dashed));

    // 2. Fallback to ResultTabKind::MultipleComparisons rows when pairwise_comparisons is empty.
    mr_res.pairwise_comparisons.clear();
    let mut doc_tab = ProjectDocument::default();
    doc_tab.add_data_sheet(ds)?;
    doc_tab.add_result_sheet(mr_res)?;
    gs_res.spec.primary_source_sheet_id = SheetId::new("mr-res");
    let sc_tab = compile_graph(&gs_res, &doc_tab)?;
    assert_eq!(filled_circle_centers(&sc_tab).len(), 5);
    assert!(plain_texts(&sc_tab).contains(&String::from("BRCA1")));
    Ok(())
}

#[test]
fn bland_altman_plot_consumes_bland_altman_result_sheet_absolute_and_percent() -> TestResult {
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 6)?;
    col.data_sets[0].title = String::from("Ref");
    col.data_sets[1].title = String::from("Device A");
    col.data_sets[2].title = String::from("Device B");
    for (r, (v0, v1, v2)) in [(10.0, 10.4, 9.8), (20.0, 20.6, 19.5), (30.0, 30.2, 29.7), (40.0, 41.0, 39.2), (50.0, 50.8, 49.4), (60.0, 61.1, 59.1)]
        .into_iter()
        .enumerate()
    {
        col.data_sets[0].cells[r][0] = Cell::number(v0);
        col.data_sets[1].cells[r][0] = Cell::number(v1);
        col.data_sets[2].cells[r][0] = Cell::number(v2);
    }
    let ds = DataSheet::new(SheetId::new("ba-ds"), "Methods", TableArchetype::Column(col))?;

    // Absolute difference on cols (0, 1)
    let ba_abs = BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: false, ..BlandAltmanSpec::default() };
    let an_abs = AnalysisSpec::new(SheetId::new("ba-abs-res"), ds.id.clone(), AnalysisKind::BlandAltman(ba_abs))?;
    let res_abs = run_bland_altman_analysis(&ds, &an_abs, &ba_abs)?;

    // Percent difference on cols (1, 2)
    let ba_pct = BlandAltmanSpec { column_a: 1, column_b: 2, percent_difference: true, ..BlandAltmanSpec::default() };
    let an_pct = AnalysisSpec::new(SheetId::new("ba-pct-res"), ds.id.clone(), AnalysisKind::BlandAltman(ba_pct))?;
    let res_pct = run_bland_altman_analysis(&ds, &an_pct, &ba_pct)?;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res_abs.clone())?;
    doc.add_result_sheet(res_pct.clone())?;

    let gs_abs = diag_graph_for_result("g-ba-abs", &ds, res_abs.id, DiagnosticPlotKind::BlandAltman)?;
    let sc_abs = compile_graph(&gs_abs, &doc)?;
    assert_eq!(filled_circle_centers(&sc_abs).len(), 6);
    let abs_texts = plain_texts(&sc_abs);
    assert!(abs_texts.iter().any(|t| t.starts_with("Bias:")));
    assert!(abs_texts.iter().any(|t| t.starts_with("+1.96 SD:")));
    assert!(abs_texts.iter().any(|t| t.starts_with("-1.96 SD:")));
    let dashed_loa_count = line_primitives(&sc_abs).iter().filter(|(_, _, d)| *d == LineDashStyle::Dashed).count();
    assert!(dashed_loa_count >= 2, "expected +/- 1.96 SD dashed LoA threshold lines");

    let gs_pct = diag_graph_for_result("g-ba-pct", &ds, res_pct.id, DiagnosticPlotKind::BlandAltman)?;
    let sc_pct = compile_graph(&gs_pct, &doc)?;
    assert_eq!(filled_circle_centers(&sc_pct).len(), 6);
    let pct_texts = plain_texts(&sc_pct);
    assert!(pct_texts.contains(&String::from("Percent Difference (%)")));
    assert!(pct_texts.iter().any(|t| t.starts_with("Bias:")));
    Ok(())
}

#[test]
fn residual_plot_consumes_nonlinear_regression_residuals_tab() -> TestResult {
    // 1. Live `NonlinearRegression` execution producing ResultSheet (+ structured multi-column Residuals tab).
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 7)?;
    let log_doses = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0];
    let obs_y = [10.2, 15.1, 34.8, 55.4, 78.9, 93.2, 99.6];
    for (r, (x, y)) in log_doses.into_iter().zip(obs_y).enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("nl-ds"), "Agonist Curve", TableArchetype::Xy(xy))?;
    let mut nl_spec = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_spec.emit_residuals_tab = true;
    let an_spec = AnalysisSpec::new(SheetId::new("nl-res"), ds.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl_spec)))?;
    let fit_res = execute_fit_analysis(&an_spec, &ds, &Default::default())?;
    assert!(
        fit_res.tabs.iter().any(|t| t.kind == ResultTabKind::Residuals),
        "NonlinearRegression with emit_residuals_tab=true must emit Residuals tab"
    );

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(fit_res.clone())?;

    // Check both linking via DataSheet and linking directly to the NonlinearRegression ResultSheet.
    for src in [ds.id.clone(), fit_res.id.clone()] {
        let gs = diag_graph_for_result("g-nl-res", &ds, src, DiagnosticPlotKind::ResidualPlot)?;
        let sc = compile_graph(&gs, &doc)?;
        assert!(sc.warnings.is_empty(), "warnings={:?}", sc.warnings);
        assert_eq!(filled_circle_centers(&sc).len(), 7);
        assert!(line_primitives(&sc).iter().any(|(_, _, d)| *d == LineDashStyle::Dashed), "expected zero baseline");
        let y_tick_texts: Vec<String> = sc
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Text(t) if t.anchor_pt.x < sc.plot_rect_pt.x && t.rotation_deg.abs() < 1.0 => Some(t.rich.plain_text()),
                _ => None,
            })
            .collect();
        assert!(y_tick_texts.contains(&String::from("0")), "Y-axis should include 0 residual tick: {y_tick_texts:?}");
        assert!(
            !y_tick_texts.contains(&String::from("90")) && !y_tick_texts.contains(&String::from("100")),
            "Y-axis should show small residuals near 0, not raw Y: {y_tick_texts:?}"
        );
    }
    // Also verify NormalQqPlot seamlessly consumes NonlinearRegression's ResultTabKind::Residuals tab.
    let qq_nl = diag_graph_for_result("g-nl-qq", &ds, fit_res.id, DiagnosticPlotKind::NormalQqPlot)?;
    let qq_sc = compile_graph(&qq_nl, &doc)?;
    assert_eq!(filled_circle_centers(&qq_sc).len(), 7);
    Ok(())
}

#[test]
fn pca_biplot_does_not_panic_on_narrow_or_short_canvases() -> TestResult {
    // CUC-1 regression: narrow/short canvases can invert `(r.x + 12.0, r.right() - 12.0)` or
    // `(r.y + 10.0, r.bottom() - 4.0)` by >= 1 ULP; `clamp_f64_safe` must never panic.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5)?;
    let data = [[1.0, 2.0, 0.5], [2.0, 3.8, 1.1], [3.0, 6.2, 1.4], [4.0, 7.9, 2.2], [5.0, 10.1, 2.9]];
    for (r, row) in data.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("pca-narrow-ds"), "PCA Narrow", TableArchetype::Column(col))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;

    for (w, h) in [(17.0, 24.0), (24.0, 16.0), (31.0, 31.0), (35.0, 35.0), (38.0, 38.0), (40.3, 40.3), (41.2, 41.2), (90.0, 60.0)] {
        let mut gs = diag_graph_for_result("g-pca-narrow", &ds, ds.id.clone(), DiagnosticPlotKind::PcaBiplot)?;
        gs.spec.canvas_size_pt = SizePt::new(w, h);
        let sc = compile_graph(&gs, &doc)?;
        assert!(!sc.primitives.is_empty(), "expected compiled primitives for {w}x{h}");
        for prim in &sc.primitives {
            if let ScenePrimitive::Text(t) = prim {
                assert!(t.anchor_pt.x.is_finite() && t.anchor_pt.y.is_finite(), "non-finite text anchor at {w}x{h}: {:?}", t.anchor_pt);
            }
        }
    }
    Ok(())
}

#[test]
fn homoscedasticity_trendline_zero_clip_cox_exclusion_and_factorial_source() -> TestResult {
    use curvebook_doc::{FactorialAnovaSpec, MultipleVariablesTable, VariableRole};

    // CUC-7: OLS trendline on |residual| crosses y = 0 inside the X span and must clip at exact
    // zero-intercept (`x = 5.142857`) rather than clamping the right endpoint at `x_max + x_pad`.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4)?;
    for (r, (x, y)) in [(0.0, 6.0), (2.0, 3.0), (4.0, 0.0), (6.0, 0.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("homo-clip-ds"), "Clip DS", TableArchetype::Xy(xy))?;
    let mut res =
        ResultSheet::new(AnalysisSpec::new(SheetId::new("res-clip"), ds.id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    res.status = ResultStatus::UpToDate;
    res.tabs.push(ResultTab {
        id: String::from("ols-resid"),
        title: String::from("Residuals"),
        kind: ResultTabKind::Residuals,
        column_headers: vec![String::from("Predicted"), String::from("Residual")],
        row_labels: vec![String::from("1"), String::from("2"), String::from("3"), String::from("4")],
        rows: vec![
            vec![ResultCell::Number { value: 0.0, prefix: None, units: None }, ResultCell::Number { value: 6.0, prefix: None, units: None }],
            vec![ResultCell::Number { value: 2.0, prefix: None, units: None }, ResultCell::Number { value: 3.0, prefix: None, units: None }],
            vec![ResultCell::Number { value: 4.0, prefix: None, units: None }, ResultCell::Number { value: 0.0, prefix: None, units: None }],
            vec![ResultCell::Number { value: 6.0, prefix: None, units: None }, ResultCell::Number { value: 0.0, prefix: None, units: None }],
        ],
        footnotes: Vec::new(),
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res.clone())?;
    let gs = diag_graph_for_result("g-homo-clip", &ds, res.id.clone(), DiagnosticPlotKind::HomoscedasticityPlot)?;
    let sc = compile_graph(&gs, &doc)?;
    let dashed_line = line_primitives(&sc)
        .into_iter()
        .find(|(a, b, d)| *d == LineDashStyle::Dashed && (b.0 - a.0).abs() > 20.0 && (b.1 - a.1).abs() > 5.0)
        .expect("expected sloped dashed OLS reference line");
    let right_x_pt = dashed_line.0.0.max(dashed_line.1.0);
    // Point at x = 6.0 sits further right than x_zero = 5.142857!
    let px_at_6 = sc.plotted_points.iter().map(|p| p.center_pt.x).fold(f64::NEG_INFINITY, f64::max);
    assert!(
        right_x_pt < px_at_6 - 1.0,
        "OLS line must clip at x_zero=5.143 left of x=6.0 ({px_at_6}), not clamp endpoint at x_max+pad ({right_x_pt})"
    );

    // I-5: Cox residual tabs (`cox-snell-residuals`, `cox-covariate-residuals`) must be excluded from HomoscedasticityPlot.
    let mut cox_res = ResultSheet::new(AnalysisSpec::new(
        SheetId::new("res-cox-excl"),
        ds.id.clone(),
        AnalysisKind::DescriptiveStats(DescriptiveSpec::default()),
    )?)?;
    cox_res.status = ResultStatus::UpToDate;
    for tid in ["cox-snell-residuals", "cox-covariate-residuals"] {
        cox_res.tabs.push(ResultTab {
            id: String::from(tid),
            title: String::from(tid),
            kind: ResultTabKind::Residuals,
            column_headers: vec![String::from("Predicted"), String::from("Residual")],
            row_labels: vec![String::from("1"), String::from("2")],
            rows: vec![
                vec![ResultCell::Number { value: 1.0, prefix: None, units: None }, ResultCell::Number { value: 0.4, prefix: None, units: None }],
                vec![ResultCell::Number { value: 2.0, prefix: None, units: None }, ResultCell::Number { value: -0.2, prefix: None, units: None }],
            ],
            footnotes: Vec::new(),
        });
    }
    doc.add_result_sheet(cox_res.clone())?;
    let gs_cox = diag_graph_for_result("g-cox-excl", &ds, cox_res.id, DiagnosticPlotKind::HomoscedasticityPlot)?;
    let sc_cox = compile_graph(&gs_cox, &doc)?;
    assert!(sc_cox.warnings.iter().any(|w| w.code == "empty_homoscedasticity"), "Cox tabs must be ignored: {:?}", sc_cox.warnings);

    // I-6: Factorial ANOVA HomoscedasticityPlot on MultipleVariables attributes SourceCellId to response col (2), not col 0.
    let mut mv = MultipleVariablesTable::new(3, 8)?;
    mv.variables[0].title = String::from("Drug");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Dose");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Response");
    let fac_rows = [
        ("A", "Low", 10.0),
        ("A", "Low", 12.0),
        ("A", "High", 18.0),
        ("A", "High", 22.0),
        ("B", "Low", 14.0),
        ("B", "Low", 16.0),
        ("B", "High", 24.0),
        ("B", "High", 28.0),
    ];
    for (r, (f1, f2, y)) in fac_rows.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(f1);
        mv.variables[1].cells[r] = Cell::text(f2);
        mv.variables[2].cells[r] = Cell::number(y);
    }
    let ds_fac = DataSheet::new(SheetId::new("mv-fac"), "Factorial MV", TableArchetype::MultipleVariables(mv))?;
    let fac_spec = FactorialAnovaSpec {
        response_column: Some(2),
        multifactor_columns: vec![0, 1],
        emit_consolidated_data_tab: true,
        ..FactorialAnovaSpec::default()
    };
    let an_fac = AnalysisSpec::new(SheetId::new("res-fac-mv"), ds_fac.id.clone(), AnalysisKind::FactorialAnova(fac_spec.clone()))?;
    let res_fac = curvebook_stats::anova::run_factorial_anova(&ds_fac, &an_fac, &fac_spec)?;
    let mut doc_fac = ProjectDocument::default();
    doc_fac.add_data_sheet(ds_fac.clone())?;
    doc_fac.add_result_sheet(res_fac.clone())?;
    let gs_fac = diag_graph_for_result("g-fac-mv", &ds_fac, res_fac.id, DiagnosticPlotKind::HomoscedasticityPlot)?;
    let sc_fac = compile_graph(&gs_fac, &doc_fac)?;
    assert_eq!(sc_fac.plotted_points.len(), 8);
    assert!(sc_fac.plotted_points.iter().all(|p| p.source_cell.sheet_id == ds_fac.id && p.source_cell.col == 2));
    Ok(())
}

#[test]
fn dendrogram_column_fallback_param_corr_large_square_and_pca_biplot_meta() -> TestResult {
    use curvebook_doc::{ClusterDirection, ClusterDistance, ClusterLinkage, MultipleVariablesTable, MultivariateSpec, VariableRole};

    // CUC-12: Fallback to `"hierarchical-dendrogram-columns"` sets axis title `"Variables"` and uses variable labels.
    let ds = build_minimal_doc_graph()?.0.data_sheets.pop().unwrap();
    let mut res_d = ResultSheet::new(AnalysisSpec::new(
        SheetId::new("res-dendro-col"),
        ds.id.clone(),
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: None,
            distance: ClusterDistance::Euclidean,
            linkage: ClusterLinkage::Ward,
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: curvebook_doc::KMeansAlgorithm::default(),
            cluster_direction: ClusterDirection::Rows,
            cut_height: None,
            emit_anova_tab: false,
        }),
    )?)?;
    res_d.status = ResultStatus::UpToDate;
    res_d.tabs.push(ResultTab {
        id: String::from("hierarchical-dendrogram-columns"),
        title: String::from("Column Dendrogram"),
        kind: ResultTabKind::Diagnostics,
        column_headers: vec![String::from("Left"), String::from("Right"), String::from("Distance"), String::from("Size")],
        row_labels: vec![String::from("M1"), String::from("M2"), String::from("M3")],
        rows: vec![
            vec![
                ResultCell::Number { value: -1.0, prefix: None, units: None },
                ResultCell::Number { value: -2.0, prefix: None, units: None },
                ResultCell::Number { value: 1.0, prefix: None, units: None },
                ResultCell::Number { value: 2.0, prefix: None, units: None },
            ],
            vec![
                ResultCell::Number { value: -3.0, prefix: None, units: None },
                ResultCell::Number { value: -4.0, prefix: None, units: None },
                ResultCell::Number { value: 1.5, prefix: None, units: None },
                ResultCell::Number { value: 2.0, prefix: None, units: None },
            ],
            vec![
                ResultCell::Number { value: 0.0, prefix: None, units: None },
                ResultCell::Number { value: 1.0, prefix: None, units: None },
                ResultCell::Number { value: 3.0, prefix: None, units: None },
                ResultCell::Number { value: 4.0, prefix: None, units: None },
            ],
        ],
        footnotes: Vec::new(),
    });
    res_d.tabs.push(ResultTab {
        id: String::from("hierarchical-height-cut-columns"),
        title: String::from("Height Cut"),
        kind: ResultTabKind::Diagnostics,
        column_headers: vec![String::from("Cluster")],
        row_labels: vec![String::from("VarAlpha"), String::from("VarBeta"), String::from("VarGamma"), String::from("VarDelta")],
        rows: vec![vec![ResultCell::Number { value: 1.0, prefix: None, units: None }]; 4],
        footnotes: Vec::new(),
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res_d.clone())?;
    let gs_d = diag_graph_for_result("g-dendro-col", &ds, res_d.id, DiagnosticPlotKind::Dendrogram)?;
    let sc_d = compile_graph(&gs_d, &doc)?;
    let d_texts = plain_texts(&sc_d);
    assert!(d_texts.iter().any(|t| t == "Variables"), "expected Variables X-axis title in {d_texts:?}");
    assert!(d_texts.iter().any(|t| t == "VarAlpha"), "expected VarAlpha leaf label in {d_texts:?}");

    // I-3: Large 165x165 covariance matrix truncates symmetrically to 158x158 (not 1000x25) and normalizes cov->corr.
    let n_cov = 165_usize;
    let cov_headers: Vec<String> = (1..=n_cov).map(|i| format!("P{i}")).collect();
    let cov_rows: Vec<Vec<ResultCell>> = (0..n_cov)
        .map(|i| (0..n_cov).map(|j| ResultCell::Number { value: if i == j { 4.0 } else { 2.0 }, prefix: None, units: None }).collect())
        .collect();
    let mut res_cov =
        ResultSheet::new(AnalysisSpec::new(SheetId::new("res-cov-165"), ds.id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    res_cov.status = ResultStatus::UpToDate;
    res_cov.tabs.push(ResultTab {
        id: String::from("covariance-matrix"),
        title: String::from("Parameter Covariance Matrix"),
        kind: ResultTabKind::CovarianceMatrix,
        column_headers: cov_headers.clone(),
        row_labels: cov_headers,
        rows: cov_rows,
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(res_cov.clone())?;
    let gs_cov = diag_graph_for_result("g-cov-165", &ds, res_cov.id, DiagnosticPlotKind::ParameterCorrelationHeatmap)?;
    let sc_cov = compile_graph(&gs_cov, &doc)?;
    assert!(sc_cov.warnings.iter().any(|w| w.code == "heatmap_cell_budget_exceeded"));
    assert!(sc_cov.warnings.iter().any(|w| w.message.contains("158x158")), "expected symmetric 158x158 warning: {:?}", sc_cov.warnings);
    let tile_colors: Vec<Rgba8> = sc_cov
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: Some(_), clip: None } if path.commands.len() >= 4 => Some(f.color),
            _ => None,
        })
        .collect();
    assert_eq!(tile_colors.len(), 158 * 158, "expected square 158x158 rendered tiles");
    let diag_color = tile_colors[0];
    let off_diag_color = tile_colors[1];
    assert_ne!(diag_color, off_diag_color, "cov->corr normalization must distinguish r=1.0 diagonal from r=0.5 off-diagonal");

    // N10-4: PCA Biplot tracks original MV (sheet_id, row, first_numeric_col) across skipped NaN rows and separates missing-group points.
    let mut mv = MultipleVariablesTable::new(3, 6)?;
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("X1");
    mv.variables[2].title = String::from("X2");
    let mv_data = [
        (Some("Ctrl"), 1.0, 2.0),
        (Some("Ctrl"), f64::NAN, 3.0), // Row 1 skipped
        (Some("Ctrl"), 2.0, 4.1),
        (Some("Trt"), 4.0, 7.9),
        (None, 3.0, 6.2), // Row 4 ungrouped
        (Some("Trt"), 5.0, 10.1),
    ];
    for (r, (g, x1, x2)) in mv_data.into_iter().enumerate() {
        if let Some(lbl) = g {
            mv.variables[0].cells[r] = Cell::text(lbl);
        }
        if x1.is_finite() {
            mv.variables[1].cells[r] = Cell::number(x1);
        }
        mv.variables[2].cells[r] = Cell::number(x2);
    }
    let ds_pca = DataSheet::new(SheetId::new("mv-pca-n104"), "PCA N10-4", TableArchetype::MultipleVariables(mv))?;
    let mut doc_pca = ProjectDocument::default();
    doc_pca.add_data_sheet(ds_pca.clone())?;
    let gs_pca = diag_graph_for_result("g-pca-n104", &ds_pca, ds_pca.id.clone(), DiagnosticPlotKind::PcaBiplot)?;
    let sc_pca = compile_graph(&gs_pca, &doc_pca)?;
    assert_eq!(sc_pca.plotted_points.len(), 5);
    let orig_rows: Vec<usize> = sc_pca.plotted_points.iter().map(|p| p.source_cell.row).collect();
    assert_eq!(orig_rows, vec![0, 2, 3, 4, 5], "source_cell.row must preserve pre-filter row indices");
    assert!(sc_pca.plotted_points.iter().all(|p| p.source_cell.sheet_id == ds_pca.id && p.source_cell.col == 1));
    assert_eq!(sc_pca.plotted_points[3].series_label, "Ungrouped");
    assert!(plain_texts(&sc_pca).iter().any(|t| t == "Ungrouped"), "missing-group points must appear as Ungrouped in legend");
    Ok(())
}

#[test]
fn cb_128_cb_129_cb_130_qq_parity_forest_ratio_log10_intercept_and_diagnostic_titles() -> TestResult {
    // 1. CB-128 + CB-130: Column table Normal Q-Q keeps exact Blom z-score X positions before and after
    //    DescriptiveStats runs, and diagnostic plots from Column tables populate X-axis titles when empty.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 9)?;
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Trt");
    for (r, v) in [1.0, 2.1, 3.5, 3.5, 4.0, 5.2, 7.9, 12.0, 100.0].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
        col.data_sets[1].cells[r][0] = Cell::number(v + 2.0);
    }
    let ds = DataSheet::new(SheetId::new("col-qq-128"), "QQ Parity", TableArchetype::Column(col))?;
    let mut gs_qq = GraphSheet::new_uninitialized_for_data(SheetId::new("g-qq-128"), &ds)?;
    gs_qq.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot);
    // Column table starts with empty x_axis.title -> CB-130 must populate "Theoretical Normal Quantiles".
    gs_qq.spec.x_axis.title.clear();
    let mut doc_raw = ProjectDocument::default();
    doc_raw.add_data_sheet(ds.clone())?;
    doc_raw.add_graph_sheet(gs_qq.clone())?;
    let sc_raw = compile_graph(&gs_qq, &doc_raw)?;
    let raw_xs: Vec<f64> = sc_raw.plotted_points.iter().map(|p| p.center_pt.x).collect();
    assert!(
        plain_texts(&sc_raw).iter().any(|t| t == "Theoretical Normal Quantiles"),
        "Column NormalQqPlot must emit default X axis title: {:?}",
        plain_texts(&sc_raw)
    );

    let desc_spec = AnalysisSpec::new(SheetId::new("res-desc-128"), ds.id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?;
    let desc_res = run_descriptive_analysis(&ds, &desc_spec, &DescriptiveSpec::default())?;
    let mut doc_desc = doc_raw;
    doc_desc.add_result_sheet(desc_res)?;
    let sc_desc = compile_graph(&gs_qq, &doc_desc)?;
    let desc_xs: Vec<f64> = sc_desc.plotted_points.iter().map(|p| p.center_pt.x).collect();
    assert_eq!(raw_xs.len(), desc_xs.len());
    for (x0, x1) in raw_xs.iter().zip(desc_xs.iter()) {
        assert!((x0 - x1).abs() < 1e-6, "CB-128 Q-Q x position drifted after DescriptiveStats: raw={x0} vs desc={x1}");
    }

    // CB-130: ROC and BlandAltman from Column table also populate X-axis titles when empty.
    for (kind, expected_x) in [(DiagnosticPlotKind::RocCurve, "1 - Specificity (FPR)"), (DiagnosticPlotKind::BlandAltman, "Average of Methods")] {
        let mut gs_d = GraphSheet::new_uninitialized_for_data(SheetId::new("g-diag-title"), &ds)?;
        gs_d.spec.kind = GraphKind::Diagnostic(kind);
        gs_d.spec.x_axis.title.clear();
        let sc_d = compile_graph(&gs_d, &doc_desc)?;
        let ts = plain_texts(&sc_d);
        assert!(ts.iter().any(|t| t == expected_x), "{kind:?} missing X title '{expected_x}': {ts:?}");
    }

    // 2. CB-129 + CB-130: Forest plot from logistic GLM defaults X scale to Log10, omits "(Intercept)",
    //    places null line at 1.0, and never shows placeholder "X" / "Y" titles.
    let spec_glm = AnalysisSpec::new(
        SheetId::new("res-glm"),
        ds.id.clone(),
        AnalysisKind::GeneralizedLinearModel(curvebook_doc::GlmSpec {
            family: curvebook_doc::GlmFamily::Logistic,
            ..curvebook_doc::GlmSpec::default()
        }),
    )?;
    let mut res_glm = ResultSheet::new(spec_glm)?;
    res_glm.status = ResultStatus::UpToDate;
    let tab = ResultTab {
        id: String::from("params"),
        title: String::from("Parameters"),
        column_headers: vec![String::from("Estimate (OR)"), String::from("95% CI (OR)")],
        row_labels: vec![String::from("(Intercept)"), String::from("Dose")],
        rows: vec![
            vec![
                ResultCell::Number { value: 0.0055, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(0.001), upper: curvebook_doc::CiBound::Finite(0.03) },
            ],
            vec![
                ResultCell::Number { value: 2.0, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(1.1), upper: curvebook_doc::CiBound::Finite(3.6) },
            ],
        ],
        footnotes: Vec::new(),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
    };
    res_glm.tabs.push(tab);
    let mut doc_f = ProjectDocument::default();
    doc_f.add_data_sheet(ds.clone())?;
    doc_f.add_result_sheet(res_glm)?;
    let gs_f = diag_graph_for_result("g-forest", &ds, SheetId::new("res-glm"), DiagnosticPlotKind::ForestPlot)?;
    let sc_f = compile_graph(&gs_f, &doc_f)?;
    let f_texts = plain_texts(&sc_f);
    assert!(!f_texts.iter().any(|t| t == "(Intercept)"), "logistic forest plot must omit (Intercept) by default: {f_texts:?}");
    assert!(f_texts.iter().any(|t| t == "Dose"), "covariate Dose must appear: {f_texts:?}");
    assert!(!f_texts.iter().any(|t| t == "X" || t == "Y"), "forest plot must not show placeholder X/Y titles: {f_texts:?}");
    assert!(f_texts.iter().any(|t| t == "Effect Ratio (95% CI)"), "expected ratio title: {f_texts:?}");
    assert!(f_texts.iter().any(|t| t == "2.00 [1.10, 3.60]"), "expected Dose CI label: {f_texts:?}");
    assert!(!f_texts.iter().any(|t| t.contains("0.01")), "Intercept CI label must be omitted: {f_texts:?}");
    assert!(f_texts.iter().any(|t| t == "1"), "Log10 forest axis should include tick '1': {f_texts:?}");
    Ok(())
}

#[test]
fn diagnostic_scale_invariance_badges_and_empty_single_col_mv_heatmap() -> TestResult {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, GlmFamily, GlmSpec, MultipleVariablesTable, OneWayAnovaSpec, ResultScalarEntry, ResultStatus, VariableRole,
    };

    // Diagnostic stat badges format tiny P-values as `< 0.0001`, never `P = 0.0000`.
    let mut mv = MultipleVariablesTable::new(2, 4)?;
    mv.variables[0].title = String::from("X");
    mv.variables[1].title = String::from("Y");
    for r in 0..4 {
        mv.variables[0].cells[r] = Cell::number((r + 1) as f64 * 1e-9);
        mv.variables[1].cells[r] = Cell::number((r + 1) as f64 * 2e-9);
    }
    let ds_mv = DataSheet::new(SheetId::new("mv-nano"), "Nano", TableArchetype::MultipleVariables(mv))?;
    let spec_homo = AnalysisSpec::new(SheetId::new("res-homo"), ds_mv.id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))?;
    let mut res = ResultSheet::new(spec_homo)?;
    res.status = ResultStatus::UpToDate;
    res.scalars.push(ResultScalarEntry { key: String::from("Heteroscedasticity Spearman rho"), value: 0.912, units: None, data_set_index: None });
    res.scalars.push(ResultScalarEntry { key: String::from("Heteroscedasticity P"), value: 1e-6, units: None, data_set_index: None });
    res.tabs.push(ResultTab {
        id: String::from("glm-diagnostics"),
        title: String::from("Diagnostics"),
        column_headers: vec![String::from("Predicted"), String::from("Residual")],
        row_labels: vec![String::from("1"), String::from("2"), String::from("3"), String::from("4")],
        rows: (1..=4)
            .map(|i| {
                vec![
                    ResultCell::Number { value: (i as f64) * 1e-9, prefix: None, units: None },
                    ResultCell::Number { value: (i as f64) * 5e-10, prefix: None, units: None },
                ]
            })
            .collect(),
        footnotes: Vec::new(),
        kind: ResultTabKind::MainSummary,
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds_mv.clone())?;
    doc.add_result_sheet(res)?;
    let gs_h = diag_graph_for_result("g-homo-nano", &ds_mv, SheetId::new("res-homo"), DiagnosticPlotKind::HomoscedasticityPlot)?;
    let sc_h = compile_graph(&gs_h, &doc)?;
    let h_texts = plain_texts(&sc_h);
    assert!(
        h_texts.iter().any(|t| t.contains("P < 0.0001")) && !h_texts.iter().any(|t| t.contains("P = 0.0000")),
        "homoscedasticity badge must format tiny P as `P < 0.0001`: {h_texts:?}"
    );

    // Direct MV dendrogram preserves numeric-coded Label IDs instead of falling back to "Obs 1".
    let mut mv_dendro = MultipleVariablesTable::new(3, 3)?;
    mv_dendro.variables[0].title = String::from("SampleID");
    mv_dendro.variables[0].role = VariableRole::Label;
    mv_dendro.variables[0].cells = vec![Cell::number(101.0), Cell::number(102.0), Cell::number(103.0)].into();
    mv_dendro.variables[1].cells = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(9.0)].into();
    mv_dendro.variables[2].cells = vec![Cell::number(1.5), Cell::number(2.2), Cell::number(8.5)].into();
    let ds_d = DataSheet::new(SheetId::new("mv-dendro"), "Dendro", TableArchetype::MultipleVariables(mv_dendro))?;
    let mut doc_d = ProjectDocument::default();
    doc_d.add_data_sheet(ds_d.clone())?;
    let mut gs_d = GraphSheet::new_uninitialized_for_data(SheetId::new("g-dendro-num"), &ds_d)?;
    gs_d.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram);
    gs_d.spec.multivariate = None;
    let sc_d = compile_graph(&gs_d, &doc_d)?;
    let d_texts = plain_texts(&sc_d);
    assert!(d_texts.iter().any(|t| t == "101") && d_texts.iter().any(|t| t == "102"), "numeric Label IDs must appear on dendrogram: {d_texts:?}");

    // All-empty single-column MV ParameterCorrelationHeatmap must warn empty rather than fabricate r = 1.0.
    let mut mv_empty = MultipleVariablesTable::new(1, 3)?;
    mv_empty.variables[0].title = String::from("EmptyVar");
    let ds_e = DataSheet::new(SheetId::new("mv-empty-corr"), "EmptyCorr", TableArchetype::MultipleVariables(mv_empty))?;
    let mut doc_e = ProjectDocument::default();
    doc_e.add_data_sheet(ds_e.clone())?;
    let mut gs_e = GraphSheet::new_uninitialized_for_data(SheetId::new("g-empty-corr"), &ds_e)?;
    gs_e.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::ParameterCorrelationHeatmap);
    gs_e.spec.multivariate = None;
    let sc_e = compile_graph(&gs_e, &doc_e)?;
    assert!(
        sc_e.warnings.iter().any(|w| w.code == "empty_correlation_heatmap"),
        "all-empty 1-col MV correlation heatmap must emit empty_correlation_heatmap warning: {:?}",
        sc_e.warnings
    );

    // Small-scale Bland-Altman avoids `Bias: 0.00` collapse.
    let mut xy_small = curvebook_doc::XyTable::new(SubcolumnMode::Single, 2, 4)?;
    for r in 0..4 {
        xy_small.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy_small.data_sets[0].cells[r][0] = Cell::number(1e-5 * (r as f64 + 1.0));
        xy_small.data_sets[1].cells[r][0] = Cell::number(1e-5 * (r as f64 + 1.0) + 2e-6 * (r as f64 + 1.0));
    }
    let ds_ba = DataSheet::new(SheetId::new("xy-ba-small"), "BaSmall", TableArchetype::Xy(xy_small))?;
    let mut doc_ba = ProjectDocument::default();
    doc_ba.add_data_sheet(ds_ba.clone())?;
    let mut gs_ba = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ba-small"), &ds_ba)?;
    gs_ba.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman);
    let sc_ba = compile_graph(&gs_ba, &doc_ba)?;
    let ba_texts = plain_texts(&sc_ba);
    assert!(!ba_texts.iter().any(|t| t == "Bias: 0.00"), "small-scale Bland-Altman bias must not collapse to `Bias: 0.00`: {ba_texts:?}");

    // 90% CI forest plot with sub-cent effects labels `(90% CI)` and avoids `0.00 [0.00, 0.00]`.
    let mut spec_f90 = AnalysisSpec::new(
        SheetId::new("res-f90"),
        ds_mv.id.clone(),
        AnalysisKind::GeneralizedLinearModel(GlmSpec { family: GlmFamily::Linear, ..GlmSpec::default() }),
    )?;
    spec_f90.confidence_level = curvebook_math::ConfidenceLevel::from_percent(90.0)?;
    let mut res_f90 = ResultSheet::new(spec_f90)?;
    res_f90.status = ResultStatus::UpToDate;
    res_f90.tabs.push(ResultTab {
        id: String::from("params"),
        title: String::from("Parameters"),
        column_headers: vec![String::from("Estimate"), String::from("90% CI")],
        row_labels: vec![String::from("Study A"), String::from("Study B")],
        rows: vec![
            vec![
                ResultCell::Number { value: 2.5e-4, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(1.0e-4), upper: curvebook_doc::CiBound::Finite(4.0e-4) },
            ],
            vec![
                ResultCell::Number { value: 3.5e-4, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(2.0e-4), upper: curvebook_doc::CiBound::Finite(5.0e-4) },
            ],
        ],
        footnotes: Vec::new(),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
    });
    let mut doc_f90 = ProjectDocument::default();
    doc_f90.add_data_sheet(ds_mv.clone())?;
    doc_f90.add_result_sheet(res_f90)?;
    let gs_f90 = diag_graph_for_result("g-f90", &ds_mv, SheetId::new("res-f90"), DiagnosticPlotKind::ForestPlot)?;
    let sc_f90 = compile_graph(&gs_f90, &doc_f90)?;
    let f90_texts = plain_texts(&sc_f90);
    assert!(f90_texts.iter().any(|t| t == "Effect Estimate (90% CI)"), "expected 90% CI X-axis title: {f90_texts:?}");
    assert!(!f90_texts.iter().any(|t| t.contains("0.00 [0.00, 0.00]")), "small forest effects must not collapse to 0.00: {f90_texts:?}");
    Ok(())
}

#[test]
fn xy_per_subcolumn_qq_with_include_x_column_plots_y_series_not_x() -> TestResult {
    use curvebook_doc::{DescriptiveSpec, SubcolumnAggregation, SubcolumnMode, XyTable};
    use curvebook_stats::column::run_descriptive_analysis;

    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 6)?;
    xy.x_title = String::from("Dose");
    xy.data_sets[0].title = String::from("Response");
    for r in 0..6 {
        xy.x_cells[r][0] = Cell::number(100.0 * (r as f64 + 1.0));
        xy.data_sets[0].cells[r][0] = Cell::number((r as f64) + 1.0);
        xy.data_sets[0].cells[r][1] = Cell::number((r as f64) + 1.5);
    }
    let ds = DataSheet::new(SheetId::new("xy-qq-sub"), "XyQqSub", TableArchetype::Xy(xy))?;
    let desc = DescriptiveSpec { aggregation: SubcolumnAggregation::PerSubcolumn, include_x_column: true, ..DescriptiveSpec::default() };
    let an_spec = AnalysisSpec::new(SheetId::new("res-qq-sub"), ds.id.clone(), AnalysisKind::DescriptiveStats(desc.clone()))?;
    let res = run_descriptive_analysis(&ds, &an_spec, &desc)?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    doc.add_result_sheet(res)?;

    let gs = diag_graph_for_result("g-qq-sub", &ds, SheetId::new("res-qq-sub"), DiagnosticPlotKind::NormalQqPlot)?;
    let sc = compile_graph(&gs, &doc)?;
    let (y_lo, y_hi) = sc.resolved_y_domain.expect("QQ plot must resolve Y domain");
    assert!(y_hi < 20.0, "Q-Q plot must render Y Response:1 (~1..6), not X Dose (100..600): resolved_y_domain=({y_lo}, {y_hi})");
    Ok(())
}

#[test]
fn residuals_vs_predictor_linear_and_nonlinear_weighted_excluded_and_repeated_x() -> TestResult {
    use curvebook_doc::{
        GlmFamily, GlmSpec, GlmWeightSpec, MultipleVariablesTable, NonlinearFitSpec, ResultCell, SubcolumnMode, VariableRole, WeightingScheme,
        XyTable,
    };
    use curvebook_stats::regression::run_glm_analysis;

    // 1. Nonlinear weighted fit with an excluded row and repeated X = 2.0.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 7)?;
    xy.data_sets[0].title = String::from("Signal");
    let raw_pts =
        [(1.0, 2.2, false), (2.0, 4.1, false), (2.0, 4.9, false), (3.0, 6.2, false), (4.0, 8.4, false), (5.0, 99.0, true), (6.0, 11.7, false)];
    for (r, (x, y, excl)) in raw_pts.into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = if excl { Cell::excluded_number(y) } else { Cell::number(y) };
    }
    let ds_nl = DataSheet::new(SheetId::new("ds-nl-rx"), "NlRx", TableArchetype::Xy(xy))?;
    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.weighting = WeightingScheme::RelativeSquare;
    nl.emit_residuals_tab = true;
    let an_nl = AnalysisSpec::new(SheetId::new("res-nl-rx"), ds_nl.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl)))?;
    let fit_res = curvebook_fit::execute_analysis(&an_nl, &ds_nl, &Default::default())?;
    let nl_tab = fit_res.tabs.iter().find(|t| t.id == "nonlinear_residuals").expect("nonlinear_residuals");
    assert_eq!(nl_tab.rows.len(), 6, "excluded row must be omitted by producer");
    assert!(["X", "Observed Y", "Weight"].iter().all(|h| nl_tab.column_headers.iter().any(|c| c == h)), "headers: {:?}", nl_tab.column_headers);
    let x_col = nl_tab.column_headers.iter().position(|h| h == "X").expect("X col");
    let x_vals: Vec<f64> = nl_tab.rows.iter().filter_map(|r| r.get(x_col).and_then(ResultCell::as_f64)).collect();
    assert_eq!(x_vals.iter().filter(|&&x| (x - 2.0).abs() < 1e-12).count(), 2, "repeated X=2 must not collapse");
    assert!(!x_vals.iter().any(|&x| (x - 5.0).abs() < 1e-12), "excluded X=5 must be absent");

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds_nl.clone())?;
    doc.add_result_sheet(fit_res.clone())?;
    // Saved/legacy weighted-fit residual plot (`None`/`None`) keeps raw residuals, Fitted Value X, and user axis title (`F2.11`, `VP4.4`).
    let mut gs_legacy = diag_graph_for_result("g-nl-rx-legacy", &ds_nl, fit_res.id.clone(), DiagnosticPlotKind::ResidualPlot)?;
    gs_legacy.spec.x_axis.title = String::from("Custom Fitted Axis");
    let sc_legacy = compile_graph(&gs_legacy, &doc)?;
    let texts_legacy = plain_texts(&sc_legacy);
    assert_eq!(sc_legacy.plotted_points.len(), 6);
    assert!(texts_legacy.iter().any(|t| t == "Custom Fitted Axis"), "user axis title must be preserved: {texts_legacy:?}");
    assert!(!texts_legacy.iter().any(|t| t.contains("Weighted Residual")), "legacy None must stay raw: {texts_legacy:?}");

    // New weighted-fit residual plot (`Some(Predictor)`, `Some(Weighted)`) uses weighted residuals + predictor X.
    let mut gs_nl = diag_graph_for_result("g-nl-rx", &ds_nl, fit_res.id.clone(), DiagnosticPlotKind::ResidualPlot)?;
    gs_nl.spec.residual_x_axis = Some(curvebook_doc::ResidualPlotXAxis::Predictor);
    gs_nl.spec.residual_y_kind = Some(curvebook_doc::ResidualPlotKind::Weighted);
    let sc_nl = compile_graph(&gs_nl, &doc)?;
    let texts_nl = plain_texts(&sc_nl);
    assert_eq!(sc_nl.plotted_points.len(), 6, "all 6 active rows incl. repeated X must plot");
    assert!(texts_nl.iter().any(|t| t.contains("Predictor (X)")), "expected Predictor (X) title: {texts_nl:?}");
    assert!(texts_nl.iter().any(|t| t.contains("Weighted Residual")), "expected Weighted Residual label: {texts_nl:?}");
    assert!(
        sc_nl
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(s), .. } if s.dash != curvebook_palette::LineDashStyle::Solid)),
        "zero dashed reference line missing"
    );

    // Empty Residuals tab must NOT fall back to raw data columns.
    let mut empty_res = fit_res;
    if let Some(tab) = empty_res.tabs.iter_mut().find(|t| t.id == "nonlinear_residuals") {
        tab.rows.clear();
    }
    let mut doc_empty = ProjectDocument::default();
    doc_empty.add_data_sheet(ds_nl)?;
    doc_empty.add_result_sheet(empty_res)?;
    let sc_empty = compile_graph(&gs_nl, &doc_empty)?;
    assert!(sc_empty.plotted_points.is_empty(), "empty Residuals tab must never fall back to raw columns");

    // 2. Linear GLM weighted single-predictor fit with repeated X = 2.0.
    let mut mv = MultipleVariablesTable::new(3, 6)?;
    for (idx, (title, vals)) in
        [("Dose", vec![1.0, 2.0, 2.0, 3.0, 4.0, 5.0]), ("Response", vec![2.1, 4.0, 4.6, 6.3, 8.1, 10.2]), ("W", vec![1.0, 4.0, 4.0, 2.0, 1.0, 0.5])]
            .into_iter()
            .enumerate()
    {
        mv.variables[idx].title = String::from(title);
        mv.variables[idx].role = VariableRole::Continuous;
        mv.variables[idx].cells = vals.into_iter().map(Cell::number).collect::<Vec<_>>().into();
    }
    let ds_glm = DataSheet::new(SheetId::new("ds-glm-rx"), "GlmRx", TableArchetype::MultipleVariables(mv))?;
    let glm_spec = GlmSpec {
        family: GlmFamily::Linear,
        response_column: 1,
        predictor_columns: vec![0],
        weights: GlmWeightSpec::Column(2),
        ..GlmSpec::default()
    };
    let an_glm = AnalysisSpec::new(SheetId::new("res-glm-rx"), ds_glm.id.clone(), AnalysisKind::GeneralizedLinearModel(glm_spec.clone()))?;
    let glm_res = run_glm_analysis(&ds_glm, &an_glm, &glm_spec)?;
    let glm_tab = glm_res.tabs.iter().find(|t| t.id == "glm-linear-residuals").expect("glm-linear-residuals");
    assert!(
        ["X", "Weight", "Weighted Residual"].iter().all(|h| glm_tab.column_headers.iter().any(|c| c == h)),
        "glm headers: {:?}",
        glm_tab.column_headers
    );
    assert_eq!(glm_tab.rows.len(), 6);
    doc.add_data_sheet(ds_glm.clone())?;
    doc.add_result_sheet(glm_res.clone())?;
    let mut gs_glm = diag_graph_for_result("g-glm-rx", &ds_glm, glm_res.id, DiagnosticPlotKind::ResidualPlot)?;
    gs_glm.spec.residual_x_axis = Some(curvebook_doc::ResidualPlotXAxis::Predictor);
    gs_glm.spec.residual_y_kind = Some(curvebook_doc::ResidualPlotKind::Weighted);
    let sc_glm = compile_graph(&gs_glm, &doc)?;
    let texts_glm = plain_texts(&sc_glm);
    assert_eq!(sc_glm.plotted_points.len(), 6, "all 6 GLM rows incl. repeated X must plot");
    assert!(texts_glm.iter().any(|t| t == "Dose"), "expected predictor variable title 'Dose' on GLM: {texts_glm:?}");
    assert!(texts_glm.iter().any(|t| t.contains("Weighted Residual")), "expected Weighted Residual on GLM: {texts_glm:?}");
    Ok(())
}
