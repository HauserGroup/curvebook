//! Integration tests for direct line-end series labels (`F5.8` / `FD7`) and
//! dismissible advisory `ChartWarning`s (`F5.10` / `FD11`).

use curvebook_chart::advisory::{
    ADVISORY_ALPHABETICAL_ORDER, ADVISORY_ANGLE_ENCODING, ADVISORY_BAR_NONLINEAR_OR_BROKEN_AXIS, ADVISORY_CONJUNCTIVE_ENCODING,
    ADVISORY_ONE_SIDED_DIVERGING, ADVISORY_OVERPLOTTING, ADVISORY_SMALL_N_BOXPLOT, ADVISORY_TOO_MANY_COLORS,
};
use curvebook_chart::{ChartWarningSeverity, compile_graph};
use curvebook_doc::{
    AxisSegment, AxisSpec, Cell, ColorChannelMapping, ColumnDesignHint, ColumnTable, ConnectingLineStyle, DataSheet, FigureStyleProfile, GraphSheet,
    GraphicalDataObject, LegendMode, LineConnectionKind, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode, PartsOfWholeLayout,
    PartsOfWholeTable, ProjectDocument, SheetId, SizeChannelMapping, SizePt, SubcolumnMode, SurvivalTable, TableArchetype, VariableRole,
    WhiskerMethod, XyTable,
};
use curvebook_math::AxisScale;
use curvebook_palette::{ColorRamp, ColormapId, LineDashStyle, MarkerFillMode, PaletteId, Rgba8};

fn make_xy_line_doc(n_series: usize, y_offsets: &[f64]) -> (ProjectDocument, GraphSheet) {
    let mut doc = ProjectDocument::default();
    let mut xy = XyTable::new(SubcolumnMode::Single, n_series, 5).expect("xy table");
    for row in 0..5 {
        xy.x_cells[row][0] = Cell::number((row as f64) * 2.0);
        for (s_idx, &y_off) in y_offsets.iter().enumerate().take(n_series) {
            xy.data_sets[s_idx].title = format!("S{}", s_idx + 1);
            xy.data_sets[s_idx].cells[row][0] = Cell::number(y_off + (row as f64) * 0.5);
        }
    }
    let data = DataSheet::new(SheetId::new("data-xy"), "XY Data", TableArchetype::Xy(xy)).expect("datasheet");
    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-xy"), &data).expect("graph");
    for s in &mut graph.spec.series {
        if let GraphicalDataObject::ScatterAndLine { line, marker, .. } = &mut s.gdo {
            let color = marker.map_or(Rgba8::BLACK, |m| m.fill_color);
            *line =
                Some(ConnectingLineStyle { kind: LineConnectionKind::PointToPoint, color, stroke_width_pt: 1.0, dash_style: LineDashStyle::Solid });
        }
    }
    doc.add_data_sheet(data).expect("add data");
    doc.add_graph_sheet(graph.clone()).expect("add graph");
    (doc, graph)
}

#[test]
fn direct_labels_place_for_2_to_4_unified_xy_series_and_suppress_legend() {
    let (doc, graph) = make_xy_line_doc(3, &[10.0, 20.0, 30.0]);
    let scene = compile_graph(&graph, &doc).expect("compile");

    assert_eq!(scene.direct_labels.len(), 3, "expected 3 direct labels on UnifiedV1 3-series XY graph");
    assert_eq!(scene.direct_labels[0].label, "S1");
    assert_eq!(scene.direct_labels[1].label, "S2");
    assert_eq!(scene.direct_labels[2].label, "S3");
    for dl in &scene.direct_labels {
        assert!(dl.bounds_pt.right() <= scene.width_pt, "direct label clipped: {dl:?}");
    }
}

#[test]
fn direct_labels_nudge_vertically_when_endpoints_collide() {
    let (doc, graph) = make_xy_line_doc(3, &[10.0, 10.0, 10.0]);
    let scene = compile_graph(&graph, &doc).expect("compile");

    assert_eq!(scene.direct_labels.len(), 3);
    let mut ys: Vec<f64> = scene.direct_labels.iter().map(|dl| dl.anchor_pt.y).collect();
    ys.sort_by(f64::total_cmp);
    assert!(ys[1] - ys[0] >= 10.4, "labels 0 and 1 collided: {ys:?}");
    assert!(ys[2] - ys[1] >= 10.4, "labels 1 and 2 collided: {ys:?}");
}

#[test]
fn direct_labels_fall_back_to_legend_when_canvas_too_short_or_legacy_or_out_of_range() {
    let (doc, mut short_graph) = make_xy_line_doc(4, &[10.0, 10.0, 10.0, 10.0]);
    short_graph.spec.canvas_size_pt = SizePt::new(252.0, 60.0);
    let short_scene = compile_graph(&short_graph, &doc).expect("compile short");
    assert!(short_scene.direct_labels.is_empty(), "expected fallback to legend on tight vertical space");

    let (doc_leg, mut leg_graph) = make_xy_line_doc(3, &[10.0, 20.0, 30.0]);
    leg_graph.spec.figure_style.profile = FigureStyleProfile::LegacyV1;
    let leg_scene = compile_graph(&leg_graph, &doc_leg).expect("compile legacy");
    assert!(leg_scene.direct_labels.is_empty(), "LegacyV1 must keep legend-only per F2.11");

    let (doc_lo, mut lo_graph) = make_xy_line_doc(3, &[10.0, 20.0, 30.0]);
    lo_graph.spec.legend.mode = LegendMode::LegendOnly;
    let lo_scene = compile_graph(&lo_graph, &doc_lo).expect("compile legend-only");
    assert!(lo_scene.direct_labels.is_empty());

    let (doc_5, graph_5) = make_xy_line_doc(5, &[1.0, 2.0, 3.0, 4.0, 5.0]);
    let scene_5 = compile_graph(&graph_5, &doc_5).expect("compile 5 series");
    assert!(scene_5.direct_labels.is_empty());
}

