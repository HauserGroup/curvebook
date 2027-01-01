//! Dual-axis Gardner–Altman estimation plot geometry, scale parity, alignment,
//! paired slope-lines, and degenerate input tests.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DiagnosticPlotKind, DifferenceDirection, GraphKind, GraphSheet,
    GroupedTable, MultipleVariablesTable, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, TwoGroupMethod, TwoGroupSpec, VariableRole,
};
use curvebook_palette::LineDashStyle;

use curvebook_chart::compile_graph;
use curvebook_chart::scene::{PathCmd, ScenePrimitive};
use curvebook_testkit::oracle::CaseFile;

fn chart_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/chart/tests/oracles/chart_diagnostics_oracles.json", include_str!("../oracles/chart_diagnostics_oracles.json"))
        .expect("load chart diagnostics oracles")
}

fn two_group_column_sheet(id: &str, hint: ColumnDesignHint, a: &[f64], b: &[f64]) -> DataSheet {
    let n = a.len().max(b.len());
    let mut col = ColumnTable::new(hint, 2, n).expect("column table");
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treated");
    for (r, &v) in a.iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    for (r, &v) in b.iter().enumerate() {
        col.data_sets[1].cells[r][0] = Cell::number(v);
    }
    DataSheet::new(SheetId::new(id), "Two Groups", TableArchetype::Column(col)).expect("data sheet")
}

#[test]
fn estimation_plot_unpaired_aligns_zero_to_group_b_mean_and_delta_to_group_a_mean() {
    let a = [10.0, 11.0, 12.0, 10.5, 11.5, 11.0]; // mean = 11.0
    let b = [14.0, 15.0, 16.0, 14.5, 15.5, 15.0]; // mean = 15.0, result-sheet A - B = -4.0
    let ds = two_group_column_sheet("col-est", ColumnDesignHint::UnpairedReplicates, &a, &b);
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-est"), &ds).expect("gs");
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs.spec.title = String::from("Estimation Plot");

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_graph_sheet(gs.clone()).expect("add gs");

    let scene = compile_graph(&gs, &doc).expect("compile estimation plot");
    assert!(scene.warnings.is_empty(), "unexpected warnings: {:?}", scene.warnings);
    assert_eq!(scene.plotted_points.len(), 12, "all 12 raw observations must emit PlottedPointMeta");

    // Extract the two horizontal dashed alignment lines (Control/A mean -> 0, Treated/B mean -> Δ).
    let mut dashed_horiz_ys: Vec<(f64, f64, f64)> = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, stroke: Some(st), .. } = prim
            && st.dash == LineDashStyle::Dashed
            && let [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] = path.commands.as_slice()
            && (p0.y - p1.y).abs() < 1e-6
            && (p1.x - p0.x).abs() > 20.0
        {
            dashed_horiz_ys.push((p0.y, p0.x, p1.x));
        }
    }
    assert_eq!(dashed_horiz_ys.len(), 2, "expected exactly 2 horizontal dashed alignment lines");

    // Sort by starting X: left strip is Group A (Control, mean=11.0), middle strip is Group B (Treated, mean=15.0).
    dashed_horiz_ys.sort_by(|u, v| u.1.total_cmp(&v.1));
    let (y_mean_a, start_x_a, right_spine_a) = dashed_horiz_ys[0];
    let (y_mean_b, start_x_b, right_spine_b) = dashed_horiz_ys[1];
    assert!(start_x_a < start_x_b, "Group A strip dashed line must start left of Group B strip");
    assert!((right_spine_a - right_spine_b).abs() < 1e-6, "both dashed alignment lines must end at the right floating axis spine");
    let right_spine_x = right_spine_b;

    // Control mean (11.0) is lower in data space -> larger screen Y; Treated mean (15.0) is higher -> smaller screen Y.
    assert!(y_mean_a > y_mean_b, "higher Treated mean must lie above Control mean in screen Y");

    // Verify right axis tick '0' sits at exact vertical pixel y_mean_a (Control/Group A baseline), not y_mean_b.
    let zero_tick = scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "0" && t.anchor_pt.x > right_spine_x => Some(t.anchor_pt.y - 3.0),
            _ => None,
        })
        .expect("floating difference axis must render a '0' tick aligned with Control/Group A mean");
    assert!((zero_tick - y_mean_a).abs() < 1e-6, "right axis '0' tick y={zero_tick} must equal Group A mean y={y_mean_a}");
    assert!((zero_tick - y_mean_b).abs() > 5.0, "right axis '0' tick must not align with Group B");

    // Verify B - A (Treated - Control) orientation in right title and footer.
    let oracles = chart_oracles();
    let oracle = curvebook_stats::two_group::unpaired_t_test(&b, &a, true, curvebook_math::ConfidenceLevel::DEFAULT_95).expect("oracle");
    oracles.assert_single("estimation_unpaired_mean_diff", oracle.difference);
    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("(Treated \u{2212} Control)"))));
    assert!(!scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("(Control \u{2212} Treated)"))));
    assert!(
        scene
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("\u{0394} = 4 (Treated \u{2212} Control, 95% CI)")))
    );
    assert!(!scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("\u{0394} = -4 ("))));
}

#[test]
fn estimation_plot_paired_mode_renders_slope_lines_and_handles_mv_and_empty() {
    let a = [10.0, 12.0, 14.0, 16.0, 18.0];
    let b = [13.0, 14.5, 17.5, 18.0, 21.5];
    let ds = two_group_column_sheet("col-paired", ColumnDesignHint::PairedRepeatedMeasures, &a, &b);
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-paired"), &ds).expect("gs");
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs.spec.estimation.paired_lines = true;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add ds");
    // Also attach a linked TwoGroupComparison(PairedT) result sheet.
    let spec = AnalysisSpec::new(
        SheetId::new("res-paired"),
        ds.id.clone(),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..TwoGroupSpec::default() }),
    )
    .expect("spec");
    let rs = curvebook_stats::run_analysis(&ds, &spec).expect("run paired t");
    doc.add_result_sheet(rs).expect("add rs");
    doc.add_graph_sheet(gs.clone()).expect("add gs");

    let scene = compile_graph(&gs, &doc).expect("compile paired estimation plot");
    assert!(scene.warnings.is_empty(), "warnings: {:?}", scene.warnings);

    // Count sloped lines (non-horizontal, non-vertical 2-point segments connecting group A -> group B).
    let slope_count = scene
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { path, stroke: Some(st), .. }
                    if st.dash == LineDashStyle::Solid
                        && matches!(path.commands.as_slice(), [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)]
                            if (p1.x - p0.x).abs() > 20.0 && (p1.y - p0.y).abs() > 1.0)
            )
        })
        .count();
    assert_eq!(slope_count, 5, "expected 5 paired slope-line connectors for 5 matched subjects");
    assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Paired mean difference"))));

    // MultipleVariables table with binary categorical column + numeric outcome.
    let mut mv = MultipleVariablesTable::new(2, 6).expect("mv");
    mv.variables[0].title = String::from("Arm");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Score");
    for (r, (g, y)) in [("Placebo", 5.0), ("Placebo", 6.0), ("Placebo", 7.0), ("Drug", 9.0), ("Drug", 10.0), ("Drug", 11.0)].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(g);
        mv.variables[1].cells[r] = Cell::number(y);
    }
    let ds_mv = DataSheet::new(SheetId::new("mv-est"), "MV Est", TableArchetype::MultipleVariables(mv)).expect("ds_mv");
    let mut gs_mv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv-est"), &ds_mv).expect("gs_mv");
    gs_mv.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    let mut doc_mv = ProjectDocument::default();
    doc_mv.add_data_sheet(ds_mv).expect("add mv");
    let scene_mv = compile_graph(&gs_mv, &doc_mv).expect("compile mv estimation");
    assert!(scene_mv.warnings.is_empty(), "mv warnings: {:?}", scene_mv.warnings);
    assert_eq!(scene_mv.plotted_points.len(), 6);

    // Degenerate insufficient observations -> graceful warning + open frame without panic.
    let ds_empty = two_group_column_sheet("col-empty", ColumnDesignHint::UnpairedReplicates, &[1.0], &[2.0]);
    let mut gs_empty = GraphSheet::new_uninitialized_for_data(SheetId::new("g-empty"), &ds_empty).expect("gs_empty");
    gs_empty.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    let mut doc_empty = ProjectDocument::default();
    doc_empty.add_data_sheet(ds_empty).expect("add empty");
    let scene_empty = compile_graph(&gs_empty, &doc_empty).expect("compile empty estimation");
    assert!(scene_empty.warnings.iter().any(|w| w.code == "empty_estimation_plot"));
}

