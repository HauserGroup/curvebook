//! Round-2 `honest-methods` guard tests for chart honesty (`F60`, `F69`, `F72`, `F73`, `F74`).

use curvebook_chart::{
    ChartScene, FillPaint, PathCmd, ScenePrimitive, compile_graph, nested_graph_unit_summary, scales::dispersion_caption_for_graph,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CartesianOrientation, Cell, ConfidenceLevel, DataSheet, DiagnosticPlotKind, ErrorBarMetric, ErrorBarSpec,
    EstimationEffectSize, GraphKind, GraphSheet, GraphicalDataObject, MultiplicityMethod, MultiplicitySpec, MultivariatePlotMode, OneWayAnovaSpec,
    OneWayMethod, PairwiseComparisonRecord, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SubcolumnMode, SummaryMeasure,
    TableArchetype, TwoGroupMethod, TwoGroupSpec, VariableRole, XColumnMode, XyTable,
};
use curvebook_palette::{LineDashStyle, Rgba8};

use super::{
    assert_no_violations, base_mv_enc, build_mv_sheet, build_nested_sheet, doc_session, exec_spec, find_dispersion_scene_text, push_if_missing,
    push_if_present, scene_text_strings,
};
use crate::common::col_sheet;

fn find_dashed_horizontal_line_y(scene: &ChartScene) -> Option<f64> {
    scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Path { path, fill: None, stroke: Some(st), .. } if st.dash == LineDashStyle::Dashed => {
            if let [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] = path.commands.as_slice()
                && (p0.y - p1.y).abs() < 1e-6
                && (p1.x - p0.x).abs() > 10.0
            {
                Some(p0.y)
            } else {
                None
            }
        }
        _ => None,
    })
}

fn find_black_marker_center_y_in_bottom_half(scene: &ChartScene) -> Option<f64> {
    let mid_y = scene.height_pt * 0.45;
    scene.primitives.iter().rev().find_map(|p| match p {
        ScenePrimitive::Path { path, fill: Some(fill), .. } if *fill == FillPaint::solid(Rgba8::BLACK) => {
            let mut y_min = f64::INFINITY;
            let mut y_max = f64::NEG_INFINITY;
            for cmd in &path.commands {
                match *cmd {
                    PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) | PathCmd::CubicTo { to: pt, .. } | PathCmd::QuadTo { to: pt, .. } => {
                        y_min = y_min.min(pt.y);
                        y_max = y_max.max(pt.y);
                    }
                    PathCmd::Close => {}
                }
            }
            let cy = 0.5 * (y_min + y_max);
            (cy.is_finite() && cy > mid_y && (y_max - y_min) > 2.0 && (y_max - y_min) < 20.0).then_some(cy)
        }
        _ => None,
    })
}

fn find_tick_y_in_bottom_half(scene: &ChartScene, target: f64) -> Option<f64> {
    let mid_y = scene.height_pt * 0.52;
    scene.primitives.iter().rev().find_map(|p| match p {
        ScenePrimitive::Text(t) if t.anchor_pt.y >= mid_y => {
            let norm = t.rich.plain_text().trim().replace('\u{2212}', "-");
            let val: f64 = norm.parse().ok()?;
            ((val - target).abs() < 1e-6).then_some(t.anchor_pt.y)
        }
        _ => None,
    })
}

