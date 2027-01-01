//! Semantic `ChartScene` fidelity assertions guarding data-to-visual correctness
//! on pre-raster vector primitives and metadata (`R28.19`).

use curvebook_chart::{ChartScene, PathCmd, PointPt, RectPt, ScenePrimitive, compile_graph, compile_layout, preflight_check_scene};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AxisScale, BracketLabelMode, BracketStyle, CartesianOrientation, Cell, ColumnDesignHint, ColumnTable,
    ConnectingLineStyle, DataSheet, DiagnosticPlotKind, DifferenceDirection, ErrorBarMetric, ErrorBarSpec, FigureCanvasPreset, GraphKind, GraphSheet,
    GraphicalDataObject, GroupedArrangement, GroupedTable, LayoutItem, LayoutSheet, LayoutSpec, LineConnectionKind, PageOrientation,
    PairwiseBracketSpec, PairwiseComparisonRecord, PhysicalUnit, PointStyleOverride, ProjectDocument, ResultSheet, ResultStatus, SheetId, SizePt,
    SubcolumnMode, SummaryMeasure, TableArchetype, TwoGroupMethod, TwoGroupSpec, XyTable,
};
use curvebook_palette::{LineDashStyle, MarkerStyle, Rgba8};

use crate::common::{TestResult, all_points_finite, assert_all_primitives_finite, col_sheet, doc_with_sheets, graph_for, scene_texts};

/// Extract all 2-point line segments from stroked primitives matching `color`.
fn stroked_segments_with_color(scene: &ChartScene, color: Rgba8, require_clip: bool) -> Vec<(PointPt, PointPt)> {
    let mut out = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip } = prim
            && st.color == color
            && (!require_clip || clip.is_some())
        {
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
                    _ => cur = None,
                }
            }
        }
    }
    out
}

/// Extract axis-aligned filled rectangle primitives inside the plot area (bars).
fn plotted_bar_rects(scene: &ChartScene) -> Vec<RectPt> {
    let mut bars = Vec::new();
    let pr = scene.plot_rect_pt;
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } = prim
            && path.commands.len() == 5
            && matches!(path.commands.last(), Some(PathCmd::Close))
        {
            let pts: Vec<PointPt> = path
                .commands
                .iter()
                .filter_map(|c| match *c {
                    PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(p),
                    _ => None,
                })
                .collect();
            if pts.len() == 4 {
                let min_x = pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
                let max_x = pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
                let min_y = pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
                let max_y = pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
                let w = max_x - min_x;
                let h = max_y - min_y;
                if w > 3.0 && h > 3.0 && min_x >= pr.x - 1.0 && max_x <= pr.right() + 1.0 && min_y >= pr.y - 1.0 && max_y <= pr.bottom() + 1.0 {
                    bars.push(RectPt::new(min_x, min_y, w, h));
                }
            }
        }
    }
    bars
}

/// Extract square/half-tick bracket geometries `(x_lo, x_hi, bar_y)` from unclipped black 4-point bracket paths.
fn extract_square_brackets(scene: &ChartScene) -> Vec<(f64, f64, f64)> {
    let mut out = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: None } = prim
            && st.color == Rgba8::BLACK
            && let [PathCmd::MoveTo(p0), PathCmd::LineTo(p1), PathCmd::LineTo(p2), PathCmd::LineTo(p3)] = path.commands.as_slice()
            && (p0.x - p1.x).abs() < 1e-6
            && (p2.x - p3.x).abs() < 1e-6
            && (p1.y - p2.y).abs() < 1e-6
            && p0.y > p1.y + 1.0
            && p3.y > p2.y + 1.0
        {
            out.push((p1.x.min(p2.x), p1.x.max(p2.x), p1.y));
        }
    }
    out
}

/// Count filled marker primitives clipped to the plot area.
fn count_clipped_marker_fills(scene: &ChartScene, color: Rgba8) -> usize {
    scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(f), clip: Some(_), .. } if f.color == color)).count()
}

// ============================================================================
// 1. Pairwise Comparison Brackets: Named Bar Center Alignment & Effective Alpha
// ============================================================================

