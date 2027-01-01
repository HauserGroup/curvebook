//! Publication-quality histogram scene compiler (`GraphKind::Histogram`).
//!
//! Renders contiguous histogram bars, XY frequency polygon curves, stepped outlines, cumulative
//! frequency curves, optional fitted Gaussian density/CDF overlays, and single- or multi-dataset
//! overlay / side-by-side layouts from either an up-to-date [`AnalysisKind::FrequencyDistribution`]
//! [`ResultSheet`] or directly from a raw [`DataSheet`].

use curvebook_doc::{
    AnalysisKind, DataSheet, FrequencyDistributionSpec, FrequencyOutputMode, GraphSheet, GraphicalDataObject, HistogramBinAlignment,
    HistogramDisplayStyle, HistogramMultiSeriesMode, ProjectDocument, ResultCell, ResultSheet, ResultStatus, SeriesSpec, SheetId,
    SubcolumnAggregation,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{FillPattern, LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_stats::frequency::{GAUSSIAN_OVERLAY_POINTS, compute_sheet_frequency_distribution, evaluate_gaussian_overlay};

use crate::markers::emit_marker;
use crate::scene::{ChartError, ChartScene, ChartWarning, PlottedPointMeta, PointPt, RectPt, ScenePrimitive, SourceCellId, StrokePaint};
use crate::xy::{
    ChromeAxes, SegmentedAxis, YTickMarginLayout, configure_plot_rect_for_y_ticks, estimate_y_preview_span, format_point_value,
    preview_y_ticks_for_axis, primary_info_sheet_id, render_cartesian_chrome_full, render_legend_and_annotations, stroke_with_dash,
};

#[derive(Debug, Clone)]
struct CompiledHistBin {
    edge_low: f64,
    edge_high: f64,
    center: f64,
    value: f64,
}

#[derive(Debug, Clone)]
struct CompiledHistSeries {
    data_set_index: usize,
    label: String,
    color: Rgba8,
    border_color: Rgba8,
    fill_pattern: FillPattern,
    bins: Vec<CompiledHistBin>,
    gaussian: Option<Vec<(f64, f64)>>,
}

#[derive(Debug, Clone)]
struct CompiledHistogramData {
    edges: Vec<f64>,
    centers: Vec<f64>,
    bin_width: f64,
    effective_mode: FrequencyOutputMode,
    series: Vec<CompiledHistSeries>,
}

/// Whether `title` is one of the default frequency titles, which follow the plotted scale.
/// An empty title is the user's choice to show none.
fn is_auto_frequency_y_title(title: &str) -> bool {
    let trimmed = title.trim();
    const MODES: [FrequencyOutputMode; 7] = [
        FrequencyOutputMode::Counts,
        FrequencyOutputMode::RelativeFrequency,
        FrequencyOutputMode::Percentages,
        FrequencyOutputMode::Density,
        FrequencyOutputMode::CumulativeCounts,
        FrequencyOutputMode::CumulativeFrequency,
        FrequencyOutputMode::CumulativePercentages,
    ];
    MODES.iter().any(|m| m.label().eq_ignore_ascii_case(trimmed))
}

fn cell_number(cell: Option<&ResultCell>) -> Option<f64> {
    cell.and_then(ResultCell::as_f64).filter(|v| v.is_finite())
}

fn mode_detail_offset(mode: FrequencyOutputMode) -> usize {
    match mode {
        FrequencyOutputMode::Counts => 0,
        FrequencyOutputMode::RelativeFrequency => 1,
        FrequencyOutputMode::Percentages => 2,
        FrequencyOutputMode::Density => 3,
        FrequencyOutputMode::CumulativeCounts => 4,
        FrequencyOutputMode::CumulativeFrequency => 5,
        FrequencyOutputMode::CumulativePercentages => 6,
    }
}

const fn gaussian_overlay_dash(style: HistogramDisplayStyle) -> LineDashStyle {
    match style {
        HistogramDisplayStyle::Bars => LineDashStyle::Solid,
        HistogramDisplayStyle::XyCurve | HistogramDisplayStyle::StepOutline => LineDashStyle::Dashed,
    }
}

fn series_spec_for_dataset(graph: &GraphSheet, data_set_index: usize) -> Option<&SeriesSpec> {
    graph
        .spec
        .series
        .iter()
        .find(|s| s.source_sheet_id == graph.spec.primary_source_sheet_id && s.data_set_index == data_set_index)
        .or_else(|| graph.spec.series.iter().find(|s| s.data_set_index == data_set_index))
}

fn gdo_colors(gdo: &GraphicalDataObject, fallback_color: Rgba8) -> (Rgba8, Rgba8) {
    match gdo {
        GraphicalDataObject::BarWithReplicates { fill_color, border_color, .. }
        | GraphicalDataObject::FloatingBar { fill_color, border_color, .. } => (*fill_color, *border_color),
        GraphicalDataObject::BoxAndWhisker { fill_color, stroke_color, .. }
        | GraphicalDataObject::Violin { fill_color, stroke_color, .. }
        | GraphicalDataObject::Raincloud { fill_color, stroke_color, .. } => (*fill_color, *stroke_color),
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
            let c = line.as_ref().map(|l| l.color).or_else(|| marker.map(|m| m.fill_color)).unwrap_or(fallback_color);
            (c, c)
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => (marker.fill_color, marker.stroke_color),
        GraphicalDataObject::BeforeAfterLines { line_color, .. } | GraphicalDataObject::KaplanMeierStep { line_color, .. } => {
            (*line_color, *line_color)
        }
        GraphicalDataObject::PartsOfWhole { .. } => (fallback_color, fallback_color),
    }
}

fn series_colors_for_dataset(graph: &GraphSheet, data_set_index: usize, fallback_color: Rgba8) -> (Rgba8, Rgba8) {
    let Some(spec) = series_spec_for_dataset(graph, data_set_index) else {
        return (fallback_color, Rgba8::BLACK);
    };
    gdo_colors(&spec.gdo, fallback_color)
}

fn extract_from_frequency_result(graph: &GraphSheet, res: &ResultSheet, fd: &FrequencyDistributionSpec) -> Option<CompiledHistogramData> {
    let detail_tab = res.tabs.iter().find(|t| t.id == "freq-detail")?;
    if detail_tab.rows.is_empty() || detail_tab.column_headers.len() < 10 {
        return None;
    }
    let summary_tab = res.tabs.iter().find(|t| t.id == "freq-summary");
    let series_count = (detail_tab.column_headers.len().saturating_sub(3)) / 7;
    if series_count == 0 {
        return None;
    }

    let effective_mode = fd.output_mode.with_cumulative(graph.spec.histogram.cumulative);
    let val_offset = mode_detail_offset(effective_mode);

    let k = detail_tab.rows.len();
    let mut edges = Vec::with_capacity(k + 1);
    let mut centers = Vec::with_capacity(k);
    for (r_idx, row) in detail_tab.rows.iter().enumerate() {
        let lo = cell_number(row.first())?;
        let hi = cell_number(row.get(1))?;
        let center = cell_number(row.get(2)).unwrap_or(0.5 * (lo + hi));
        if r_idx == 0 {
            edges.push(lo);
        }
        edges.push(hi);
        centers.push(center);
    }
    let fallback_bw = match edges.as_slice() {
        [e0, e1, ..] => (e1 - e0).abs().max(1e-12),
        _ => 1.0,
    };
    let bin_width = res
        .scalars
        .iter()
        .find(|s| s.key == "Bin width" && s.data_set_index.is_none())
        .map(|s| s.value)
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(fallback_bw);
    let e_first = *edges.first()?;
    let e_last = *edges.last()?;

    let show_gauss = graph.spec.histogram.show_gaussian_overlay;
    let result_dsi_order: Vec<usize> = res.scalars.iter().filter(|sc| sc.key == "N").filter_map(|sc| sc.data_set_index).collect();
    let result_bound_series = graph.spec.series.iter().any(|s| s.source_sheet_id == res.id);
    let mut out_series = Vec::with_capacity(series_count);

    for s_idx in 0..series_count {
        let base_col = 3 + 7 * s_idx;
        let mut bins = Vec::with_capacity(k);
        for ((row, edge_pair), &center) in detail_tab.rows.iter().zip(edges.windows(2)).zip(centers.iter()) {
            let &[edge_low, edge_high] = edge_pair else { continue };
            let value = cell_number(row.get(base_col + val_offset)).unwrap_or(0.0);
            bins.push(CompiledHistBin { edge_low, edge_high, center, value });
        }

        let orig_dsi = result_dsi_order.get(s_idx).copied();
        let series_spec = if result_bound_series {
            graph.spec.series.iter().find(|s| s.source_sheet_id == res.id && s.data_set_index == s_idx).or_else(|| graph.spec.series.get(s_idx))
        } else {
            orig_dsi.and_then(|d| series_spec_for_dataset(graph, d)).or_else(|| graph.spec.series.get(s_idx))
        };
        let dsi = orig_dsi.or_else(|| series_spec.map(|s| s.data_set_index)).unwrap_or(s_idx);
        let palette_idx = if result_bound_series { s_idx } else { dsi };
        let summary_label = summary_tab.and_then(|st| st.row_labels.get(s_idx)).cloned();
        let spec_label = series_spec.and_then(|s| s.legend_label.clone());
        let label = spec_label.or(summary_label).unwrap_or_else(|| format!("Series {}", dsi + 1));
        let slot_idx = series_spec.and_then(|sp| sp.palette_slot).unwrap_or(palette_idx);
        let fallback = graph.spec.palette.color_at(slot_idx);
        let (color, border_color) = series_spec.map_or((fallback, Rgba8::BLACK), |sp| gdo_colors(&sp.gdo, fallback));
        let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
        let explicit_pat = series_spec.map_or(FillPattern::Solid, |sp| sp.fill_pattern);
        let fill_pattern = crate::hatching::resolve_fill_pattern(explicit_pat, graph.spec.palette, slot_idx, series_count, legacy_v1);

        let gaussian = if show_gauss {
            let cached = if effective_mode == fd.output_mode {
                res.fitted_curves
                    .iter()
                    .find(|fc| fc.data_set_index == dsi && fc.equation_id.starts_with("histogram_gaussian"))
                    .or_else(|| res.fitted_curves.get(s_idx).filter(|fc| fc.equation_id.starts_with("histogram_gaussian")))
                    .map(|fc| fc.points.iter().map(|p| (p.x, p.y)).collect::<Vec<(f64, f64)>>())
            } else {
                None
            };
            cached.or_else(|| {
                let row = summary_tab.and_then(|st| st.rows.get(s_idx))?;
                let n = cell_number(row.first())? as usize;
                let mean = cell_number(row.get(6))?;
                let sd = cell_number(row.get(7))?;
                evaluate_gaussian_overlay(mean, sd, n, bin_width, effective_mode, (e_first, e_last), GAUSSIAN_OVERLAY_POINTS)
            })
        } else {
            None
        };

        out_series.push(CompiledHistSeries { data_set_index: dsi, label, color, border_color, fill_pattern, bins, gaussian });
    }

    Some(CompiledHistogramData { edges, centers, bin_width, effective_mode, series: out_series })
}

fn extract_from_raw_data_sheet(graph: &GraphSheet, sheet: &DataSheet, warnings: &mut Vec<ChartWarning>) -> Option<CompiledHistogramData> {
    let selected: Vec<usize> =
        graph.spec.series.iter().filter(|s| s.source_sheet_id == graph.spec.primary_source_sheet_id).map(|s| s.data_set_index).collect();
    let effective_mode = graph.spec.histogram.output_mode.with_cumulative(graph.spec.histogram.cumulative);
    let fd_spec = FrequencyDistributionSpec {
        binning_rule: graph.spec.histogram.binning_rule,
        first_bin_center: None,
        last_bin_center: None,
        output_mode: effective_mode,
        overlay_gaussian: graph.spec.histogram.show_gaussian_overlay,
        aggregation: SubcolumnAggregation::PooledGrandSample,
        create_histogram_graph: false,
    };

    let dist = match compute_sheet_frequency_distribution(sheet, &selected, &fd_spec) {
        Ok(d) => d,
        Err(curvebook_stats::StatsError::EmptyInput) => {
            warnings.push(ChartWarning::new("empty_histogram_data", format!("no finite values available to bin on '{}'", sheet.id)));
            return None;
        }
        Err(err) => {
            warnings.push(ChartWarning::new("histogram_binning_error", format!("histogram binning failed on '{}': {err}", sheet.id)));
            return None;
        }
    };

    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let series_count = dist.series.len();
    let mut out_series = Vec::with_capacity(series_count);
    for (s_pos, s) in dist.series.into_iter().enumerate() {
        let dsi = s.data_set_index;
        let sp_opt = series_spec_for_dataset(graph, dsi);
        let slot_idx = sp_opt.and_then(|sp| sp.palette_slot).unwrap_or(s_pos);
        let fallback = graph.spec.palette.color_at(slot_idx);
        let (color, border_color) = series_colors_for_dataset(graph, dsi, fallback);
        let explicit_pat = sp_opt.map_or(FillPattern::Solid, |sp| sp.fill_pattern);
        let fill_pattern = crate::hatching::resolve_fill_pattern(explicit_pat, graph.spec.palette, slot_idx, series_count, legacy_v1);
        let label = sp_opt.and_then(|sp| sp.legend_label.clone()).unwrap_or(s.label);
        let bins = s
            .bins
            .into_iter()
            .map(|b| CompiledHistBin { edge_low: b.edge_low, edge_high: b.edge_high, center: b.center, value: b.value_for_mode(effective_mode) })
            .collect();
        out_series.push(CompiledHistSeries { data_set_index: dsi, label, color, border_color, fill_pattern, bins, gaussian: s.gaussian_overlay });
    }

    Some(CompiledHistogramData { edges: dist.edges, centers: dist.centers, bin_width: dist.bin_width, effective_mode, series: out_series })
}

fn resolve_histogram_data(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<CompiledHistogramData> {
    let primary_id = &graph.spec.primary_source_sheet_id;
    if let Some(res) = doc.result_sheet(primary_id) {
        match &res.status {
            ResultStatus::Dirty => {
                warnings.push(ChartWarning::new(
                    "pending_source_result",
                    format!("source result sheet '{primary_id}' is pending recalculation; derived data omitted"),
                ));
                return None;
            }
            ResultStatus::Failed { message, .. } => {
                warnings.push(ChartWarning::new(
                    "failed_source_result",
                    format!("source result sheet '{primary_id}' failed: {message}; derived data omitted"),
                ));
                return None;
            }
            ResultStatus::UpToDate | ResultStatus::FrozenStale | ResultStatus::Imported | ResultStatus::ImportedStale => {}
        }
        if !res.is_computed_readable() {
            warnings
                .push(ChartWarning::new("stale_source_result", format!("source result sheet '{primary_id}' is not up to date; histogram omitted")));
            return None;
        }
        if let AnalysisKind::FrequencyDistribution(fd) = &res.analysis.kind
            && let Some(compiled) = extract_from_frequency_result(graph, res, fd)
        {
            return Some(compiled);
        }
        if let Some(ds) = res.analyzable_data.as_ref() {
            return extract_from_raw_data_sheet(graph, ds, warnings);
        }
        warnings.push(ChartWarning::new("missing_histogram_data", format!("result sheet '{primary_id}' has no frequency distribution data")));
        return None;
    }

    if let Some(ds) = doc.data_sheet(primary_id) {
        return extract_from_raw_data_sheet(graph, ds, warnings);
    }

    warnings.push(ChartWarning::new("missing_source_sheet", format!("primary data sheet '{primary_id}' not found")));
    None
}

fn build_aligned_x_ticks(graph: &GraphSheet, data: &CompiledHistogramData) -> Option<Vec<(f64, String)>> {
    if graph.spec.x_axis.segments.len() > 1 || graph.spec.x_axis.segments.first().and_then(|s| s.major_tick_interval).is_some() {
        return None;
    }
    let coords: &[f64] = match graph.spec.histogram.bin_alignment {
        HistogramBinAlignment::BinCenters => &data.centers,
        HistogramBinAlignment::BinEdges => &data.edges,
    };
    if coords.is_empty() {
        return None;
    }
    let max_labels = match graph.spec.histogram.bin_alignment {
        HistogramBinAlignment::BinCenters => 10_usize,
        HistogramBinAlignment::BinEdges => 11_usize,
    };
    let stride = coords.len().div_ceil(max_labels).max(1);
    let mut ticks = Vec::new();
    for (i, &val) in coords.iter().enumerate() {
        if i % stride == 0 || i + 1 == coords.len() {
            // Avoid crowding the penultimate tick when the final tick is forced.
            if i + 1 == coords.len() && stride > 1 && i % stride != 0 && coords.len().saturating_sub(1) - (i - (i % stride)) < stride / 2 {
                ticks.pop();
            }
            ticks.push((val, format_point_value(val)));
        }
    }
    Some(ticks)
}

fn build_histogram_legend_items(graph: &GraphSheet, data: &CompiledHistogramData) -> Vec<crate::scales::LegendEntry> {
    let style = graph.spec.histogram.display_style;
    let alpha_u8 = effective_bar_alpha_u8(graph.spec.histogram.bar_alpha, data.series.len(), graph.spec.histogram.multi_series_mode);
    let mut items = Vec::new();
    for s in &data.series {
        match style {
            HistogramDisplayStyle::Bars => {
                items.push(crate::scales::LegendEntry {
                    label: s.label.clone(),
                    swatch_color: s.color.with_alpha(alpha_u8),
                    stroke_color: Some(s.border_color),
                    marker_shape: None,
                    marker_fill_mode: curvebook_palette::MarkerFillMode::Filled,
                    dash_style: None,
                    is_box_swatch: true,
                    fill_pattern: s.fill_pattern,
                    band_color: None,
                    band_border_dash: None,
                });
            }
            HistogramDisplayStyle::XyCurve | HistogramDisplayStyle::StepOutline => {
                let col = s.color.with_alpha(255);
                items.push(crate::scales::LegendEntry {
                    label: s.label.clone(),
                    swatch_color: col,
                    stroke_color: Some(col),
                    marker_shape: None,
                    marker_fill_mode: curvebook_palette::MarkerFillMode::Filled,
                    dash_style: Some(LineDashStyle::Solid),
                    is_box_swatch: false,
                    fill_pattern: FillPattern::Solid,
                    band_color: None,
                    band_border_dash: None,
                });
            }
        }
        if s.gaussian.is_some() {
            let col = s.color.with_alpha(255);
            items.push(crate::scales::LegendEntry {
                label: format!("{} (Gaussian)", s.label),
                swatch_color: col,
                stroke_color: Some(col),
                marker_shape: None,
                marker_fill_mode: curvebook_palette::MarkerFillMode::Filled,
                dash_style: Some(gaussian_overlay_dash(style)),
                is_box_swatch: false,
                fill_pattern: FillPattern::Solid,
                band_color: None,
                band_border_dash: None,
            });
        }
    }
    items
}

fn effective_bar_alpha_u8(bar_alpha: f32, series_count: usize, mode: HistogramMultiSeriesMode) -> u8 {
    let clamped = bar_alpha.clamp_or_lo(0.05, 1.0);
    let eff = if series_count >= 2 && matches!(mode, HistogramMultiSeriesMode::Overlay) { clamped.min(0.55) } else { clamped };
    (eff * 255.0).round().clamp_or_lo(12.0, 255.0) as u8
}

fn emit_split_polyline(scene: &mut ChartScene, points: &[(f64, f64)], x_axis: &SegmentedAxis, y_axis: &SegmentedAxis, stroke: StrokePaint) {
    let mut diag = crate::scales::ScaleDiagnostics::default();
    for seg_path in crate::scales::split_polyline_across_segments(points, &x_axis.resolved, &y_axis.resolved, &mut diag) {
        scene.primitives.push(ScenePrimitive::Path { path: seg_path.path, fill: None, stroke: Some(stroke), clip: Some(seg_path.clip_rect) });
    }
}

/// Compile a [`curvebook_doc::GraphKind::Histogram`] sheet into vector primitives inside `scene`.
pub fn compile_histogram_graph(graph: &GraphSheet, doc: &ProjectDocument, scene: &mut ChartScene) -> Result<(), ChartError> {
    compile_histogram_graph_with_typography(graph, doc, scene, curvebook_text::ExportTypography::bundled_only())
}

#[doc(hidden)]
pub fn compile_histogram_graph_with_typography(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let hist_opt = resolve_histogram_data(graph, doc, &mut scene.warnings);
    let legend_items = hist_opt.as_ref().map(|d| build_histogram_legend_items(graph, d)).unwrap_or_default();
    let show_legend = graph.spec.legend.visible
        && (legend_items.len() > 1 || (legend_items.len() == 1 && hist_opt.as_ref().is_some_and(|d| d.series.iter().any(|s| s.gaussian.is_some()))));
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let info_id = primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
    let legend_reserve = if show_legend {
        crate::scales::auto_legend_reserve(
            &graph.spec.legend,
            legend_items.iter().map(|it| it.label.as_str()),
            doc,
            info_id,
            crate::scales::LegendReserveCanvas { canvas_w_pt: scene.width_pt, canvas_h_pt: scene.height_pt, has_y2: false, style: Some(style) },
            typography,
        )
    } else {
        None
    };

    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let Some(data) = hist_opt else {
        configure_plot_rect_for_y_ticks(graph, Some(doc), scene, &YTickMarginLayout { legend_reserve, ..Default::default() }, typography);
        let r = scene.plot_rect_pt;
        let x_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
            &graph.spec.x_axis,
            crate::scales::AxisOrientation::Horizontal,
            r.x,
            r.right(),
            (0.0, 1.0),
            legacy_v1,
        );
        let y_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
            &graph.spec.y_axis,
            crate::scales::AxisOrientation::Vertical,
            r.bottom(),
            r.y,
            (0.0, 1.0),
            legacy_v1,
        );
        render_cartesian_chrome_full(scene, graph, doc, &ChromeAxes { x: &x_axis, y: &y_axis, y2: None, cat_x: None, cat_y: None }, typography);
        render_legend_and_annotations(scene, graph, doc, &[], typography)?;
        return Ok(());
    };

    let mut y_samples = vec![0.0_f64];
    for s in &data.series {
        for b in &s.bins {
            if b.value.is_finite() {
                y_samples.push(b.value);
            }
        }
        if let Some(pts) = &s.gaussian {
            for &(_, y) in pts {
                if y.is_finite() {
                    y_samples.push(y);
                }
            }
        }
    }
    let (y_prev_bot, y_prev_top) = estimate_y_preview_span(graph, scene, 0.0);
    let y_preview_axis = SegmentedAxis::build_with_legacy_v1_mode(
        &graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        (y_prev_bot, y_prev_top),
        &y_samples,
        true,
        0.08,
        legacy_v1,
    );
    let y_preview_ticks = preview_y_ticks_for_axis(graph, doc, &y_preview_axis, typography);
    configure_plot_rect_for_y_ticks(
        graph,
        Some(doc),
        scene,
        &YTickMarginLayout { legend_reserve, y_ticks: &y_preview_ticks, ..Default::default() },
        typography,
    );
    let (e_first, e_last) = match (data.edges.first().copied(), data.edges.last().copied()) {
        (Some(lo), Some(hi)) if hi > lo => (lo, hi),
        _ => (0.0, 1.0),
    };
    let span = e_last - e_first;
    let safe_bw = if data.bin_width.is_finite() && data.bin_width > 0.0 { data.bin_width } else { span * 0.02 };
    let x_pad = 0.15 * safe_bw.clamp_or_lo(span * 0.02, span.max(1e-12) * 2.0);
    if graph.spec.aspect_mode != curvebook_doc::AspectMode::Auto {
        let r0 = scene.plot_rect_pt;
        let x_pre = SegmentedAxis::build_exact_with_legacy_v1_mode(
            &graph.spec.x_axis,
            crate::scales::AxisOrientation::Horizontal,
            r0.x,
            r0.right(),
            (e_first - x_pad, e_last + x_pad),
            legacy_v1,
        );
        let x_span = crate::cartesian::axis_aspect_span(&x_pre);
        let y_span = crate::cartesian::axis_aspect_span(&y_preview_axis);
        scene.plot_rect_pt = crate::cartesian::apply_aspect_mode_to_plot_rect(r0, graph.spec.aspect_mode, x_span, y_span);
    }
    let r = scene.plot_rect_pt;
    let x_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &graph.spec.x_axis,
        crate::scales::AxisOrientation::Horizontal,
        r.x,
        r.right(),
        (e_first - x_pad, e_last + x_pad),
        legacy_v1,
    );
    let y_axis = SegmentedAxis::build_with_legacy_v1_mode(
        &graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        (r.bottom(), r.y),
        &y_samples,
        true,
        0.08,
        legacy_v1,
    );
    let (_, y_zero_pt, _) = y_axis.map_clamped_to_nearest(0.0);

    let effective_graph = if is_auto_frequency_y_title(&graph.spec.y_axis.title) && graph.spec.y_axis.title.trim() != data.effective_mode.label() {
        let mut cloned = graph.clone();
        cloned.spec.y_axis.title = data.effective_mode.label().to_owned();
        std::borrow::Cow::Owned(cloned)
    } else {
        std::borrow::Cow::Borrowed(graph)
    };
    let x_ticks = build_aligned_x_ticks(graph, &data);
    render_cartesian_chrome_full(
        scene,
        effective_graph.as_ref(),
        doc,
        &ChromeAxes { x: &x_axis, y: &y_axis, y2: None, cat_x: x_ticks.as_deref(), cat_y: None },
        typography,
    );

    let style = crate::resolve_figure_style(doc, &graph.spec);
    let series_count = data.series.len();
    let alpha_u8 = effective_bar_alpha_u8(graph.spec.histogram.bar_alpha, series_count, graph.spec.histogram.multi_series_mode);
    let source_id: SheetId = graph.spec.primary_source_sheet_id.clone();

    let (hidden_x_bins, clipped_y_bins) = count_hidden_bins(&data, &x_axis, &y_axis, graph.spec.histogram.display_style);
    match graph.spec.histogram.display_style {
        HistogramDisplayStyle::Bars => {
            let bar_style =
                HistogramBarStyle { alpha_u8, data_line_pt: style.data_line_pt, multi_series_mode: graph.spec.histogram.multi_series_mode };
            render_histogram_bars(scene, &data, (&x_axis, &y_axis), r, bar_style, &source_id);
        }
        HistogramDisplayStyle::XyCurve => {
            render_histogram_xy_curve(scene, &data, (&x_axis, &y_axis), r, style.fit_curve_pt, &source_id);
        }
        HistogramDisplayStyle::StepOutline => {
            for s in &data.series {
                let mut raw_poly: Vec<(f64, f64)> = Vec::with_capacity(s.bins.len() * 2 + 2);
                if let Some(first) = s.bins.first() {
                    raw_poly.push((first.edge_low, 0.0));
                }
                for (b_idx, bin) in s.bins.iter().enumerate() {
                    raw_poly.push((bin.edge_low, bin.value));
                    raw_poly.push((bin.edge_high, bin.value));
                    if let (Some((_, cx)), Some((_, cy))) = (x_axis.map_value(bin.center), y_axis.map_value(bin.value)) {
                        scene.plotted_points.push(PlottedPointMeta {
                            source_cell: SourceCellId { sheet_id: source_id.clone(), row: b_idx, col: s.data_set_index, subcol: 0 },
                            center_pt: PointPt::new(cx, cy),
                            radius_pt: 4.0,
                            series_label: s.label.clone(),
                            value_summary: format!("bin {} = {}", format_point_value(bin.center), format_point_value(bin.value)),
                        });
                    }
                }
                if let Some(last) = s.bins.last() {
                    raw_poly.push((last.edge_high, 0.0));
                }
                let stroke = StrokePaint::solid(s.color.with_alpha(255), style.step_outline_pt);
                emit_split_polyline(scene, &raw_poly, &x_axis, &y_axis, stroke);
            }
        }
    }

    // Optional Gaussian density / CDF overlay curves drawn on top of bars/curves.
    let mut clipped_gaussian_pts = 0_usize;
    for s in &data.series {
        if let Some(pts) = &s.gaussian {
            let finite_pts: Vec<(f64, f64)> = pts.iter().copied().filter(|&(x, y)| x.is_finite() && y.is_finite()).collect();
            clipped_gaussian_pts += finite_pts.iter().filter(|&&(x, y)| x_axis.map_value(x).is_some() && y_axis.map_value(y).is_none()).count();
            let dash = gaussian_overlay_dash(graph.spec.histogram.display_style);
            let stroke = stroke_with_dash(s.color.with_alpha(255), 1.7, dash);
            emit_split_polyline(scene, &finite_pts, &x_axis, &y_axis, stroke);
        }
    }
    if hidden_x_bins > 0 {
        scene.warnings.push(ChartWarning::new(
            "histogram_values_outside_axis",
            format!("{hidden_x_bins} histogram bin(s) with data lie outside the X-axis limits and are not shown"),
        ));
    }
    if clipped_y_bins > 0 {
        scene.warnings.push(ChartWarning::new(
            "histogram_values_outside_axis",
            format!("{clipped_y_bins} histogram bin value(s) lie outside the Y-axis limits and were clipped"),
        ));
    } else if clipped_gaussian_pts > 0 {
        scene.warnings.push(ChartWarning::new(
            "histogram_values_outside_axis",
            format!("{clipped_gaussian_pts} Gaussian overlay point(s) lie outside the Y-axis limits and were clipped"),
        ));
    }

    let plotted_cols: Vec<usize> = data.series.iter().map(|s| s.data_set_index).collect();
    draw_histogram_excluded_marks(scene, graph, doc, &x_axis, y_zero_pt, style.marker_diameter_pt, &plotted_cols);

    let final_legend = if show_legend { legend_items.as_slice() } else { &[] };
    render_legend_and_annotations(scene, graph, doc, final_legend, typography)?;
    Ok(())
}