#[test]
fn honest_models_f60_and_f72_volcano_unadjusted_p_and_posthoc_threshold_honesty() {
    let mut violations = Vec::new();
    let ds_mv = build_mv_sheet(
        "f60-volc-mv",
        "Omics Unadj",
        &[
            ("log2FC", None, vec![-2.0, -0.5, 1.5, 2.5].into_iter().map(Cell::number).collect()),
            ("-log10(unadjusted P)", None, vec![3.0, 0.4, 2.2, 4.1].into_iter().map(Cell::number).collect()),
            ("Unadjusted P", None, vec![0.001, 0.4, 0.006, 0.0001].into_iter().map(Cell::number).collect()),
            ("-log10(adj. P)", None, vec![2.8, 0.3, 1.9, 3.7].into_iter().map(Cell::number).collect()),
            ("-log10(q)", None, vec![2.5, 0.2, 1.7, 3.4].into_iter().map(Cell::number).collect()),
        ],
    );
    let ds_col = col_sheet(
        "f72-col",
        "Groups",
        &[("Ctrl", &[10.0, 11.0, 10.5, 9.8, 10.2]), ("Low", &[12.0, 13.0, 12.5, 11.8, 12.2]), ("Hi", &[18.0, 19.0, 18.5, 17.8, 18.2])],
    );
    let session = doc_session("F60 F72", vec![ds_mv, ds_col]);
    let mut doc = session.document().clone();

    // 1. F60: "-log10(unadjusted P)" and "Unadjusted P" must label "-log10(P)" (not "-log10(adj. P)").
    let mv_ds = doc.data_sheet(&SheetId::new("f60-volc-mv")).expect("mv").clone();
    for (y_col, expected, banned) in [
        (1_usize, "-log10(P)", Some("-log10(adj. P)")),
        (2_usize, "-log10(P)", Some("-log10(adj. P)")),
        (3_usize, "-log10(adj. P)", None),
        (4_usize, "-log10(q)", None),
    ] {
        let mut gv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f60-mv"), &mv_ds).expect("gv");
        gv.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
        gv.spec.y_axis.title.clear();
        gv.spec.multivariate = Some(base_mv_enc(y_col));
        let tx = scene_text_strings(&compile_graph(&gv, &doc).expect("compile mv"));
        if !tx.iter().any(|t| t == expected) {
            violations.push(format!("[f60-mv-col{y_col}] expected Y-axis `{expected}`, got {tx:?}"));
        }
        if let Some(bad) = banned
            && tx.iter().any(|t| t == bad)
        {
            violations.push(format!("[f60-mv-col{y_col}] unadjusted header mislabeled as `{bad}`: {tx:?}"));
        }
    }

    // F60 ResultTab fallback with "Unadjusted P" column header must select raw P (not adj. P).
    let mut rs_unadj = ResultSheet::new(
        AnalysisSpec::new(
            "res-f60-tab-unadj",
            "f72-col",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, threshold: 0.05, ..Default::default() },
                ..Default::default()
            }),
        )
        .expect("spec"),
    )
    .expect("rs");
    rs_unadj.status = ResultStatus::UpToDate;
    rs_unadj.tabs.push(ResultTab {
        id: String::from("mc"),
        title: String::from("Multiple Comparisons"),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec![String::from("Mean Diff."), String::from("Unadjusted P")],
        row_labels: vec![String::from("Skipped"), String::from("Low vs Ctrl"), String::from("Hi vs Ctrl")],
        rows: vec![
            vec![ResultCell::Text(String::from("N/A")), ResultCell::Text(String::from("N/A"))],
            vec![
                ResultCell::Number { value: 2.0, prefix: None, units: None },
                ResultCell::PValue { raw: 0.02, formatted: String::from("0.020"), stars: String::from("*") },
            ],
            vec![
                ResultCell::Number { value: 8.0, prefix: None, units: None },
                ResultCell::PValue { raw: 0.001, formatted: String::from("0.001"), stars: String::from("***") },
            ],
        ],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(rs_unadj).expect("add unadj");
    let col_ds = doc.data_sheet(&SheetId::new("f72-col")).expect("col").clone();
    let mut gv_unadj = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f60-tab"), &col_ds).expect("gv_unadj");
    gv_unadj.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gv_unadj.spec.primary_source_sheet_id = SheetId::new("res-f60-tab-unadj");
    gv_unadj.spec.y_axis.title.clear();
    let tx_unadj = scene_text_strings(&compile_graph(&gv_unadj, &doc).expect("compile tab"));
    if !tx_unadj.iter().any(|t| t == "-log10(P)") || tx_unadj.iter().any(|t| t == "-log10(adj. P)") {
        violations.push(format!("[f60-tab-unadj] Unadjusted P tab mislabeled: {tx_unadj:?}"));
    }

    // 2. F72: Non-MultipleRowTTests post-hoc volcano dashed threshold line must match executed Q or alpha.
    // Case A: OneWayAnova FDR Q = 0.10 -> threshold line at -log10(0.10) = 1.0, so q = 0.08 (-log10 = 1.097) is ABOVE line (smaller screen Y).
    let mut rs_fdr10 = ResultSheet::new(
        AnalysisSpec::new(
            "res-f72-fdr10",
            "f72-col",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.10, ..Default::default() },
                ..Default::default()
            }),
        )
        .expect("fdr10"),
    )
    .expect("rs");
    rs_fdr10.status = ResultStatus::UpToDate;
    rs_fdr10.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("Low vs Ctrl"),
        label_b: String::from("Ctrl"),
        raw_p_or_q: 0.08,
        significant: true,
        is_fdr_q: true,
        estimate_diff: Some(2.0),
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    doc.add_result_sheet(rs_fdr10).expect("add fdr10");
    let mut gv_fdr10 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f72-fdr10"), &col_ds).expect("gv");
    gv_fdr10.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gv_fdr10.spec.primary_source_sheet_id = SheetId::new("res-f72-fdr10");
    let sc_fdr10 = compile_graph(&gv_fdr10, &doc).expect("compile fdr10");
    let line_y_fdr10 = find_dashed_horizontal_line_y(&sc_fdr10);
    let pt_y_fdr10 = sc_fdr10.plotted_points.first().map(|p| p.center_pt.y);
    match (line_y_fdr10, pt_y_fdr10) {
        (Some(ly), Some(py)) if py < ly => {}
        other => violations.push(format!("[f72-fdr10] expected q=0.08 point ABOVE Q=0.10 dashed line (py < ly), got {other:?}")),
    }

    // Case B: OneWayAnova 99% CI FWER (alpha = 0.01, default threshold = 0.05) -> threshold line at 2.0, so p = 0.03 (1.523) is BELOW line (larger screen Y).
    let mut spec_fwer99 = AnalysisSpec::new(
        "res-f72-fwer99",
        "f72-col",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, threshold: 0.05, ..Default::default() },
            ..Default::default()
        }),
    )
    .expect("fwer99");
    spec_fwer99.confidence_level = ConfidenceLevel::PERCENT_99;
    let mut rs_fwer99 = ResultSheet::new(spec_fwer99).expect("rs");
    rs_fwer99.status = ResultStatus::UpToDate;
    rs_fwer99.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("Low vs Ctrl"),
        label_b: String::from("Ctrl"),
        raw_p_or_q: 0.03,
        significant: false,
        is_fdr_q: false,
        estimate_diff: Some(2.0),
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    doc.add_result_sheet(rs_fwer99).expect("add fwer99");
    let mut gv_fwer99 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f72-fwer99"), &col_ds).expect("gv");
    gv_fwer99.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    gv_fwer99.spec.primary_source_sheet_id = SheetId::new("res-f72-fwer99");
    let sc_fwer99 = compile_graph(&gv_fwer99, &doc).expect("compile fwer99");
    let line_y_fwer99 = find_dashed_horizontal_line_y(&sc_fwer99);
    let pt_y_fwer99 = sc_fwer99.plotted_points.first().map(|p| p.center_pt.y);
    match (line_y_fwer99, pt_y_fwer99) {
        (Some(ly), Some(py)) if py > ly => {}
        other => violations.push(format!("[f72-fwer99] expected p=0.03 point BELOW alpha=0.01 dashed line (py > ly), got {other:?}")),
    }

    assert_no_violations("honest_models_f60_and_f72", &violations);
}