#[test]
fn direct_label_user_offset_shifts_anchor_while_preserving_default_anchor() {
    let (doc, mut graph) = make_xy_line_doc(2, &[10.0, 30.0]);
    let baseline = compile_graph(&graph, &doc).expect("baseline");
    assert_eq!(baseline.direct_labels.len(), 2);
    let orig_anchor = baseline.direct_labels[0].anchor_pt;

    graph.spec.series[0].direct_label_offset_pt = Some((6.0, -8.5));
    let shifted = compile_graph(&graph, &doc).expect("shifted");
    assert_eq!(shifted.direct_labels.len(), 2);
    assert!((shifted.direct_labels[0].default_anchor_pt.x - orig_anchor.x).abs() < 1e-9);
    assert!((shifted.direct_labels[0].default_anchor_pt.y - orig_anchor.y).abs() < 1e-9);
    assert!((shifted.direct_labels[0].anchor_pt.x - (orig_anchor.x + 6.0)).abs() < 1e-9);
    assert!((shifted.direct_labels[0].anchor_pt.y - (orig_anchor.y - 8.5)).abs() < 1e-9);
}

#[test]
fn direct_labels_place_on_unified_survival_graph() {
    let mut doc = ProjectDocument::default();
    let mut surv = SurvivalTable::new(2, 4).expect("survival table");
    surv.cohorts[0].title = String::from("Ctrl");
    surv.cohorts[1].title = String::from("Drug");
    let times = [1.0, 3.0, 6.0, 10.0];
    let c0 = [1.0, 1.0, 1.0, 0.0];
    let c1 = [0.0, 0.0, 1.0, 0.0];
    for r in 0..4 {
        surv.times[r] = Cell::number(times[r]);
        surv.cohorts[0].cells[r][0] = Cell::number(c0[r]);
        surv.cohorts[1].cells[r][0] = Cell::number(c1[r]);
    }
    let data = DataSheet::new(SheetId::new("data-surv"), "Survival", TableArchetype::Survival(surv)).expect("ds");
    let graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-surv"), &data).expect("graph");
    doc.add_data_sheet(data).expect("add data");
    doc.add_graph_sheet(graph.clone()).expect("add graph");

    let scene = compile_graph(&graph, &doc).expect("compile survival");
    assert_eq!(scene.direct_labels.len(), 2, "expected 2 direct labels on UnifiedV1 survival graph");
    assert_eq!(scene.direct_labels[0].label, "Ctrl");
    assert_eq!(scene.direct_labels[1].label, "Drug");
}