#[test]
fn bracket_endpoints_align_with_named_bar_centers_and_stars_reflect_effective_alpha() -> TestResult {
    let ds = col_sheet(
        "d-brk",
        "Dose Response",
        &[("Vehicle", &[10.0, 11.0, 12.0]), ("Low Dose", &[16.0, 17.0, 18.0]), ("Mid Dose", &[22.0, 23.0, 24.0]), ("High Dose", &[30.0, 31.0, 32.0])],
    )?;

    let build_result = |threshold: f64, p_mid: f64, sig_mid: bool, p_high: f64, sig_high: bool| -> TestResult<ResultSheet> {
        let mut anova = curvebook_doc::OneWayAnovaSpec::default();
        anova.multiplicity.threshold = threshold;
        let mut spec = AnalysisSpec::new(SheetId::new("r-anova"), ds.id.clone(), AnalysisKind::OneWayAnova(anova))?;
        spec.confidence_level = curvebook_doc::ConfidenceLevel::from_percent((1.0 - threshold) * 100.0)?;
        let mut rs = ResultSheet::new(spec)?;
        rs.status = ResultStatus::UpToDate;
        rs.pairwise_comparisons = vec![
            PairwiseComparisonRecord {
                group_a: 0,
                group_b: 2,
                label_a: String::from("Vehicle"),
                label_b: String::from("Mid Dose"),
                raw_p_or_q: p_mid,
                is_fdr_q: false,
                significant: sig_mid,
                estimate_diff: Some(-12.0),
                ci_lower: None,
                ci_upper: None,
                ci_coverage: None,
                standard_error: None,
            },
            PairwiseComparisonRecord {
                group_a: 0,
                group_b: 3,
                label_a: String::from("Vehicle"),
                label_b: String::from("High Dose"),
                raw_p_or_q: p_high,
                is_fdr_q: false,
                significant: sig_high,
                estimate_diff: Some(-20.0),
                ci_lower: None,
                ci_upper: None,
                ci_coverage: None,
                standard_error: None,
            },
        ];
        Ok(rs)
    };

    // Case A: alpha = 0.05 -> p = 0.03 is significant ("*"), p = 0.005 is significant ("**").
    let rs_05 = build_result(0.05, 0.03, true, 0.005, true)?;
    let doc_05 = doc_with_sheets(vec![ds.clone()], vec![rs_05.clone()])?;

    let mut gs = graph_for("g-brk", &ds, ds.id.clone(), GraphKind::Column)?;
    for s in &mut gs.spec.series {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgb(64, 128, 192),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: None,
        };
    }
    gs.spec.comparisons = vec![
        PairwiseBracketSpec {
            result_sheet_id: SheetId::new("r-anova"),
            group_a: 0,
            group_b: 2,
            label_mode: BracketLabelMode::SummaryStars,
            style: BracketStyle::Square,
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 8.5,
            bracket_step_pt: Some(14.0),
            cells: None,
        },
        PairwiseBracketSpec {
            result_sheet_id: SheetId::new("r-anova"),
            group_a: 0,
            group_b: 3,
            label_mode: BracketLabelMode::SummaryStars,
            style: BracketStyle::Square,
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 8.5,
            bracket_step_pt: Some(14.0),
            cells: None,
        },
    ];

    let scene_05 = compile_graph(&gs, &doc_05)?;
    assert_all_primitives_finite(&scene_05);
    assert!(scene_05.warnings.is_empty(), "unexpected warnings: {:?}", scene_05.warnings);

    let mut bars = plotted_bar_rects(&scene_05);
    bars.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(bars.len(), 4, "expected 4 plotted column bars, got {}", bars.len());
    let bar_centers: Vec<f64> = bars.iter().map(|r| r.center().x).collect();

    let mut brackets = extract_square_brackets(&scene_05);
    brackets.sort_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
    assert_eq!(brackets.len(), 2, "expected 2 square brackets, got {brackets:?}");

    // Shorter span: Vehicle (0) vs Mid Dose (2)
    let (lo0, hi0, y0) = brackets[0];
    assert!(
        (lo0 - bar_centers[0]).abs() < 1e-2 && (hi0 - bar_centers[2]).abs() < 1e-2,
        "Vehicle vs Mid Dose bracket [{lo0:.2}, {hi0:.2}] must match bar centers [{:.2}, {:.2}]",
        bar_centers[0],
        bar_centers[2]
    );
    // Wider span: Vehicle (0) vs High Dose (3), stacked strictly above inner bracket
    let (lo1, hi1, y1) = brackets[1];
    assert!(
        (lo1 - bar_centers[0]).abs() < 1e-2 && (hi1 - bar_centers[3]).abs() < 1e-2,
        "Vehicle vs High Dose bracket [{lo1:.2}, {hi1:.2}] must match bar centers [{:.2}, {:.2}]",
        bar_centers[0],
        bar_centers[3]
    );
    assert!(y1 < y0, "outer bracket y={y1:.2} must stack above inner bracket y={y0:.2}");

    // Verify star labels sit at bracket midpoints and reflect alpha=0.05 thresholds.
    let expected_mid_05 = rs_05.analysis.p_value_format.stars_at_alpha(0.03, 0.05);
    let expected_high_05 = rs_05.analysis.p_value_format.stars_at_alpha(0.005, 0.05);
    assert_eq!(expected_mid_05, "*");
    assert_eq!(expected_high_05, "**");

    let mid0 = 0.5 * (lo0 + hi0);
    let mid1 = 0.5 * (lo1 + hi1);
    assert!(
        scene_05.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Text(t) if t.rich.plain_text() == expected_mid_05 && (t.anchor_pt.x - mid0).abs() < 1e-2
        )),
        "expected '{expected_mid_05}' centered at Vehicle..Mid midpoint {mid0:.2}"
    );
    assert!(
        scene_05.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Text(t) if t.rich.plain_text() == expected_high_05 && (t.anchor_pt.x - mid1).abs() < 1e-2
        )),
        "expected '{expected_high_05}' centered at Vehicle..High midpoint {mid1:.2}"
    );

    // Case B: tighten effective alpha to 0.01 -> p=0.03 becomes "ns", p=0.005 downgrades from "**" to "*".
    let rs_01 = build_result(0.01, 0.03, false, 0.005, true)?;
    let doc_01 = doc_with_sheets(vec![ds.clone()], vec![rs_01.clone()])?;
    let scene_01 = compile_graph(&gs, &doc_01)?;
    assert_all_primitives_finite(&scene_01);

    let expected_high_01 = rs_01.analysis.p_value_format.stars_at_alpha(0.005, 0.01);
    assert_eq!(expected_high_01, "*");
    assert!(
        scene_01.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Text(t) if t.rich.plain_text() == "ns" && (t.anchor_pt.x - mid0).abs() < 1e-2
        )),
        "at alpha=0.01, p=0.03 must render 'ns' at midpoint {mid0:.2}"
    );
    assert!(
        scene_01.primitives.iter().any(|p| matches!(
            p,
            ScenePrimitive::Text(t) if t.rich.plain_text() == expected_high_01 && (t.anchor_pt.x - mid1).abs() < 1e-2
        )),
        "at alpha=0.01, p=0.005 must render '{expected_high_01}' at midpoint {mid1:.2}"
    );
    assert!(
        !scene_01.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "**")),
        "at alpha=0.01, p=0.005 must not keep alpha=0.05 '**' label"
    );

    // Case C: excluding all observations in "Low Dose" removes its bar and shifts remaining bars;
    // brackets must track the new named bar centers for Vehicle, Mid Dose, and High Dose rather
    // than stale positional indices.
    let mut ds_no_low = ds.clone();
    if let TableArchetype::Column(ref mut ct) = ds_no_low.archetype {
        for r in 0..ct.data_sets[1].cells.len() {
            ct.data_sets[1].cells[r][0] = Cell::empty();
        }
    }
    let doc_no_low = doc_with_sheets(vec![ds_no_low], vec![rs_05])?;
    let scene_shifted = compile_graph(&gs, &doc_no_low)?;
    assert_all_primitives_finite(&scene_shifted);
    let mut shifted_bars = plotted_bar_rects(&scene_shifted);
    shifted_bars.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(shifted_bars.len(), 3, "emptying Low Dose should leave 3 bars");
    let shifted_centers: Vec<f64> = shifted_bars.iter().map(|r| r.center().x).collect();
    let mut shifted_brackets = extract_square_brackets(&scene_shifted);
    shifted_brackets.sort_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
    assert_eq!(shifted_brackets.len(), 2);
    assert!(
        (shifted_brackets[0].0 - shifted_centers[0]).abs() < 1e-2 && (shifted_brackets[0].1 - shifted_centers[1]).abs() < 1e-2,
        "Vehicle vs Mid Dose must align to shifted bar centers [0, 1] after removing Low Dose"
    );
    assert!(
        (shifted_brackets[1].0 - shifted_centers[0]).abs() < 1e-2 && (shifted_brackets[1].1 - shifted_centers[2]).abs() < 1e-2,
        "Vehicle vs High Dose must align to shifted bar centers [0, 2] after removing Low Dose"
    );

    // Case D: Grouped 2x2 simple-effect bracket ("T1 | Ctrl" vs "T1 | Drug") aligns to the exact
    // two clustered bars in row T1, not cluster centers or row T2.
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    gt.row_titles = vec![String::from("T1"), String::from("T2")];
    gt.data_sets[0].title = String::from("Ctrl");
    gt.data_sets[1].title = String::from("Drug");
    let vals = [[10.0, 12.0, 20.0, 22.0], [14.0, 16.0, 28.0, 30.0]];
    for (r, row) in vals.iter().enumerate() {
        gt.data_sets[0].cells[r][0] = Cell::number(row[0]);
        gt.data_sets[0].cells[r][1] = Cell::number(row[1]);
        gt.data_sets[1].cells[r][0] = Cell::number(row[2]);
        gt.data_sets[1].cells[r][1] = Cell::number(row[3]);
    }
    let ds_grp = DataSheet::new(SheetId::new("d-grp"), "Grouped", TableArchetype::Grouped(gt))?;
    let mut rs_grp =
        ResultSheet::new(AnalysisSpec::new(SheetId::new("r-grp"), ds_grp.id.clone(), AnalysisKind::FactorialAnova(Default::default()))?)?;
    rs_grp.status = ResultStatus::UpToDate;
    rs_grp.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("T1 | Ctrl"),
        label_b: String::from("T1 | Drug"),
        raw_p_or_q: 0.002,
        is_fdr_q: false,
        significant: true,
        estimate_diff: Some(-10.0),
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    let doc_grp = doc_with_sheets(vec![ds_grp.clone()], vec![rs_grp])?;
    let mut gs_grp = graph_for("g-grp", &ds_grp, ds_grp.id.clone(), GraphKind::Grouped)?;
    gs_grp.spec.grouped_arrangement = GroupedArrangement::Interleaved;
    for s in &mut gs_grp.spec.series {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgb(80, 140, 200),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: None,
        };
    }
    gs_grp.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("r-grp"),
        group_a: 0,
        group_b: 1,
        label_mode: BracketLabelMode::SummaryStars,
        style: BracketStyle::Square,
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: Some(14.0),
        cells: None,
    });
    let scene_grp = compile_graph(&gs_grp, &doc_grp)?;
    assert_all_primitives_finite(&scene_grp);
    let mut grp_bars = plotted_bar_rects(&scene_grp);
    grp_bars.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(grp_bars.len(), 4, "expected 4 grouped bars");
    let grp_brackets = extract_square_brackets(&scene_grp);
    assert_eq!(grp_brackets.len(), 1, "expected 1 grouped simple-effect bracket");
    assert!(
        (grp_brackets[0].0 - grp_bars[0].center().x).abs() < 1e-2 && (grp_brackets[0].1 - grp_bars[1].center().x).abs() < 1e-2,
        "T1 | Ctrl vs T1 | Drug bracket [{:.2}, {:.2}] must align to first cluster bars [{:.2}, {:.2}]",
        grp_brackets[0].0,
        grp_brackets[0].1,
        grp_bars[0].center().x,
        grp_bars[1].center().x
    );
    Ok(())
}

// ============================================================================
// 2. Estimation Plots: Linked vs Unlinked Parity & Horizontal <-> Vertical Rotation
// ============================================================================