/// Count the bins whose data the axis limits keep out of the figure: `(outside X, cut off along Y)`.
fn count_hidden_bins(data: &CompiledHistogramData, x_axis: &SegmentedAxis, y_axis: &SegmentedAxis, style: HistogramDisplayStyle) -> (usize, usize) {
    let is_curve = matches!(style, HistogramDisplayStyle::XyCurve);
    let is_cumulative = data.effective_mode.is_cumulative();
    let (mut outside_x, mut outside_y) = (0_usize, 0_usize);
    for s in &data.series {
        let mut prev_value = 0.0;
        for bin in &s.bins {
            // A cumulative bin adds data only where the count rises.
            let has_data = bin.value != if is_cumulative { prev_value } else { 0.0 };
            prev_value = bin.value;
            let shown_x = if is_curve {
                x_axis.map_value(if is_cumulative { bin.edge_high } else { bin.center }).is_some()
            } else {
                let (lo, hi) = (bin.edge_low.min(bin.edge_high), bin.edge_low.max(bin.edge_high));
                x_axis.segments.iter().any(|seg| hi > seg.domain_min.min(seg.domain_max) && lo < seg.domain_min.max(seg.domain_max))
            };
            if !shown_x {
                outside_x += usize::from(has_data);
            } else if y_axis.map_value(bin.value).is_none() && (is_curve || bin.value != 0.0) {
                outside_y += 1;
            }
        }
    }
    (outside_x, outside_y)
}