#[test]
fn all_eight_advisory_warnings_trigger_and_can_be_dismissed_per_graph() {
    // 1. Too many colour-coded categories (> 8 or > palette distinct count).
    let (doc_colors, graph_colors) = make_xy_line_doc(9, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
    let scene_colors = compile_graph(&graph_colors, &doc_colors).expect("compile colors");
    let w_colors = scene_colors.warnings.iter().find(|w| w.code == ADVISORY_TOO_MANY_COLORS).expect("too many colors advisory");
    assert_eq!(w_colors.severity, ChartWarningSeverity::Advisory);
    assert!(w_colors.suggestion.is_some());

    let mut dismissed_graph = graph_colors.clone();
    dismissed_graph.spec.dismissed_advisories.push(ADVISORY_TOO_MANY_COLORS.to_owned());
    let dismissed_scene = compile_graph(&dismissed_graph, &doc_colors).expect("compile dismissed");
    assert!(!dismissed_scene.warnings.iter().any(|w| w.code == ADVISORY_TOO_MANY_COLORS));

    // 2. Conjunctive encoding (>= 3 simultaneous non-positional encodings: colour + shape + size).
    let (doc_conj, mut graph_conj) = make_xy_line_doc(2, &[5.0, 15.0]);
    if let GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } = &mut graph_conj.spec.series[1].gdo {
        m.size_pt = 9.0;
    }
    let scene_conj = compile_graph(&graph_conj, &doc_conj).expect("compile conjunctive");
    assert!(
        scene_conj.warnings.iter().any(|w| w.code == ADVISORY_CONJUNCTIVE_ENCODING && w.severity == ChartWarningSeverity::Advisory),
        "expected conjunctive encoding advisory: {:?}",
        scene_conj.warnings
    );

    // 3. Heavy overplotting (40 tightly clustered opaque points).
    let mut doc_over = ProjectDocument::default();
    let mut xy_over = XyTable::new(SubcolumnMode::Single, 1, 40).expect("xy");
    for r in 0..40 {
        xy_over.x_cells[r][0] = Cell::number(5.0 + (r as f64) * 0.001);
        xy_over.data_sets[0].cells[r][0] = Cell::number(10.0 + (r as f64) * 0.001);
    }
    let ds_over = DataSheet::new(SheetId::new("data-over"), "Over", TableArchetype::Xy(xy_over)).expect("ds");
    let mut gr_over = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-over"), &ds_over).expect("gr");
    doc_over.add_data_sheet(ds_over).expect("add");
    doc_over.add_graph_sheet(gr_over.clone()).expect("add");
    let sc_over = compile_graph(&gr_over, &doc_over).expect("compile over");
    assert!(sc_over.warnings.iter().any(|w| w.code == ADVISORY_OVERPLOTTING && w.severity == ChartWarningSeverity::Advisory));
    if let GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } = &mut gr_over.spec.series[0].gdo {
        m.fill_mode = MarkerFillMode::Open;
    }
    let sc_over_open = compile_graph(&gr_over, &doc_over).expect("compile over open");
    assert!(!sc_over_open.warnings.iter().any(|w| w.code == ADVISORY_OVERPLOTTING));

    // 4. Alphabetical category order (>= 4 categories).
    let mut doc_alpha = ProjectDocument::default();
    let mut col_alpha = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 6).expect("col");
    let names = ["Apple", "Banana", "Cherry", "Date"];
    for (c, name) in names.iter().enumerate() {
        col_alpha.data_sets[c].title = (*name).to_owned();
        for r in 0..6 {
            col_alpha.data_sets[c].cells[r][0] = Cell::number(10.0 + (r as f64));
        }
    }
    let ds_alpha = DataSheet::new(SheetId::new("data-alpha"), "Alpha", TableArchetype::Column(col_alpha)).expect("ds");
    let gr_alpha = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-alpha"), &ds_alpha).expect("gr");
    doc_alpha.add_data_sheet(ds_alpha).expect("add");
    doc_alpha.add_graph_sheet(gr_alpha.clone()).expect("add");
    let sc_alpha = compile_graph(&gr_alpha, &doc_alpha).expect("compile alpha");
    assert!(sc_alpha.warnings.iter().any(|w| w.code == ADVISORY_ALPHABETICAL_ORDER && w.severity == ChartWarningSeverity::Advisory));

    // 5. Angle encoding (PartsOfWhole Donut vs StackedFractionBar).
    let mut doc_pow = ProjectDocument::default();
    let mut pow = PartsOfWholeTable::new(1, 3).expect("pow");
    for (r, v) in [30.0, 50.0, 20.0].iter().enumerate() {
        pow.slice_labels[r] = format!("Slice {}", r + 1);
        pow.data_sets[0].cells[r][0] = Cell::number(*v);
    }
    let ds_pow = DataSheet::new(SheetId::new("data-pow"), "PoW", TableArchetype::PartsOfWhole(pow)).expect("ds");
    let mut gr_pow = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-pow"), &ds_pow).expect("gr");
    doc_pow.add_data_sheet(ds_pow).expect("add");
    doc_pow.add_graph_sheet(gr_pow.clone()).expect("add");
    let sc_pow = compile_graph(&gr_pow, &doc_pow).expect("compile pow");
    assert!(sc_pow.warnings.iter().any(|w| w.code == ADVISORY_ANGLE_ENCODING && w.severity == ChartWarningSeverity::Advisory));
    gr_pow.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, show_center_total: false };
    let sc_pow_bar = compile_graph(&gr_pow, &doc_pow).expect("compile pow bar");
    assert!(!sc_pow_bar.warnings.iter().any(|w| w.code == ADVISORY_ANGLE_ENCODING));

    // 6. One-sided diverging colour map.
    let mut doc_div = ProjectDocument::default();
    let mut mv_tbl = MultipleVariablesTable::new(3, 4).expect("mv");
    mv_tbl.variables[0].title = String::from("X");
    mv_tbl.variables[0].role = VariableRole::Continuous;
    mv_tbl.variables[0].cells = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)].into();
    mv_tbl.variables[1].title = String::from("Y");
    mv_tbl.variables[1].role = VariableRole::Continuous;
    mv_tbl.variables[1].cells = vec![Cell::number(2.0), Cell::number(3.0), Cell::number(4.0), Cell::number(5.0)].into();
    mv_tbl.variables[2].title = String::from("Z");
    mv_tbl.variables[2].role = VariableRole::Continuous;
    mv_tbl.variables[2].cells = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(4.0), Cell::number(8.0)].into();
    let ds_div = DataSheet::new(SheetId::new("data-div"), "MV", TableArchetype::MultipleVariables(mv_tbl)).expect("ds");
    let mut gr_div = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-div"), &ds_div).expect("gr");
    gr_div.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(2, ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: false }, None),
        size: SizeChannelMapping::Constant { radius_pt: 4.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    doc_div.add_data_sheet(ds_div).expect("add");
    doc_div.add_graph_sheet(gr_div.clone()).expect("add");
    let sc_div = compile_graph(&gr_div, &doc_div).expect("compile div");
    assert!(sc_div.warnings.iter().any(|w| w.code == ADVISORY_ONE_SIDED_DIVERGING && w.severity == ChartWarningSeverity::Advisory));

    // 7. Box plot with n < 5 (Krzywinski & Altman, 2014).
    let mut doc_box = ProjectDocument::default();
    let mut col_box = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).expect("col box");
    for (c, ds) in col_box.data_sets.iter_mut().enumerate() {
        ds.title = format!("G{}", c + 1);
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number(5.0 + (r as f64) + (c as f64));
        }
    }
    let ds_box = DataSheet::new(SheetId::new("data-box"), "Box", TableArchetype::Column(col_box)).expect("ds");
    let mut gr_box = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-box"), &ds_box).expect("gr");
    for s in &mut gr_box.spec.series {
        s.gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            fill_color: PaletteId::OkabeIto.color_at(0),
            stroke_color: Rgba8::BLACK,
            show_outliers: true,
            show_all_points: false,
        };
    }
    doc_box.add_data_sheet(ds_box).expect("add");
    doc_box.add_graph_sheet(gr_box.clone()).expect("add");
    let sc_box = compile_graph(&gr_box, &doc_box).expect("compile box");
    assert!(sc_box.warnings.iter().any(|w| w.code == ADVISORY_SMALL_N_BOXPLOT && w.severity == ChartWarningSeverity::Advisory));

    // 8. Bar chart on log / broken value axis.
    let mut doc_bar = ProjectDocument::default();
    let mut col_bar = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).expect("col bar");
    for (c, ds) in col_bar.data_sets.iter_mut().enumerate() {
        ds.title = format!("B{}", c + 1);
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number(10.0 + (r as f64) * 5.0);
        }
    }
    let ds_bar = DataSheet::new(SheetId::new("data-bar"), "Bar", TableArchetype::Column(col_bar)).expect("ds");
    let mut gr_bar = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-bar"), &ds_bar).expect("gr");
    for (idx, s) in gr_bar.spec.series.iter_mut().enumerate() {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: curvebook_doc::SummaryMeasure::Mean,
            fill_color: gr_bar.spec.palette.color_at(idx).with_alpha(210),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm),
        };
    }
    gr_bar.spec.y_axis = AxisSpec::linear("Response");
    gr_bar.spec.y_axis.segments[0].scale = AxisScale::Log10;
    doc_bar.add_data_sheet(ds_bar).expect("add");
    doc_bar.add_graph_sheet(gr_bar.clone()).expect("add");
    let sc_bar_log = compile_graph(&gr_bar, &doc_bar).expect("compile bar log");
    assert!(sc_bar_log.warnings.iter().any(|w| w.code == ADVISORY_BAR_NONLINEAR_OR_BROKEN_AXIS && w.severity == ChartWarningSeverity::Advisory));

    gr_bar.spec.y_axis = AxisSpec::linear("Response");
    gr_bar.spec.y_axis.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(15.0), scale: AxisScale::Linear, ..AxisSegment::default() },
        AxisSegment { min: Some(20.0), max: Some(40.0), scale: AxisScale::Linear, ..AxisSegment::default() },
    ];
    let sc_bar_broken = compile_graph(&gr_bar, &doc_bar).expect("compile bar broken");
    assert!(sc_bar_broken.warnings.iter().any(|w| w.code == ADVISORY_BAR_NONLINEAR_OR_BROKEN_AXIS));
}