fn assert_vertical_estimation_contrast(sc: &ChartScene, label: &str, variant: &str, positive: bool) {
    let mut lines: Vec<(f64, f64, f64)> = sc
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(st), .. } if st.dash == LineDashStyle::Dashed => {
                if let [PathCmd::MoveTo(a), PathCmd::LineTo(b)] = path.commands.as_slice()
                    && (a.y - b.y).abs() < 1e-6
                    && (b.x - a.x).abs() > 20.0
                {
                    Some((a.x.min(b.x), a.x.max(b.x), a.y))
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect();
    lines.sort_by(|u, v| u.0.total_cmp(&v.0));
    assert_eq!(lines.len(), 2, "{label} {variant} vertical must emit 2 dashed alignment lines");
    let y_ctrl = lines[0].2;
    let y_trt = lines[1].2;
    let right_spine_x = lines[1].1;
    if positive {
        assert!(y_trt < y_ctrl - 10.0, "{label} {variant}: Treated y={y_trt:.2} must lie above Control y={y_ctrl:.2}");
    } else {
        assert!(y_trt > y_ctrl + 10.0, "{label} {variant}: Treated y={y_trt:.2} must lie below Control y={y_ctrl:.2}");
    }
    let zero_tick = sc
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "0" && t.anchor_pt.x > right_spine_x => Some(t.anchor_pt.y - 3.0),
            _ => None,
        })
        .expect("floating difference axis must render '0' tick");
    assert!((zero_tick - y_ctrl).abs() < 1e-3, "{label} {variant}: floating '0' tick y={zero_tick:.3} must align with Control y={y_ctrl:.3}");
}

fn assert_horizontal_estimation_contrast(sc: &ChartScene, label: &str, variant: &str, positive: bool) {
    let mean_x = |col_idx: usize| -> f64 {
        let pts: Vec<f64> = sc.plotted_points.iter().filter(|p| p.source_cell.col == col_idx).map(|p| p.center_pt.x).collect();
        pts.iter().sum::<f64>() / (pts.len() as f64)
    };
    let ctrl_x = mean_x(0);
    let trt_x = mean_x(1);
    if positive {
        assert!(trt_x > ctrl_x + 10.0, "{label} {variant} horizontal: Treated X ({trt_x:.2}) must exceed Control X ({ctrl_x:.2})");
    } else {
        assert!(trt_x + 10.0 < ctrl_x, "{label} {variant} horizontal: Treated X ({trt_x:.2}) must be left of Control X ({ctrl_x:.2})");
    }
    let mut vlines: Vec<(f64, f64, f64)> = sc
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(st), .. } if st.dash == LineDashStyle::Dashed => {
                if let [PathCmd::MoveTo(a), PathCmd::LineTo(b)] = path.commands.as_slice()
                    && (a.x - b.x).abs() < 1e-6
                    && (b.y - a.y).abs() > 20.0
                {
                    Some((a.y.min(b.y), a.y.max(b.y), a.x))
                } else {
                    None
                }
            }
            _ => None,
        })
        .collect();
    vlines.sort_by(|u, v| u.0.total_cmp(&v.0));
    assert_eq!(vlines.len(), 1, "{label} {variant} horizontal must emit 1 vertical dashed null line in effect panel: {vlines:?}");
    let x_null = vlines[0].2;
    let bot_spine_y = vlines[0].1;
    let zero_tick_x = sc
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "0" && t.anchor_pt.y > bot_spine_y - 2.0 => Some(t.anchor_pt.x),
            _ => None,
        })
        .expect("horizontal effect panel must render '0' tick");
    assert!((zero_tick_x - x_null).abs() < 1.0, "{label} {variant} horizontal: '0' tick x={zero_tick_x:.2} must align with null x={x_null:.2}");
    let effect_ci_mid_x = sc
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) } if st.dash == LineDashStyle::Solid && st.width_pt >= 1.2 => {
                if let [PathCmd::MoveTo(a), PathCmd::LineTo(b)] = path.commands.as_slice()
                    && (a.y - b.y).abs() < 1e-6
                    && (b.x - a.x).abs() > 4.0
                    && a.x.min(b.x) > sc.width_pt * 0.5
                {
                    Some(0.5 * (a.x + b.x))
                } else {
                    None
                }
            }
            _ => None,
        })
        .expect("horizontal effect panel must emit horizontal CI whisker");
    if positive {
        assert!(effect_ci_mid_x > x_null + 5.0, "{label} {variant} horizontal: positive CI mid x={effect_ci_mid_x:.2} must lie right of {x_null:.2}");
    } else {
        assert!(effect_ci_mid_x + 5.0 < x_null, "{label} {variant} horizontal: negative CI mid x={effect_ci_mid_x:.2} must lie left of {x_null:.2}");
    }
}

#[test]
fn estimation_plot_linked_vs_unlinked_agree_on_contrast_and_survive_rotation() -> TestResult {
    // Test both positive contrast (Treated > Control: +6.0) and negative contrast (Treated < Control: -5.0).
    for (label, positive, ctrl, trt, expected_delta_token) in [
        (
            "positive",
            true,
            &[10.0, 11.0, 12.0, 10.5, 11.5, 11.0][..],
            &[16.0, 17.0, 18.0, 16.5, 17.5, 17.0][..],
            "\u{0394} = 6 (Treated \u{2212} Control",
        ),
        (
            "negative",
            false,
            &[18.0, 19.0, 20.0, 18.5, 19.5, 19.0][..],
            &[13.0, 14.0, 15.0, 13.5, 14.5, 14.0][..],
            "\u{0394} = -5 (Treated \u{2212} Control",
        ),
    ] {
        let ds = col_sheet("d-est", "Est Data", &[("Control", ctrl), ("Treated", trt)])?;
        let mut gs = graph_for("g-est", &ds, ds.id.clone(), GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot))?;
        gs.spec.title = String::from("Estimation");

        let doc_unlinked = doc_with_sheets(vec![ds.clone()], vec![])?;
        let spec = AnalysisSpec::new(
            SheetId::new("r-t"),
            ds.id.clone(),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                difference_direction: Some(DifferenceDirection::SecondMinusFirst),
                ..TwoGroupSpec::default()
            }),
        )?;
        let rs = curvebook_stats::run_analysis(&ds, &spec)?;
        let doc_linked = doc_with_sheets(vec![ds.clone()], vec![rs])?;

        // Vertical orientation: unlinked vs linked must agree on contrast text, point count, and alignment geometry.
        for (variant, doc) in [("unlinked", &doc_unlinked), ("linked", &doc_linked)] {
            let sc = compile_graph(&gs, doc)?;
            assert_all_primitives_finite(&sc);
            assert!(sc.warnings.is_empty(), "{label} {variant} vertical warnings: {:?}", sc.warnings);
            assert_eq!(sc.plotted_points.len(), 12);
            let texts = scene_texts(&sc);
            assert!(texts.iter().any(|t| t.contains(expected_delta_token)), "{label} {variant} vertical missing '{expected_delta_token}': {texts:?}");
            assert_vertical_estimation_contrast(&sc, label, variant, positive);
        }

        // Horizontal orientation: unlinked vs linked must preserve contrast direction, null line alignment, and points.
        let mut gs_h = gs.clone();
        gs_h.spec.orientation = CartesianOrientation::Horizontal;
        for (variant, doc) in [("unlinked", &doc_unlinked), ("linked", &doc_linked)] {
            let sc = compile_graph(&gs_h, doc)?;
            assert_all_primitives_finite(&sc);
            assert!(sc.warnings.is_empty(), "{label} {variant} horizontal warnings: {:?}", sc.warnings);
            assert_eq!(sc.plotted_points.len(), 12);
            let texts = scene_texts(&sc);
            assert!(texts.iter().any(|t| t.contains("(Treated \u{2212} Control)")), "{label} {variant} horizontal missing contrast title: {texts:?}");
            assert!(!texts.iter().any(|t| t.contains("(Control \u{2212} Treated)")), "{label} {variant} horizontal flipped contrast: {texts:?}");
            assert_horizontal_estimation_contrast(&sc, label, variant, positive);
        }
    }

    // Also verify 3-group Cumming estimation plot survives Vertical <-> Horizontal rotation with identical point count.
    let ds3 = col_sheet(
        "d-cumming",
        "Cumming",
        &[("Ctrl", &[10.0, 11.0, 12.0, 10.5]), ("Low", &[14.0, 15.0, 16.0, 14.5]), ("High", &[20.0, 21.0, 22.0, 20.5])],
    )?;
    let doc3 = doc_with_sheets(vec![ds3.clone()], vec![])?;
    let mut gs3 = graph_for("g-cumming", &ds3, ds3.id.clone(), GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot))?;
    let cumming_v = compile_graph(&gs3, &doc3)?;
    gs3.spec.orientation = CartesianOrientation::Horizontal;
    let cumming_h = compile_graph(&gs3, &doc3)?;
    assert_all_primitives_finite(&cumming_v);
    assert_all_primitives_finite(&cumming_h);
    assert_eq!(cumming_v.plotted_points.len(), 12);
    assert_eq!(cumming_h.plotted_points.len(), 12);
    Ok(())
}