fn histogram_cell_clip(seg_x: &crate::scales::ResolvedSegment, seg_y: &crate::scales::ResolvedSegment, plot_rect: RectPt) -> Option<RectPt> {
    let x0 = seg_x.span_start_pt.min(seg_x.span_end_pt).max(plot_rect.x);
    let x1 = seg_x.span_start_pt.max(seg_x.span_end_pt).min(plot_rect.right());
    let y0 = seg_y.span_start_pt.min(seg_y.span_end_pt).max(plot_rect.y);
    let y1 = seg_y.span_start_pt.max(seg_y.span_end_pt).min(plot_rect.bottom());
    (x1 > x0 && y1 > y0).then(|| RectPt::new(x0, y0, x1 - x0, y1 - y0))
}

struct HistogramBarStyle {
    alpha_u8: u8,
    data_line_pt: f64,
    multi_series_mode: HistogramMultiSeriesMode,
}

fn render_histogram_bars(
    scene: &mut ChartScene,
    data: &CompiledHistogramData,
    axes: (&SegmentedAxis, &SegmentedAxis),
    r: RectPt,
    bar_style: HistogramBarStyle,
    source_id: &SheetId,
) {
    let (x_axis, y_axis) = axes;
    let series_count = data.series.len();
    let dodged = series_count >= 2 && matches!(bar_style.multi_series_mode, HistogramMultiSeriesMode::SideBySide);
    for (s_pos, s) in data.series.iter().enumerate() {
        let fill_color = s.color.with_alpha(bar_style.alpha_u8);
        let stroke = StrokePaint::solid(s.border_color, bar_style.data_line_pt);
        for (b_idx, bin) in s.bins.iter().enumerate() {
            let (bin_x_lo, bin_x_hi) = (bin.edge_low.min(bin.edge_high), bin.edge_low.max(bin.edge_high));
            let (bin_y_lo, bin_y_hi) = (0.0_f64.min(bin.value), 0.0_f64.max(bin.value));
            let mut meta_pt: Option<PointPt> = None;
            for seg_x in &x_axis.segments {
                let (sx_lo, sx_hi) = (seg_x.domain_min.min(seg_x.domain_max), seg_x.domain_min.max(seg_x.domain_max));
                if bin_x_hi <= sx_lo || bin_x_lo >= sx_hi {
                    continue;
                }
                let (x0_raw, _) = seg_x.map_clamped(bin_x_lo);
                let (x1_raw, _) = seg_x.map_clamped(bin_x_hi);
                let (mut bx0, mut bx1) = if x0_raw <= x1_raw { (x0_raw, x1_raw) } else { (x1_raw, x0_raw) };
                if (bx1 - bx0) <= 1e-6 {
                    continue;
                }
                if dodged {
                    (bx0, bx1) = crate::scales::position::dodge_span_interval(bx0, bx1, s_pos, series_count, 0.04);
                }
                for seg_y in &y_axis.segments {
                    let (sy_lo, sy_hi) = (seg_y.domain_min.min(seg_y.domain_max), seg_y.domain_min.max(seg_y.domain_max));
                    let (y_val_pt, _) = seg_y.map_clamped(bin.value);
                    if bin_y_hi > sy_lo && bin_y_lo < sy_hi {
                        let (y_seg_zero_pt, _) = seg_y.map_clamped(0.0);
                        let (top, height, width) = (y_val_pt.min(y_seg_zero_pt), (y_seg_zero_pt - y_val_pt).abs(), bx1 - bx0);
                        if width > 0.05
                            && height > 0.05
                            && let Some(seg_clip) = histogram_cell_clip(seg_x, seg_y, r)
                        {
                            crate::hatching::emit_patterned_rect(
                                &mut scene.primitives,
                                RectPt::new(bx0, top, width, height),
                                fill_color,
                                s.fill_pattern,
                                Some(stroke),
                                Some(seg_clip),
                                crate::hatching::HatchMetrics::PLOT,
                            );
                        }
                    }
                    if meta_pt.is_none() || (bin.value >= sy_lo && bin.value <= sy_hi) {
                        meta_pt = Some(PointPt::new(0.5 * (bx0 + bx1), y_val_pt));
                    }
                }
            }
            if let Some(center_pt) = meta_pt {
                scene.plotted_points.push(PlottedPointMeta {
                    source_cell: SourceCellId { sheet_id: source_id.clone(), row: b_idx, col: s.data_set_index, subcol: 0 },
                    center_pt,
                    radius_pt: 4.0,
                    series_label: s.label.clone(),
                    value_summary: format!("bin {} = {}", format_point_value(bin.center), format_point_value(bin.value)),
                });
            }
        }
    }
}