#[test]
fn too_many_colors_ignores_shared_group_colors_and_repel_moves_labels_off_obstacles() {
    use curvebook_chart::scales::label_layout::{LabelRepelConfig, RepelLabelInput, place_repelled_labels};
    use curvebook_chart::{PointPt, RectPt};

    // 10 replicate series sharing only 2 distinct colours must NOT trigger too-many-colors advisory.
    let (doc_rep, mut graph_rep) = make_xy_line_doc(10, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
    let c0 = Rgba8::rgb(0, 114, 178);
    let c1 = Rgba8::rgb(213, 94, 0);
    for (idx, s) in graph_rep.spec.series.iter_mut().enumerate() {
        let col = if idx % 2 == 0 { c0 } else { c1 };
        if let GraphicalDataObject::ScatterAndLine { marker, line, .. } = &mut s.gdo {
            if let Some(m) = marker {
                m.fill_color = col;
                m.stroke_color = col;
            }
            if let Some(l) = line {
                l.color = col;
            }
        }
    }
    let sc_rep = compile_graph(&graph_rep, &doc_rep).expect("compile 10 replicate curves");
    assert!(
        !sc_rep.warnings.iter().any(|w| w.code == ADVISORY_TOO_MANY_COLORS),
        "10 curves in 2 distinct colours must not trigger too_many_colors: {:?}",
        sc_rep.warnings
    );

    // Single label overlapping a data-point obstacle (with no label-label overlap) must repel away.
    let plot = RectPt::new(0.0, 0.0, 200.0, 200.0);
    let inputs = vec![RepelLabelInput { anchor_pt: PointPt::new(50.0, 100.0), width_pt: 40.0, height_pt: 12.0, priority: 0.0 }];
    // Place an obstacle right inside the label's initial box (around x = 70, y = 90).
    let obstacle = PointPt::new(66.0, 90.0);
    let no_obs = place_repelled_labels(plot, &inputs, &[], LabelRepelConfig::default());
    let with_obs = place_repelled_labels(plot, &inputs, &[obstacle], LabelRepelConfig::default());
    assert!(
        (no_obs[0].text_anchor_pt.x - with_obs[0].text_anchor_pt.x).abs() > 1e-3
            || (no_obs[0].text_anchor_pt.y - with_obs[0].text_anchor_pt.y).abs() > 1e-3,
        "label overlapping an obstacle must move even without label-label overlap: before={:?}, after={:?}",
        no_obs[0],
        with_obs[0]
    );
}

#[test]
fn single_unnamed_default_xy_series_suppresses_placeholder_a_legend() {
    // 1. Single default-titled ("A") XY data set suppresses the redundant placeholder legend.
    let mut doc = ProjectDocument::default();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).expect("xy table");
    assert_eq!(xy.data_sets[0].title, "A");
    for row in 0..4 {
        xy.x_cells[row][0] = Cell::number((row as f64) + 1.0);
        xy.data_sets[0].cells[row][0] = Cell::number(((row as f64) + 1.0) * 10.0);
    }
    let data = DataSheet::new(SheetId::new("xy-lone-a"), "Lone A", TableArchetype::Xy(xy)).expect("ds");
    let graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g-lone-a"), &data).expect("graph");
    doc.add_data_sheet(data).expect("add data");
    doc.add_graph_sheet(graph.clone()).expect("add graph");

    let suppressed = compile_graph(&graph, &doc).expect("compile lone A");
    assert!(suppressed.legend_entries.is_empty(), "lone default 'A' XY series should omit placeholder legend: {:?}", suppressed.legend_entries);

    // 2. Explicit `legend_label` on a lone series preserves the legend even if the text is "A".
    let mut explicit_label_graph = graph.clone();
    explicit_label_graph.spec.series[0].legend_label = Some(String::from("A"));
    let with_explicit_label = compile_graph(&explicit_label_graph, &doc).expect("compile explicit label");
    assert_eq!(with_explicit_label.legend_entries.len(), 1);
    assert_eq!(with_explicit_label.legend_entries[0].label, "A");

    // 3. Explicitly positioned legend preserves the legend entry.
    let mut positioned_graph = graph.clone();
    positioned_graph.spec.legend.position_pt = Some((140.0, 40.0));
    let with_pos = compile_graph(&positioned_graph, &doc).expect("compile positioned legend");
    assert_eq!(with_pos.legend_entries.len(), 1);
    assert_eq!(with_pos.legend_entries[0].label, "A");

    // 4. Single named XY data set preserves its legend entry.
    let mut named_doc = doc.clone();
    if let TableArchetype::Xy(xy_mut) = &mut named_doc.data_sheet_mut(&SheetId::new("xy-lone-a")).expect("mut ds").archetype {
        xy_mut.data_sets[0].title = String::from("Compound A");
    }
    let with_name = compile_graph(&graph, &named_doc).expect("compile named series");
    assert_eq!(with_name.legend_entries.len(), 1);
    assert_eq!(with_name.legend_entries[0].label, "Compound A");

    // 5. Multi-series XY graph with default names ("A", "B") preserves both legend entries.
    let mut multi_doc = ProjectDocument::default();
    let mut xy_multi = XyTable::new(SubcolumnMode::Single, 2, 4).expect("xy multi");
    assert_eq!(xy_multi.data_sets[0].title, "A");
    assert_eq!(xy_multi.data_sets[1].title, "B");
    for row in 0..4 {
        xy_multi.x_cells[row][0] = Cell::number((row as f64) + 1.0);
        xy_multi.data_sets[0].cells[row][0] = Cell::number((row as f64) * 5.0);
        xy_multi.data_sets[1].cells[row][0] = Cell::number((row as f64) * 8.0);
    }
    let multi_data = DataSheet::new(SheetId::new("xy-ab"), "Two Sets", TableArchetype::Xy(xy_multi)).expect("ds");
    let multi_graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g-ab"), &multi_data).expect("graph");
    multi_doc.add_data_sheet(multi_data).expect("add data");
    multi_doc.add_graph_sheet(multi_graph.clone()).expect("add graph");
    let multi_scene = compile_graph(&multi_graph, &multi_doc).expect("compile multi A/B");
    assert_eq!(multi_scene.legend_entries.len(), 2);
    assert_eq!(multi_scene.legend_entries[0].label, "A");
    assert_eq!(multi_scene.legend_entries[1].label, "B");
}