// ============================================================================
// 3. Hiding & Excluding an Observation Removes Marker, Error Bar, and Line Vertex
// ============================================================================

#[test]
fn hiding_or_excluding_observation_removes_marker_error_bar_and_line_vertex() -> TestResult {
    let line_color = Rgba8::rgb(24, 96, 176);
    let marker_color = Rgba8::rgb(200, 60, 40);
    let eb_color = Rgba8::rgb(40, 140, 70);

    let make_xy_doc = |exclude_row2: bool| -> TestResult<(ProjectDocument, DataSheet, GraphSheet)> {
        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 4)?;
        xy.data_sets[0].title = String::from("Response");
        let rows: [(f64, [f64; 3]); 4] = [
            (1.0, [2.0, 3.0, 4.0]),    // mean 3.0
            (2.0, [7.0, 8.0, 9.0]),    // mean 8.0
            (3.0, [4.0, 5.0, 6.0]),    // mean 5.0
            (4.0, [10.0, 11.0, 12.0]), // mean 11.0
        ];
        for (r, (xv, ys)) in rows.into_iter().enumerate() {
            xy.x_cells[r][0] = Cell::number(xv);
            for (sub, yv) in ys.into_iter().enumerate() {
                xy.data_sets[0].cells[r][sub] = if exclude_row2 && r == 2 { Cell::excluded_number(yv) } else { Cell::number(yv) };
            }
        }
        let ds = DataSheet::new(SheetId::new("d-xy-hide"), "XY Hide", TableArchetype::Xy(xy))?;
        let mut gs = graph_for("g-xy-hide", &ds, ds.id.clone(), GraphKind::Xy)?;
        gs.spec.x_axis.segments[0].min = Some(0.0);
        gs.spec.x_axis.segments[0].max = Some(5.0);
        gs.spec.y_axis.segments[0].min = Some(0.0);
        gs.spec.y_axis.segments[0].max = Some(14.0);
        gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle { fill_color: marker_color, stroke_color: marker_color, ..MarkerStyle::default() }),
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: LineDashStyle::Solid,
                stroke_width_pt: 1.5,
                color: line_color,
            }),
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
        gs.spec.series[0].y_error_bars = Some(ErrorBarSpec {
            metric: ErrorBarMetric::Sd,
            stroke_width_pt: Some(1.2),
            cap_width_pt: Some(6.0),
            color: Some(eb_color),
            ..ErrorBarSpec::default()
        });
        let doc = doc_with_sheets(vec![ds.clone()], vec![])?;
        Ok((doc, ds, gs))
    };

    // Baseline: 4 visible rows -> 4 markers, 4 error bar stems + 8 caps, 3 connecting line segments.
    let (doc_base, _ds_base, gs_base) = make_xy_doc(false)?;
    let base_scene = compile_graph(&gs_base, &doc_base)?;
    assert_all_primitives_finite(&base_scene);
    assert_eq!(base_scene.plotted_points.len(), 4);
    assert_eq!(count_clipped_marker_fills(&base_scene, marker_color), 4);

    let count_stems_and_caps = |sc: &ChartScene| -> (usize, usize, Vec<(PointPt, PointPt)>) {
        let segs = stroked_segments_with_color(sc, eb_color, true);
        let stems = segs.iter().filter(|(a, b)| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() > 2.0).count();
        let caps = segs.iter().filter(|(a, b)| (a.y - b.y).abs() < 1e-6 && (a.x - b.x).abs() > 2.0).count();
        (stems, caps, segs)
    };
    let (base_stems, base_caps, _) = count_stems_and_caps(&base_scene);
    assert_eq!((base_stems, base_caps), (4, 8), "baseline must have 4 error bar stems and 8 caps");
    assert_eq!(stroked_segments_with_color(&base_scene, line_color, true).len(), 3, "baseline must have 3 connecting line segments");

    let row1_pt = base_scene.plotted_points.iter().find(|p| p.source_cell.row == 1).unwrap().center_pt;
    let row2_pt = base_scene.plotted_points.iter().find(|p| p.source_cell.row == 2).unwrap().center_pt;

    // Subcase A: PointStyleOverride { hidden: true } on row 1 removes its marker, error bar, and line vertex.
    let mut gs_hidden = gs_base.clone();
    gs_hidden.spec.point_overrides.push(PointStyleOverride { series_index: 0, point_index: 1, hidden: true, ..PointStyleOverride::default() });
    let hidden_scene = compile_graph(&gs_hidden, &doc_base)?;
    assert_all_primitives_finite(&hidden_scene);
    assert_eq!(hidden_scene.plotted_points.len(), 3, "hidden row 1 must be omitted from plotted_points");
    assert!(!hidden_scene.plotted_points.iter().any(|p| p.source_cell.row == 1));
    assert_eq!(count_clipped_marker_fills(&hidden_scene, marker_color), 3, "hidden row 1 marker primitive must be omitted");

    let (hid_stems, hid_caps, hid_eb_segs) = count_stems_and_caps(&hidden_scene);
    assert_eq!((hid_stems, hid_caps), (3, 6), "hidden row 1 error bar must be omitted");
    assert!(
        !hid_eb_segs.iter().any(|(a, b)| (0.5 * (a.x + b.x) - row1_pt.x).abs() < 0.5),
        "no error bar segment may remain at hidden row 1 x={:.2}",
        row1_pt.x
    );
    let hid_lines = stroked_segments_with_color(&hidden_scene, line_color, true);
    assert_eq!(hid_lines.len(), 1, "UnifiedV1 connecting line must break at hidden row 1 (1 segment [row 2->3] instead of bridging)");
    assert!(
        !hid_lines.iter().any(|(a, b)| (a.x - row1_pt.x).abs() < 0.5 || (b.x - row1_pt.x).abs() < 0.5),
        "connecting line must not retain vertex at hidden row 1 x={:.2}: {hid_lines:?}",
        row1_pt.x
    );
    let mut gs_hidden_legacy = gs_hidden.clone();
    gs_hidden_legacy.spec.figure_style.profile = curvebook_doc::FigureStyleProfile::LegacyV1;
    let legacy_hid_scene = compile_graph(&gs_hidden_legacy, &doc_base)?;
    assert_eq!(
        stroked_segments_with_color(&legacy_hid_scene, line_color, true).len(),
        2,
        "LegacyV1 must preserve legacy bridging across hidden row 1 (F2.11)"
    );

    // Subcase B: Cell::excluded_number on all replicates of row 2 removes its marker, error bar, and line vertex.
    let (doc_excl, _ds_excl, gs_excl) = make_xy_doc(true)?;
    let excl_scene = compile_graph(&gs_excl, &doc_excl)?;
    assert_all_primitives_finite(&excl_scene);
    assert_eq!(excl_scene.plotted_points.len(), 3, "excluded row 2 must be omitted from plotted_points");
    assert!(!excl_scene.plotted_points.iter().any(|p| p.source_cell.row == 2));
    assert_eq!(count_clipped_marker_fills(&excl_scene, marker_color), 3, "excluded row 2 marker primitive must be omitted");

    let (excl_stems, excl_caps, excl_eb_segs) = count_stems_and_caps(&excl_scene);
    assert_eq!((excl_stems, excl_caps), (3, 6), "excluded row 2 error bar must be omitted");
    assert!(
        !excl_eb_segs.iter().any(|(a, b)| (0.5 * (a.x + b.x) - row2_pt.x).abs() < 0.5),
        "no error bar segment may remain at excluded row 2 x={:.2}",
        row2_pt.x
    );
    let excl_lines = stroked_segments_with_color(&excl_scene, line_color, true);
    assert_eq!(excl_lines.len(), 1, "UnifiedV1 connecting line must break at excluded row 2 (1 segment [row 0->1] instead of bridging)");
    assert!(
        !excl_lines.iter().any(|(a, b)| (a.x - row2_pt.x).abs() < 0.5 || (b.x - row2_pt.x).abs() < 0.5),
        "connecting line must not retain vertex at excluded row 2 x={:.2}: {excl_lines:?}",
        row2_pt.x
    );
    // Excluded replicates are drawn as open grey marks under UnifiedV1 (F4.3) without entering summaries or plotted_points.
    let excl_grey_strokes = excl_scene
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { fill: None, stroke: Some(s), clip: Some(c), .. }
                    if s.color == curvebook_chart::EXCLUDED_POINT_STROKE_COLOR && *c == excl_scene.plot_rect_pt
            )
        })
        .count();
    assert_eq!(excl_grey_strokes, 3, "UnifiedV1 must draw all 3 excluded replicates of row 2 as open grey marks");

    let mut gs_excl_hidden = gs_excl.clone();
    gs_excl_hidden.spec.hide_excluded_points = true;
    let excl_hidden_scene = compile_graph(&gs_excl_hidden, &doc_excl)?;
    let hidden_grey_strokes = excl_hidden_scene
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { fill: None, stroke: Some(s), clip: Some(c), .. }
                    if s.color == curvebook_chart::EXCLUDED_POINT_STROKE_COLOR && *c == excl_hidden_scene.plot_rect_pt
            )
        })
        .count();
    assert_eq!(hidden_grey_strokes, 0, "hide_excluded_points=true must suppress open grey excluded marks");

    let mut gs_excl_legacy = gs_excl.clone();
    gs_excl_legacy.spec.figure_style.profile = curvebook_doc::FigureStyleProfile::LegacyV1;
    let legacy_excl_scene = compile_graph(&gs_excl_legacy, &doc_excl)?;
    assert_eq!(
        stroked_segments_with_color(&legacy_excl_scene, line_color, true).len(),
        2,
        "LegacyV1 must preserve legacy bridging across excluded row 2 (F2.11)"
    );

    // Subcase C: Column chart cell exclusion removes the excluded point from plotted_points and summary bar height.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 4)?;
    col.data_sets[0].title = String::from("Group A");
    col.data_sets[0].cells[0][0] = Cell::number(10.0);
    col.data_sets[0].cells[1][0] = Cell::number(12.0);
    col.data_sets[0].cells[2][0] = Cell::number(14.0);
    col.data_sets[0].cells[3][0] = Cell::excluded_number(500.0);
    let ds_col = DataSheet::new(SheetId::new("d-col-excl"), "Col Excl", TableArchetype::Column(col))?;
    let doc_col = doc_with_sheets(vec![ds_col.clone()], vec![])?;
    let mut gs_col = graph_for("g-col-excl", &ds_col, ds_col.id.clone(), GraphKind::Column)?;
    gs_col.spec.series[0].gdo = GraphicalDataObject::AlignedDotPlot {
        summary: SummaryMeasure::Mean,
        marker: MarkerStyle { fill_color: marker_color, stroke_color: marker_color, ..MarkerStyle::default() },
        show_crossbar: true,
    };
    let col_scene = compile_graph(&gs_col, &doc_col)?;
    assert_all_primitives_finite(&col_scene);
    assert_eq!(col_scene.plotted_points.len(), 3, "excluded outlier in column table must not emit PlottedPointMeta");
    assert!(!col_scene.plotted_points.iter().any(|p| p.source_cell.row == 3));
    assert_eq!(count_clipped_marker_fills(&col_scene, marker_color), 3, "excluded outlier marker must not be drawn");
    Ok(())
}

