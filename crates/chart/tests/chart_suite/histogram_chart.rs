//! Histogram scene compilation tests (`GraphKind::Histogram`): contiguous bars, XY frequency
//! polygon curve, stepped outline, bin-center vs. bin-edge X ticks, cumulative mode, Gaussian
//! density/CDF overlay, multi-series overlay & side-by-side layout, raw DataSheet binding, and
//! stale/failed ResultSheet omission.

use curvebook_chart::{PathCmd, ScenePrimitive, compile_graph};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, FrequencyBinningRule, FrequencyDistributionSpec,
    FrequencyOutputMode, GraphKind, GraphSheet, GraphicalDataObject, HistogramBinAlignment, HistogramDisplayStyle, HistogramMultiSeriesMode,
    HistogramSpec, ProjectDocument, ResultStatus, SheetId, TableArchetype,
};
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_stats::run_analysis;
use curvebook_testkit::oracle::CaseFile;

fn make_two_group_column_sheet() -> DataSheet {
    let a = [1.2, 2.5, 2.8, 3.1, 3.9, 4.0, 4.4, 5.2, 6.1, 7.8, 8.3, 9.5];
    let b = [4.0, 5.1, 5.8, 6.2, 7.0, 7.5, 8.1, 8.9, 9.4, 10.2, 11.0, 12.1];
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 2, a.len()).unwrap();
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treated");
    let mut ds = DataSheet::new("col-1", "Assay Values", TableArchetype::Column(col)).unwrap();
    for r in 0..a.len() {
        ds.set_cell(CellCoord::new(r, 0, 0), Cell::number(a[r])).unwrap();
        ds.set_cell(CellCoord::new(r, 1, 0), Cell::number(b[r])).unwrap();
    }
    ds
}

#[test]
fn histogram_from_frequency_result_renders_bars_gaussian_curve_and_edge_ticks() {
    let ds = make_two_group_column_sheet();
    let fd = FrequencyDistributionSpec {
        binning_rule: FrequencyBinningRule::ExplicitWidth { width: 2.0 },
        first_bin_center: Some(2.0),
        last_bin_center: Some(12.0),
        output_mode: FrequencyOutputMode::Counts,
        overlay_gaussian: true,
        ..FrequencyDistributionSpec::default()
    };
    let spec = AnalysisSpec::new("res-fd", "col-1", AnalysisKind::FrequencyDistribution(fd)).unwrap();
    let res = run_analysis(&ds, &spec).expect("frequency distribution");

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();
    doc.add_result_sheet(res).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hist"), &ds).unwrap();
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    gs.initialized = true;
    gs.spec.kind = GraphKind::Histogram;
    gs.spec.primary_source_sheet_id = SheetId::new("res-fd");
    gs.spec.x_axis.title = String::from("Value");
    gs.spec.y_axis.title = String::from("Number of values");
    gs.spec.histogram = HistogramSpec {
        display_style: HistogramDisplayStyle::Bars,
        bin_alignment: HistogramBinAlignment::BinCenters,
        cumulative: false,
        show_gaussian_overlay: true,
        multi_series_mode: HistogramMultiSeriesMode::Overlay,
        ..HistogramSpec::default()
    };
    doc.add_graph_sheet(gs.clone()).unwrap();

    // 1. Bars + overlay + Gaussian overlay.
    let scene = compile_graph(&gs, &doc).expect("compile histogram bars");
    assert!(scene.warnings.is_empty(), "unexpected warnings: {:?}", scene.warnings);
    assert_eq!(scene.plotted_points.len(), 12, "2 series x 6 bins plotted points");
    let filled_rects = scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), clip: Some(_), .. })).count();
    assert!(filled_rects >= 6, "expected histogram bar rectangles, got {filled_rects}");
    let gaussian_paths = scene
        .primitives
        .iter()
        .filter(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() > 50))
        .count();
    assert_eq!(gaussian_paths, 2, "expected 2 Gaussian overlay curves");

    // 2. Side-by-side multi-series + BinEdges ticks + cumulative curve.
    let mut gs_sbs = gs.clone();
    gs_sbs.spec.histogram.multi_series_mode = HistogramMultiSeriesMode::SideBySide;
    gs_sbs.spec.histogram.bin_alignment = HistogramBinAlignment::BinEdges;
    gs_sbs.spec.histogram.cumulative = true;
    let scene_sbs = compile_graph(&gs_sbs, &doc).expect("compile side-by-side cumulative histogram");
    assert!(scene_sbs.warnings.is_empty());
    // Edge tick labels should include "1" and "13" (edges [1, 3, 5, 7, 9, 11, 13]).
    let tick_texts: Vec<String> = scene_sbs
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(tick_texts.iter().any(|t| t == "1"), "expected left edge tick '1' in {tick_texts:?}");
    assert!(tick_texts.iter().any(|t| t == "13"), "expected right edge tick '13' in {tick_texts:?}");

    // 3. XY frequency polygon curve and StepOutline modes compile cleanly.
    for style in [HistogramDisplayStyle::XyCurve, HistogramDisplayStyle::StepOutline] {
        let mut g_alt = gs.clone();
        g_alt.spec.histogram.display_style = style;
        let sc = compile_graph(&g_alt, &doc).expect("compile alt histogram style");
        assert!(sc.warnings.is_empty());
        let line_paths = sc
            .primitives
            .iter()
            .filter(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.iter().any(|c| matches!(c, PathCmd::LineTo(_)))))
            .count();
        assert!(line_paths >= 2, "expected line paths for {style:?}");
    }
}