fn make_column_bar_doc(values: &[f64], study_design: Option<curvebook_doc::StudyDeclaration>) -> (ProjectDocument, GraphSheet) {
    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, values.len()).expect("col");
    for (c, ds) in col.data_sets.iter_mut().enumerate() {
        ds.title = format!("G{}", c + 1);
        for (r, &v) in values.iter().enumerate() {
            ds.cells[r][0] = Cell::number(v + (c as f64) * 0.5);
        }
    }
    let mut ds = DataSheet::new(SheetId::new("d-col-base"), "ColBase", TableArchetype::Column(col)).expect("ds");
    ds.study_design = study_design;
    let mut gr = GraphSheet::new_uninitialized_for_data(SheetId::new("g-col-base"), &ds).expect("gr");
    for (idx, s) in gr.spec.series.iter_mut().enumerate() {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: curvebook_doc::SummaryMeasure::Mean,
            fill_color: gr.spec.palette.color_at(idx).with_alpha(210),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: None,
        };
    }
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_graph_sheet(gr.clone()).expect("add gr");
    (doc, gr)
}

fn ratio_study_declaration() -> curvebook_doc::StudyDeclaration {
    curvebook_doc::StudyDeclaration {
        quantity_label: Some(String::from("Fold change")),
        normalization_basis: Some(curvebook_doc::StudyNormalizationBasis::Reference { source: curvebook_doc::StudySourceRef::Column { col: 0 } }),
        ..curvebook_doc::StudyDeclaration::default()
    }
}