// ============================================================================
// 4. Non-Default Aspect Ratios & Layout Orientations Propagate into Bounds
// ============================================================================

#[test]
fn non_default_aspect_ratios_and_layout_orientations_propagate_into_rendered_bounds() -> TestResult {
    let ds = col_sheet("d-asp", "Aspect Data", &[("A", &[10.0, 12.0]), ("B", &[25.0, 27.0]), ("C", &[40.0, 42.0])])?;
    let mut gs_base = graph_for("g-asp", &ds, ds.id.clone(), GraphKind::Column)?;
    for s in &mut gs_base.spec.series {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgb(70, 130, 180),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: None,
        };
    }
    let doc = doc_with_sheets(vec![ds], vec![])?;

    // 4a. Non-default canvas aspect ratios (widescreen 16:9, square 1:1, tall portrait 3:4).
    let wide_sz = FigureCanvasPreset::Slide16x9.dimensions_pt();
    let square_sz = SizePt::new(360.0, 360.0);
    let tall_sz = FigureCanvasPreset::FullPagePortrait.dimensions_pt();

    let mut ratios = Vec::new();
    for (name, sz) in [("wide_16x9", wide_sz), ("square_1x1", square_sz), ("tall_portrait", tall_sz)] {
        let mut gs = gs_base.clone();
        gs.spec.canvas_size_pt = sz;
        let sc = compile_graph(&gs, &doc)?;
        assert_all_primitives_finite(&sc);
        assert!((sc.width_pt - sz.width).abs() < 1e-6, "{name}: scene.width_pt mismatch");
        assert!((sc.height_pt - sz.height).abs() < 1e-6, "{name}: scene.height_pt mismatch");
        let pr = sc.plot_rect_pt;
        assert!(pr.x >= 0.0 && pr.y >= 0.0 && pr.right() <= sc.width_pt + 1e-6 && pr.bottom() <= sc.height_pt + 1e-6);
        ratios.push((name, pr.width / pr.height));
    }
    assert!(
        ratios[0].1 > ratios[1].1 && ratios[1].1 > ratios[2].1,
        "plot_rect aspect ratios must decrease monotonically from wide to square to tall: {ratios:?}"
    );

    // 4b. CartesianOrientation::Vertical vs CartesianOrientation::Horizontal bar geometry propagation.
    let sc_vert = compile_graph(&gs_base, &doc)?;
    let mut gs_horiz = gs_base.clone();
    gs_horiz.spec.orientation = CartesianOrientation::Horizontal;
    let sc_horiz = compile_graph(&gs_horiz, &doc)?;
    assert_all_primitives_finite(&sc_horiz);

    let v_bars = plotted_bar_rects(&sc_vert);
    let h_bars = plotted_bar_rects(&sc_horiz);
    assert_eq!(v_bars.len(), 3);
    assert_eq!(h_bars.len(), 3);

    // Vertical bars have uniform widths and varying heights (A < B < C); horizontal bars have uniform heights and varying widths.
    let v_w_span = v_bars.iter().map(|b| b.width).fold(0.0_f64, f64::max) - v_bars.iter().map(|b| b.width).fold(f64::INFINITY, f64::min);
    let v_h_span = v_bars.iter().map(|b| b.height).fold(0.0_f64, f64::max) - v_bars.iter().map(|b| b.height).fold(f64::INFINITY, f64::min);
    assert!(v_w_span < 1.0 && v_h_span > 20.0, "vertical bars should have uniform width and varying height: {v_bars:?}");

    let h_h_span = h_bars.iter().map(|b| b.height).fold(0.0_f64, f64::max) - h_bars.iter().map(|b| b.height).fold(f64::INFINITY, f64::min);
    let h_w_span = h_bars.iter().map(|b| b.width).fold(0.0_f64, f64::max) - h_bars.iter().map(|b| b.width).fold(f64::INFINITY, f64::min);
    assert!(h_h_span < 1.0 && h_w_span > 20.0, "horizontal bars should have uniform height and varying width: {h_bars:?}");

    // 4c. LayoutSpec PageOrientation::Portrait vs PageOrientation::Landscape propagates into layout scene bounds.
    let mut doc_with_graph = doc;
    doc_with_graph.add_graph_sheet(gs_base.clone())?;

    let mut layout_spec = LayoutSpec {
        width: 210.0,
        height: 297.0,
        unit: PhysicalUnit::Millimeters,
        orientation: PageOrientation::Portrait,
        grid_template: None,
        align_plot_origins: false,
        panel_badges: curvebook_doc::PanelBadgeStyle::UpperCaseLetters,
        background_fill: Some(Rgba8::WHITE),
        items: vec![LayoutItem::LiveGraph {
            id: String::from("p1"),
            graph_sheet_id: gs_base.id.clone(),
            bounds_pt: curvebook_doc::RectPt::new(24.0, 24.0, 320.0, 220.0),
            scale_percent: 100.0,
            badge_override: None,
        }],
        ..LayoutSpec::default()
    };
    let portrait_sheet = LayoutSheet::new(SheetId::new("l-port"), "Portrait Layout", layout_spec.clone())?;
    let portrait_scene = compile_layout(&portrait_sheet, &doc_with_graph)?;
    assert_all_primitives_finite(&portrait_scene);
    let port_expected = layout_spec.page_size_pt();
    assert!(portrait_scene.height_pt > portrait_scene.width_pt, "Portrait layout must have height > width");
    assert!((portrait_scene.width_pt - port_expected.width).abs() < 1e-6);
    assert!((portrait_scene.height_pt - port_expected.height).abs() < 1e-6);
    assert!(portrait_scene.warnings.is_empty(), "portrait layout warnings: {:?}", portrait_scene.warnings);

    layout_spec.orientation = PageOrientation::Landscape;
    let landscape_sheet = LayoutSheet::new(SheetId::new("l-land"), "Landscape Layout", layout_spec.clone())?;
    let landscape_scene = compile_layout(&landscape_sheet, &doc_with_graph)?;
    assert_all_primitives_finite(&landscape_scene);
    let land_expected = layout_spec.page_size_pt();
    assert!(landscape_scene.width_pt > landscape_scene.height_pt, "Landscape layout must have width > height");
    assert!((landscape_scene.width_pt - land_expected.width).abs() < 1e-6);
    assert!((landscape_scene.height_pt - land_expected.height).abs() < 1e-6);
    assert!((landscape_scene.width_pt - portrait_scene.height_pt).abs() < 1e-6);
    assert!((landscape_scene.height_pt - portrait_scene.width_pt).abs() < 1e-6);
    Ok(())
}