#[test]
fn histogram_direct_from_raw_datasheet_and_dirty_result_guard() {
    let ds = make_two_group_column_sheet();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();

    // Direct raw DataSheet binding (e.g., Change Graph Type -> Histogram).
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-raw"), &ds).unwrap();
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    gs.initialized = true;
    gs.spec.kind = GraphKind::Histogram;
    gs.spec.histogram.binning_rule = FrequencyBinningRule::AutoSturges;
    gs.spec.histogram.output_mode = FrequencyOutputMode::Percentages;
    gs.spec.histogram.show_gaussian_overlay = true;
    doc.add_graph_sheet(gs.clone()).unwrap();

    let scene = compile_graph(&gs, &doc).expect("compile raw-bound histogram");
    assert!(scene.warnings.is_empty(), "unexpected warnings: {:?}", scene.warnings);
    assert!(!scene.plotted_points.is_empty());

    // Dirty FrequencyDistribution ResultSheet must NOT plot stale bars and must emit pending warning.
    let spec = AnalysisSpec::new("res-dirty", "col-1", AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec::default())).unwrap();
    let mut res = run_analysis(&ds, &spec).unwrap();
    res.status = ResultStatus::Dirty;
    doc.add_result_sheet(res).unwrap();

    let mut gs_dirty = gs;
    gs_dirty.id = SheetId::new("g-dirty");
    gs_dirty.spec.primary_source_sheet_id = SheetId::new("res-dirty");
    doc.add_graph_sheet(gs_dirty.clone()).unwrap();

    let dirty_scene = compile_graph(&gs_dirty, &doc).expect("compile dirty histogram");
    assert!(dirty_scene.plotted_points.is_empty(), "dirty result must not plot stale histogram bars");
    assert!(dirty_scene.warnings.iter().any(|w| w.code == "pending_source_result"));
}