#[test]
fn honest_models_f69_f73_and_f74_estimation_and_dispersion_honesty() {
    let mut violations = Vec::new();

    // 1. F69: Cumming CliffsDelta on completely separated groups plots delta = +1.0 / -1.0 (NOT raw median diff 0.3).
    let ds_sep_pos = col_sheet("f69-pos", "SepPos", &[("Control", &[1.0, 1.1, 1.2, 1.15]), ("Treated", &[1.3, 1.4, 1.5, 1.45])]);
    let ds_sep_neg = col_sheet("f69-neg", "SepNeg", &[("Control", &[1.3, 1.4, 1.5, 1.45]), ("Treated", &[1.0, 1.1, 1.2, 1.15])]);
    // 2. F73: Outlier-heavy 2-group data where arithmetic mean diff (~14.1) != trimmed mean / median diff (~2.0).
    let ds_out = col_sheet(
        "f73-out",
        "OutlierArms",
        &[("Ctrl", &[10.0, 10.5, 11.0, 11.5, 12.0, 12.5, 13.0]), ("Drug", &[11.6, 12.8, 12.7, 13.9, 13.6, 14.9, 100.0])],
    );
    // 3. F74: Multi-series Column, Nested, MV CategoricalSummary, XY MeanSd+CI, and XY X-only small-n.
    let ds_col_f74 = col_sheet("f74-col", "Col74", &[("A", &[10.0, 11.0, 12.0, 13.0, 14.0]), ("B", &[20.0, 21.0, 22.0, 23.0, 24.0])]);
    let ds_nest_f74 = build_nested_sheet(
        "f74-nest",
        "Nest74",
        "Mouse",
        "Well",
        &[("A", &[&[10.0, 11.0], &[12.0, 13.0], &[14.0, 15.0], &[16.0, 17.0]]), ("B", &[&[20.0, 21.0], &[22.0, 23.0], &[24.0, 25.0], &[26.0, 27.0]])],
    );
    let ds_mv_f74 = build_mv_sheet(
        "f74-mv",
        "Mv74",
        &[
            ("Grp", Some(VariableRole::Categorical), vec!["A", "A", "A", "A", "B", "B", "B", "B"].into_iter().map(Cell::text).collect()),
            ("Val", None, vec![10.0, 11.0, 12.0, 13.0, 20.0, 21.0, 22.0, 23.0].into_iter().map(Cell::number).collect()),
        ],
    );
    let mut xy_msd = XyTable::new(SubcolumnMode::RawReplicates(4), 1, 2).expect("xy");
    xy_msd.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd };
    xy_msd.x_cells = vec![vec![Cell::number(1.0), Cell::number(0.2)], vec![Cell::number(5.0), Cell::number(0.3)]].into();
    xy_msd.data_sets[0].title = String::from("Y");
    xy_msd.data_sets[0].cells =
        vec![[10.0, 11.0, 12.0, 13.0].into_iter().map(Cell::number).collect(), [20.0, 21.0, 22.0, 23.0].into_iter().map(Cell::number).collect()]
            .into();
    let ds_xy_msd = DataSheet::new(SheetId::new("f74-xy-msd"), "XyMsd", TableArchetype::Xy(xy_msd)).expect("ds");

    let mut xy_xonly = XyTable::new(SubcolumnMode::RawReplicates(5), 1, 2).expect("xy");
    xy_xonly.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(3) };
    xy_xonly.x_cells =
        vec![vec![Cell::number(1.0), Cell::number(1.1), Cell::number(1.2)], vec![Cell::number(5.0), Cell::number(5.1), Cell::empty()]].into();
    xy_xonly.data_sets[0].title = String::from("Y");
    xy_xonly.data_sets[0].cells = vec![
        [10.0, 11.0, 12.0, 13.0, 14.0].into_iter().map(Cell::number).collect(),
        [20.0, 21.0, 22.0, 23.0, 24.0].into_iter().map(Cell::number).collect(),
    ]
    .into();
    let ds_xy_xonly = DataSheet::new(SheetId::new("f74-xy-xonly"), "XyXOnly", TableArchetype::Xy(xy_xonly)).expect("ds");

    let mut session = doc_session("F69 F73 F74", vec![ds_sep_pos, ds_sep_neg, ds_out, ds_col_f74, ds_nest_f74, ds_mv_f74, ds_xy_msd, ds_xy_xonly]);

    // Check F69: separated groups must plot Cliff's delta at +1.0 / -1.0 (aligned with "1" / "-1" tick, far from "0").
    for (sid, target_val) in [("f69-pos", 1.0_f64), ("f69-neg", -1.0_f64)] {
        let ds = session.document().data_sheet(&SheetId::new(sid)).expect("sep");
        let mut g = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{sid}")), ds).expect("g");
        g.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
        g.spec.estimation.effect_size = EstimationEffectSize::CliffsDelta;
        let sc = compile_graph(&g, session.document()).expect("compile cliffs");
        let tx = scene_text_strings(&sc).join(" | ");
        push_if_missing(&mut violations, sid, "scene", &tx, "Cliff's \u{03b4}", "expected Cliff's delta axis");
        let marker_y = find_black_marker_center_y_in_bottom_half(&sc);
        let tick0_y = find_tick_y_in_bottom_half(&sc, 0.0);
        let tick1_y = find_tick_y_in_bottom_half(&sc, target_val);
        match (marker_y, tick0_y, tick1_y) {
            (Some(my), Some(y0), Some(y1)) if (my - y1).abs() < (y1 - y0).abs() * 0.15 => {}
            other => violations.push(format!("[{sid}] Cliff's delta marker must sit near `{target_val}` tick (not 0.3 median diff): {other:?}")),
        }
    }

    // Check F73: Horizontal EstimationPlot linked to YuenT / PairedYuenT / PairedSignTest / ShiftFunction.
    let out_ds = session.document().data_sheet(&SheetId::new("f73-out")).expect("out").clone();
    for (rid, method, expect_title, ban_title) in [
        ("res-f73-yuen", TwoGroupMethod::YuenT, "Trimmed mean difference", "Mean difference"),
        ("res-f73-pyuen", TwoGroupMethod::PairedYuenT, "Paired trimmed mean diff.", "Paired mean difference"),
        ("res-f73-sign", TwoGroupMethod::PairedSignTest, "Paired median difference", "Paired mean difference"),
        ("res-f73-shift", TwoGroupMethod::ShiftFunction, "Median difference", "Mean difference"),
    ] {
        let spec = AnalysisSpec::new(rid, "f73-out", AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() })).expect("spec");
        let _ = exec_spec(&mut session, &spec);
        let mut g = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{rid}")), &out_ds).expect("g");
        g.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
        g.spec.orientation = CartesianOrientation::Horizontal;
        g.spec.primary_source_sheet_id = SheetId::new(rid);
        let sc = compile_graph(&g, session.document()).expect("compile horiz est");
        let tx = scene_text_strings(&sc);
        let joined = tx.join(" | ");
        push_if_missing(&mut violations, rid, "horiz_est", &joined, expect_title, "horizontal estimation plot must match linked estimator");
        push_if_present(&mut violations, rid, "horiz_est", &joined, ban_title, "horizontal estimation plot fell back to arithmetic mean");
        if tx.iter().any(|t| t == "15" || t == "20") {
            violations.push(format!("[{rid}] horizontal estimation axis expanded to arithmetic outlier mean (~14): {tx:?}"));
        }
    }

    // Check F74a: Multi-series Column (Mean+SD + Median+SEM), Nested (Mean+SD + Median+SEM), MV CategoricalSummary (Median+SD), XY (MeanSd X+CI + Raw Y+SD).
    let doc = session.document();
    let col74 = doc.data_sheet(&SheetId::new("f74-col")).expect("col74");
    let mut g_col = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f74-col"), col74).expect("g_col");
    g_col.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Mean,
        fill_color: Rgba8::rgb(100, 140, 180),
        border_color: Rgba8::BLACK,
        border_width_pt: 0.75,
        replicate_overlay: None,
    };
    g_col.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    g_col.spec.series[1].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Median,
        fill_color: Rgba8::rgb(180, 120, 100),
        border_color: Rgba8::BLACK,
        border_width_pt: 0.75,
        replicate_overlay: None,
    };
    g_col.spec.series[1].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sem, ..ErrorBarSpec::default() });
    let cap_col = dispersion_caption_for_graph(&g_col.spec, doc).unwrap_or_default();
    let sc_col = compile_graph(&g_col, doc).expect("compile f74-col");
    let sc_col_tx = scene_text_strings(&sc_col);
    let sc_col_cap = find_dispersion_scene_text(&sc_col_tx).unwrap_or("");
    for (surf, txt) in [("dispersion", cap_col.as_str()), ("scene", sc_col_cap)] {
        push_if_missing(&mut violations, "f74-col-incompat", surf, txt, "SD", "compatible Mean+SD must remain labeled");
        push_if_present(&mut violations, "f74-col-incompat", surf, txt, "SEM", "incompatible Median+SEM must not be labeled");
    }

    let nest74 = doc.data_sheet(&SheetId::new("f74-nest")).expect("nest74");
    let TableArchetype::Nested(ref nest_tbl) = nest74.archetype else { panic!("expected nested") };
    let mut g_nest = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f74-nest"), nest74).expect("g_nest");
    g_nest.spec.series[0].gdo =
        GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Mean, marker: Default::default(), show_crossbar: true };
    g_nest.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    g_nest.spec.series[1].gdo =
        GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Median, marker: Default::default(), show_crossbar: true };
    g_nest.spec.series[1].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sem, ..ErrorBarSpec::default() });
    let nest_sum = nested_graph_unit_summary(&g_nest, nest_tbl).unwrap_or_default();
    push_if_missing(&mut violations, "f74-nest-incompat", "nested", &nest_sum, "SD", "compatible nested Mean+SD must remain labeled");
    push_if_present(&mut violations, "f74-nest-incompat", "nested", &nest_sum, "SEM", "incompatible nested Median+SEM must not be labeled");

    let mv74 = doc.data_sheet(&SheetId::new("f74-mv")).expect("mv74");
    let mut g_mv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f74-mv"), mv74).expect("g_mv");
    g_mv.spec.kind = GraphKind::MultipleVariables;
    let mut enc = base_mv_enc(1);
    enc.plot_mode = MultivariatePlotMode::CategoricalSummary {
        gdo: GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Median, marker: Default::default(), show_crossbar: true },
        y_error_bars: Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() }),
    };
    g_mv.spec.multivariate = Some(enc);
    if let Some(cap_mv) = dispersion_caption_for_graph(&g_mv.spec, doc) {
        violations.push(format!("[f74-mv-incompat] CategoricalSummary Median+SD must emit None, got `{cap_mv}`"));
    }

    let xy_msd_ds = doc.data_sheet(&SheetId::new("f74-xy-msd")).expect("xy_msd");
    let mut g_msd = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f74-msd"), xy_msd_ds).expect("g_msd");
    g_msd.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    g_msd.spec.series[0].x_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, ..ErrorBarSpec::default() });
    let cap_msd = dispersion_caption_for_graph(&g_msd.spec, doc).unwrap_or_default();
    let sc_msd = compile_graph(&g_msd, doc).expect("compile msd");
    let sc_msd_tx = scene_text_strings(&sc_msd);
    let sc_msd_cap = find_dispersion_scene_text(&sc_msd_tx).unwrap_or("");
    for (surf, txt) in [("dispersion", cap_msd.as_str()), ("scene", sc_msd_cap)] {
        push_if_missing(&mut violations, "f74-xy-msd", surf, txt, "SD", "compatible Y SD must remain labeled");
        push_if_present(&mut violations, "f74-xy-msd", surf, txt, "95% CI", "incompatible MeanSd X 95% CI must not be labeled");
    }

    // Check F74b: XY drawing Y 95% CI for all rows while omitting X 95% CI (n_x <= 3) clarifies "X 95% CI not drawn".
    let xy_xonly_ds = doc.data_sheet(&SheetId::new("f74-xy-xonly")).expect("xy_xonly");
    let mut g_xonly = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f74-xonly"), xy_xonly_ds).expect("g_xonly");
    g_xonly.spec.series[0].y_error_bars = Some(ErrorBarSpec::default());
    g_xonly.spec.series[0].x_error_bars = Some(ErrorBarSpec::default());
    let cap_xonly = dispersion_caption_for_graph(&g_xonly.spec, doc).unwrap_or_default();
    let sc_xonly = compile_graph(&g_xonly, doc).expect("compile xonly");
    let sc_xonly_tx = scene_text_strings(&sc_xonly);
    let sc_xonly_cap = find_dispersion_scene_text(&sc_xonly_tx).unwrap_or("");
    for (surf, txt) in [("dispersion", cap_xonly.as_str()), ("scene", sc_xonly_cap)] {
        push_if_missing(&mut violations, "f74-xy-xonly", surf, txt, "X 95% CI not drawn for 2 points", "XY X-only omission must clarify X 95% CI");
        push_if_present(&mut violations, "f74-xy-xonly", surf, txt, "Error bars: 95% CI (not drawn", "must not imply Y 95% CI was omitted");
    }

    assert_no_violations("honest_models_f69_f73_and_f74", &violations);
}