// ============================================================================
// 5. Off-Scale XY Line Segments Clip Analytically at plot_rect Without Slope Distortion
// ============================================================================

#[test]
fn off_scale_xy_segments_clip_analytically_across_all_borders_and_log_scale() -> TestResult {
    let line_color = Rgba8::rgb(16, 104, 184);
    let marker_color = Rgba8::rgb(210, 56, 36);

    let compile_xy = |pts: &[(f64, f64)], x_range: (f64, f64), y_range: (f64, f64), y_scale: AxisScale| -> TestResult<ChartScene> {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, pts.len())?;
        xy.data_sets[0].title = String::from("Trace");
        for (r, &(xv, yv)) in pts.iter().enumerate() {
            xy.x_cells[r][0] = Cell::number(xv);
            xy.data_sets[0].cells[r][0] = Cell::number(yv);
        }
        let ds = DataSheet::new(SheetId::new("d-clip"), "Clip", TableArchetype::Xy(xy))?;
        let mut gs = graph_for("g-clip", &ds, ds.id.clone(), GraphKind::Xy)?;
        gs.spec.x_axis.segments[0].min = Some(x_range.0);
        gs.spec.x_axis.segments[0].max = Some(x_range.1);
        gs.spec.y_axis.segments[0].min = Some(y_range.0);
        gs.spec.y_axis.segments[0].max = Some(y_range.1);
        gs.spec.y_axis.segments[0].scale = y_scale;
        gs.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle { fill_color: marker_color, stroke_color: marker_color, ..MarkerStyle::default() }),
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: LineDashStyle::Solid,
                stroke_width_pt: 1.6,
                color: line_color,
            }),
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
        let doc = doc_with_sheets(vec![ds], vec![])?;
        Ok(compile_graph(&gs, &doc)?)
    };

    // 5a. Linear axes X=[0, 10], Y=[0, 10] with a double-off-scale pass-through (-2, -1) -> (12, 13)
    //     entering left border at (0, 1) and exiting top border at (9, 10), followed by a bottom
    //     excursion to (14, -5) which enters top/right or stays outside, so let's test clean single
    //     pass-through first!
    let passthrough_scene = compile_xy(&[(-2.0, -1.0), (12.0, 13.0)], (0.0, 10.0), (0.0, 10.0), AxisScale::Linear)?;
    assert!(all_points_finite(&passthrough_scene));
    assert!(passthrough_scene.plotted_points.is_empty(), "both off-scale endpoints must be suppressed from plotted_points");
    assert!(
        passthrough_scene.warnings.iter().any(|w| w.code == "axis_segment_out_of_range"),
        "expected axis_segment_out_of_range warning: {:?}",
        passthrough_scene.warnings
    );

    let r = passthrough_scene.plot_rect_pt;
    let map_x = |x: f64| r.x + (x / 10.0) * r.width;
    let map_y = |y: f64| r.bottom() - (y / 10.0) * r.height;

    let pt_segs = stroked_segments_with_color(&passthrough_scene, line_color, true);
    assert_eq!(pt_segs.len(), 1, "double-off-scale pass-through must produce 1 analytically clipped segment: {pt_segs:?}");
    let (a, b) = pt_segs[0];
    assert!((a.x - map_x(0.0)).abs() < 1e-3 && (a.y - map_y(1.0)).abs() < 1e-3, "pass-through entry must hit left border at (0, 1): got {a:?}");
    assert!((b.x - map_x(9.0)).abs() < 1e-3 && (b.y - map_y(10.0)).abs() < 1e-3, "pass-through exit must hit top border at (9, 10): got {b:?}");
    let expected_slope = (map_y(13.0) - map_y(-1.0)) / (map_x(12.0) - map_x(-2.0));
    let actual_slope = (b.y - a.y) / (b.x - a.x);
    assert!(
        (actual_slope - expected_slope).abs() < 1e-5,
        "clipped segment slope {actual_slope:.6} must equal unclipped analytic slope {expected_slope:.6}"
    );

    // 5b. Multi-border excursion crossing top, bottom, and right borders on X=[0, 10], Y=[0, 10].
    //     (2, 4) -> (4, 14) hits top y=10 at x=3.2
    //     (4, 14) -> (6, 2) hits top y=10 at x=4 + 2*(4/12)=4.666667
    //     (6, 2) -> (8, -6) hits bottom y=0 at x=6.5
    //     (8, -6) -> (12, 10) hits bottom y=0 at x=9.5 and right x=10 at y=2.0
    let multi_pts = [(2.0, 4.0), (4.0, 14.0), (6.0, 2.0), (8.0, -6.0), (12.0, 10.0)];
    let multi_scene = compile_xy(&multi_pts, (0.0, 10.0), (0.0, 10.0), AxisScale::Linear)?;
    assert!(all_points_finite(&multi_scene));
    assert_eq!(multi_scene.plotted_points.len(), 2, "only in-range points (2,4) and (6,2) may emit PlottedPointMeta");
    let preflight = preflight_check_scene(&multi_scene);
    assert!(preflight.iter().any(|i| i.code == "axis_segment_out_of_range"));

    let mr = multi_scene.plot_rect_pt;
    let mmx = |x: f64| mr.x + (x / 10.0) * mr.width;
    let mmy = |y: f64| mr.bottom() - (y / 10.0) * mr.height;
    let multi_segs = stroked_segments_with_color(&multi_scene, line_color, true);
    assert_eq!(multi_segs.len(), 4, "expected 4 analytically clipped segments across top/bottom/right borders: {multi_segs:?}");

    let expected_segs = [((2.0, 4.0), (3.2, 10.0)), ((4.0 + 2.0 / 3.0, 10.0), (6.0, 2.0)), ((6.0, 2.0), (6.5, 0.0)), ((9.5, 0.0), (10.0, 2.0))];
    for (idx, ((s0, s1), ((ex0, ey0), (ex1, ey1)))) in multi_segs.iter().zip(expected_segs).enumerate() {
        for p in [s0, s1] {
            assert!(
                p.x >= mr.x - 1e-4 && p.x <= mr.right() + 1e-4 && p.y >= mr.y - 1e-4 && p.y <= mr.bottom() + 1e-4,
                "seg {idx} point {p:?} escaped plot_rect {mr:?}"
            );
        }
        assert!(
            (s0.x - mmx(ex0)).abs() < 1e-3 && (s0.y - mmy(ey0)).abs() < 1e-3,
            "seg {idx} start mismatch: got {s0:?}, expected ({:.3}, {:.3})",
            mmx(ex0),
            mmy(ey0)
        );
        assert!(
            (s1.x - mmx(ex1)).abs() < 1e-3 && (s1.y - mmy(ey1)).abs() < 1e-3,
            "seg {idx} end mismatch: got {s1:?}, expected ({:.3}, {:.3})",
            mmx(ex1),
            mmy(ey1)
        );
    }

    // 5c. Log10 Y-axis analytic clipping: X=[0, 10] linear, Y=[1, 100] Log10.
    //     (2, 10) -> (6, 1000): log10(10)=1, log10(100)=2, log10(1000)=3 -> hits top y=100 at x=4.0 exactly.
    let log_scene = compile_xy(&[(2.0, 10.0), (6.0, 1000.0)], (0.0, 10.0), (1.0, 100.0), AxisScale::Log10)?;
    assert!(all_points_finite(&log_scene));
    assert_eq!(log_scene.plotted_points.len(), 1, "off-scale log10 point Y=1000 must be suppressed");
    let lr = log_scene.plot_rect_pt;
    let lmx = |x: f64| lr.x + (x / 10.0) * lr.width;
    let lmy = |y: f64| lr.bottom() - (y.log10() / 2.0) * lr.height;
    let log_segs = stroked_segments_with_color(&log_scene, line_color, true);
    assert_eq!(log_segs.len(), 1, "expected 1 log10 clipped segment: {log_segs:?}");
    let (la, lb) = log_segs[0];
    assert!((la.x - lmx(2.0)).abs() < 1e-3 && (la.y - lmy(10.0)).abs() < 1e-3, "log seg start: {la:?}");
    assert!(
        (lb.x - lmx(4.0)).abs() < 1e-3 && (lb.y - lr.y).abs() < 1e-3,
        "log10 seg must clip at x=4.0 in log10 space (not clamped x=6.0 or linear x=2.36): got {lb:?}, expected x={:.3}",
        lmx(4.0)
    );
    Ok(())
}