#[test]
fn estimation_plot_grouped_paired_aligns_coordinates_and_skips_incomplete_pairs() {
    // 2 columns x 3 rows x 2 replicates = 6 coordinate slots; exclude (r=0, c=0, sub=1) and
    // leave (r=2, c=1, sub=0) empty so only 4 aligned (row, subcol) pairs remain, each with exact diff +3.0.
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3).expect("grouped table");
    gt.data_sets[0].title = String::from("Baseline");
    gt.data_sets[1].title = String::from("FollowUp");
    let a_vals = [[10.0, 99.0], [12.0, 14.0], [88.0, 16.0]];
    let b_vals = [[13.0, 20.0], [15.0, 17.0], [0.0, 19.0]];
    for r in 0..3 {
        for s in 0..2 {
            gt.data_sets[0].cells[r][s] = Cell::number(a_vals[r][s]);
            gt.data_sets[1].cells[r][s] = Cell::number(b_vals[r][s]);
        }
    }
    gt.data_sets[0].cells[0][1].excluded = true;
    gt.data_sets[1].cells[2][0] = Cell::empty();

    let ds = DataSheet::new(SheetId::new("grp-est-paired"), "Grouped Paired", TableArchetype::Grouped(gt)).expect("ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp-paired"), &ds).expect("gs");
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs.spec.estimation.paired_lines = true;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_graph_sheet(gs.clone()).expect("add gs");

    let scene = compile_graph(&gs, &doc).expect("compile grouped paired estimation plot");
    assert!(
        scene.warnings.iter().any(|w| w.code == "estimation_bootstrap_degenerate"),
        "constant paired diff must emit degenerate CI warning: {:?}",
        scene.warnings
    );
    // Only the 4 complete pairs (8 points total) must be plotted — no trailing unpaired points.
    assert_eq!(scene.plotted_points.len(), 8, "expected exactly 8 plotted observations (4 matched pairs)");
    assert!(
        scene
            .plotted_points
            .iter()
            .all(|pt| !(pt.source_cell.row == 0 && pt.source_cell.subcol == 1) && !(pt.source_cell.row == 2 && pt.source_cell.subcol == 0)),
        "incomplete (row, subcol) pairs must be dropped on both sides"
    );
    let slope_count = scene
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { path, stroke: Some(st), .. }
                    if st.dash == LineDashStyle::Solid
                        && matches!(path.commands.as_slice(), [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)]
                            if (p1.x - p0.x).abs() > 20.0 && (p1.y - p0.y).abs() > 1.0)
            )
        })
        .count();
    assert_eq!(slope_count, 4, "expected exactly 4 aligned paired slope connectors");
    // Every aligned pair has b - a == +3.0 (FollowUp - Baseline).
    assert!(
        scene
            .primitives
            .iter()
            .any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("\u{0394} = 3 (FollowUp \u{2212} Baseline"))),
        "aligned paired difference must equal Δ = 3 (FollowUp - Baseline)"
    );
    assert!(!scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("\u{0394} = -3 ("))));
}

fn run_estimation_with_method(
    ds: &DataSheet,
    method: TwoGroupMethod,
    paired_lines: bool,
    y_scale_opt: Option<Vec<curvebook_doc::AxisSegment>>,
) -> curvebook_chart::ChartScene {
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add ds");
    let spec = AnalysisSpec::new(
        SheetId::new("res-r24"),
        ds.id.clone(),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method,
            difference_direction: Some(DifferenceDirection::SecondMinusFirst),
            ..TwoGroupSpec::default()
        }),
    )
    .expect("spec");
    let rs = curvebook_stats::run_analysis(ds, &spec).expect("run two group");
    doc.add_result_sheet(rs).expect("add rs");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-r24"), ds).expect("gs");
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs.spec.primary_source_sheet_id = SheetId::new("res-r24");
    gs.spec.estimation.paired_lines = paired_lines;
    if let Some(segs) = y_scale_opt {
        gs.spec.y_axis.segments = segs;
    }
    doc.add_graph_sheet(gs.clone()).expect("add gs");
    compile_graph(&gs, &doc).expect("compile estimation plot")
}

fn extract_effect_val_and_ci(
    scene: &curvebook_chart::ChartScene,
    vals_a: &[f64],
    vals_b: &[f64],
    group_a_center: f64,
    is_ratio: bool,
) -> (f64, Option<(f64, f64)>) {
    // Reconstruct pixel->data scale directly from raw plotted observations (affine in data).
    let raw_y = |p: &curvebook_chart::scene::PlottedPointMeta| -> f64 {
        if p.source_cell.col == 0 { vals_a[p.source_cell.row] } else { vals_b[p.source_cell.row] }
    };
    let p_lo = scene.plotted_points.iter().min_by(|u, v| raw_y(u).total_cmp(&raw_y(v))).expect("min plotted point");
    let p_hi = scene.plotted_points.iter().max_by(|u, v| raw_y(u).total_cmp(&raw_y(v))).expect("max plotted point");
    let d_lo = raw_y(p_lo);
    let d_hi = raw_y(p_hi);
    let y_px_to_anchor = |y_px: f64| -> f64 { d_lo + (y_px - p_lo.center_pt.y) * (d_hi - d_lo) / (p_hi.center_pt.y - p_lo.center_pt.y) };
    let to_effect = |anchor_val: f64| if is_ratio { anchor_val / group_a_center } else { anchor_val - group_a_center };

    // Rightmost horizontal dashed alignment line tracks `eff_anchor` from `mean_b_x` -> `right_spine_x`.
    let eff_line = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(st), .. } if st.dash == LineDashStyle::Dashed => {
                if let [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] = path.commands.as_slice()
                    && (p0.y - p1.y).abs() < 1e-6
                    && (p1.x - p0.x).abs() > 20.0
                {
                    Some((p0.x, p0.y))
                } else {
                    None
                }
            }
            _ => None,
        })
        .max_by(|u, v| u.0.total_cmp(&v.0))
        .expect("dashed alignment line for Group B / effect");
    let est = to_effect(y_px_to_anchor(eff_line.1));

    // Effect CI stem uses solid stroke width 2.0 (group CI stems use 1.5).
    let eff_ci_stem = scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if st.dash == LineDashStyle::Solid && (st.width_pt - 2.0).abs() < 0.05 => {
            if let [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] = path.commands.as_slice()
                && (p0.x - p1.x).abs() < 1e-6
            {
                let val0 = to_effect(y_px_to_anchor(p0.y.max(p1.y))); // larger screen Y = smaller data value
                let val1 = to_effect(y_px_to_anchor(p0.y.min(p1.y))); // smaller screen Y = larger data value
                Some((val0, val1))
            } else {
                None
            }
        }
        _ => None,
    });
    (est, eff_ci_stem)
}