#[test]
fn hidden_bar_baseline_preserves_manual_10_60_frame_and_separates_advisory_from_ratio_and_log() {
    use curvebook_chart::advisory::ADVISORY_HIDDEN_BAR_BASELINE;
    use curvebook_chart::xy::{hidden_bar_baseline, resolve_bar_baseline, resolve_quantity_baseline};
    use curvebook_doc::{StudyDeclaration, StudyNormalizationBasis};

    // 1. Only non-percent Reference qualifies as a declared ratio (never Denominator, % of control, Custom, or bare label).
    assert!(ratio_study_declaration().is_declared_ratio());
    assert!(
        !StudyDeclaration {
            normalization_basis: Some(StudyNormalizationBasis::Denominator { source: curvebook_doc::StudySourceRef::Column { col: 0 } }),
            ..StudyDeclaration::default()
        }
        .is_declared_ratio()
    );
    assert!(
        !StudyDeclaration {
            units: Some(String::from("% of control")),
            normalization_basis: Some(StudyNormalizationBasis::Reference { source: curvebook_doc::StudySourceRef::Column { col: 0 } }),
            ..StudyDeclaration::default()
        }
        .is_declared_ratio()
    );
    assert!(
        !StudyDeclaration {
            quantity_label: Some(String::from("Fold change ratio")),
            normalization_basis: Some(StudyNormalizationBasis::Custom { description: String::from("relative to day 0") }),
            ..StudyDeclaration::default()
        }
        .is_declared_ratio()
    );
    assert!(!StudyDeclaration { normalization_basis: Some(StudyNormalizationBasis::None), ..StudyDeclaration::default() }.is_declared_ratio());

    // 2. Manual 10-60 frame on linear amount bars preserves limits and emits dismissible VPD4 advisory.
    let (doc_amt, mut gr_amt) = make_column_bar_doc(&[20.0, 35.0, 50.0], None);
    gr_amt.spec.y_axis = AxisSpec::linear("Amount");
    gr_amt.spec.y_axis.segments[0].min = Some(10.0);
    gr_amt.spec.y_axis.segments[0].max = Some(60.0);
    let sc_amt = compile_graph(&gr_amt, &doc_amt).expect("compile manual 10-60");
    let adv =
        sc_amt.warnings.iter().find(|w| w.code == ADVISORY_HIDDEN_BAR_BASELINE).expect("manual 10-60 bar must emit advisory_hidden_bar_baseline");
    assert_eq!(adv.severity, ChartWarningSeverity::Advisory);
    assert!(adv.message.contains("baseline 0"), "expected baseline 0 message: {}", adv.message);
    assert!(adv.suggestion.as_deref().is_some_and(|s| s.contains("dot")), "expected dot/strip suggestion: {:?}", adv.suggestion);
    // Author's manual bounds remain untouched.
    assert_eq!(gr_amt.spec.y_axis.segments[0].min, Some(10.0));
    assert_eq!(gr_amt.spec.y_axis.segments[0].max, Some(60.0));

    // Dismissing hides only the advisory.
    let mut gr_dismissed = gr_amt.clone();
    gr_dismissed.spec.dismissed_advisories.push(ADVISORY_HIDDEN_BAR_BASELINE.to_owned());
    let sc_dismissed = compile_graph(&gr_dismissed, &doc_amt).expect("compile dismissed");
    assert!(!sc_dismissed.warnings.iter().any(|w| w.code == ADVISORY_HIDDEN_BAR_BASELINE));

    // VP3.2 + F2.11: Linear-axis explicitly declared ratio anchors at 1; Denominator and % of control anchor at 0;
    // LegacyV1 filled-area XY graph keeps its stored/data Y range instead of pulling down to 0 or 1.
    let (doc_ratio, mut gr_ratio) = make_column_bar_doc(&[1.4, 2.0, 2.8], Some(ratio_study_declaration()));
    gr_ratio.spec.y_axis = AxisSpec::linear("Fold change");
    let sc_ratio = compile_graph(&gr_ratio, &doc_ratio).expect("compile linear ratio bar");
    assert!(
        sc_ratio
            .primitives
            .iter()
            .any(|p| matches!(p, curvebook_chart::ScenePrimitive::Text(t) if t.rich.plain_text() == "1" || t.rich.plain_text() == "1.0")),
        "linear-axis declared ratio bar should include baseline tick 1"
    );
    let mut xy_area = curvebook_doc::XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
    for (r, (x, y)) in [(1.0, 10.0), (2.0, 12.0), (3.0, 14.0)].into_iter().enumerate() {
        xy_area.x_cells[r][0] = Cell::number(x);
        xy_area.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let mut doc_area = ProjectDocument::default();
    let ds_area = DataSheet::new(SheetId::new("xy-area"), "Area", TableArchetype::Xy(xy_area)).expect("ds");
    let mut gr_area = GraphSheet::new_uninitialized_for_data(SheetId::new("g-area"), &ds_area).expect("gr");
    gr_area.spec.figure_style.profile = curvebook_doc::FigureStyleProfile::LegacyV1;
    gr_area.spec.series[0].gdo = curvebook_doc::GraphicalDataObject::ScatterAndLine {
        marker: None,
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            color: curvebook_palette::Rgba8::rgb(10, 20, 30),
            stroke_width_pt: 1.0,
            dash_style: LineDashStyle::Solid,
        }),
        area_fill: Some(curvebook_doc::AreaFillSpec { fill_color: curvebook_palette::Rgba8::rgba(10, 20, 30, 80), baseline_y: 0.0 }),
        replicate_lines: curvebook_doc::ReplicateLineMode::default(),
    };
    doc_area.add_data_sheet(ds_area).expect("add");
    doc_area.add_graph_sheet(gr_area.clone()).expect("add");
    let sc_area = compile_graph(&gr_area, &doc_area).expect("compile legacy area");
    let area_has_zero_tick = sc_area
        .primitives
        .iter()
        .any(|p| matches!(p, curvebook_chart::ScenePrimitive::Text(t) if t.rich.plain_text() == "0" && t.anchor_pt.x < sc_area.plot_rect_pt.x));
    assert!(!area_has_zero_tick, "LegacyV1 area graph must preserve its Y range instead of anchoring to 0");

    // 3. Declared ratio bars: manual 2-10 hides baseline 1; manual 0.5-4.0 shows baseline 1 cleanly.
    let (doc_ratio, mut gr_ratio) = make_column_bar_doc(&[1.5, 2.5, 3.0], Some(ratio_study_declaration()));
    gr_ratio.spec.y_axis = AxisSpec::linear("Ratio");
    gr_ratio.spec.y_axis.segments[0].min = Some(2.0);
    gr_ratio.spec.y_axis.segments[0].max = Some(10.0);
    let sc_ratio_hidden = compile_graph(&gr_ratio, &doc_ratio).expect("compile ratio 2-10");
    let ratio_adv = sc_ratio_hidden.warnings.iter().find(|w| w.code == ADVISORY_HIDDEN_BAR_BASELINE).expect("ratio 2-10 must warn");
    assert!(ratio_adv.message.contains("baseline 1"), "expected baseline 1 message: {}", ratio_adv.message);

    gr_ratio.spec.y_axis.segments[0].min = Some(0.5);
    gr_ratio.spec.y_axis.segments[0].max = Some(4.0);
    let sc_ratio_ok = compile_graph(&gr_ratio, &doc_ratio).expect("compile ratio 0.5-4.0");
    assert!(!sc_ratio_ok.warnings.iter().any(|w| w.code == ADVISORY_HIDDEN_BAR_BASELINE));

    // 4. Log axis without ratio semantics offers dots; log axis WITH declared ratio including 1.0 stays clean.
    let (doc_log, mut gr_log) = make_column_bar_doc(&[10.0, 20.0, 40.0], None);
    gr_log.spec.y_axis = AxisSpec::linear("Amount");
    gr_log.spec.y_axis.segments[0].scale = AxisScale::Log10;
    let sc_log = compile_graph(&gr_log, &doc_log).expect("compile log no ratio");
    let log_adv = sc_log.warnings.iter().find(|w| w.code == ADVISORY_HIDDEN_BAR_BASELINE).expect("log without ratio must warn");
    assert!(log_adv.message.contains("logarithmic"), "expected log message: {}", log_adv.message);
    assert!(log_adv.suggestion.as_deref().is_some_and(|s| s.contains("dot")));

    let (doc_log_ratio, mut gr_log_ratio) = make_column_bar_doc(&[0.5, 2.0, 4.0], Some(ratio_study_declaration()));
    gr_log_ratio.spec.y_axis = AxisSpec::linear("Fold change");
    gr_log_ratio.spec.y_axis.segments[0].scale = AxisScale::Log10;
    gr_log_ratio.spec.y_axis.segments[0].min = Some(0.1);
    gr_log_ratio.spec.y_axis.segments[0].max = Some(10.0);
    let sc_log_ratio = compile_graph(&gr_log_ratio, &doc_log_ratio).expect("compile log with ratio");
    assert!(!sc_log_ratio.warnings.iter().any(|w| w.code == ADVISORY_HIDDEN_BAR_BASELINE));

    // 5. Direct resolver checks (including legacy negative range preservation).
    let ax_10_60 = curvebook_chart::xy::SegmentedAxis::build_with_legacy_v1_mode(
        &gr_amt.spec.y_axis,
        curvebook_chart::scales::AxisOrientation::Vertical,
        (200.0, 20.0),
        &[20.0, 50.0],
        false,
        0.0,
        false,
    );
    assert_eq!(resolve_bar_baseline(&ax_10_60), 10.0);
    assert_eq!(resolve_quantity_baseline(&ax_10_60, false), 10.0);
    assert_eq!(hidden_bar_baseline(&ax_10_60, false), Some(0.0));
    let mut neg_spec = AxisSpec::linear("Neg");
    neg_spec.segments[0].min = Some(-100.0);
    neg_spec.segments[0].max = Some(-50.0);
    let ax_neg = curvebook_chart::xy::SegmentedAxis::build_with_legacy_v1_mode(
        &neg_spec,
        curvebook_chart::scales::AxisOrientation::Vertical,
        (200.0, 20.0),
        &[-100.0, -50.0],
        false,
        0.0,
        true,
    );
    assert_eq!(resolve_bar_baseline(&ax_neg), -50.0);
    assert_eq!(hidden_bar_baseline(&ax_neg, false), Some(0.0));
}