#[test]
fn selective_raster_layer_marks_dense_scatter_only_and_preserves_vector_curves_axes_and_labels() -> TestResult {
    use curvebook_chart::DEFAULT_RASTER_LAYER_DPI;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CurveSamplePoint, FittedCurveOverlay, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode,
        NonlinearFitSpec, RegressionOverlaySpec, ResultSheet, ResultStatus, SizeChannelMapping, VariableRole,
    };

    // 1. XY dense scatter (60 points) + fitted curve + title + axis labels.
    let n = 60_usize;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, n)?;
    xy.data_sets[0].title = String::from("Signal");
    for r in 0..n {
        let x = (r as f64) * 0.2;
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(2.0 * x + 1.0);
    }
    let ds = DataSheet::new(SheetId::new("d-rast-xy"), "Dense XY", TableArchetype::Xy(xy))?;

    let an_spec =
        AnalysisSpec::new(SheetId::new("res-rast-fit"), ds.id.clone(), AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("line"))))?;
    let mut fit_res = ResultSheet::new(an_spec)?;
    fit_res.status = ResultStatus::UpToDate;
    fit_res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("line"),
        converged: true,
        ambiguous: false,
        points: (0..25)
            .map(|i| {
                let x = (i as f64) * 0.5;
                CurveSamplePoint { x, y: 2.0 * x + 1.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }
            })
            .collect(),
    });

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-rast-xy"), &ds)?;
    gs.spec.title = String::from("Dense Scatter");
    gs.spec.x_axis.title = String::from("Time (s)");
    gs.spec.y_axis.title = String::from("Response (AU)");
    gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: fit_res.id.clone(),
        sample_segments: 32,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let mut doc = doc_with_sheets(vec![ds], vec![fit_res])?;

    // Threshold None (for 60 points < 5,000) and threshold > point count produce zero RasterLayers,
    // and Some(0) explicitly disables selective rasterization.
    assert!(compile_graph(&gs, &doc)?.raster_layers.is_empty());
    gs.spec.rasterize_dense_scatter_threshold = Some(100);
    assert!(compile_graph(&gs, &doc)?.raster_layers.is_empty());
    gs.spec.rasterize_dense_scatter_threshold = Some(0);
    assert!(compile_graph(&gs, &doc)?.raster_layers.is_empty());

    // Threshold <= point count marks ONLY the 60 scatter markers in `raster_layers`.
    gs.spec.rasterize_dense_scatter_threshold = Some(50);
    let scene = compile_graph(&gs, &doc)?;
    assert_eq!(scene.raster_layers.len(), 1, "expected 1 selective RasterLayer");
    let layer = &scene.raster_layers[0];
    assert_eq!(layer.dpi, DEFAULT_RASTER_LAYER_DPI);
    assert_eq!(layer.bounds_pt, scene.plot_rect_pt);
    assert_eq!(layer.primitive_len(), n);
    assert!(!scene.primitives[layer.primitive_range()].iter().any(|p| matches!(p, ScenePrimitive::Text(_))));
    // Title and axis labels remain outside the raster layer as vector text.
    let outside_texts: Vec<String> = scene
        .primitives
        .iter()
        .enumerate()
        .filter(|(idx, _)| !layer.primitive_range().contains(idx))
        .filter_map(|(_, p)| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(outside_texts.iter().any(|t| t == "Dense Scatter"));
    assert!(outside_texts.iter().any(|t| t == "Time (s)"));

    // Multi-panel layout forwards and shifts RasterLayers cleanly.
    doc.add_graph_sheet(gs.clone())?;
    let mut layout_spec = LayoutSpec::default();
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("p1"),
        graph_sheet_id: gs.id.clone(),
        bounds_pt: curvebook_doc::RectPt::new(20.0, 20.0, 240.0, 170.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    let layout = LayoutSheet::new(SheetId::new("l-rast"), "Layout", layout_spec)?;
    let layout_scene = compile_layout(&layout, &doc)?;
    assert_eq!(layout_scene.raster_layers.len(), 1, "layout must preserve panel RasterLayer");
    assert_eq!(layout_scene.raster_layers[0].primitive_len(), n);

    // Multivariate BubbleScatter with labels keeps labels vector outside the RasterLayer.
    let mut mv = MultipleVariablesTable::new(3, 6)?;
    mv.variables[0].title = String::from("X");
    mv.variables[1].title = String::from("Y");
    mv.variables[2].title = String::from("Label");
    mv.variables[2].lock_role(VariableRole::Label);
    for r in 0..6 {
        mv.variables[0].cells[r] = Cell::number(r as f64 + 1.0);
        mv.variables[1].cells[r] = Cell::number((r as f64) * 2.0 + 1.0);
        mv.variables[2].cells[r] = Cell::text(format!("P{r}"));
    }
    let mv_ds = DataSheet::new(SheetId::new("d-rast-mv"), "MV", TableArchetype::MultipleVariables(mv))?;
    let mut mv_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-rast-mv"), &mv_ds)?;
    mv_gs.spec.rasterize_dense_scatter_threshold = Some(4);
    mv_gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: curvebook_doc::ColorChannelMapping::Constant(Rgba8::rgb(0, 114, 178)),
        size: SizeChannelMapping::Constant { radius_pt: 3.0 },
        label_column: Some(2),
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let mv_doc = doc_with_sheets(vec![mv_ds], vec![])?;
    let mv_scene = compile_graph(&mv_gs, &mv_doc)?;
    assert_eq!(mv_scene.raster_layers.len(), 1);
    let mv_layer_range = mv_scene.raster_layers[0].primitive_range();
    assert!(!mv_scene.primitives[mv_layer_range.clone()].iter().any(|p| matches!(p, ScenePrimitive::Text(_))));
    assert!(mv_scene.primitives.iter().enumerate().any(|(i, p)| !mv_layer_range.contains(&i) && matches!(p, ScenePrimitive::Text(_))));
    Ok(())
}

#[test]
fn dense_scatter_uses_automatic_threshold_and_preserves_legacy_v1() -> TestResult {
    let n = curvebook_chart::DEFAULT_DENSE_SCATTER_RASTER_THRESHOLD;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, n)?;
    for r in 0..n {
        let x = (r as f64) * 0.01;
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number((x * 0.5).sin());
    }
    let ds = DataSheet::new(SheetId::new("d-auto-rast"), "Auto Dense", TableArchetype::Xy(xy))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-auto-rast"), &ds)?;
    gs.initialized = true;
    gs.spec.rasterize_dense_scatter_threshold = None;
    let doc = doc_with_sheets(vec![ds], vec![])?;

    // UnifiedV1 with None automatically triggers RasterLayer at >= 5,000 points.
    let unified_scene = compile_graph(&gs, &doc)?;
    assert_eq!(unified_scene.raster_layers.len(), 1, "expected automatic RasterLayer at 5,000 points");
    assert_eq!(unified_scene.raster_layers[0].primitive_len(), n);

    // Some(0) explicitly disables selective rasterization.
    let mut disabled = gs.clone();
    disabled.spec.rasterize_dense_scatter_threshold = Some(0);
    assert!(compile_graph(&disabled, &doc)?.raster_layers.is_empty());

    // LegacyV1 preserves F2.11 behavior with None.
    let mut legacy = gs;
    legacy.spec.figure_style.profile = curvebook_doc::FigureStyleProfile::LegacyV1;
    assert!(compile_graph(&legacy, &doc)?.raster_layers.is_empty());
    Ok(())
}