#[test]
fn histogram_preserves_dataset_index_with_empty_leading_column_and_matches_gaussian_legend_dash() {
    // Column 0 ("Empty") has no values; Column 1 ("Active") has finite values.
    let vals = [1.0, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0];
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 2, vals.len()).unwrap();
    col.data_sets[0].title = String::from("Empty");
    col.data_sets[1].title = String::from("Active");
    let mut ds = DataSheet::new("col-sparse", "Sparse Assay", TableArchetype::Column(col)).unwrap();
    for (r, &v) in vals.iter().enumerate() {
        ds.set_cell(CellCoord::new(r, 1, 0), Cell::number(v)).unwrap();
    }

    let color_col0 = Rgba8::rgb(220, 20, 20);
    let color_col1 = Rgba8::rgb(20, 140, 220);

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-sparse"), &ds).unwrap();
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    gs.initialized = true;
    gs.spec.kind = GraphKind::Histogram;
    gs.spec.histogram.binning_rule = FrequencyBinningRule::ExplicitWidth { width: 2.0 };
    gs.spec.histogram.show_gaussian_overlay = true;
    gs.spec.series[0].legend_label = Some(String::from("Series Zero"));
    gs.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
        summary: curvebook_doc::SummaryMeasure::Mean,
        fill_color: color_col0,
        border_color: color_col0,
        border_width_pt: 1.0,
        replicate_overlay: None,
    };
    gs.spec.series[1].legend_label = Some(String::from("Series One"));
    gs.spec.series[1].gdo = GraphicalDataObject::BarWithReplicates {
        summary: curvebook_doc::SummaryMeasure::Mean,
        fill_color: color_col1,
        border_color: color_col1,
        border_width_pt: 1.0,
        replicate_overlay: None,
    };
    doc.add_graph_sheet(gs.clone()).unwrap();

    // 1. Raw DataSheet binding preserves data_set_index == 1, custom label, and color_col1.
    let raw_scene = compile_graph(&gs, &doc).expect("compile sparse raw histogram");
    assert!(raw_scene.warnings.is_empty(), "unexpected warnings: {:?}", raw_scene.warnings);
    assert!(!raw_scene.plotted_points.is_empty());
    for pt in &raw_scene.plotted_points {
        assert_eq!(pt.source_cell.col, 1, "must attribute plotted bin to column 1, not empty column 0");
        assert_eq!(pt.series_label, "Series One");
    }
    let bar_strokes: Vec<Rgba8> = raw_scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { fill: Some(_), stroke: Some(st), clip: Some(_), .. } => Some(st.color),
            _ => None,
        })
        .collect();
    assert!(!bar_strokes.is_empty());
    assert!(bar_strokes.iter().all(|&c| c == color_col1), "expected bars to use column 1 color {color_col1:?}, got {bar_strokes:?}");

    // 2. ResultSheet binding also preserves data_set_index == 1 when column 0 is empty.
    let fd = FrequencyDistributionSpec {
        binning_rule: FrequencyBinningRule::ExplicitWidth { width: 2.0 },
        overlay_gaussian: true,
        ..FrequencyDistributionSpec::default()
    };
    let res = run_analysis(&ds, &AnalysisSpec::new("res-sparse", "col-sparse", AnalysisKind::FrequencyDistribution(fd)).unwrap()).unwrap();
    doc.add_result_sheet(res).unwrap();
    let mut gs_res = gs.clone();
    gs_res.id = SheetId::new("g-sparse-res");
    gs_res.spec.primary_source_sheet_id = SheetId::new("res-sparse");
    let res_scene = compile_graph(&gs_res, &doc).expect("compile sparse result histogram");
    assert!(res_scene.warnings.is_empty());
    assert!(res_scene.plotted_points.iter().all(|pt| pt.source_cell.col == 1 && pt.series_label == "Series One"));

    // 3. Gaussian legend line dash matches rendered Gaussian overlay dash in Bars (Solid) and XyCurve/StepOutline (Dashed).
    for (style, expected_dash) in [
        (HistogramDisplayStyle::Bars, LineDashStyle::Solid),
        (HistogramDisplayStyle::XyCurve, LineDashStyle::Dashed),
        (HistogramDisplayStyle::StepOutline, LineDashStyle::Dashed),
    ] {
        let mut g_dash = gs.clone();
        g_dash.spec.histogram.display_style = style;
        let sc = compile_graph(&g_dash, &doc).expect("compile dash-parity histogram");
        let curve_dash = sc
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: Some(_) } if path.commands.len() > 50 => Some(st.dash),
                _ => None,
            })
            .expect("rendered Gaussian overlay curve");
        assert_eq!(curve_dash, expected_dash, "rendered Gaussian curve dash mismatch for {style:?}");

        // Legend swatch line for the Gaussian entry is an unclipped 2-point horizontal path stroked with `color_col1`.
        let legend_line_dashes: Vec<LineDashStyle> = sc
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: None } if path.commands.len() == 2 && st.color == color_col1 => {
                    Some(st.dash)
                }
                _ => None,
            })
            .collect();
        assert!(!legend_line_dashes.is_empty(), "expected Gaussian legend line swatch for {style:?}");
        assert_eq!(
            *legend_line_dashes.last().unwrap(),
            curve_dash,
            "Gaussian legend dash must match rendered curve dash for {style:?}: legend={legend_line_dashes:?}, curve={curve_dash:?}"
        );
    }
}