#[test]
fn estimation_plot_verifies_ci_geometry_pairing_precedence_method_estimators_and_axis_guards() {
    // R2-4: Explicit group-mean CI and difference CI whisker pixel verification across UnpairedT, WelchT, and PairedT.
    let a = [10.0, 11.0, 12.0, 10.5, 11.5, 11.0];
    let b = [14.0, 18.0, 12.0, 16.0, 20.0, 15.0];
    let ds = two_group_column_sheet("col-r24", ColumnDesignHint::PairedRepeatedMeasures, &a, &b);

    let run_with_method = |method: TwoGroupMethod, paired_lines: bool, y_scale_opt: Option<Vec<curvebook_doc::AxisSegment>>| {
        run_estimation_with_method(&ds, method, paired_lines, y_scale_opt)
    };

    let extract_vertical_whisker_spans = |scene: &curvebook_chart::ChartScene| -> Vec<(f64, f64)> {
        let mut spans: Vec<(f64, f64, f64)> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. }
                    if st.dash == LineDashStyle::Solid && (st.width_pt - 1.5).abs() < 0.05 || (st.width_pt - 2.0).abs() < 0.05 =>
                {
                    if let [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] = path.commands.as_slice()
                        && (p0.x - p1.x).abs() < 1e-6
                        && (p1.y - p0.y).abs() > 2.0
                    {
                        Some((p0.x, p0.y.min(p1.y), p0.y.max(p1.y)))
                    } else {
                        None
                    }
                }
                _ => None,
            })
            .collect();
        spans.sort_by(|x, y| x.0.total_cmp(&y.0));
        spans.into_iter().map(|(_, top, bot)| (top, bot)).collect()
    };

    let sc_unpaired = run_with_method(TwoGroupMethod::UnpairedT, false, None);
    let sc_welch = run_with_method(TwoGroupMethod::WelchT, false, None);
    let sc_paired = run_with_method(TwoGroupMethod::PairedT, true, None);
    assert!(sc_unpaired.warnings.is_empty());
    assert!(sc_welch.warnings.is_empty());
    assert!(sc_paired.warnings.is_empty());

    let w_unpaired = extract_vertical_whisker_spans(&sc_unpaired);
    let w_welch = extract_vertical_whisker_spans(&sc_welch);
    let w_paired = extract_vertical_whisker_spans(&sc_paired);
    // Group A CI, Group B CI, and Difference CI (3 vertical CI stems).
    assert_eq!(w_unpaired.len(), 3, "expected 3 CI stems (A, B, Diff), got {w_unpaired:?}");
    assert_eq!(w_welch.len(), 3);
    assert_eq!(w_paired.len(), 3);

    // Group A & B individual CIs have identical sample means/SEs across UnpairedT and WelchT, while
    // Welch's Satterthwaite df makes the difference CI slightly wider than pooled Student t.
    let len_u_a = w_unpaired[0].1 - w_unpaired[0].0;
    let len_u_b = w_unpaired[1].1 - w_unpaired[1].0;
    let len_u_diff = w_unpaired[2].1 - w_unpaired[2].0;
    let len_w_diff = w_welch[2].1 - w_welch[2].0;
    let len_p_diff = w_paired[2].1 - w_paired[2].0;
    assert!(len_u_b > len_u_a * 2.0, "Group B variance is much larger than Group A");
    assert!(len_w_diff > len_u_diff, "Welch diff CI ({len_w_diff}) must be wider than pooled ({len_u_diff}) for equal n, unequal var");
    assert!((len_p_diff - len_u_diff).abs() > 1e-3, "Paired diff CI must differ from unpaired diff CI");

    // CUC-4 #2 & N10-1: PairedRepeatedMeasures + linked UnpairedT with estimation_paired_lines = true
    // must ignore slope lines (emit warning, 0 slope lines) and match UnpairedT diff CI exactly.
    let sc_unpaired_toggled = run_with_method(TwoGroupMethod::UnpairedT, true, None);
    assert!(sc_unpaired_toggled.warnings.iter().any(|w| w.code == "paired_lines_ignored_for_unpaired_test"));
    let slope_count = sc_unpaired_toggled
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { path, stroke: Some(st), .. }
                    if st.dash == LineDashStyle::Solid
                        && matches!(path.commands.as_slice(), [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)]
                            if (p1.x - p0.x).abs() > 20.0 && (p1.y - p0.y).abs() > 1.0)
            )
        })
        .count();
    assert_eq!(slope_count, 0, "unpaired test must not draw paired slope lines");
    let w_toggled = extract_vertical_whisker_spans(&sc_unpaired_toggled);
    assert!(((w_toggled[2].1 - w_toggled[2].0) - len_u_diff).abs() < 1e-6);

    // Unlinked PairedRepeatedMeasures with estimation_paired_lines = false must NOT force paired mode.
    let mut doc_unlinked = ProjectDocument::default();
    doc_unlinked.add_data_sheet(ds.clone()).expect("add ds");
    let mut gs_unlinked = GraphSheet::new_uninitialized_for_data(SheetId::new("g-unlinked"), &ds).expect("gs");
    gs_unlinked.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_unlinked.spec.estimation.paired_lines = false;
    let sc_unlinked = compile_graph(&gs_unlinked, &doc_unlinked).expect("compile unlinked");
    assert!(
        !sc_unlinked.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Paired"))),
        "PairedRepeatedMeasures must not force paired mode when estimation_paired_lines == false"
    );

    // CUC-4 #1: Segmented Y-axis & incompatible non-linear Y-axis emit warnings and fall back cleanly,
    // whereas RatioPairedT on Log10 Y-axis succeeds natively.
    let seg_broken = vec![
        curvebook_doc::AxisSegment {
            min: Some(0.0),
            max: Some(12.0),
            scale: curvebook_math::AxisScale::Linear,
            length_share: 1.0,
            ..Default::default()
        },
        curvebook_doc::AxisSegment {
            min: Some(14.0),
            max: Some(25.0),
            scale: curvebook_math::AxisScale::Linear,
            length_share: 1.0,
            ..Default::default()
        },
    ];
    let sc_broken = run_with_method(TwoGroupMethod::UnpairedT, false, Some(seg_broken));
    assert!(sc_broken.warnings.iter().any(|w| w.code == "estimation_plot_segmented_y_unsupported"));

    let seg_log = vec![curvebook_doc::AxisSegment { scale: curvebook_math::AxisScale::Log10, ..Default::default() }];
    let sc_log_lin = run_with_method(TwoGroupMethod::UnpairedT, false, Some(seg_log.clone()));
    assert!(sc_log_lin.warnings.iter().any(|w| w.code == "estimation_plot_nonlinear_y_unsupported"));
    let sc_log_ratio = run_with_method(TwoGroupMethod::RatioPairedT, true, Some(seg_log));
    assert!(sc_log_ratio.warnings.is_empty(), "RatioPairedT on Log10 should not warn: {:?}", sc_log_ratio.warnings);

    // CUC-4 #4: Unequal paired MultipleVariables with Label IDs matches by subject ID and drops unmatched dots.
    let mut mv = MultipleVariablesTable::new(3, 5).expect("mv");
    mv.variables[0].title = String::from("Subject");
    mv.variables[0].lock_role(VariableRole::Label);
    mv.variables[1].title = String::from("Arm");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Resp");
    let rows = [("S1", "Pre", 10.0), ("S2", "Pre", 12.0), ("S2", "Post", 15.0), ("S1", "Post", 13.0), ("S3", "Post", 99.0)];
    for (r, (s, arm, y)) in rows.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(s);
        mv.variables[1].cells[r] = Cell::text(arm);
        mv.variables[2].cells[r] = Cell::number(y);
    }
    let ds_mv = DataSheet::new(SheetId::new("mv-unequal"), "MV Paired", TableArchetype::MultipleVariables(mv)).expect("ds_mv");
    let mut gs_mv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv-unequal"), &ds_mv).expect("gs_mv");
    gs_mv.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_mv.spec.estimation.paired_lines = true;
    let mut doc_mv = ProjectDocument::default();
    doc_mv.add_data_sheet(ds_mv).expect("add mv");
    let sc_mv = compile_graph(&gs_mv, &doc_mv).expect("compile mv unequal");
    assert!(sc_mv.warnings.iter().any(|w| w.code == "unmatched_mv_paired_observations_omitted"));
    assert_eq!(sc_mv.plotted_points.len(), 4, "unmatched S3 must be omitted from plotted points too");
    // Paired difference (S1: 13-10=3, S2: 15-12=3) -> Δ = 3 (Post - Pre, exact match by subject ID).
    assert!(sc_mv.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("\u{0394} = 3 (Post \u{2212} Pre"))));
    assert!(!sc_mv.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("\u{0394} = -3 ("))));
}

#[test]
fn estimation_plot_cross_checks_ratio_nonparametric_oracles_and_missing_ci() {
    let a = [10.0, 11.0, 12.0, 10.5, 11.5, 11.0];
    let b = [14.0, 18.0, 12.0, 16.0, 20.0, 15.0];
    let ds = two_group_column_sheet("col-t1f4", ColumnDesignHint::PairedRepeatedMeasures, &a, &b);

    let oracles = chart_oracles();
    let g_a = (a.iter().map(|v| v.ln()).sum::<f64>() / (a.len() as f64)).exp();
    let ratio_cases = [
        ("estimation_lognormal_unpaired_t", TwoGroupMethod::LognormalUnpairedT, false),
        ("estimation_lognormal_welch_t", TwoGroupMethod::LognormalWelchT, false),
        ("estimation_ratio_paired_t", TwoGroupMethod::RatioPairedT, true),
    ];
    for (case_id, method, paired) in ratio_cases {
        let sc = run_estimation_with_method(&ds, method, paired, None);
        assert!(sc.warnings.is_empty(), "{method:?} warnings: {:?}", sc.warnings);
        let (est, ci_opt) = extract_effect_val_and_ci(&sc, &a, &b, g_a, true);
        let (ci_lo, ci_hi) = ci_opt.expect("ratio CI whisker");
        oracles.assert_case(case_id, &[("estimate", est.into()), ("ci_lower", ci_lo.into()), ("ci_upper", ci_hi.into())]);
        assert!(
            sc.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("(Treated / Control, 95% CI)"))),
            "{method:?} must display Treated / Control Ratio footer"
        );
        assert!(
            sc.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("geometric means (Treated / Control)"))),
            "{method:?} must label geometric mean ratio axis as Treated / Control"
        );
    }

    let mut a_sorted = a.to_vec();
    a_sorted.sort_by(f64::total_cmp);
    let med_a = 0.5 * (a_sorted[a_sorted.len() / 2 - 1] + a_sorted[a_sorted.len() / 2]);
    let nonparam_cases = [
        ("estimation_mann_whitney_hl", TwoGroupMethod::MannWhitneyU, false),
        ("estimation_wilcoxon_paired_hl", TwoGroupMethod::WilcoxonSignedRank, true),
        ("estimation_paired_sign_median", TwoGroupMethod::PairedSignTest, true),
    ];
    for (case_id, method, paired) in nonparam_cases {
        let sc = run_estimation_with_method(&ds, method, paired, None);
        assert!(sc.warnings.is_empty(), "{method:?} warnings: {:?}", sc.warnings);
        let (est, ci_opt) = extract_effect_val_and_ci(&sc, &a, &b, med_a, false);
        let (ci_lo, ci_hi) = ci_opt.expect("nonparametric CI whisker");
        oracles.assert_case(case_id, &[("estimate", est.into()), ("ci_lower", ci_lo.into()), ("ci_upper", ci_hi.into())]);
        assert!(
            sc.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("(Treated \u{2212} Control, 95% CI)"))),
            "{method:?} must display Treated - Control HL footer"
        );
    }

    // T1F-3: Small sample sizes where `paired_sign_test` / `wilcoxon_matched_pairs` return `None` CI
    // must NOT emit a zero-width whisker or claim "95% CI", and must emit a warning.
    let a2 = [10.0, 12.0];
    let b2 = [14.0, 18.0];
    let ds2 = two_group_column_sheet("col-n2", ColumnDesignHint::PairedRepeatedMeasures, &a2, &b2);
    for method in [TwoGroupMethod::PairedSignTest, TwoGroupMethod::WilcoxonSignedRank] {
        let sc2 = run_estimation_with_method(&ds2, method, true, None);
        assert!(
            sc2.warnings.iter().any(|w| w.code == "estimation_plot_ci_unavailable"),
            "{method:?} n=2 expected estimation_plot_ci_unavailable warning, got {:?}",
            sc2.warnings
        );
        let (_, ci_missing) = extract_effect_val_and_ci(&sc2, &a2, &b2, 11.0, false);
        assert!(ci_missing.is_none(), "{method:?} n=2 must NOT draw a zero-width effect CI whisker");
        assert!(!sc2.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("95% CI"))));
        assert!(sc2.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("(Treated \u{2212} Control)"))));
    }
}