#[test]
fn fitted_support_splits_extrapolation_marks_dashed_boundary_and_extrapolated_ec50() -> TestResult {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ConnectingLineStyle, DataSheet, ExtrapolatedMidpoint, FitBandKind, FittedCurveSupport, GraphicalDataObject,
        LineConnectionKind, NonlinearFitSpec, ProjectDocument, RegressionOverlaySpec, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_fit::execute_analysis as execute_fit;
    use curvebook_palette::LineDashStyle;

    // Example d: time-course observations from 0 to 8 hours (plus one excluded check after refit).
    let make_doc = |exclude_last: bool| -> TestResult<(ProjectDocument, DataSheet)> {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5)?;
        for (r, (t, y)) in [(0.0, 10.0), (2.0, 22.0), (4.0, 34.0), (6.0, 45.0), (8.0, 56.0)].into_iter().enumerate() {
            xy.x_cells[r][0] = Cell::number(t);
            let mut c = Cell::number(y);
            if exclude_last && r == 4 {
                c.excluded = true;
            }
            xy.data_sets[0].cells[r][0] = c;
        }
        let ds = DataSheet::new(SheetId::new("xy-ex-d"), "Example d", TableArchetype::Xy(xy))?;
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone())?;
        Ok((doc, ds))
    };

    // 1. Default fit stays strictly within fitted predictor range [0, 8], records pointwise band kind,
    //    and shrinks to [0, 6] when the final point (t = 8 h) is excluded and refitted.
    let (mut doc, ds) = make_doc(false)?;
    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.confidence_bands = true;
    let spec_default = AnalysisSpec::new(SheetId::new("fit-default"), ds.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl.clone())))?;
    let res_default = execute_fit(&spec_default, &ds, &Default::default())?;
    let sup_default = res_default.fit_support_for_dataset(0).expect("fit support recorded");
    assert_eq!(sup_default.observed_x_range, Some((0.0, 8.0)));
    assert_eq!(sup_default.band_kind, Some(FitBandKind::PointwiseConfidence));
    let default_curve_max_x = res_default.fitted_curves[0].points.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
    assert!((default_curve_max_x - 8.0).abs() < 1e-9, "default fit must stop at 8h, got {default_curve_max_x}");

    let (_, ds_excl) = make_doc(true)?;
    let res_excl = execute_fit(&spec_default, &ds_excl, &Default::default())?;
    let sup_excl = res_excl.fit_support_for_dataset(0).expect("excluded refit support recorded");
    assert_eq!(sup_excl.observed_x_range, Some((0.0, 6.0)), "excluding final point must shrink fitted support to [0, 6]");
    let excl_curve_max_x = res_excl.fitted_curves[0].points.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
    assert!((excl_curve_max_x - 6.0).abs() < 1e-9, "refitted curve must stop at 6h, got {excl_curve_max_x}");

    // 2. Requested extension to 12h splits solid interior [0, 8] and dashed extension [8, 12]
    //    at full opacity and stroke width (never faded/hidden).
    nl.plot_x_min = Some(0.0);
    nl.plot_x_max = Some(12.0);
    let spec_ext = AnalysisSpec::new(SheetId::new("fit-ext-12h"), ds.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl)))?;
    let mut res_ext = execute_fit(&spec_ext, &ds, &Default::default())?;
    res_ext.fitted_curve_support = vec![FittedCurveSupport {
        data_set_index: 0,
        observed_x_range: Some((0.0, 8.0)),
        band_kind: Some(FitBandKind::PointwiseConfidenceAndPrediction),
        extrapolated_midpoints: vec![ExtrapolatedMidpoint { name: String::from("EC50"), x: 11.2, y: Some(74.0) }],
    }];
    doc.add_result_sheet(res_default.clone())?;
    doc.add_result_sheet(res_ext.clone())?;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ex-d"), &ds)?;
    gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: res_default.id.clone(),
        show_confidence_band: true,
        show_prediction_band: false,
        shaded_ribbon: true,
        sample_segments: 256,
    });
    let sc_default = compile_graph(&gs, &doc)?;
    assert!(!sc_default.warnings.iter().any(|w| w.code == "curve_extrapolated"));

    gs.spec.series[0].regression_overlay.as_mut().expect("overlay").result_sheet_id = res_ext.id.clone();
    let sc_ext = compile_graph(&gs, &doc)?;
    assert!(sc_ext.warnings.iter().any(|w| w.code == "curve_extrapolated"));
    assert!(sc_ext.warnings.iter().any(|w| w.code == "extrapolated_midpoint"));
    let curve_color = gs.spec.palette.color_at(0);
    let solid_strokes: Vec<_> = sc_ext
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { fill: None, stroke: Some(st), .. }
                if st.dash == LineDashStyle::Solid && st.color == curve_color && st.color.a == 255 =>
            {
                Some(st.width_pt)
            }
            _ => None,
        })
        .collect();
    let dashed_strokes: Vec<_> = sc_ext
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { fill: None, stroke: Some(st), .. }
                if st.dash == LineDashStyle::Dashed && st.color == curve_color && st.color.a == 255 =>
            {
                Some(st.width_pt)
            }
            _ => None,
        })
        .collect();
    assert!(!solid_strokes.is_empty() && !dashed_strokes.is_empty(), "expected both solid interior and full-opacity dashed extrapolated curve");
    assert!((solid_strokes[0] - dashed_strokes[0]).abs() < 1e-9, "extrapolated stroke width must match fitted curve");
    assert!(
        sc_ext.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("EC50 (extrap.)"))),
        "expected extrapolated EC50 marker label"
    );

    // 3. Dashed series keeps its dash style and adds an explicit boundary tick + "extrap." label.
    let mut gs_dashed = gs;
    if let GraphicalDataObject::ScatterAndLine { line: Some(l), .. } = &mut gs_dashed.spec.series[0].gdo {
        l.dash_style = LineDashStyle::Dashed;
    } else {
        gs_dashed.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
            marker: None,
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: LineDashStyle::Dashed,
                stroke_width_pt: 1.2,
                color: curvebook_palette::Rgba8::BLACK,
            }),
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
            area_fill: None,
        };
    }
    let sc_dashed = compile_graph(&gs_dashed, &doc)?;
    assert!(
        sc_dashed.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "extrap.")),
        "dashed series must mark the extrapolation boundary explicitly with 'extrap.' label"
    );

    // 4. Saved LegacyV1 graph with a dashed connecting line keeps its non-ambiguous fitted curve solid (F2.11).
    let mut gs_legacy = gs_dashed.clone();
    gs_legacy.spec.figure_style.profile = curvebook_doc::FigureStyleProfile::LegacyV1;
    let sc_legacy = compile_graph(&gs_legacy, &doc)?;
    assert!(
        !sc_legacy.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "extrap.")),
        "LegacyV1 graph with dashed connecting line must keep non-ambiguous fitted curve interior solid"
    );
    Ok(())
}