fn render_histogram_xy_curve(
    scene: &mut ChartScene,
    data: &CompiledHistogramData,
    axes: (&SegmentedAxis, &SegmentedAxis),
    r: RectPt,
    fit_curve_pt: f64,
    source_id: &SheetId,
) {
    let (x_axis, y_axis) = axes;
    let is_cumulative = data.effective_mode.is_cumulative();
    for s in &data.series {
        let curve_color = s.color.with_alpha(255);
        let marker = MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 2.6,
            fill_color: curve_color,
            stroke_color: curve_color,
            stroke_width_pt: 0.6,
        };
        let mut raw_pts: Vec<(f64, f64)> = Vec::with_capacity(s.bins.len() + usize::from(is_cumulative));
        // Cumulative curves hold each cumulative count at the bin's upper edge, starting at 0 on
        // the first lower edge (`CB-1716`).
        if is_cumulative && let Some(first) = s.bins.first() {
            raw_pts.push((first.edge_low, 0.0));
        }
        let mut visible_markers: Vec<(RectPt, PointPt)> = Vec::with_capacity(s.bins.len());
        for (b_idx, bin) in s.bins.iter().enumerate() {
            let x_val = if is_cumulative { bin.edge_high } else { bin.center };
            raw_pts.push((x_val, bin.value));
            let Some((x_seg_idx, cx)) = x_axis.map_value(x_val) else {
                continue;
            };
            let Some((y_seg_idx, cy)) = y_axis.map_value(bin.value) else {
                continue;
            };
            let pt = PointPt::new(cx, cy);
            let clip =
                x_axis.segments.get(x_seg_idx).zip(y_axis.segments.get(y_seg_idx)).and_then(|(sx, sy)| histogram_cell_clip(sx, sy, r)).unwrap_or(r);
            visible_markers.push((clip, pt));
            scene.plotted_points.push(PlottedPointMeta {
                source_cell: SourceCellId { sheet_id: source_id.clone(), row: b_idx, col: s.data_set_index, subcol: 0 },
                center_pt: pt,
                radius_pt: 4.0,
                series_label: s.label.clone(),
                value_summary: format!("bin {} = {}", format_point_value(x_val), format_point_value(bin.value)),
            });
        }
        let stroke = StrokePaint::solid(curve_color, fit_curve_pt);
        emit_split_polyline(scene, &raw_pts, x_axis, y_axis, stroke);
        for (clip_rect, pt) in visible_markers {
            emit_marker(&mut scene.primitives, pt, &marker, Some(clip_rect));
        }
    }
}