#[test]
fn r26_7_bootstrap_half_violin_cumming_layouts_and_degenerate_guards() {
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec, CartesianOrientation, EstimationComparisonMode, EstimationEffectSize};

    fn multi_col_sheet(id: &str, cols: &[(&str, &[f64])]) -> DataSheet {
        let max_len = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(0);
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols.len(), max_len).expect("col");
        for (ci, (title, vals)) in cols.iter().enumerate() {
            col.data_sets[ci].title = (*title).to_owned();
            for (r, &v) in vals.iter().enumerate() {
                col.data_sets[ci].cells[r][0] = Cell::number(v);
            }
        }
        DataSheet::new(SheetId::new(id), "Multi", TableArchetype::Column(col)).expect("ds")
    }

    fn count_half_violin_polygons(scene: &curvebook_chart::ChartScene) -> usize {
        scene
            .primitives
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    ScenePrimitive::Path { path, fill: Some(_), .. }
                        if matches!(path.commands.last(), Some(PathCmd::Close))
                            && (path.commands.len() >= 20
                                || (path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. }))
                                    && path.commands.iter().any(|c| matches!(c, PathCmd::LineTo(_)))))
                )
            })
            .count()
    }

    // 1. Two-group BCa half-violin + linked ResultSheet::bootstrap_distributions reuse + cache latency < 50 ms.
    let a = [10.0, 11.2, 14.5, 10.6, 13.6, 12.4, 11.1, 10.8];
    let b = [12.1, 15.3, 15.9, 14.4, 16.0, 15.2, 13.8, 15.6];
    let ds2 = two_group_column_sheet("col-boot", ColumnDesignHint::UnpairedReplicates, &a, &b);
    let boot = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 2_000, seed: 77 };
    let spec2 = AnalysisSpec::new(
        SheetId::new("res-boot"),
        SheetId::new("col-boot"),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::WelchT,
            bootstrap_ci: Some(boot),
            difference_direction: Some(DifferenceDirection::SecondMinusFirst),
            ..TwoGroupSpec::default()
        }),
    )
    .unwrap();
    let res2 = curvebook_stats::run_analysis(&ds2, &spec2).expect("bootstrap analysis");
    let mut gs2 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-boot"), &ds2).expect("gs");
    gs2.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs2.spec.estimation.bootstrap = boot;
    let mut doc2 = ProjectDocument::default();
    doc2.add_data_sheet(ds2).unwrap();
    doc2.add_result_sheet(res2).unwrap();
    doc2.add_graph_sheet(gs2.clone()).unwrap();

    let sc_boot = compile_graph(&gs2, &doc2).expect("compile boot");
    assert_eq!(count_half_violin_polygons(&sc_boot), 1, "expected 1 bootstrap half-violin polygon");
    let oracle_boot = curvebook_stats::bootstrap::bootstrap_two_group_effect_distribution(
        &b,
        &a,
        false,
        EstimationEffectSize::MeanDifference,
        curvebook_math::ConfidenceLevel::DEFAULT_95,
        boot,
    )
    .expect("oracle");
    assert!((oracle_boot.ci.estimate - 3.0125).abs() < 1e-12);
    let expected_footer = "\u{0394} = 3.0125 (Treated \u{2212} Control, 95% CI)";
    let scene_texts: Vec<String> = sc_boot
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(scene_texts.iter().any(|t| t == expected_footer), "scene must contain exact bootstrap footer `{expected_footer}`, got: {scene_texts:?}");
    let linked_dist = doc2.result_sheets[0].bootstrap_distributions.first().expect("linked bootstrap distribution");
    assert_eq!(linked_dist.method, BootstrapCiMethod::Bca);
    assert!((linked_dist.estimate - oracle_boot.ci.estimate).abs() < 1e-12);
    assert!(linked_dist.lower < oracle_boot.ci.estimate && oracle_boot.ci.estimate < linked_dist.upper);

    // Disable half-violin via show_bootstrap_curve=false.
    let mut gs_no_violin = gs2.clone();
    gs_no_violin.spec.estimation.show_bootstrap_curve = false;
    let sc_no_violin = compile_graph(&gs_no_violin, &doc2).expect("compile no violin");
    assert_eq!(count_half_violin_polygons(&sc_no_violin), 0);

    // Unlinked standardized Hedges' g and Cliff's delta render independent contrast axis & repeated compile stays deterministic via LRU cache.
    for eff in [EstimationEffectSize::HedgesG, EstimationEffectSize::CliffsDelta] {
        let mut gs_std = gs2.clone();
        gs_std.spec.estimation.effect_size = eff;
        let warm = compile_graph(&gs_std, &doc2).expect("warm compile");
        let sc_cached = compile_graph(&gs_std, &doc2).expect("cached compile");
        assert_eq!(warm.primitives, sc_cached.primitives, "repeat compile for {eff:?} must be bit-identical via LRU cache");
        assert_eq!(count_half_violin_polygons(&sc_cached), 1);
    }

    // 2. Cumming multi-group layouts: SharedControl, PairedRepeated, AdjacentPairs (4 cols & odd 3 cols), Horizontal.
    let c0 = [10.0, 10.5, 11.0, 10.2, 10.8, 10.4];
    let c1 = [13.0, 13.6, 14.1, 13.2, 13.9, 13.5];
    let c2 = [16.0, 16.4, 17.0, 16.1, 16.8, 16.5];
    let c3 = [18.5, 19.0, 19.4, 18.7, 19.1, 18.9];
    let ds4 = multi_col_sheet("col-4", &[("Baseline", &c0), ("Dose1", &c1), ("Dose2", &c2), ("Dose3", &c3)]);
    let mut doc4 = ProjectDocument::default();
    doc4.add_data_sheet(ds4.clone()).unwrap();

    for (mode, orient, expected_violins) in [
        (EstimationComparisonMode::SharedControl, CartesianOrientation::Vertical, 3),
        (EstimationComparisonMode::PairedRepeated, CartesianOrientation::Vertical, 3),
        (EstimationComparisonMode::AdjacentPairs, CartesianOrientation::Vertical, 2),
        (EstimationComparisonMode::SharedControl, CartesianOrientation::Horizontal, 3),
    ] {
        let mut gs4 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-4"), &ds4).unwrap();
        gs4.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
        gs4.spec.orientation = orient;
        gs4.spec.estimation.comparison_mode = mode;
        gs4.spec.estimation.paired_lines = mode == EstimationComparisonMode::PairedRepeated;
        doc4.graph_sheets.clear();
        doc4.add_graph_sheet(gs4.clone()).unwrap();
        let sc4 = compile_graph(&gs4, &doc4).expect("cumming 4-col");
        assert_eq!(count_half_violin_polygons(&sc4), expected_violins, "violin count for {mode:?} {orient:?}");
        assert_eq!(sc4.plotted_points.len(), 24, "all 24 raw observations plotted");
    }

    // Odd trailing column in AdjacentPairs emits warning & compares only first pair.
    let ds3 = multi_col_sheet("col-3", &[("A", &c0), ("B", &c1), ("Trailing", &c2)]);
    let mut gs3 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-3"), &ds3).unwrap();
    gs3.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs3.spec.estimation.comparison_mode = EstimationComparisonMode::AdjacentPairs;
    let mut doc3 = ProjectDocument::default();
    doc3.add_data_sheet(ds3).unwrap();
    doc3.add_graph_sheet(gs3.clone()).unwrap();
    let sc3 = compile_graph(&gs3, &doc3).expect("odd adjacent pairs");
    assert!(sc3.warnings.iter().any(|w| w.code == "estimation_adjacent_trailing_column"));
    assert_eq!(count_half_violin_polygons(&sc3), 1);

    // 3. Degenerate constant groups never panic and still render cleanly.
    let ds_const = multi_col_sheet("col-const", &[("ConstA", &[5.0, 5.0, 5.0]), ("ConstB", &[8.0, 8.0, 8.0])]);
    let mut gs_const = GraphSheet::new_uninitialized_for_data(SheetId::new("g-const"), &ds_const).unwrap();
    gs_const.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    let mut doc_const = ProjectDocument::default();
    doc_const.add_data_sheet(ds_const).unwrap();
    doc_const.add_graph_sheet(gs_const.clone()).unwrap();
    let sc_const = compile_graph(&gs_const, &doc_const).expect("constant groups");
    assert_eq!(sc_const.plotted_points.len(), 6);
}