#[test]
fn display_omission_warnings_are_non_dismissible_idempotent_and_area_fill_anchors_ratio_at_one() {
    use curvebook_chart::advisory::{
        ADVISORY_HIDDEN_BAR_BASELINE, WARNING_DISPLAY_OMISSION_AXIS_BREAK, WARNING_DISPLAY_OMISSION_FRAME_CLIPPED,
        WARNING_DISPLAY_OMISSION_NON_POSITIVE_LOG, append_display_omission_warnings,
    };
    use curvebook_chart::{PathCmd, ScenePrimitive};
    use curvebook_doc::{AreaFillSpec, ConnectingLineStyle, LineConnectionKind, ReplicateLineMode};

    // Build XY dataset with points spanning below/inside/above manual 10-60 and a 0.0 point for log check.
    let mut doc = ProjectDocument::default();
    let ys = [0.0, 5.0, 20.0, 40.0, 75.0];
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, ys.len()).expect("xy");
    for (r, &y) in ys.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new(SheetId::new("xy-omission"), "XyOm", TableArchetype::Xy(xy)).expect("ds");
    let mut gr = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy-omission"), &ds).expect("gr");
    gr.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
        summary: curvebook_doc::SummaryMeasure::Mean,
        fill_color: PaletteId::OkabeIto.color_at(0).with_alpha(180),
        border_color: Rgba8::BLACK,
        border_width_pt: 0.75,
        replicate_overlay: None,
    };
    gr.spec.y_axis = AxisSpec::linear("Y");
    gr.spec.y_axis.segments[0].min = Some(10.0);
    gr.spec.y_axis.segments[0].max = Some(60.0);
    // Dismiss the baseline advisory — factual omission warnings MUST remain visible!
    gr.spec.dismissed_advisories.push(ADVISORY_HIDDEN_BAR_BASELINE.to_owned());
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_graph_sheet(gr.clone()).expect("add gr");

    let mut sc_clip = compile_graph(&gr, &doc).expect("compile xy clip");
    assert!(!sc_clip.warnings.iter().any(|w| w.code == ADVISORY_HIDDEN_BAR_BASELINE));
    let clip_warn = sc_clip
        .warnings
        .iter()
        .find(|w| w.code == WARNING_DISPLAY_OMISSION_FRAME_CLIPPED)
        .expect("clipped points must emit non-dismissible display_omission_frame_clipped");
    assert_eq!(clip_warn.severity, ChartWarningSeverity::Error);
    assert!(clip_warn.message.contains("3 active point(s)"), "expected 3 clipped points (0, 5, 75): {}", clip_warn.message);

    // Repeated passes never duplicate factual warnings.
    append_display_omission_warnings(&mut sc_clip);
    append_display_omission_warnings(&mut sc_clip);
    assert_eq!(sc_clip.warnings.iter().filter(|w| w.code == WARNING_DISPLAY_OMISSION_FRAME_CLIPPED).count(), 1);

    // Broken-axis gap emits WARNING_DISPLAY_OMISSION_AXIS_BREAK distinct from clipping.
    gr.spec.y_axis.segments = vec![
        AxisSegment { min: Some(0.0), max: Some(30.0), scale: AxisScale::Linear, ..AxisSegment::default() },
        AxisSegment { min: Some(50.0), max: Some(80.0), scale: AxisScale::Linear, ..AxisSegment::default() },
    ];
    let sc_break = compile_graph(&gr, &doc).expect("compile xy break");
    let break_warn = sc_break.warnings.iter().find(|w| w.code == WARNING_DISPLAY_OMISSION_AXIS_BREAK).expect("y=40 must emit axis break warning");
    assert_eq!(break_warn.severity, ChartWarningSeverity::Error);
    assert!(break_warn.message.contains("1 active point(s)"), "expected 1 gap point: {}", break_warn.message);
    assert!(!sc_break.warnings.iter().any(|w| w.code == WARNING_DISPLAY_OMISSION_FRAME_CLIPPED));

    // Log axis counts exact zero once in NonPositiveOnLogAxis with zero_on_log_count subset marker.
    gr.spec.y_axis = AxisSpec::linear("Y");
    gr.spec.y_axis.segments[0].scale = AxisScale::Log10;
    let sc_log = compile_graph(&gr, &doc).expect("compile xy log");
    let log_warn = sc_log.warnings.iter().find(|w| w.code == WARNING_DISPLAY_OMISSION_NON_POSITIVE_LOG).expect("y=0 must emit log omission warning");
    assert_eq!(log_warn.severity, ChartWarningSeverity::Error);
    assert!(log_warn.message.contains("1 active point(s)") && log_warn.message.contains("1 exact zero"), "unexpected log msg: {}", log_warn.message);

    // Area fill anchors default baseline_y=0.0 at 1.0 for declared ratios and keeps explicit 5.0 untouched.
    let mut ratio_doc = ProjectDocument::default();
    let mut xy_r = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy r");
    for (r, y) in [1.5, 2.5, 3.5].into_iter().enumerate() {
        xy_r.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy_r.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let mut ds_r = DataSheet::new(SheetId::new("xy-ratio"), "Ratio", TableArchetype::Xy(xy_r)).expect("ds r");
    ds_r.study_design = Some(ratio_study_declaration());
    let mut gr_r = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy-ratio"), &ds_r).expect("gr r");
    gr_r.spec.y_axis = AxisSpec::linear("Fold change");
    gr_r.spec.y_axis.segments[0].min = Some(0.0);
    gr_r.spec.y_axis.segments[0].max = Some(4.0);
    let area_color = PaletteId::OkabeIto.color_at(0).with_alpha(64);
    gr_r.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: None,
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: curvebook_palette::LineDashStyle::Solid,
            stroke_width_pt: 1.0,
            color: PaletteId::OkabeIto.color_at(0),
        }),
        replicate_lines: ReplicateLineMode::default(),
        area_fill: Some(AreaFillSpec { baseline_y: 0.0, fill_color: area_color }),
    };
    ratio_doc.add_data_sheet(ds_r).expect("add ds r");
    ratio_doc.add_graph_sheet(gr_r.clone()).expect("add gr r");
    let sc_r = compile_graph(&gr_r, &ratio_doc).expect("compile ratio area");
    let max_poly_y = sc_r
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: None, .. } if f.color == area_color => path
                .commands
                .iter()
                .filter_map(|c| match c {
                    PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                    _ => None,
                })
                .reduce(f64::max),
            _ => None,
        })
        .reduce(f64::max)
        .expect("ratio area polygon present");
    let expected_y_at_1 = sc_r.plot_rect_pt.bottom() - sc_r.plot_rect_pt.height * (1.0 / 4.0);
    assert!((max_poly_y - expected_y_at_1).abs() < 1.0, "default ratio area baseline should sit at y=1.0 ({expected_y_at_1}), got {max_poly_y}");

    // Explicit non-default baseline_y=5.0 stays at 5.0 (clamped/mapped to plot top on 0-4 frame).
    if let GraphicalDataObject::ScatterAndLine { area_fill: Some(af), .. } = &mut gr_r.spec.series[0].gdo {
        af.baseline_y = 5.0;
    }
    let sc_r_explicit = compile_graph(&gr_r, &ratio_doc).expect("compile explicit baseline area");
    let min_poly_y = sc_r_explicit
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: None, .. } if f.color == area_color => path
                .commands
                .iter()
                .filter_map(|c| match c {
                    PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                    _ => None,
                })
                .reduce(f64::min),
            _ => None,
        })
        .reduce(f64::min)
        .expect("explicit area polygon present");
    assert!((min_poly_y - sc_r_explicit.plot_rect_pt.y).abs() < 1.0, "explicit baseline_y=5.0 must stay at 5.0 (plot top)");
}