#[test]
fn histogram_can_disable_gaussian_guards_inf_bin_width_and_maps_result_subset_series() {
    // 1. CUC-8: Disabling `show_gaussian_overlay` on graph suppresses Gaussian curve even when `fd.overlay_gaussian == true`,
    //    and non-finite `Bin width` scalar is ignored without corrupting X-axis range.
    let vals_a = [1.0, 2.0, 2.5, 3.0, 3.5, 4.0];
    let vals_b = [2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let vals_c = [5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 3, vals_a.len()).unwrap();
    col.data_sets[0].title = String::from("Alpha");
    col.data_sets[1].title = String::from("Beta");
    col.data_sets[2].title = String::from("Gamma");
    let mut ds = DataSheet::new("col-n41", "Subset Assay", TableArchetype::Column(col)).unwrap();
    for r in 0..vals_a.len() {
        ds.set_cell(CellCoord::new(r, 0, 0), Cell::number(vals_a[r])).unwrap();
        ds.set_cell(CellCoord::new(r, 1, 0), Cell::number(vals_b[r])).unwrap();
        ds.set_cell(CellCoord::new(r, 2, 0), Cell::number(vals_c[r])).unwrap();
    }

    let fd = FrequencyDistributionSpec {
        binning_rule: FrequencyBinningRule::ExplicitWidth { width: 2.0 },
        overlay_gaussian: true,
        ..FrequencyDistributionSpec::default()
    };
    let mut spec = AnalysisSpec::new("res-n41", "col-n41", AnalysisKind::FrequencyDistribution(fd)).unwrap();
    spec.selected_data_sets = vec![1, 2]; // Subset skipping col 0 ("Alpha")
    let mut res = run_analysis(&ds, &spec).expect("run subset freq");
    let analyzable = res.analyzable_data.clone().expect("analyzable_data");

    // Corrupt "Bin width" scalar to +Inf to verify finiteness guard.
    if let Some(bw) = res.scalars.iter_mut().find(|s| s.key == "Bin width") {
        bw.value = f64::INFINITY;
    }

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_result_sheet(res).unwrap();

    // Result-bound GraphSheet mirroring `create_histogram_graph_for_result` (positional series 0, 1 on `res-n41`).
    let color_beta = Rgba8::rgb(210, 40, 40);
    let color_gamma = Rgba8::rgb(30, 170, 70);
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-n41"), &analyzable).unwrap();
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    gs.initialized = true;
    gs.spec.kind = GraphKind::Histogram;
    gs.spec.primary_source_sheet_id = SheetId::new("res-n41");
    gs.spec.histogram.show_gaussian_overlay = false; // User turned OFF overlay despite fd.overlay_gaussian == true
    for (idx, (lbl, col_rgb)) in [("Beta Custom", color_beta), ("Gamma Custom", color_gamma)].into_iter().enumerate() {
        gs.spec.series[idx].source_sheet_id = SheetId::new("res-n41");
        gs.spec.series[idx].data_set_index = idx;
        gs.spec.series[idx].legend_label = Some(String::from(lbl));
        gs.spec.series[idx].gdo = GraphicalDataObject::BarWithReplicates {
            summary: curvebook_doc::SummaryMeasure::Mean,
            fill_color: col_rgb,
            border_color: col_rgb,
            border_width_pt: 1.0,
            replicate_overlay: None,
        };
    }

    let scene = compile_graph(&gs, &doc).expect("compile subset histogram");
    assert!(scene.warnings.is_empty(), "unexpected warnings: {:?}", scene.warnings);
    assert!(!scene.plotted_points.is_empty());

    // CUC-8: Zero Gaussian curves emitted when graph.spec.histogram.show_gaussian_overlay == false.
    let gauss_curves = scene
        .primitives
        .iter()
        .filter(|p| matches!(p, ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() > 50))
        .count();
    assert_eq!(gauss_curves, 0, "Gaussian overlay must be suppressible when fd.overlay_gaussian == true");
    assert!(!scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("(Gaussian)"))));

    // CUC-8 (+Inf bin_width): plotted bar rects remain wide & inside plot_rect_pt.
    let bar_strokes: Vec<Rgba8> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { fill: Some(_), stroke: Some(st), clip: Some(_), .. } => Some(st.color),
            _ => None,
        })
        .collect();
    assert!(bar_strokes.contains(&color_beta), "Beta series color must map to positional index 0: {bar_strokes:?}");
    assert!(bar_strokes.contains(&color_gamma), "Gamma series color must map to positional index 1 (not dropped): {bar_strokes:?}");
    assert!(scene.plotted_points.iter().all(|p| p.series_label == "Beta Custom" || p.series_label == "Gamma Custom"));
}