#[test]
fn cb_065_cb_136_cb_137_cb_138_cb_161_estimation_direction_methods_pairing_and_lognormal() {
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec, CartesianOrientation, EstimationComparisonMode, EstimationEffectSize};

    let a = [10.0, 11.0, 12.0, 10.5, 11.5, 11.0]; // mean = 11.0
    let b = [14.0, 15.0, 16.0, 14.5, 15.5, 15.0]; // mean = 15.0 (Treated - Control = +4.0)
    let ds = two_group_column_sheet("col-cb65", ColumnDesignHint::UnpairedReplicates, &a, &b);

    // CB-065 + CB-136: Auto and SharedControl with/without bootstrap curve and with/without linked t-test
    // all orient effects uniformly as Treated - Control (> 0), including Hedges' g and Cliff's delta.
    for effect in [EstimationEffectSize::MeanDifference, EstimationEffectSize::HedgesG, EstimationEffectSize::CliffsDelta] {
        for mode in [EstimationComparisonMode::Auto, EstimationComparisonMode::SharedControl] {
            for show_boot in [true, false] {
                let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cb"), &ds).expect("gs");
                gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
                gs.spec.estimation.comparison_mode = mode;
                gs.spec.estimation.effect_size = effect;
                gs.spec.estimation.show_bootstrap_curve = show_boot;
                let mut doc = ProjectDocument::default();
                doc.add_data_sheet(ds.clone()).unwrap();
                doc.add_graph_sheet(gs.clone()).unwrap();
                let sc = compile_graph(&gs, &doc).expect("compile unlinked");
                let texts: Vec<String> = sc
                    .primitives
                    .iter()
                    .filter_map(|p| match p {
                        ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                        _ => None,
                    })
                    .collect();
                assert!(
                    texts.iter().any(|s| s.contains("Treated \u{2212} Control")),
                    "expected Treated - Control label for {effect:?}/{mode:?}/boot={show_boot}, got {texts:?}"
                );
                assert!(
                    !texts.iter().any(|s| s.contains("Control \u{2212} Treated") || s.contains("= -")),
                    "unexpected reversed sign for {effect:?}/{mode:?}/boot={show_boot}: {texts:?}"
                );
            }
        }
    }

    // CB-137: Unlinked MedianDifference computes sample median difference (not Hodges-Lehmann)
    // and clearly distinguishes Sample median difference vs linked Mann-Whitney Hodges-Lehmann.
    let a_skew = [1.0, 2.0, 3.0, 4.0, 100.0]; // sample median = 3.0
    let b_skew = [10.0, 11.0, 12.0, 13.0, 200.0]; // sample median = 12.0 -> med diff = +9.0
    let ds_skew = two_group_column_sheet("col-cb137", ColumnDesignHint::UnpairedReplicates, &a_skew, &b_skew);
    let mut gs_med = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cb137"), &ds_skew).unwrap();
    gs_med.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_med.spec.estimation.effect_size = EstimationEffectSize::MedianDifference;
    gs_med.spec.estimation.show_bootstrap_curve = false;
    let mut doc_skew = ProjectDocument::default();
    doc_skew.add_data_sheet(ds_skew.clone()).unwrap();
    doc_skew.add_graph_sheet(gs_med.clone()).unwrap();
    let sc_med = compile_graph(&gs_med, &doc_skew).expect("median diff");
    let (med_est, _) = extract_effect_val_and_ci(&sc_med, &a_skew, &b_skew, 3.0, false);
    assert!((med_est - 9.0).abs() < 1e-8, "expected sample median diff 9.0, got {med_est}");
    assert!(sc_med.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Median difference"))));

    // CB-138: PairedRepeated mode on 2-group Unpaired data with paired_lines=false must still
    // compute paired mean diff and narrower paired CI matching paired_t_test(&b, &a).
    let a_pair = [10.0, 20.0, 30.0, 40.0, 50.0, 60.0];
    let b_pair = [13.0, 22.9, 33.1, 43.0, 52.9, 63.1]; // strong pairing -> mean diff = +3.0, tiny paired SD ~ 0.09
    let ds_pair = two_group_column_sheet("col-cb138", ColumnDesignHint::UnpairedReplicates, &a_pair, &b_pair);
    let mut gs_pair = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cb138"), &ds_pair).unwrap();
    gs_pair.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_pair.spec.estimation.comparison_mode = EstimationComparisonMode::PairedRepeated;
    gs_pair.spec.estimation.show_bootstrap_curve = false;
    gs_pair.spec.estimation.paired_lines = false;
    let mut doc_pair = ProjectDocument::default();
    doc_pair.add_data_sheet(ds_pair).unwrap();
    doc_pair.add_graph_sheet(gs_pair.clone()).unwrap();
    let sc_pair = compile_graph(&gs_pair, &doc_pair).expect("paired repeated");
    let (_, ci_pair_opt) = extract_effect_val_and_ci(&sc_pair, &a_pair, &b_pair, 35.0, false);
    let (p_lo, p_hi) = ci_pair_opt.expect("paired CI");
    assert!((p_hi - p_lo) < 0.5, "paired repeated CI must reflect strong pairing (width < 0.5), got ({p_lo}, {p_hi})");

    // CB-161: Cumming mode with linked LognormalUnpairedT displays ratio scale and consistent values
    // across Vertical and Horizontal orientations, with and without bootstrap curves.
    let mut col_cum = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    col_cum.data_sets[0].title = String::from("Ctrl");
    col_cum.data_sets[1].title = String::from("Dose1");
    col_cum.data_sets[2].title = String::from("Dose2");
    for (r, v) in [1.0, 2.0, 4.0, 8.0].into_iter().enumerate() {
        col_cum.data_sets[0].cells[r][0] = Cell::number(v);
        col_cum.data_sets[1].cells[r][0] = Cell::number(v * 10.0);
        col_cum.data_sets[2].cells[r][0] = Cell::number(v * 2.0);
    }
    let ds_cum = DataSheet::new(SheetId::new("col-cb161"), "Lognormal Cumming", TableArchetype::Column(col_cum)).unwrap();
    let spec_log = AnalysisSpec::new(
        SheetId::new("res-cb161"),
        SheetId::new("col-cb161"),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::LognormalUnpairedT,
            bootstrap_ci: Some(BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 19 }),
            ..TwoGroupSpec::default()
        }),
    )
    .unwrap();
    let rs_log = curvebook_stats::run_analysis(&ds_cum, &spec_log).expect("run lognormal");
    for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
        for show_boot in [true, false] {
            let mut gs_cum = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cb161"), &ds_cum).unwrap();
            gs_cum.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
            gs_cum.spec.primary_source_sheet_id = SheetId::new("res-cb161");
            gs_cum.spec.orientation = orient;
            gs_cum.spec.estimation.comparison_mode = EstimationComparisonMode::SharedControl;
            gs_cum.spec.estimation.show_bootstrap_curve = show_boot;
            gs_cum.spec.estimation.bootstrap = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 19 };
            let mut doc_cum = ProjectDocument::default();
            doc_cum.add_data_sheet(ds_cum.clone()).unwrap();
            doc_cum.add_result_sheet(rs_log.clone()).unwrap();
            doc_cum.add_graph_sheet(gs_cum.clone()).unwrap();
            let sc_cum = compile_graph(&gs_cum, &doc_cum).expect("cumming lognormal");
            let texts: Vec<String> = sc_cum
                .primitives
                .iter()
                .filter_map(|p| match p {
                    ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
                    _ => None,
                })
                .collect();
            assert!(
                texts.iter().any(|s| s.contains("Ratio of geometric means")),
                "expected ratio axis title for {orient:?}/boot={show_boot}: {texts:?}"
            );
            assert!(
                !texts.iter().any(|s| s == "1e-12"),
                "ratio axis must not collapse lower bound to 1e-12 for {orient:?}/boot={show_boot}: {texts:?}"
            );
            // Both Vertical and Horizontal must place the null ratio line (x or y dashed line) inside the effect panel.
            let has_null_dashed = sc_cum.primitives.iter().any(|p| match p {
                ScenePrimitive::Path { path, stroke: Some(st), .. } if st.dash == LineDashStyle::Dashed => {
                    matches!(path.commands.as_slice(), [PathCmd::MoveTo(_), PathCmd::LineTo(_)])
                }
                _ => false,
            });
            assert!(has_null_dashed, "expected ratio null reference line for {orient:?}/boot={show_boot}");
        }
    }
}

#[test]
fn cb_139_zero_variance_estimation_plot_emits_warning_and_omits_interval() {
    let a = [5.0, 5.0, 5.0, 5.0];
    let b = [7.0, 7.0, 7.0, 7.0];
    let ds = two_group_column_sheet("col-cb139", ColumnDesignHint::UnpairedReplicates, &a, &b);
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cb139"), &ds).unwrap();
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();
    let sc = compile_graph(&gs, &doc).expect("compile zero var");
    assert!(
        sc.warnings.iter().any(|w| w.code == "estimation_bootstrap_degenerate"),
        "expected estimation_bootstrap_degenerate warning, got {:?}",
        sc.warnings
    );
    let (est, ci_opt) = extract_effect_val_and_ci(&sc, &a, &b, 5.0, false);
    assert!((est - 2.0).abs() < 1e-6, "expected effect diff=2.0, got {est}");
    assert!(ci_opt.is_none(), "zero-variance groups must NOT draw a zero-width effect CI whisker");
}

#[test]
fn cb_783_estimation_plot_beeswarm_handles_many_tied_values_fast() {
    let n = 600;
    let a = vec![10.0_f64; n];
    let b = vec![14.0_f64; n];
    let ds = two_group_column_sheet("est-783", ColumnDesignHint::UnpairedReplicates, &a, &b);
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-783"), &ds).unwrap();
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();
    let sc = compile_graph(&gs, &doc).expect("compile estimation plot with 600 tied observations per group");
    assert_eq!(sc.plotted_points.len(), 2 * n);
}

#[test]
fn cb_812_estimation_plot_treats_paired_yuen_t_as_paired_trimmed_mean() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, EstimationComparisonMode, ResultSheet, ResultStatus, TwoGroupMethod, TwoGroupSpec};

    let a = [10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 100.0];
    let b = [12.0, 13.5, 14.2, 15.1, 16.3, 17.0, 18.4, 19.2, 20.5, 102.0];
    let ds = two_group_column_sheet("est-812", ColumnDesignHint::PairedRepeatedMeasures, &a, &b);

    let tg = TwoGroupSpec { method: TwoGroupMethod::PairedYuenT, trim_proportion: 0.20, ..TwoGroupSpec::default() };
    let mut spec = AnalysisSpec::new(SheetId::new("res-812"), SheetId::new("est-812"), AnalysisKind::TwoGroupComparison(tg)).unwrap();
    spec.selected_data_sets = vec![0, 1];
    let mut res = ResultSheet::new(spec).unwrap();
    res.status = ResultStatus::UpToDate;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-812"), &ds).unwrap();
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs.spec.estimation.paired_lines = true;
    gs.spec.estimation.comparison_mode = EstimationComparisonMode::PairedRepeated;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_result_sheet(res).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();

    let sc = compile_graph(&gs, &doc).expect("compile PairedYuenT estimation plot");
    assert!(
        !sc.warnings.iter().any(|w| w.code == "paired_lines_ignored_for_unpaired_test"),
        "PairedYuenT must be recognized as paired without paired_lines_ignored_for_unpaired_test: {:?}",
        sc.warnings
    );
    let texts: Vec<String> = sc
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("Paired trimmed mean diff.")),
        "PairedYuenT estimation plot must label paired trimmed mean difference, got {texts:?}"
    );
}