fn draw_histogram_excluded_marks(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    x_axis: &SegmentedAxis,
    y_zero_pt: f64,
    marker_diameter_pt: f64,
    plotted_cols: &[usize],
) {
    if !crate::should_draw_excluded_points(&graph.spec) {
        return;
    }
    let clip = scene.plot_rect_pt;
    let excl_marker = crate::excluded_point_marker_style(marker_diameter_pt);
    for v in collect_histogram_excluded_values(graph, doc, plotted_cols) {
        if let Some((_, px)) = x_axis.map_value(v) {
            emit_marker(&mut scene.primitives, PointPt::new(px, y_zero_pt), &excl_marker, Some(clip));
        }
    }
}

fn collect_histogram_excluded_values(graph: &GraphSheet, doc: &ProjectDocument, plotted_cols: &[usize]) -> Vec<f64> {
    let source_ds = doc.data_sheet(&graph.spec.primary_source_sheet_id).or_else(|| {
        doc.result_sheet(&graph.spec.primary_source_sheet_id)
            .and_then(|res| res.analysis.source_sheet_id.as_ref())
            .and_then(|sid| doc.data_sheet(sid))
    });
    let Some(ds) = source_ds else {
        return Vec::new();
    };
    let include_col = |col_idx: usize| plotted_cols.is_empty() || plotted_cols.contains(&col_idx);
    let mut out = Vec::new();
    match &ds.archetype {
        curvebook_doc::TableArchetype::Column(t) => {
            for (c_idx, col) in t.data_sets.iter().enumerate() {
                if !include_col(c_idx) {
                    continue;
                }
                for subcells in &col.cells {
                    for cell in subcells {
                        if let Some(v) = cell.excluded_number_value() {
                            out.push(v);
                        }
                    }
                }
            }
        }
        curvebook_doc::TableArchetype::Grouped(t) => {
            for (c_idx, col) in t.data_sets.iter().enumerate() {
                if !include_col(c_idx) {
                    continue;
                }
                for subcells in &col.cells {
                    for cell in subcells {
                        if let Some(v) = cell.excluded_number_value() {
                            out.push(v);
                        }
                    }
                }
            }
        }
        curvebook_doc::TableArchetype::Xy(t) => {
            for (c_idx, col) in t.data_sets.iter().enumerate() {
                if !include_col(c_idx) {
                    continue;
                }
                for subcells in &col.cells {
                    for cell in subcells {
                        if let Some(v) = cell.excluded_number_value() {
                            out.push(v);
                        }
                    }
                }
            }
        }
        curvebook_doc::TableArchetype::MultipleVariables(t) => {
            for (c_idx, var) in t.variables.iter().enumerate() {
                if !include_col(c_idx) {
                    continue;
                }
                for cell in &var.cells {
                    if let Some(v) = cell.excluded_number_value() {
                        out.push(v);
                    }
                }
            }
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, FrequencyDistributionSpec, GraphKind, GraphSheet,
        GraphicalDataObject, ReplicateLineMode, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, TableArchetype,
    };
    use curvebook_palette::PaletteId;

    use super::{extract_from_frequency_result, extract_from_raw_data_sheet};

    #[test]
    fn f46_histogram_fallback_colors_respect_palette_slot() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).expect("col");
        assert_eq!(col.data_sets.len(), 2);
        for (c, ds) in col.data_sets.iter_mut().enumerate() {
            ds.title = format!("G{c}");
            assert_eq!(ds.cells.len(), 5);
            for (r, row) in ds.cells.iter_mut().enumerate() {
                row[0] = Cell::number((r + c + 1) as f64);
            }
        }
        let ds = DataSheet::new(SheetId::new("h-ds"), "HistDs", TableArchetype::Column(col)).expect("ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-h"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Histogram;
        gs.spec.set_palette(PaletteId::OkabeIto);
        gs.spec.series.try_remove(0); // Only data_set_index = 1 remains.
        gs.spec.series[0].palette_slot = Some(4);
        gs.spec.series[0].gdo =
            GraphicalDataObject::ScatterAndLine { marker: None, line: None, replicate_lines: ReplicateLineMode::default(), area_fill: None };

        let mut warnings = Vec::new();
        let raw = extract_from_raw_data_sheet(&gs, &ds, &mut warnings).expect("raw hist");
        assert_eq!(raw.series.len(), 1);
        assert_eq!(raw.series[0].color, gs.spec.palette.color_at(4), "raw histogram must use palette_slot 4");

        let fd_spec = FrequencyDistributionSpec::default();
        let mut spec = AnalysisSpec::new("res-h", "h-ds", AnalysisKind::FrequencyDistribution(fd_spec.clone())).expect("spec");
        spec.selected_data_sets = vec![1];
        let mut rs = ResultSheet::new(spec).expect("rs");
        rs.status = ResultStatus::UpToDate;
        let num = |v: f64| ResultCell::Number { value: v, prefix: None, units: None };
        rs.tabs.push(ResultTab {
            id: "freq-detail".into(),
            title: "Detail".into(),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![
                "Bin Low".into(),
                "Bin High".into(),
                "Bin Center".into(),
                "Count".into(),
                "Rel".into(),
                "Pct".into(),
                "Dens".into(),
                "CumC".into(),
                "CumF".into(),
                "CumP".into(),
            ],
            row_labels: vec!["Bin 1".into()],
            rows: vec![vec![num(0.0), num(2.0), num(1.0), num(5.0), num(1.0), num(100.0), num(0.5), num(5.0), num(1.0), num(100.0)]],
            footnotes: Vec::new(),
        });
        let from_res = extract_from_frequency_result(&gs, &rs, &fd_spec).expect("res hist");
        assert_eq!(from_res.series.len(), 1);
        assert_eq!(from_res.series[0].color, gs.spec.palette.color_at(4), "result histogram must use palette_slot 4");
    }
}