#[test]
fn histogram_can_turn_off_cumulative_for_result_and_raw_sources() {
    // Regression for T1F-2: `graph.spec.histogram.cumulative = false` must override a cumulative
    // output mode on both result-sourced and raw-sourced histograms instead of leaving cumulative values.
    use curvebook_doc::FrequencyOutputMode;

    // Exact mapping invariants across all output modes.
    assert_eq!(FrequencyOutputMode::CumulativeCounts.with_cumulative(false), FrequencyOutputMode::Counts);
    assert_eq!(FrequencyOutputMode::CumulativeFrequency.with_cumulative(false), FrequencyOutputMode::RelativeFrequency);
    assert_eq!(FrequencyOutputMode::CumulativePercentages.with_cumulative(false), FrequencyOutputMode::Percentages);
    assert_eq!(FrequencyOutputMode::Density.with_cumulative(false), FrequencyOutputMode::Density);
    assert_eq!(FrequencyOutputMode::Counts.with_cumulative(true), FrequencyOutputMode::CumulativeCounts);
    assert_eq!(FrequencyOutputMode::RelativeFrequency.with_cumulative(true), FrequencyOutputMode::CumulativeFrequency);
    assert_eq!(FrequencyOutputMode::Density.with_cumulative(true), FrequencyOutputMode::CumulativeFrequency);
    assert_eq!(FrequencyOutputMode::Percentages.with_cumulative(true), FrequencyOutputMode::CumulativePercentages);

    let oracles = CaseFile::from_json_str(
        "crates/chart/tests/oracles/chart_diagnostics_oracles.json",
        include_str!("../oracles/chart_diagnostics_oracles.json"),
    )
    .expect("load chart diagnostics oracles");
    let vals = oracles.case("histogram_non_cumulative_counts").expect("histogram case").input_f64_vec(&oracles.file, "values").expect("values");
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 1, vals.len()).unwrap();
    col.data_sets[0].title = String::from("Sample");
    let mut ds = DataSheet::new("col-t1f2", "Freq Assay", TableArchetype::Column(col)).unwrap();
    for (r, &v) in vals.iter().enumerate() {
        ds.set_cell(CellCoord::new(r, 0, 0), Cell::number(v)).unwrap();
    }

    let fd = FrequencyDistributionSpec {
        output_mode: FrequencyOutputMode::CumulativeCounts,
        binning_rule: FrequencyBinningRule::ExplicitWidth { width: 2.0 },
        overlay_gaussian: true,
        ..FrequencyDistributionSpec::default()
    };
    let spec = AnalysisSpec::new("res-t1f2", "col-t1f2", AnalysisKind::FrequencyDistribution(fd)).unwrap();
    let res = run_analysis(&ds, &spec).expect("run cumulative freq analysis");
    let analyzable = res.analyzable_data.clone().expect("analyzable_data");

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).unwrap();
    doc.add_result_sheet(res).unwrap();

    // 1. Result-sourced histogram with cumulative turned OFF on the graph.
    let mut g_res = GraphSheet::new_uninitialized_for_data(SheetId::new("g-t1f2-res"), &analyzable).unwrap();
    g_res.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    g_res.initialized = true;
    g_res.spec.kind = GraphKind::Histogram;
    g_res.spec.primary_source_sheet_id = SheetId::new("res-t1f2");
    g_res.spec.histogram.cumulative = false;
    g_res.spec.histogram.output_mode = FrequencyOutputMode::Counts;
    g_res.spec.histogram.show_gaussian_overlay = true;
    g_res.spec.series[0].source_sheet_id = SheetId::new("res-t1f2");
    g_res.spec.series[0].data_set_index = 0;

    let parse_bin_vals = |sc: &curvebook_chart::ChartScene| -> Vec<f64> {
        sc.plotted_points
            .iter()
            .map(|p| {
                let raw = p.value_summary.split(" = ").nth(1).expect("bin value summary").replace('\u{2212}', "-");
                raw.parse::<f64>().expect("finite bin value")
            })
            .collect()
    };

    let sc_res = compile_graph(&g_res, &doc).expect("compile non-cumulative result histogram");
    let ys_res = parse_bin_vals(&sc_res);
    assert_eq!(ys_res.len(), 3, "expected 3 histogram bins, got {ys_res:?}");
    oracles.assert_assertion("histogram_non_cumulative_counts", "bin_counts", ys_res.clone());
    assert!(ys_res[2] < ys_res[1], "final bin must drop below middle bin rather than remaining monotonically cumulative: {ys_res:?}");
    assert!(
        sc_res.plotted_points[2].center_pt.y > sc_res.plotted_points[1].center_pt.y,
        "plotted final bar top must sit lower on screen than middle peak"
    );

    // 2. Raw-sourced histogram with `output_mode = CumulativePercentages` and `cumulative = false`.
    let mut g_raw = GraphSheet::new_uninitialized_for_data(SheetId::new("g-t1f2-raw"), &analyzable).unwrap();
    g_raw.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    g_raw.initialized = true;
    g_raw.spec.kind = GraphKind::Histogram;
    g_raw.spec.primary_source_sheet_id = SheetId::new("col-t1f2");
    g_raw.spec.histogram.cumulative = false;
    g_raw.spec.histogram.output_mode = FrequencyOutputMode::CumulativePercentages;
    g_raw.spec.histogram.binning_rule = FrequencyBinningRule::ExplicitWidth { width: 2.0 };
    g_raw.spec.series[0].source_sheet_id = SheetId::new("col-t1f2");
    g_raw.spec.series[0].data_set_index = 0;

    let sc_raw = compile_graph(&g_raw, &doc).expect("compile non-cumulative raw histogram");
    let ys_raw = parse_bin_vals(&sc_raw);
    let sum_pct: f64 = ys_raw.iter().sum();
    oracles.assert_assertion("histogram_non_cumulative_counts", "percentage_sum", sum_pct);
    assert!(ys_raw.last().copied().unwrap_or(100.0) < 50.0, "last bin must not be 100% cumulative total: {ys_raw:?}");
}