#[test]
fn linked_yuen_plot_uses_studentized_trimmed_estimates_and_intervals() {
    use curvebook_doc::{BootstrapCiSpec, PairedTrimmedEstimand};

    let a = [10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 110.0];
    let b = [12.0, 13.5, 14.2, 15.1, 16.3, 17.0, 18.4, 19.2, 20.5, 22.0];
    for (method, hint, estimand) in [
        (TwoGroupMethod::YuenT, ColumnDesignHint::UnpairedReplicates, PairedTrimmedEstimand::WithinPairDifferences),
        (TwoGroupMethod::PairedYuenT, ColumnDesignHint::PairedRepeatedMeasures, PairedTrimmedEstimand::WithinPairDifferences),
        (TwoGroupMethod::PairedYuenT, ColumnDesignHint::PairedRepeatedMeasures, PairedTrimmedEstimand::MarginalTrimmedMeans),
    ] {
        let ds = two_group_column_sheet("yuen-data", hint, &a, &b);
        let spec = AnalysisSpec::new(
            SheetId::new("yuen-result"),
            ds.id.clone(),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method,
                trim_proportion: 0.20,
                paired_trimmed_estimand: estimand,
                difference_direction: Some(DifferenceDirection::SecondMinusFirst),
                bootstrap_ci: Some(BootstrapCiSpec { resamples: 1_000, seed: 17, ..BootstrapCiSpec::default() }),
                ..TwoGroupSpec::default()
            }),
        )
        .unwrap();
        let res = curvebook_stats::run_analysis(&ds, &spec).expect("Yuen analysis");
        let scalar = |key| res.scalars.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("missing {key} for {method:?} {estimand:?}")).value;
        let expected = scalar("BootstrapTrimmedDiffEstimate");
        let (expected_lo, expected_hi) = (scalar("BootstrapTrimmedDiffLower"), scalar("BootstrapTrimmedDiffUpper"));
        let group_a_center = res.scalars.iter().find(|s| s.key == "TrimmedMean" && s.data_set_index == Some(0)).expect("group A center").value;

        let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("yuen-plot"), &ds).unwrap();
        graph.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
        graph.spec.primary_source_sheet_id = res.id.clone();
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).unwrap();
        doc.add_result_sheet(res).unwrap();
        doc.add_graph_sheet(graph.clone()).unwrap();

        let scene = compile_graph(&graph, &doc).expect("Yuen estimation plot");
        let (estimate, ci) = extract_effect_val_and_ci(&scene, &a, &b, group_a_center, false);
        let (lo, hi) = ci.expect("studentized interval whisker");
        assert!(expected > 0.0 && estimate > 0.0, "{method:?} {estimand:?}: the outlier reversed the plotted effect");
        for (actual, expected) in [(estimate, expected), (lo, expected_lo), (hi, expected_hi)] {
            assert!((actual - expected).abs() < 1e-8, "{method:?} {estimand:?}: got {actual}, expected {expected}");
        }
    }
}

#[test]
fn f24_estimation_plots_respect_mv_cols_selected_cols_series_and_dunnett_control() {
    use curvebook_doc::{
        CartesianOrientation, EstimationComparisonMode, EstimationEffectSize, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod,
        ResultSheet, ResultStatus,
    };

    let scene_texts = |scene: &curvebook_chart::ChartScene| -> Vec<String> {
        scene.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect()
    };

    // 1. Linked MV TwoGroupComparison in Cumming layout (HedgesG) preserves mv_group_column / mv_response_column.
    let mut mv = MultipleVariablesTable::new(4, 8).expect("mv");
    mv.variables[0].title = "ExtraCat".into();
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = "ExtraNum".into();
    mv.variables[2].title = "Cohort".into();
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[3].title = "Response".into();
    for r in 0..8 {
        mv.variables[0].cells[r] = Cell::text(if r < 4 { "WrongA" } else { "WrongB" });
        mv.variables[1].cells[r] = Cell::number(900.0 + r as f64);
        mv.variables[2].cells[r] = Cell::text(if r < 4 { "Ctrl" } else { "Drug" });
        mv.variables[3].cells[r] = Cell::number(if r < 4 { 10.0 + r as f64 } else { 20.0 + (r - 4) as f64 });
    }
    let ds_mv = DataSheet::new(SheetId::new("mv-f24"), "MvF24", TableArchetype::MultipleVariables(mv)).expect("ds");
    let tg_spec = AnalysisSpec::new(
        SheetId::new("res-mv-f24"),
        ds_mv.id.clone(),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::UnpairedT,
            mv_group_column: Some(2),
            mv_response_column: Some(3),
            ..TwoGroupSpec::default()
        }),
    )
    .expect("spec");
    let mut res_mv = ResultSheet::new(tg_spec).expect("res");
    res_mv.status = ResultStatus::UpToDate;
    let mut gs_mv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv-f24"), &ds_mv).expect("gs");
    gs_mv.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_mv.spec.primary_source_sheet_id = res_mv.id.clone();
    gs_mv.spec.estimation.effect_size = EstimationEffectSize::HedgesG;
    let mut doc_mv = ProjectDocument::default();
    doc_mv.add_data_sheet(ds_mv).expect("add ds");
    doc_mv.add_result_sheet(res_mv).expect("add res");
    let sc_mv = compile_graph(&gs_mv, &doc_mv).expect("compile mv cumming");
    let mv_texts = scene_texts(&sc_mv);
    assert!(mv_texts.iter().any(|t| t == "Ctrl") && mv_texts.iter().any(|t| t == "Drug"), "expected Cohort levels: {mv_texts:?}");
    assert!(!mv_texts.iter().any(|t| t == "WrongA" || t == "WrongB"), "must not read ExtraCat col 0: {mv_texts:?}");
    assert!(sc_mv.plotted_points.iter().all(|p| p.source_cell.col == 3), "points must read mv_response_column=3");

    // 2. Ungrouped MV Cumming respects selected_data_sets.
    let mut mv_num = MultipleVariablesTable::new(3, 5).expect("mv_num");
    mv_num.variables[0].title = "Ignored".into();
    mv_num.variables[1].title = "Alpha".into();
    mv_num.variables[2].title = "Beta".into();
    for r in 0..5 {
        mv_num.variables[0].cells[r] = Cell::number(500.0 + r as f64);
        mv_num.variables[1].cells[r] = Cell::number(10.0 + r as f64);
        mv_num.variables[2].cells[r] = Cell::number(16.0 + r as f64);
    }
    let ds_mv_num = DataSheet::new(SheetId::new("mv-num-f24"), "MvNum", TableArchetype::MultipleVariables(mv_num)).expect("ds");
    let mut tg_num_spec =
        AnalysisSpec::new(SheetId::new("res-mv-num"), ds_mv_num.id.clone(), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).expect("spec");
    tg_num_spec.selected_data_sets = vec![1, 2];
    let mut res_mv_num = ResultSheet::new(tg_num_spec).expect("res");
    res_mv_num.status = ResultStatus::UpToDate;
    let mut gs_mv_num = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv-num"), &ds_mv_num).expect("gs");
    gs_mv_num.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_mv_num.spec.primary_source_sheet_id = res_mv_num.id.clone();
    gs_mv_num.spec.estimation.effect_size = EstimationEffectSize::HedgesG;
    let mut doc_mv_num = ProjectDocument::default();
    doc_mv_num.add_data_sheet(ds_mv_num).expect("add ds");
    doc_mv_num.add_result_sheet(res_mv_num).expect("add res");
    let sc_mv_num = compile_graph(&gs_mv_num, &doc_mv_num).expect("compile ungrouped mv");
    let mv_num_texts = scene_texts(&sc_mv_num);
    assert!(mv_num_texts.iter().any(|t| t == "Alpha") && mv_num_texts.iter().any(|t| t == "Beta"), "{mv_num_texts:?}");
    assert!(!mv_num_texts.iter().any(|t| t == "Ignored"), "ungrouped MV must honor selected_data_sets: {mv_num_texts:?}");

    // 3. Unlinked Column Cumming & Grouped Gardner-Altman respect remapped graph.spec.series.
    let mut col4 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 4).expect("col4");
    for (c, (title, base)) in [("Inserted", 900.0), ("G1", 10.0), ("G2", 14.0), ("G3", 18.0)].into_iter().enumerate() {
        col4.data_sets[c].title = title.into();
        for r in 0..4 {
            col4.data_sets[c].cells[r][0] = Cell::number(base + r as f64);
        }
    }
    let ds_col4 = DataSheet::new(SheetId::new("col4-f24"), "Col4", TableArchetype::Column(col4)).expect("ds");
    let mut gs_col4 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-col4"), &ds_col4).expect("gs");
    gs_col4.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_col4.spec.series.try_remove(0); // Simulates series remapped to [1, 2, 3] after insertColumn(0).
    let mut doc_col4 = ProjectDocument::default();
    doc_col4.add_data_sheet(ds_col4).expect("add ds");
    let sc_col4 = compile_graph(&gs_col4, &doc_col4).expect("compile col4 cumming");
    let col4_texts = scene_texts(&sc_col4);
    assert!(col4_texts.iter().any(|t| t == "G1") && col4_texts.iter().any(|t| t == "G3"), "{col4_texts:?}");
    assert!(!col4_texts.iter().any(|t| t == "Inserted"), "unlinked Column Cumming must respect series: {col4_texts:?}");

    let mut grp3 = GroupedTable::new(SubcolumnMode::RawReplicates(1), 3, 4).expect("grp3");
    for (c, (title, base)) in [("Inserted", 500.0), ("Ctrl", 10.0), ("Trt", 16.0)].into_iter().enumerate() {
        grp3.data_sets[c].title = title.into();
        for r in 0..4 {
            grp3.data_sets[c].cells[r][0] = Cell::number(base + r as f64);
        }
    }
    let ds_grp3 = DataSheet::new(SheetId::new("grp3-f24"), "Grp3", TableArchetype::Grouped(grp3)).expect("ds");
    let mut gs_grp3 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp3"), &ds_grp3).expect("gs");
    gs_grp3.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_grp3.spec.orientation = CartesianOrientation::Horizontal;
    gs_grp3.spec.series.try_remove(0); // Remapped to [1, 2].
    let mut doc_grp3 = ProjectDocument::default();
    doc_grp3.add_data_sheet(ds_grp3.clone()).expect("add ds");
    let sc_grp3 = compile_graph(&gs_grp3, &doc_grp3).expect("compile grp3 cumming");
    let grp3_texts = scene_texts(&sc_grp3);
    assert!(grp3_texts.iter().any(|t| t == "Ctrl") && grp3_texts.iter().any(|t| t == "Trt"), "{grp3_texts:?}");
    assert!(!grp3_texts.iter().any(|t| t == "Inserted"), "unlinked Grouped Cumming must respect series: {grp3_texts:?}");

    // Grouped Gardner-Altman with 2-group linked spec empty preferred_cols fallback uses remapped series [1, 2].
    let mut gs_grp_ga = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp-ga"), &ds_grp3).expect("gs");
    gs_grp_ga.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_grp_ga.spec.series.try_remove(0); // [1, 2]
    let mut res_2g = ResultSheet::new(
        AnalysisSpec::new(SheetId::new("res-grp-2g"), ds_grp3.id.clone(), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).expect("spec"),
    )
    .expect("res");
    res_2g.status = ResultStatus::UpToDate;
    gs_grp_ga.spec.primary_source_sheet_id = res_2g.id.clone();
    doc_grp3.add_result_sheet(res_2g).expect("add res");
    let sc_grp_ga = compile_graph(&gs_grp_ga, &doc_grp3).expect("compile grp ga");
    let grp_ga_texts = scene_texts(&sc_grp_ga);
    assert!(grp_ga_texts.iter().any(|t| t == "Ctrl") && grp_ga_texts.iter().any(|t| t == "Trt"), "{grp_ga_texts:?}");
    assert!(!grp_ga_texts.iter().any(|t| t == "Inserted"), "Grouped Gardner-Altman must respect series: {grp_ga_texts:?}");

    // 4. SharedControl Cumming respects OneWayAnova Dunnett { control_column: 1 } after insertColumn(0).
    let mut anova_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 4).expect("anova_col");
    for (c, (title, base)) in [("Extra", 30.0), ("Ctrl", 10.0), ("DrugA", 15.0), ("DrugB", 22.0)].into_iter().enumerate() {
        anova_col.data_sets[c].title = title.into();
        for r in 0..4 {
            anova_col.data_sets[c].cells[r][0] = Cell::number(base + r as f64);
        }
    }
    let ds_anova = DataSheet::new(SheetId::new("col-dunnett"), "Dunnett", TableArchetype::Column(anova_col)).expect("ds");
    let anova_spec = AnalysisSpec::new(
        SheetId::new("res-dunnett"),
        ds_anova.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 1 }, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }),
    )
    .expect("spec");
    let res_anova = curvebook_stats::run_analysis(&ds_anova, &anova_spec).expect("run dunnett anova");
    let mut gs_anova = GraphSheet::new_uninitialized_for_data(SheetId::new("g-dunnett"), &ds_anova).expect("gs");
    gs_anova.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_anova.spec.primary_source_sheet_id = res_anova.id.clone();
    gs_anova.spec.estimation.comparison_mode = EstimationComparisonMode::SharedControl;
    let mut doc_anova = ProjectDocument::default();
    doc_anova.add_data_sheet(ds_anova).expect("add ds");
    doc_anova.add_result_sheet(res_anova).expect("add res");
    let sc_anova = compile_graph(&gs_anova, &doc_anova).expect("compile dunnett cumming");
    let anova_texts = scene_texts(&sc_anova);
    assert!(
        anova_texts.iter().any(|t| t.contains("(vs. Ctrl)")),
        "SharedControl Cumming must label Dunnett control_column=1 (Ctrl): {anova_texts:?}"
    );
    assert!(!anova_texts.iter().any(|t| t.contains("(vs. Extra)")), "must not hardcode control index 0: {anova_texts:?}");
}