#[test]
fn km_graph_supports_fraction_cumulative_event_orientation() -> crate::common::TestResult {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, GraphKind, GraphicalDataObject, MultiplicitySpec, SurvivalAnalysisSpec, SurvivalDisplayMetric, SurvivalTable,
    };

    let mut surv = SurvivalTable::new(1, 5)?;
    surv.cohorts[0].title = String::from("ArmA");
    for (r, (t, ev)) in [(1.0, 1.0), (2.0, 0.0), (3.0, 1.0), (4.0, 1.0), (5.0, 1.0)].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(ev);
    }
    let ds = DataSheet::new(SheetId::new("surv-fe"), "SurvFE", TableArchetype::Survival(surv))?;
    let km_spec = SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: false,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: MultiplicitySpec::default(),
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        status_codes: None,
        treat_other_as: Default::default(),
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    };
    let an = AnalysisSpec::new(SheetId::new("res-surv-fe"), ds.id.clone(), AnalysisKind::Survival(km_spec.clone()))?;
    let res = curvebook_stats::survival::run_survival_analysis(&ds, &an, &km_spec)?;
    let doc = crate::common::doc_with_sheets(vec![ds.clone()], vec![res.clone()])?;
    let mut gs = crate::common::graph_for("g-surv-fe", &ds, res.id, GraphKind::Survival)?;
    if let Some(series) = gs.spec.series.first_mut()
        && let GraphicalDataObject::KaplanMeierStep { display_metric, .. } = &mut series.gdo
    {
        *display_metric = SurvivalDisplayMetric::FractionCumulativeEvent;
    }
    let scene = compile_graph(&gs, &doc)?;
    crate::common::assert_all_primitives_finite(&scene);
    // Y axis ticks for FractionCumulativeEvent must stay on the [0, 1] fraction scale (max tick <= 1.0, never 100).
    let y_ticks = crate::scales_axes::extract_y_tick_numbers(&scene);
    assert!(y_ticks.iter().all(|&t| (0.0..=1.0 + 1e-9).contains(&t)), "FractionCumulativeEvent Y ticks must stay in [0, 1], got {y_ticks:?}");
    assert!(y_ticks.iter().any(|&t| t > 0.4), "expected fraction Y ticks spanning [0, 1], got {y_ticks:?}");
    Ok(())
}