#[test]
fn cb_741_zoomed_histogram_skips_offscreen_bins_and_overlay_points() {
    let mut doc = ProjectDocument::new("CB-741").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 20).unwrap();
    for r in 0..20 {
        if let Some(cell) = col.data_sets.first_mut().and_then(|c| c.cells.get_mut(r)).and_then(|row| row.first_mut()) {
            *cell = Cell::number((r as f64) * 5.0);
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("col-741"), "Col", TableArchetype::Column(col)).unwrap()).unwrap();
    let ds_ref = doc.data_sheet(&SheetId::new("col-741")).unwrap();

    for style in [HistogramDisplayStyle::Bars, HistogramDisplayStyle::XyCurve] {
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-741"), ds_ref).unwrap();
        gs.initialized = true;
        gs.spec.kind = GraphKind::Histogram;
        gs.spec.primary_source_sheet_id = SheetId::new("col-741");
        gs.spec.histogram.display_style = style;
        gs.spec.histogram.binning_rule = FrequencyBinningRule::ExplicitWidth { width: 10.0 };
        gs.spec.histogram.show_gaussian_overlay = true;
        if let Some(seg) = gs.spec.x_axis.segments.first_mut() {
            seg.min = Some(30.0);
            seg.max = Some(60.0);
        }
        let sc = compile_graph(&gs, &doc).expect("compile zoomed histogram");
        let r = sc.plot_rect_pt;
        // No off-screen bin should pile up on the left or right axis edge.
        assert!(
            sc.plotted_points.len() <= 5,
            "{style:?}: zoomed X=[30,60] with bin width 10 must skip off-screen bins, got {} points",
            sc.plotted_points.len()
        );
        for pt in &sc.plotted_points {
            assert!(
                pt.center_pt.x > r.x + 1.0 && pt.center_pt.x < r.right() - 1.0,
                "{style:?}: plotted bin point {:?} must not pile on plot edge [{}, {}]",
                pt.center_pt,
                r.x,
                r.right()
            );
        }
    }
}

#[test]
fn cb_1687_1712_1713_1716_histogram_title_clipping_excluded_scope_and_cumulative_edges() {
    let mut doc = ProjectDocument::new("HistWave2").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 12).unwrap();
    col.data_sets[0].title = String::from("ColA");
    col.data_sets[1].title = String::from("ColB");
    for r in 0..10 {
        col.data_sets[0].cells[r][0] = Cell::number(if r < 8 { 0.5 } else { 1.5 });
        col.data_sets[1].cells[r][0] = Cell::number(5.0);
    }
    // Excluded value ONLY in unplotted ColB (x = 1.25).
    col.data_sets[1].cells[10][0] = Cell::excluded_number(1.25);
    let ds = DataSheet::new(SheetId::new("col-hist-w2"), "HistW2", TableArchetype::Column(col)).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();

    // 1. CB-1687 + CB-1716: Cumulative XyCurve plots at bin upper edges (1.0 and 2.0) and matches Y title.
    let mut gs_cum = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cum"), &ds).unwrap();
    gs_cum.initialized = true;
    gs_cum.spec.kind = GraphKind::Histogram;
    gs_cum.spec.series.truncate(1); // Plot ONLY ColA (index 0)
    gs_cum.spec.y_axis.title = String::from("Number of values"); // stale non-cumulative default title
    gs_cum.spec.histogram.cumulative = true;
    gs_cum.spec.histogram.output_mode = FrequencyOutputMode::Counts;
    gs_cum.spec.histogram.display_style = HistogramDisplayStyle::XyCurve;
    gs_cum.spec.histogram.binning_rule = FrequencyBinningRule::ExplicitWidth { width: 1.0 };
    let sc_cum = compile_graph(&gs_cum, &doc).expect("compile cumulative xy curve");
    let texts: Vec<String> = sc_cum
        .primitives
        .iter()
        .filter_map(|p| if let curvebook_chart::ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None })
        .collect();
    assert!(texts.iter().any(|t| t == "Cumulative count"), "CB-1687: stale auto Y title should match cumulative bars: {texts:?}");
    assert!(
        sc_cum.plotted_points.iter().any(|p| p.value_summary.contains("bin 1 = 8"))
            && sc_cum.plotted_points.iter().any(|p| p.value_summary.contains("bin 2 = 10")),
        "CB-1716: cumulative XY curve must plot at upper bin edges (1 and 2): {:?}",
        sc_cum.plotted_points.iter().map(|p| &p.value_summary).collect::<Vec<_>>()
    );

    // 2. CB-1712: Bin count 8 exceeds manual Y max 5 -> clipped (no marker at y_max) with warning.
    let mut gs_clip = gs_cum.clone();
    gs_clip.spec.histogram.cumulative = false;
    gs_clip.spec.y_axis.segments[0].max = Some(5.0);
    let sc_clip = compile_graph(&gs_clip, &doc).expect("compile clipped histogram xy curve");
    assert!(
        sc_clip.warnings.iter().any(|w| w.code == "histogram_values_outside_axis"),
        "CB-1712: clipped histogram curve must emit warning: {:?}",
        sc_clip.warnings
    );
    assert_eq!(sc_clip.plotted_points.len(), 1, "CB-1712: bin exceeding Y max must not emit a clamped marker at y_max");

    // 3. CB-1713: Excluded point in unplotted ColB must NOT be drawn on ColA's histogram.
    let mut gs_excl = gs_cum;
    gs_excl.spec.hide_excluded_points = false;
    let sc_excl = compile_graph(&gs_excl, &doc).expect("compile histogram with unplotted exclusion");
    let mut gs_no_excl = gs_excl.clone();
    gs_no_excl.spec.hide_excluded_points = true;
    let sc_no_excl = compile_graph(&gs_no_excl, &doc).expect("compile without excluded");
    assert_eq!(
        sc_excl.primitives.len(),
        sc_no_excl.primitives.len(),
        "CB-1713: excluded value in unplotted ColB must not emit a mark on ColA's histogram"
    );
}