#[test]
fn f46_estimation_plot_keeps_gardner_altman_on_insert_aligns_linked_two_group_and_guards_missing_control() {
    use curvebook_doc::{
        EstimationComparisonMode, EstimationEffectSize, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, ResultSheet,
        ResultStatus,
    };

    let scene_texts = |scene: &curvebook_chart::ChartScene| -> Vec<String> {
        scene.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect()
    };

    // 1. Unlinked vertical 2-group Gardner-Altman keeps 2-group Gardner-Altman layout after insertColumn(0) remaps series to [1, 2].
    let mut col3 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5).expect("col3");
    for (c, (title, base)) in [("Inserted", 900.0), ("Control", 10.0), ("Treated", 15.0)].into_iter().enumerate() {
        col3.data_sets[c].title = title.into();
        for r in 0..5 {
            col3.data_sets[c].cells[r][0] = Cell::number(base + r as f64);
        }
    }
    let ds3 = DataSheet::new(SheetId::new("col3-f46"), "Col3F46", TableArchetype::Column(col3)).expect("ds");
    let mut gs_ga = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ga-f46"), &ds3).expect("gs");
    gs_ga.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_ga.spec.series.try_remove(0); // Remapped to [1, 2].
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds3.clone()).expect("add ds");
    let sc_ga = compile_graph(&gs_ga, &doc).expect("compile unlinked vertical ga");
    let ga_texts = scene_texts(&sc_ga);
    assert!(
        ga_texts.iter().any(|t| t.contains("\u{0394} = 5 (Treated \u{2212} Control, 95% CI)")),
        "remapped 2-series vertical plot must stay Gardner-Altman, not flip to Cumming: {ga_texts:?}"
    );
    assert!(!ga_texts.iter().any(|t| t == "Inserted"), "must not plot inserted col 0: {ga_texts:?}");

    // 2. Linked TwoGroupComparison with empty selected_data_sets and series=[1, 2] plots [1, 2] in Cumming (HedgesG) just like Gardner-Altman.
    let mut res_2g = ResultSheet::new(
        AnalysisSpec::new(SheetId::new("res-2g-f46"), ds3.id.clone(), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).expect("spec"),
    )
    .expect("res");
    res_2g.status = ResultStatus::UpToDate;
    doc.add_result_sheet(res_2g.clone()).expect("add res");
    let mut gs_hg = gs_ga.clone();
    gs_hg.id = SheetId::new("g-hg-f46");
    gs_hg.spec.primary_source_sheet_id = res_2g.id.clone();
    gs_hg.spec.estimation.effect_size = EstimationEffectSize::HedgesG;
    let sc_hg = compile_graph(&gs_hg, &doc).expect("compile linked 2g hedges g");
    let hg_texts = scene_texts(&sc_hg);
    assert!(hg_texts.iter().any(|t| t == "Control") && hg_texts.iter().any(|t| t == "Treated"), "{hg_texts:?}");
    assert!(!hg_texts.iter().any(|t| t == "Inserted"), "linked TwoGroupComparison Cumming must honor series=[1,2]: {hg_texts:?}");

    // 3. SharedControl Cumming with OneWayAnova Dunnett { control_column: 1 } where Control has n=1 must warn & omit contrasts instead of rebinding to col 0.
    let mut col_ctrl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 3).expect("col_ctrl");
    for (c, (title, base)) in [("DrugA", 10.0), ("Control", 20.0), ("DrugB", 30.0)].into_iter().enumerate() {
        col_ctrl.data_sets[c].title = title.into();
        for r in 0..3 {
            col_ctrl.data_sets[c].cells[r][0] = Cell::number(base + r as f64);
        }
    }
    col_ctrl.data_sets[1].cells[1][0].excluded = true;
    col_ctrl.data_sets[1].cells[2][0].excluded = true; // Control now has n=1.
    let ds_ctrl = DataSheet::new(SheetId::new("col-ctrl-n1"), "CtrlN1", TableArchetype::Column(col_ctrl)).expect("ds");
    let anova_spec = AnalysisSpec::new(
        SheetId::new("res-dunnett-n1"),
        ds_ctrl.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 1 }, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }),
    )
    .expect("spec");
    let mut res_ctrl = ResultSheet::new(anova_spec).expect("res");
    res_ctrl.status = ResultStatus::UpToDate;
    let mut gs_ctrl = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ctrl-n1"), &ds_ctrl).expect("gs");
    gs_ctrl.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_ctrl.spec.primary_source_sheet_id = res_ctrl.id.clone();
    gs_ctrl.spec.estimation.comparison_mode = EstimationComparisonMode::SharedControl;
    let mut doc_ctrl = ProjectDocument::default();
    doc_ctrl.add_data_sheet(ds_ctrl).expect("add ds");
    doc_ctrl.add_result_sheet(res_ctrl).expect("add res");
    let sc_ctrl = compile_graph(&gs_ctrl, &doc_ctrl).expect("compile missing control");
    assert!(
        sc_ctrl.warnings.iter().any(|w| w.code == "estimation_missing_control_group" && w.message.contains("Control")),
        "expected estimation_missing_control_group naming Control, got {:?}",
        sc_ctrl.warnings
    );
    assert!(sc_ctrl.plotted_points.is_empty(), "must not silently plot DrugB - DrugA when Dunnett Control dropped out");
}