#[test]
fn histogram_keeps_a_cleared_y_title_empty() {
    let ds = make_two_group_column_sheet();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hist-untitled"), &ds).unwrap();
    gs.initialized = true;
    gs.spec.kind = GraphKind::Histogram;
    gs.spec.histogram.output_mode = FrequencyOutputMode::Counts;
    let has_counts =
        |gs: &GraphSheet| super::common::scene_texts(&compile_graph(gs, &doc).unwrap()).iter().any(|t| t == FrequencyOutputMode::Counts.label());
    gs.spec.y_axis.title = FrequencyOutputMode::Percentages.label().to_owned();
    assert!(has_counts(&gs), "an automatic title still follows the plotted frequency scale");
    gs.spec.y_axis.title.clear();
    assert!(!has_counts(&gs), "a cleared Y title must stay cleared");
}

#[test]
fn histogram_density_cumulative_and_gaussian_overlay_match_r_oracle() {
    use curvebook_testkit::oracle::ActualValue;

    let oracles = CaseFile::from_json_str(
        "crates/chart/tests/oracles/chart_distribution_and_volcano_oracles.json",
        include_str!("../oracles/chart_distribution_and_volcano_oracles.json"),
    )
    .expect("load chart distribution oracles");
    let case_id = "histogram_density_cumulative_and_gaussian_overlay_r";
    let vals = oracles.case(case_id).expect("histogram oracle case").input_f64_vec(&oracles.file, "values").expect("values");

    let mut col = ColumnTable::new(ColumnDesignHint::default(), 1, vals.len()).unwrap();
    col.data_sets[0].title = String::from("Sample");
    let mut ds = DataSheet::new("col-hist-r", "HistR", TableArchetype::Column(col)).unwrap();
    for (r, &v) in vals.iter().enumerate() {
        ds.set_cell(CellCoord::new(r, 0, 0), Cell::number(v)).unwrap();
    }

    let compile_mode = |mode: FrequencyOutputMode, cumulative: bool| -> (Vec<f64>, Vec<f64>, Vec<(f64, f64)>) {
        let fd = FrequencyDistributionSpec {
            binning_rule: FrequencyBinningRule::ExplicitWidth { width: 2.0 },
            first_bin_center: Some(1.0),
            last_bin_center: Some(7.0),
            output_mode: mode,
            overlay_gaussian: true,
            ..FrequencyDistributionSpec::default()
        };
        let res = run_analysis(&ds, &AnalysisSpec::new("res-hist-r", "col-hist-r", AnalysisKind::FrequencyDistribution(fd)).unwrap())
            .expect("frequency analysis");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).unwrap();
        doc.add_result_sheet(res).unwrap();

        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hist-r"), &ds).unwrap();
        gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
        gs.initialized = true;
        gs.spec.kind = GraphKind::Histogram;
        gs.spec.primary_source_sheet_id = SheetId::new("res-hist-r");
        gs.spec.histogram = HistogramSpec {
            display_style: HistogramDisplayStyle::Bars,
            bin_alignment: HistogramBinAlignment::BinCenters,
            cumulative,
            output_mode: mode,
            show_gaussian_overlay: true,
            ..HistogramSpec::default()
        };
        let scene = compile_graph(&gs, &doc).expect("compile histogram scene");
        assert!(scene.warnings.is_empty(), "unexpected warnings for {mode:?}: {:?}", scene.warnings);
        let (x_min, x_max) = scene.resolved_x_domain.expect("resolved x domain");
        let (y_min, y_max) = scene.resolved_y_domain.expect("resolved y domain");
        let plot = scene.plot_rect_pt;
        let px_to_x = |px: f64| x_min + ((px - plot.x) / plot.width) * (x_max - x_min);
        let py_to_y = |py: f64| y_min + ((plot.bottom() - py) / plot.height) * (y_max - y_min);

        assert_eq!(scene.plotted_points.len(), 4, "expected 4 histogram bins for {mode:?}");
        let mids: Vec<f64> = scene.plotted_points.iter().map(|pt| px_to_x(pt.center_pt.x)).collect();
        let heights: Vec<f64> = scene.plotted_points.iter().map(|pt| py_to_y(pt.center_pt.y)).collect();

        let gauss_pts: Vec<(f64, f64)> = scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() == 201 => Some(
                    path.commands
                        .iter()
                        .filter_map(|c| match *c {
                            PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some((px_to_x(pt.x), py_to_y(pt.y))),
                            _ => None,
                        })
                        .collect(),
                ),
                _ => None,
            })
            .expect("201-point Gaussian overlay polyline");
        (mids, heights, gauss_pts)
    };

    let (mids, counts_f, gauss_counts) = compile_mode(FrequencyOutputMode::Counts, false);
    let (_, density, gauss_density) = compile_mode(FrequencyOutputMode::Density, false);
    let (_, cum_counts_f, _) = compile_mode(FrequencyOutputMode::CumulativeCounts, true);
    let (_, cum_freq, gauss_cdf) = compile_mode(FrequencyOutputMode::CumulativeFrequency, true);

    let round_exact_ints = |xs: &[f64]| -> Vec<i64> {
        xs.iter()
            .map(|&v| {
                let r = v.round();
                assert!((v - r).abs() < 1e-9, "expected integer bin count, got {v}");
                r as i64
            })
            .collect()
    };
    let sample_at = |pts: &[(f64, f64)], indices: [usize; 4], expected_xs: [f64; 4]| -> Vec<f64> {
        indices
            .into_iter()
            .zip(expected_xs)
            .map(|(idx, exp_x)| {
                let (x, y) = pts[idx];
                assert!((x - exp_x).abs() < 1e-9, "overlay index {idx}: x={x} != {exp_x}");
                y
            })
            .collect()
    };

    let gauss_density_at_mids = sample_at(&gauss_density, [25, 75, 125, 175], [1.0, 3.0, 5.0, 7.0]);
    let gauss_counts_at_mids = sample_at(&gauss_counts, [25, 75, 125, 175], [1.0, 3.0, 5.0, 7.0]);
    let gauss_cdf_at_upper_edges = sample_at(&gauss_cdf, [50, 100, 150, 200], [2.0, 4.0, 6.0, 8.0]);

    oracles.assert_case(
        case_id,
        &[
            ("counts", ActualValue::from(round_exact_ints(&counts_f))),
            ("mids", ActualValue::from(mids)),
            ("density", ActualValue::from(density)),
            ("cumulative_counts", ActualValue::from(round_exact_ints(&cum_counts_f))),
            ("cumulative_frequency", ActualValue::from(cum_freq)),
            ("gaussian_density_at_mids", ActualValue::from(gauss_density_at_mids)),
            ("gaussian_counts_at_mids", ActualValue::from(gauss_counts_at_mids)),
            ("gaussian_cdf_at_upper_edges", ActualValue::from(gauss_cdf_at_upper_edges)),
        ],
    );

    // Direct raw DataSheet binding with width=2 in Density mode matches the same R density oracle.
    let mut raw_doc = ProjectDocument::default();
    raw_doc.add_data_sheet(ds.clone()).unwrap();
    let mut gs_raw = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hist-r-raw"), &ds).unwrap();
    gs_raw.initialized = true;
    gs_raw.spec.kind = GraphKind::Histogram;
    gs_raw.spec.histogram.binning_rule = FrequencyBinningRule::ExplicitWidth { width: 2.0 };
    gs_raw.spec.histogram.output_mode = FrequencyOutputMode::Density;
    gs_raw.spec.histogram.cumulative = false;
    let sc_raw = compile_graph(&gs_raw, &raw_doc).expect("compile raw density histogram");
    let (ry_min, ry_max) = sc_raw.resolved_y_domain.expect("raw y domain");
    let rplot = sc_raw.plot_rect_pt;
    let raw_density: Vec<f64> =
        sc_raw.plotted_points.iter().map(|pt| ry_min + ((rplot.bottom() - pt.center_pt.y) / rplot.height) * (ry_max - ry_min)).collect();
    oracles.assert_assertion(case_id, "density", raw_density);
}