#[test]
fn f61_one_way_anova_estimation_stays_on_mv_numeric_cols_and_honors_series_without_control_col() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, EstimationComparisonMode, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec,
        OneWayMethod, VariableRole,
    };

    // (a) MV table with 3 numeric columns ["Ctrl", "Low", "High"] + inserted categorical col 3 "Batch"
    //     linked to OneWayAnova (Dunnett control_column=0) must stay on numeric columns, never switch to Batch!
    let mut mv = MultipleVariablesTable::new(4, 6).expect("mv");
    mv.variables[0].title = "Ctrl".into();
    mv.variables[1].title = "Low".into();
    mv.variables[2].title = "High".into();
    mv.variables[3].title = "Batch".into();
    mv.variables[3].lock_role(VariableRole::Categorical);
    let batches = ["B1", "B1", "B2", "B2", "B3", "B3"];
    for (r, b) in batches.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(10.0 + r as f64);
        mv.variables[1].cells[r] = Cell::number(15.0 + r as f64);
        mv.variables[2].cells[r] = Cell::number(22.0 + r as f64);
        mv.variables[3].cells[r] = Cell::text(b);
    }
    let ds_mv = DataSheet::new(SheetId::new("mv-f61"), "MvF61", TableArchetype::MultipleVariables(mv)).expect("ds");
    let mv_spec = AnalysisSpec::new(
        SheetId::new("res-mv-f61"),
        ds_mv.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }),
    )
    .expect("spec");
    let res_mv = curvebook_stats::run_analysis(&ds_mv, &mv_spec).expect("run mv anova");
    let mut gs_mv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv-f61"), &ds_mv).expect("gs");
    gs_mv.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_mv.spec.primary_source_sheet_id = res_mv.id.clone();
    gs_mv.spec.estimation.comparison_mode = EstimationComparisonMode::SharedControl;
    let mut doc_mv = ProjectDocument::default();
    doc_mv.add_data_sheet(ds_mv).expect("add ds");
    doc_mv.add_result_sheet(res_mv).expect("add res");
    let sc_mv = compile_graph(&gs_mv, &doc_mv).expect("compile mv one-way estimation");
    let mv_texts = crate::common::scene_texts(&sc_mv);
    assert!(
        mv_texts.iter().any(|t| t == "Ctrl") && mv_texts.iter().any(|t| t == "Low") && mv_texts.iter().any(|t| t == "High"),
        "OneWayAnova MV estimation plot must keep numeric columns Ctrl/Low/High: {mv_texts:?}"
    );
    assert!(
        !mv_texts.iter().any(|t| matches!(t.as_str(), "B1" | "B2" | "B3")),
        "OneWayAnova MV estimation plot must not switch to inserted categorical column Batch: {mv_texts:?}"
    );

    // (b) Column table ["New", "Ctrl", "Low", "High"] (after insertColumn(0)) linked to OneWayAnova(TukeyHsd)
    //     with selected_data_sets=[] and graph.spec.series=[1, 2, 3] must keep ["Ctrl", "Low", "High"]
    //     and keep "Ctrl" as shared control (not "New").
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 4).expect("col");
    for (c, (title, base)) in [("New", 100.0), ("Ctrl", 10.0), ("Low", 15.0), ("High", 25.0)].into_iter().enumerate() {
        col.data_sets[c].title = title.into();
        for r in 0..4 {
            col.data_sets[c].cells[r][0] = Cell::number(base + r as f64);
        }
    }
    let ds_col = DataSheet::new(SheetId::new("col-f61"), "ColF61", TableArchetype::Column(col)).expect("ds");
    let tukey_spec = AnalysisSpec::new(
        SheetId::new("res-tukey-f61"),
        ds_col.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }),
    )
    .expect("spec");
    let res_tukey = curvebook_stats::run_analysis(&ds_col, &tukey_spec).expect("run tukey anova");
    let mut gs_tukey = GraphSheet::new_uninitialized_for_data(SheetId::new("g-tukey-f61"), &ds_col).expect("gs");
    gs_tukey.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs_tukey.spec.primary_source_sheet_id = res_tukey.id.clone();
    gs_tukey.spec.estimation.comparison_mode = EstimationComparisonMode::SharedControl;
    gs_tukey.spec.series.try_remove(0); // Remapped after insertColumn(0): series now references [1, 2, 3].
    let mut doc_col = ProjectDocument::default();
    doc_col.add_data_sheet(ds_col).expect("add ds");
    doc_col.add_result_sheet(res_tukey).expect("add res");
    let sc_tukey = compile_graph(&gs_tukey, &doc_col).expect("compile tukey estimation");
    let tukey_texts = crate::common::scene_texts(&sc_tukey);
    assert!(
        tukey_texts.iter().any(|t| t == "Ctrl") && tukey_texts.iter().any(|t| t == "Low") && tukey_texts.iter().any(|t| t == "High"),
        "OneWayAnova(TukeyHsd) estimation plot must keep series groups Ctrl/Low/High: {tukey_texts:?}"
    );
    assert!(
        !tukey_texts.iter().any(|t| t == "New"),
        "OneWayAnova(TukeyHsd) estimation plot must not shift shared control onto inserted col 0 'New': {tukey_texts:?}"
    );
}

#[test]
fn f67_gardner_altman_linked_one_way_anova_on_mv_stays_on_numeric_columns_after_categorical_insert() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, ResultSheet,
        ResultStatus, VariableRole,
    };

    // 2-numeric-col MV table ["Ctrl", "Drug"] + inserted Categorical col 2 "Batch" (3 levels)
    // linked to OneWayAnova and rendered as Gardner-Altman must plot "Ctrl" vs "Drug", never "B1" vs "B2".
    let mut mv = MultipleVariablesTable::new(3, 6).expect("mv");
    mv.variables[0].title = "Ctrl".into();
    mv.variables[1].title = "Drug".into();
    mv.variables[2].title = "Batch".into();
    mv.variables[2].lock_role(VariableRole::Categorical);
    for (r, b) in ["B1", "B1", "B2", "B2", "B3", "B3"].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(10.0 + r as f64);
        mv.variables[1].cells[r] = Cell::number(16.0 + r as f64);
        mv.variables[2].cells[r] = Cell::text(b);
    }
    let ds = DataSheet::new(SheetId::new("mv-f67"), "MvF67", TableArchetype::MultipleVariables(mv)).expect("ds");
    let mut res = ResultSheet::new(
        AnalysisSpec::new(
            SheetId::new("res-f67"),
            ds.id.clone(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
        )
        .expect("spec"),
    )
    .expect("res");
    res.status = ResultStatus::UpToDate;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f67"), &ds).expect("gs");
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs.spec.primary_source_sheet_id = res.id.clone();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_result_sheet(res).expect("add res");

    let sc = compile_graph(&gs, &doc).expect("compile 2-group mv one-way gardner-altman");
    let texts = crate::common::scene_texts(&sc);
    assert!(
        texts.iter().any(|t| t == "Ctrl") && texts.iter().any(|t| t == "Drug"),
        "Gardner-Altman linked to OneWayAnova on MV must keep Ctrl/Drug: {texts:?}"
    );
    assert!(texts.iter().any(|t| t.contains("Drug \u{2212} Ctrl")), "Gardner-Altman delta caption must compare Drug - Ctrl: {texts:?}");
    assert!(
        !texts.iter().any(|t| matches!(t.as_str(), "B1" | "B2" | "B3")),
        "Gardner-Altman linked to OneWayAnova on MV must not hijack Batch levels: {texts:?}"
    );

    // Also check inserting Categorical "Batch" at col 0 (["Batch", "Ctrl", "Drug"]) with series remapped to [1, 2].
    let mut mv0 = MultipleVariablesTable::new(3, 6).expect("mv0");
    mv0.variables[0].title = "Batch".into();
    mv0.variables[0].lock_role(VariableRole::Categorical);
    mv0.variables[1].title = "Ctrl".into();
    mv0.variables[2].title = "Drug".into();
    for (r, b) in ["B1", "B1", "B2", "B2", "B3", "B3"].into_iter().enumerate() {
        mv0.variables[0].cells[r] = Cell::text(b);
        mv0.variables[1].cells[r] = Cell::number(10.0 + r as f64);
        mv0.variables[2].cells[r] = Cell::number(16.0 + r as f64);
    }
    let ds0 = DataSheet::new(SheetId::new("mv-f67-0"), "MvF67Col0", TableArchetype::MultipleVariables(mv0)).expect("ds0");
    let mut res0 = ResultSheet::new(
        AnalysisSpec::new(
            SheetId::new("res-f67-0"),
            ds0.id.clone(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
        )
        .expect("spec0"),
    )
    .expect("res0");
    res0.status = ResultStatus::UpToDate;
    let mut gs0 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f67-0"), &ds0).expect("gs0");
    gs0.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs0.spec.primary_source_sheet_id = res0.id.clone();
    gs0.spec.series.try_remove(0); // Remapped series -> [1, 2].
    let mut doc0 = ProjectDocument::default();
    doc0.add_data_sheet(ds0).expect("add ds0");
    doc0.add_result_sheet(res0).expect("add res0");
    let sc0 = compile_graph(&gs0, &doc0).expect("compile col0-batch gardner-altman");
    let texts0 = crate::common::scene_texts(&sc0);
    assert!(
        texts0.iter().any(|t| t == "Ctrl") && texts0.iter().any(|t| t == "Drug") && texts0.iter().any(|t| t.contains("Drug \u{2212} Ctrl")),
        "col-0 Batch insert must still keep Ctrl/Drug in Gardner-Altman: {texts0:?}"
    );
    assert!(!texts0.iter().any(|t| matches!(t.as_str(), "B1" | "B2" | "B3")), "must not hijack Batch: {texts0:?}");
}
