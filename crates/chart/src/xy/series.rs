//! XY scatter, bar, area, replicate trajectory, spline interpolation, and error-bar series compilation.

use curvebook_doc::{
    AxisSpec, DataSheet, ErrorBarMetric, ErrorBarSpec, FramePreset, GraphSheet, GraphSpec, GraphicalDataObject, GroupedArrangement,
    LineConnectionKind, ProjectDocument, ReplicateLineMode, SeriesSpec, SheetId, SubcolumnMode, SummaryMeasure, TableArchetype, XColumnMode, XyTable,
};
use curvebook_math::AxisScale;
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};

use super::distribution::{DistributionOverlayMeta, render_distribution_overlay, resolve_direct_distribution_meta};
use super::fit_overlay::{FittedOverlayData, OverlayDrawTarget, render_fitted_curve_overlay, resolve_fitted_overlay};
use super::{
    AxisErrorTarget, ChromeAxes, SegmentedAxis, YTickMarginLayout, configure_plot_rect_for_y_ticks, emit_directional_error_bar,
    estimate_y_preview_span, format_point_value, is_log_like, preview_y_ticks_for_axis, primary_info_sheet_id, render_cartesian_chrome_full,
    render_legend_and_annotations_with_offset, resolve_data_sheet, stroke_with_dash, summarize_subcells,
};
use crate::markers::{MarkerSizingMode, emit_marker, emit_marker_with_mode};
use crate::scales::{
    ResolvedSegment, clip_edge_for_area_top, clip_edge_to_segment_cell, clip_point_segment_for_area_top, clip_point_segment_to_rect, scale_transform,
    segment_cell_rect,
};
use crate::scene::{
    ChartError, ChartScene, ChartWarning, FillPaint, Path2D, PathCmd, PlottedPointMeta, PointPt, RectPt, ScenePrimitive, SourceCellId, StrokePaint,
};

// ============================================================================
// XY Scene Builder (`compile_xy_graph`)
// ============================================================================

#[derive(Debug, Clone)]
struct XyDatum {
    row: usize,
    x_center: f64,
    x_lo: f64,
    x_hi: f64,
    y_center: f64,
    y_lo: f64,
    y_hi: f64,
}

#[derive(Debug, Clone)]
struct ExtractedXySeries {
    series_index: usize,
    sheet_id: SheetId,
    col_index: usize,
    active_x_rows: Vec<(usize, f64)>,
    points: Vec<XyDatum>,
    replicates: Vec<(f64, f64, usize, usize)>,
    excluded_points: Vec<(f64, f64)>,
    has_x_err: bool,
    has_y_err: bool,
    label: String,
    default_color: Rgba8,
    fitted_overlay: Option<FittedOverlayData>,
    direct_distribution: Option<(DistributionOverlayMeta, Vec<curvebook_doc::CurveSamplePoint>)>,
    rout_outliers: Vec<RoutOutlier>,
}

#[derive(Debug, Clone)]
struct RoutOutlier {
    source: SourceCellId,
    x: f64,
    y: f64,
}

/// Compile an XY graph sheet into vector primitives inside `scene`.
pub fn compile_xy_graph(graph: &GraphSheet, doc: &ProjectDocument, scene: &mut ChartScene) -> Result<(), ChartError> {
    compile_xy_graph_with_options(graph, doc, &crate::CompileOptions::default(), scene)
}

fn push_unresolved_source_warning(doc: &ProjectDocument, sheet_id: &SheetId, is_primary: bool, warnings: &mut Vec<ChartWarning>) {
    if let Some(res) = doc.result_sheet(sheet_id) {
        match &res.status {
            curvebook_doc::ResultStatus::Dirty => {
                warnings.push(ChartWarning::new(
                    "pending_source_result",
                    format!("source result sheet '{sheet_id}' is pending recalculation; derived data omitted"),
                ));
                return;
            }
            curvebook_doc::ResultStatus::Failed { message, .. } => {
                warnings.push(ChartWarning::new(
                    "failed_source_result",
                    format!("source result sheet '{sheet_id}' failed: {message}; derived data omitted"),
                ));
                return;
            }
            curvebook_doc::ResultStatus::UpToDate | curvebook_doc::ResultStatus::Imported | curvebook_doc::ResultStatus::ImportedStale => {}
        }
    }
    let prefix = if is_primary { "primary data sheet" } else { "series source sheet" };
    warnings.push(ChartWarning::new("missing_source_sheet", format!("{prefix} '{sheet_id}' not found")));
}

/// Compile an XY graph sheet into vector primitives inside `scene` with explicit [`crate::CompileOptions`].
pub fn compile_xy_graph_with_options(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    options: &crate::CompileOptions,
    scene: &mut ChartScene,
) -> Result<(), ChartError> {
    compile_xy_graph_with_options_and_typography(graph, doc, options, scene, curvebook_text::ExportTypography::bundled_only())
}

pub(crate) fn compile_xy_graph_with_options_and_typography(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    options: &crate::CompileOptions,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    if resolve_data_sheet(doc, &graph.spec.primary_source_sheet_id).is_none() {
        push_unresolved_source_warning(doc, &graph.spec.primary_source_sheet_id, true, &mut scene.warnings);
    }

    let has_y2_series = graph.spec.series.iter().any(|s| s.bind_to_right_y2);
    let has_y2 = graph.spec.y2_axis.is_some() || has_y2_series || matches!(graph.spec.frame_preset, FramePreset::DualYSecondaryRight);
    let extracted = extract_all_xy_series(graph, doc, &mut scene.warnings);
    let info_id = primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
    let all_legend_labels = collect_xy_legend_labels(&graph.spec, &extracted);
    let legend_reserve = crate::scales::auto_legend_reserve(
        &graph.spec.legend,
        all_legend_labels.iter().map(String::as_str),
        doc,
        info_id,
        crate::scales::LegendReserveCanvas { canvas_w_pt: scene.width_pt, canvas_h_pt: scene.height_pt, has_y2 },
        typography,
    );
    let fit_summary_w =
        crate::fit_summary::reserved_adjacent_fit_summary_width_pt(graph, doc, scene.width_pt, has_y2, &options.fit_summary, typography);
    let (x_vals, y_vals, y2_vals) = collect_xy_domain_values(&graph.spec, &extracted);
    let has_bar_y =
        graph.spec.series.iter().any(|s| !s.bind_to_right_y2 && s.show_raw_data && matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }));
    let has_bar_y2 =
        graph.spec.series.iter().any(|s| s.bind_to_right_y2 && s.show_raw_data && matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }));
    let y_headroom = crate::scales::DEFAULT_AUTORANGE_HEADROOM.default_xy_top_headroom_frac;

    let (y_prev_bot, y_prev_top) = estimate_y_preview_span(graph, scene, 0.0);
    let y_preview_axis =
        SegmentedAxis::build(&graph.spec.y_axis, crate::scales::AxisOrientation::Vertical, y_prev_bot, y_prev_top, &y_vals, has_bar_y, y_headroom);
    let y_preview_ticks = preview_y_ticks_for_axis(graph, doc, &y_preview_axis, typography);
    configure_plot_rect_for_y_ticks(
        graph,
        Some(doc),
        scene,
        &YTickMarginLayout { has_y2, legend_reserve, fit_summary_w_pt: fit_summary_w, y_ticks: &y_preview_ticks, ..Default::default() },
        typography,
    );

    let r = scene.plot_rect_pt;
    let x_axis = SegmentedAxis::build(&graph.spec.x_axis, crate::scales::AxisOrientation::Horizontal, r.x, r.right(), &x_vals, false, 0.0);
    let y_axis = SegmentedAxis::build(&graph.spec.y_axis, crate::scales::AxisOrientation::Vertical, r.bottom(), r.y, &y_vals, has_bar_y, y_headroom);
    let y2_axis = if has_y2 {
        let y2_spec = graph.spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Y2"));
        let source = if y2_vals.is_empty() { &y_vals } else { &y2_vals };
        Some(SegmentedAxis::build(&y2_spec, crate::scales::AxisOrientation::Vertical, r.bottom(), r.y, source, has_bar_y2, y_headroom))
    } else {
        None
    };

    render_cartesian_chrome_full(
        scene,
        graph,
        doc,
        &ChromeAxes { x: &x_axis, y: &y_axis, y2: y2_axis.as_ref(), cat_x: None, cat_y: None },
        typography,
    );

    let mut render_order: Vec<usize> = (0..graph.spec.series.len().min(extracted.len())).collect();
    if matches!(graph.spec.grouped_arrangement, GroupedArrangement::Superimposed) {
        render_order.sort_by(|&a, &b| match (graph.spec.series.get(a), graph.spec.series.get(b)) {
            (Some(sa), Some(sb)) => {
                let (ma, la) = series_z_size(&sa.gdo);
                let (mb, lb) = series_z_size(&sb.gdo);
                mb.total_cmp(&ma).then_with(|| lb.total_cmp(&la)).then_with(|| a.cmp(&b))
            }
            _ => a.cmp(&b),
        });
    }
    let override_idx = crate::PointOverrideIndex::new(&graph.spec);
    let mut curve_samples_pt: Vec<PointPt> = Vec::new();
    for idx in render_order {
        let (Some(series_spec), Some(data)) = (graph.spec.series.get(idx), extracted.get(idx)) else {
            continue;
        };
        let target_y = if series_spec.bind_to_right_y2 { y2_axis.as_ref().unwrap_or(&y_axis) } else { &y_axis };
        render_xy_series(scene, &graph.spec, &override_idx, series_spec, data, &x_axis, target_y);
        if options.fit_summary.enabled
            && let Some(ov) = &data.fitted_overlay
        {
            let dx_data = series_data_x_offset(series_spec);
            let (dx_pt, dy_pt) = series_pt_offset(series_spec);
            for cp in &ov.curve.points {
                if let (Some((_, px)), Some((_, py))) = (x_axis.map_value(cp.x + dx_data), target_y.map_value(cp.y)) {
                    curve_samples_pt.push(PointPt::new(px + dx_pt, py + dy_pt));
                }
            }
        }
    }

    let legend_items = build_xy_legend_items(&graph.spec, &extracted);
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let direct_placed = if !has_y2 {
        collect_xy_direct_label_candidates(&graph.spec, &extracted, legend_items.len(), &x_axis, &y_axis, y2_axis.as_ref()).is_some_and(
            |candidates| {
                crate::scales::direct_labels::try_place_and_render_direct_labels(scene, &graph.spec, doc, info_id, &style, &candidates, typography)
            },
        )
    } else {
        false
    };

    let effective_legend_items: &[crate::scales::LegendEntry] = if direct_placed { &[] } else { &legend_items };
    let legend_bounds = render_legend_and_annotations_with_offset(scene, graph, doc, effective_legend_items, 0.0, typography)?;
    if options.fit_summary.enabled {
        let entries = crate::fit_summary::extract_fit_summary_entries(graph, doc, options.fit_summary.max_metrics_per_series);
        let legend_bottom_y = legend_bounds.filter(|lb| lb.x > scene.plot_rect_pt.right()).map(RectPt::bottom);
        let y2_offset = if has_y2 { 48.0 } else { 0.0 };
        if let Some(eval) = crate::fit_summary::evaluate_fit_summary_placement_with_typography(
            scene,
            &entries,
            &curve_samples_pt,
            legend_bottom_y,
            y2_offset,
            &options.fit_summary,
            typography,
        ) {
            crate::fit_summary::render_fit_summary_card(
                scene,
                &entries,
                eval.chosen.bounds_pt,
                eval.chosen.font_size_pt,
                options.fit_summary.bordered,
            );
        }
    }
    Ok(())
}

fn xy_series_shows_in_legend(spec: &SeriesSpec, data: &ExtractedXySeries) -> bool {
    let draws_anything = spec.show_raw_data || data.fitted_overlay.is_some() || data.direct_distribution.is_some();
    let explicit_empty = spec.legend_label.as_ref().is_some_and(|s| s.trim().is_empty());
    draws_anything && !explicit_empty && !data.label.trim().is_empty()
}

fn collect_xy_direct_label_candidates(
    spec: &GraphSpec,
    extracted: &[ExtractedXySeries],
    total_legend_items: usize,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    y2_axis: Option<&SegmentedAxis>,
) -> Option<Vec<crate::scales::direct_labels::DirectLabelCandidate>> {
    let mut candidates = Vec::new();
    for (series_spec, data) in spec.series.iter().zip(extracted.iter()) {
        if !xy_series_shows_in_legend(series_spec, data) {
            continue;
        }
        let has_line = series_spec.show_raw_data && matches!(series_spec.gdo, GraphicalDataObject::ScatterAndLine { line: Some(_), .. });
        let has_curve = data.fitted_overlay.as_ref().is_some_and(|ov| ov.curve.converged) || data.direct_distribution.is_some();
        if !has_line && !has_curve {
            return None;
        }

        let target_y = if series_spec.bind_to_right_y2 { y2_axis.unwrap_or(y_axis) } else { y_axis };
        let dx_data = series_data_x_offset(series_spec);
        let (dx_pt, dy_pt) = series_pt_offset(series_spec);
        let mut best_end: Option<PointPt> = None;
        let map_end = |x_val: f64, y_val: f64, cur: &mut Option<PointPt>| {
            if let (Some((_, px)), Some((_, py))) = (x_axis.map_value(x_val + dx_data), target_y.map_value(y_val)) {
                let pt = PointPt::new(px + dx_pt, py + dy_pt);
                if pt.x.is_finite() && pt.y.is_finite() && cur.is_none_or(|c| pt.x >= c.x) {
                    *cur = Some(pt);
                }
            }
        };

        if let Some(ov) = &data.fitted_overlay
            && ov.curve.converged
        {
            for cp in &ov.curve.points {
                map_end(cp.x, cp.y, &mut best_end);
            }
        }
        if best_end.is_none()
            && let Some((_, pts)) = &data.direct_distribution
        {
            for cp in pts {
                map_end(cp.x, cp.y, &mut best_end);
            }
        }
        if best_end.is_none() && series_spec.show_raw_data {
            for pt in &data.points {
                map_end(pt.x_center, pt.y_center, &mut best_end);
            }
        }

        let end_pt = best_end?;
        let color = match &series_spec.gdo {
            GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => l.color,
            _ => crate::fit_summary::resolved_series_curve_color(series_spec, data.default_color),
        };
        candidates.push(crate::scales::direct_labels::DirectLabelCandidate {
            series_index: data.series_index,
            label: data.label.clone(),
            end_pt,
            color,
            user_offset_pt: series_spec.direct_label_offset_pt,
        });
    }
    if candidates.len() != total_legend_items {
        return None;
    }
    Some(candidates)
}

fn collect_xy_legend_labels(spec: &GraphSpec, extracted: &[ExtractedXySeries]) -> Vec<String> {
    let mut labels: Vec<String> =
        spec.series.iter().zip(extracted.iter()).filter(|(s, d)| xy_series_shows_in_legend(s, d)).map(|(_, d)| d.label.clone()).collect();
    for d in extracted {
        let auto_shades = d
            .fitted_overlay
            .as_ref()
            .and_then(|ov| ov.distribution.as_ref())
            .or_else(|| d.direct_distribution.as_ref().map(|(m, _)| m))
            .map(|m| m.auto_shades.as_slice())
            .unwrap_or(&[]);
        for sh in auto_shades {
            if !sh.label.trim().is_empty() && !labels.iter().any(|l| l == &sh.label) {
                labels.push(sh.label.clone());
            }
        }
    }
    labels
}

fn build_xy_legend_items(spec: &GraphSpec, extracted: &[ExtractedXySeries]) -> Vec<crate::scales::LegendEntry> {
    let mut legend_items = Vec::new();
    for (series_spec, data) in spec.series.iter().zip(extracted.iter()) {
        if !xy_series_shows_in_legend(series_spec, data) {
            continue;
        }
        let dist_meta =
            data.fitted_overlay.as_ref().and_then(|ov| ov.distribution.as_ref()).or_else(|| data.direct_distribution.as_ref().map(|(m, _)| m));
        let is_shade_series = dist_meta.is_some_and(|m| m.is_shade_series);
        let is_continuous_dist = dist_meta.is_some_and(|m| !m.is_discrete && !m.is_shade_series);
        let is_discrete_pmf_bar = dist_meta.is_some_and(|m| m.is_discrete && !m.cumulative && !m.is_shade_series)
            && matches!(series_spec.gdo, GraphicalDataObject::BarWithReplicates { .. });
        let curve_color = crate::fit_summary::resolved_series_curve_color(series_spec, data.default_color);
        let shade_swatch_color = if is_shade_series {
            let explicit_fill = match &series_spec.gdo {
                GraphicalDataObject::ScatterAndLine { area_fill: Some(af), .. } => Some(af.fill_color),
                _ => Some(curve_color),
            };
            Some(super::distribution::shade_accent_color(spec.palette, curve_color, explicit_fill))
        } else {
            None
        };
        let marker = if is_shade_series || (is_continuous_dist && (data.direct_distribution.is_some() || !series_spec.show_raw_data)) {
            None
        } else {
            match &series_spec.gdo {
                GraphicalDataObject::ScatterAndLine { marker, .. } => *marker,
                GraphicalDataObject::AlignedDotPlot { marker, .. } => Some(*marker),
                _ => None,
            }
        };
        let line_color = if is_shade_series || is_discrete_pmf_bar {
            None
        } else {
            match &series_spec.gdo {
                GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => Some(l.color),
                _ if data.fitted_overlay.as_ref().is_some_and(|ov| ov.curve.converged) || data.direct_distribution.is_some() => Some(curve_color),
                _ => None,
            }
        };
        let line_dash = match &series_spec.gdo {
            GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => l.dash_style,
            _ => LineDashStyle::Solid,
        };
        let swatch_fill = if let Some(sc) = shade_swatch_color {
            Some(sc.with_alpha(120))
        } else {
            match &series_spec.gdo {
                GraphicalDataObject::ScatterAndLine { area_fill: Some(af), .. } => Some(af.fill_color),
                GraphicalDataObject::BarWithReplicates { fill_color, .. } => Some(*fill_color),
                _ => None,
            }
        };
        let swatch_border = if let Some(sc) = shade_swatch_color {
            Some(sc)
        } else {
            match &series_spec.gdo {
                GraphicalDataObject::BarWithReplicates { border_color, .. } => Some(*border_color),
                _ => None,
            }
        };
        let entry = if let Some(fill) = swatch_fill {
            crate::scales::LegendEntry {
                label: data.label.clone(),
                swatch_color: fill,
                stroke_color: swatch_border.or(line_color),
                marker_shape: marker.map(|m| m.shape),
                marker_fill_mode: marker.map_or(curvebook_palette::MarkerFillMode::Filled, |m| m.fill_mode),
                dash_style: None,
                is_box_swatch: true,
            }
        } else {
            let swatch_color = marker.map_or_else(|| line_color.unwrap_or(Rgba8::BLACK), |m| m.fill_color);
            let stroke_color = line_color.or_else(|| marker.map(|m| m.stroke_color));
            crate::scales::LegendEntry {
                label: data.label.clone(),
                swatch_color,
                stroke_color,
                marker_shape: marker.map(|m| m.shape),
                marker_fill_mode: marker.map_or(curvebook_palette::MarkerFillMode::Filled, |m| m.fill_mode),
                dash_style: line_color.map(|_| line_dash),
                is_box_swatch: false,
            }
        };
        legend_items.push(entry);
        if let Some(dm) = dist_meta {
            let shade_col = super::distribution::shade_accent_color(spec.palette, curve_color, None);
            for sh in &dm.auto_shades {
                if !legend_items.iter().any(|it| it.label == sh.label) {
                    legend_items.push(crate::scales::LegendEntry {
                        label: sh.label.clone(),
                        swatch_color: shade_col.with_alpha(120),
                        stroke_color: None,
                        marker_shape: None,
                        marker_fill_mode: curvebook_palette::MarkerFillMode::Filled,
                        dash_style: None,
                        is_box_swatch: true,
                    });
                }
            }
        }
    }
    legend_items
}

fn extract_all_xy_series(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Vec<ExtractedXySeries> {
    let mut out = Vec::with_capacity(graph.spec.series.len());
    let palette = graph.spec.palette;
    for (idx, series_spec) in graph.spec.series.iter().enumerate() {
        let color = palette.color_at(idx);
        let sheet_opt = resolve_data_sheet(doc, &series_spec.source_sheet_id);
        if sheet_opt.is_none() && series_spec.source_sheet_id != graph.spec.primary_source_sheet_id {
            push_unresolved_source_warning(doc, &series_spec.source_sheet_id, false, warnings);
        }

        let mut active_x_rows = Vec::new();
        let mut points = Vec::new();
        let mut replicates = Vec::new();
        let mut excluded_points = Vec::new();
        let mut fallback_label = format!("Series {}", idx + 1);
        let has_x_err = series_spec.x_error_bars.is_some();
        let has_y_err = series_spec.y_error_bars.is_some();

        let sheet_id = sheet_opt.map_or_else(|| series_spec.source_sheet_id.clone(), |s| s.id.clone());
        if let Some(sheet) = sheet_opt
            && let TableArchetype::Xy(xy) = &sheet.archetype
        {
            if let Some(ds) = xy.data_sets.get(series_spec.data_set_index) {
                fallback_label = ds.title.clone();
                if series_spec.show_raw_data || series_spec.regression_overlay.is_none() {
                    extract_xy_table_series(xy, series_spec, &mut active_x_rows, &mut points, &mut replicates, &mut excluded_points, warnings);
                }
            } else if series_spec.show_raw_data || series_spec.regression_overlay.is_none() {
                warnings.push(ChartWarning::new(
                    "missing_data_set",
                    format!("data set index {} out of bounds in '{}'", series_spec.data_set_index, sheet.id),
                ));
            }
        }

        let (fitted_overlay, rout_outliers) = match resolve_fitted_overlay(doc, &graph.spec.series, series_spec, warnings) {
            Some((overlay, outliers)) => {
                let markers = sheet_opt.map_or_else(Vec::new, |sheet| resolve_rout_outliers(sheet, series_spec.data_set_index, outliers));
                (Some(overlay), markers)
            }
            None => (None, Vec::new()),
        };
        let base_label = series_spec.legend_label.clone().unwrap_or(fallback_label);
        let mut label_tags: Vec<&str> = Vec::new();
        if let Some(ov) = fitted_overlay.as_ref() {
            if let Some(tag) = ov.imported_label.as_deref() {
                label_tags.push(tag);
            }
            if !ov.curve.converged {
                label_tags.push("Not converged");
            }
        }
        let label = if label_tags.is_empty() { base_label } else { format!("{base_label} [{}]", label_tags.join(", ")) };
        let direct_distribution = if fitted_overlay.is_none()
            && let Some(res) = doc.result_sheet(&series_spec.source_sheet_id)
            && res.has_displayable_output()
        {
            let has_sibling_shade = graph.spec.series.iter().any(|s| s.data_set_index >= 1 && s.source_sheet_id == series_spec.source_sheet_id);
            resolve_direct_distribution_meta(res, series_spec.data_set_index, has_sibling_shade).map(|(meta, curve_pts)| {
                let pts = if curve_pts.is_empty() {
                    points
                        .iter()
                        .map(|p| curvebook_doc::CurveSamplePoint {
                            x: p.x_center,
                            y: p.y_center,
                            ci_lower: None,
                            ci_upper: None,
                            pred_lower: None,
                            pred_upper: None,
                        })
                        .collect()
                } else {
                    curve_pts
                };
                (meta, pts)
            })
        } else {
            None
        };
        out.push(ExtractedXySeries {
            series_index: idx,
            sheet_id,
            col_index: series_spec.data_set_index,
            active_x_rows,
            points,
            replicates,
            excluded_points,
            has_x_err,
            has_y_err,
            label,
            default_color: color,
            fitted_overlay,
            direct_distribution,
            rout_outliers,
        });
    }
    out
}

fn extract_xy_table_series(
    xy: &XyTable,
    series_spec: &SeriesSpec,
    active_x_rows: &mut Vec<(usize, f64)>,
    points: &mut Vec<XyDatum>,
    replicates: &mut Vec<(f64, f64, usize, usize)>,
    excluded_points: &mut Vec<(f64, f64)>,
    warnings: &mut Vec<ChartWarning>,
) {
    let Some(ds) = xy.data_sets.get(series_spec.data_set_index) else {
        return;
    };
    let y_summary = if xy.y_subcolumn_mode == SubcolumnMode::MedianIqr
        || series_spec.y_error_bars.is_some_and(|e| e.metric == ErrorBarMetric::InterquartileRange)
    {
        SummaryMeasure::Median
    } else {
        SummaryMeasure::Mean
    };
    let x_submode = match xy.x_mode {
        XColumnMode::Numbers { subcolumn_mode } => subcolumn_mode,
        XColumnMode::DateOrElapsedTime { .. } | XColumnMode::GeneratedSequence { .. } => SubcolumnMode::Single,
    };
    let keep_replicates = !xy.y_subcolumn_mode.is_pre_summarized()
        && (series_spec.y_error_bars.is_none()
            || matches!(
                series_spec.gdo,
                GraphicalDataObject::ScatterAndLine { replicate_lines: ReplicateLineMode::IndividualReplicateTrajectories, .. }
                    | GraphicalDataObject::BarWithReplicates { replicate_overlay: Some(_), .. }
            ));
    let y_presummarized = xy.y_subcolumn_mode.is_pre_summarized();

    for row in 0..xy.row_count() {
        let Some((xc, xlo, xhi)) = extract_xy_x_row(xy, row, x_submode, series_spec.x_error_bars.as_ref(), warnings) else {
            if matches!(xy.x_mode, XColumnMode::Numbers { .. })
                && let Some(x_excl) = xy.x_cells.get(row).and_then(|c| c.first()).and_then(curvebook_doc::Cell::excluded_number_value)
                && let Some(subcells) = ds.cells.get(row)
            {
                let cells_iter = if y_presummarized { subcells.get(..subcells.len().min(1)).unwrap_or_default() } else { subcells.as_slice() };
                for cell in cells_iter {
                    if let Some(yv) = cell.active_number().or_else(|| cell.excluded_number_value()) {
                        excluded_points.push((x_excl, yv));
                    }
                }
            }
            continue;
        };
        active_x_rows.push((row, xc));
        let Some(subcells) = ds.cells.get(row) else {
            continue;
        };
        if y_presummarized {
            if let Some(yv) = subcells.first().and_then(curvebook_doc::Cell::excluded_number_value) {
                excluded_points.push((xc, yv));
            }
        } else {
            for cell in subcells {
                if let Some(yv) = cell.excluded_number_value() {
                    excluded_points.push((xc, yv));
                }
            }
        }
        if keep_replicates {
            for (subcol, cell) in subcells.iter().enumerate() {
                if let Some(yv) = cell.active_number() {
                    replicates.push((xc, yv, row, subcol));
                }
            }
        }
        if let Some((yc, ylo, yhi)) = summarize_subcells(xy.y_subcolumn_mode, subcells, y_summary, series_spec.y_error_bars.as_ref(), warnings) {
            points.push(XyDatum { row, x_center: xc, x_lo: xlo, x_hi: xhi, y_center: yc, y_lo: ylo, y_hi: yhi });
        }
    }
}

fn extract_xy_x_row(
    xy: &XyTable,
    row: usize,
    x_submode: SubcolumnMode,
    x_err: Option<&ErrorBarSpec>,
    warnings: &mut Vec<ChartWarning>,
) -> Option<(f64, f64, f64)> {
    if matches!(xy.x_mode, XColumnMode::Numbers { .. }) && (x_submode.is_pre_summarized() || matches!(x_submode, SubcolumnMode::RawReplicates(_))) {
        let cells = xy.x_cells.get(row)?;
        summarize_subcells(x_submode, cells, SummaryMeasure::Mean, x_err, warnings)
    } else {
        let x = xy.x_value_at(row)?;
        Some((x, x, x))
    }
}

fn resolve_rout_outliers(sheet: &DataSheet, col: usize, outliers: &[SourceCellId]) -> Vec<RoutOutlier> {
    let TableArchetype::Xy(xy) = &sheet.archetype else {
        return Vec::new();
    };
    let Some(ds) = xy.data_sets.get(col) else {
        return Vec::new();
    };
    outliers
        .iter()
        .filter(|source| source.sheet_id == sheet.id && source.col == col)
        .filter_map(|source| {
            let x = xy.x_summary_at(source.row).ok().flatten()?;
            let y = ds.cells.get(source.row)?.get(source.subcol)?.active_number()?;
            Some(RoutOutlier { source: source.clone(), x, y })
        })
        .collect()
}

fn series_data_x_offset(spec: &SeriesSpec) -> f64 {
    if spec.offset.x_data.is_finite() { spec.offset.x_data } else { 0.0 }
}

fn series_pt_offset(spec: &SeriesSpec) -> (f64, f64) {
    let dx = if spec.offset.x_pt.is_finite() { spec.offset.x_pt } else { 0.0 };
    // Page-space Y grows downward, so positive `offset.y_pt` nudges visually upward (`-y`).
    let dy = if spec.offset.y_pt.is_finite() { -spec.offset.y_pt } else { 0.0 };
    (dx, dy)
}

fn collect_xy_domain_values(spec: &GraphSpec, extracted: &[ExtractedXySeries]) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let mut x_vals = Vec::new();
    let mut y_vals = Vec::new();
    let mut y2_vals = Vec::new();
    for (s_spec, item) in spec.series.iter().zip(extracted.iter()) {
        let target_y = if s_spec.bind_to_right_y2 { &mut y2_vals } else { &mut y_vals };
        let dx = series_data_x_offset(s_spec);
        if s_spec.show_raw_data {
            for pt in &item.points {
                x_vals.push(pt.x_center + dx);
                if item.has_x_err {
                    x_vals.push(pt.x_lo + dx);
                    x_vals.push(pt.x_hi + dx);
                }
                target_y.push(pt.y_center);
                if item.has_y_err {
                    target_y.push(pt.y_lo);
                    target_y.push(pt.y_hi);
                }
            }
            for &(rx, ry, _, _) in &item.replicates {
                x_vals.push(rx + dx);
                target_y.push(ry);
            }
            for point in &item.rout_outliers {
                x_vals.push(point.x + dx);
                target_y.push(point.y);
            }
        }
        if let Some(ov) = &item.fitted_overlay {
            if ov.distribution.is_some() {
                target_y.push(0.0);
            }
            for cp in &ov.curve.points {
                x_vals.push(cp.x + dx);
                target_y.push(cp.y);
                if ov.spec.show_confidence_band {
                    if let Some(lo) = cp.ci_lower {
                        target_y.push(lo);
                    }
                    if let Some(hi) = cp.ci_upper {
                        target_y.push(hi);
                    }
                }
                if ov.spec.show_prediction_band {
                    if let Some(lo) = cp.pred_lower {
                        target_y.push(lo);
                    }
                    if let Some(hi) = cp.pred_upper {
                        target_y.push(hi);
                    }
                }
            }
        }
        if let Some((_, dist_pts)) = &item.direct_distribution {
            target_y.push(0.0);
            for cp in dist_pts {
                x_vals.push(cp.x + dx);
                target_y.push(cp.y);
            }
        }
    }
    (x_vals, y_vals, y2_vals)
}

fn is_xy_summary_row_hidden(override_idx: &crate::PointOverrideIndex<'_>, spec: &SeriesSpec, data: &ExtractedXySeries, row: usize) -> bool {
    if override_idx.is_empty() {
        return false;
    }
    if !data.replicates.is_empty() && spec.y_error_bars.is_none() {
        let start = data.replicates.partition_point(|&(_, _, rep_row, _)| rep_row < row);
        let mut has_row_rep = false;
        let mut all_reps_hidden = true;
        if let Some(tail) = data.replicates.get(start..) {
            for &(_, _, rep_row, subcol) in tail {
                if rep_row != row {
                    break;
                }
                has_row_rep = true;
                if !override_idx.is_point_hidden(data.series_index, row, Some(subcol)) {
                    all_reps_hidden = false;
                    break;
                }
            }
        }
        if has_row_rep {
            return all_reps_hidden;
        }
    }
    override_idx.is_point_hidden(data.series_index, row, Some(0))
}

fn emit_xy_area_fill(
    scene: &mut ChartScene,
    af: curvebook_doc::AreaFillSpec,
    line_opt: Option<curvebook_doc::ConnectingLineStyle>,
    data_runs: &[Vec<(f64, f64)>],
    axes: (&SegmentedAxis, &SegmentedAxis),
    offsets: (f64, f64),
    clip: RectPt,
) {
    let (x_axis, y_axis) = axes;
    let (dx_pt, dy_pt) = offsets;
    let kind = line_opt.map_or(LineConnectionKind::PointToPoint, |l| l.kind);
    let area_cells = build_clipped_xy_area_cell_paths(data_runs, x_axis, y_axis, kind, (dx_pt, dy_pt), clip);
    let mut warned_log_floor = false;
    for (y_seg_idx, cell_clip, top_path) in area_cells {
        let (raw_base_py, base_clipped) = y_axis.segments.get(y_seg_idx).map_or_else(
            || {
                let (_, p, c) = y_axis.map_clamped_to_nearest(af.baseline_y);
                (p, c)
            },
            |seg| seg.map_clamped(af.baseline_y),
        );
        if base_clipped && !warned_log_floor && y_axis.segments.iter().any(|s| is_log_like(s.scale)) && af.baseline_y <= 0.0 {
            warned_log_floor = true;
            scene
                .warnings
                .push(ChartWarning::new("log_axis_floor_clip", format!("area fill baseline {} clipped to segment floor on log axis", af.baseline_y)));
        }
        if let Some(mut poly) = build_area_polygon_from_path(top_path, raw_base_py) {
            if dx_pt != 0.0 || dy_pt != 0.0 {
                poly.translate_in_place(dx_pt, dy_pt);
            }
            scene.primitives.push(ScenePrimitive::Path {
                path: poly,
                fill: Some(FillPaint::solid(af.fill_color)),
                stroke: None,
                clip: Some(cell_clip),
            });
        }
    }
}

fn emit_xy_error_bars(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    spec: &SeriesSpec,
    data: &ExtractedXySeries,
    axes: (&SegmentedAxis, &SegmentedAxis),
    offsets: (f64, f64, f64),
    clip: RectPt,
) {
    let (x_axis, y_axis) = axes;
    let (dx_data, dx_pt, dy_pt) = offsets;
    let err_default = Rgba8::BLACK;
    for pt in &data.points {
        if is_xy_summary_row_hidden(override_idx, spec, data, pt.row) {
            continue;
        }
        let shifted_x = pt.x_center + dx_data;
        if let (Some(eb), Some((_, px))) = (&spec.y_error_bars, x_axis.map_value(shifted_x)) {
            let start_idx = scene.primitives.len();
            emit_directional_error_bar(
                scene,
                px + dx_pt,
                pt.y_center,
                pt.y_lo,
                pt.y_hi,
                AxisErrorTarget { axis: y_axis, is_vertical: true, spec: eb, default_color: err_default, clip },
            );
            if let Some(added) = scene.primitives.get_mut(start_idx..) {
                translate_primitives(added, 0.0, dy_pt);
            }
        }
        if let (Some(eb), Some((_, py))) = (&spec.x_error_bars, y_axis.map_value(pt.y_center)) {
            let start_idx = scene.primitives.len();
            emit_directional_error_bar(
                scene,
                py + dy_pt,
                shifted_x,
                pt.x_lo + dx_data,
                pt.x_hi + dx_data,
                AxisErrorTarget { axis: x_axis, is_vertical: false, spec: eb, default_color: err_default, clip },
            );
            if let Some(added) = scene.primitives.get_mut(start_idx..) {
                translate_primitives(added, dx_pt, 0.0);
            }
        }
    }
}

fn render_xy_series(
    scene: &mut ChartScene,
    graph_spec: &GraphSpec,
    override_idx: &crate::PointOverrideIndex<'_>,
    spec: &SeriesSpec,
    data: &ExtractedXySeries,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
) {
    let clip = scene.plot_rect_pt;
    let is_bar = matches!(spec.gdo, GraphicalDataObject::BarWithReplicates { .. });
    let (marker_opt, line_opt, area_opt, is_spaghetti) = match &spec.gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, area_fill, replicate_lines } => {
            (*marker, *line, *area_fill, *replicate_lines == ReplicateLineMode::IndividualReplicateTrajectories)
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => (Some(*marker), None, None, false),
        GraphicalDataObject::BarWithReplicates { .. } => (None, None, None, false),
        _ => (Some(MarkerStyle { fill_color: data.default_color, stroke_color: data.default_color, ..MarkerStyle::default() }), None, None, false),
    };

    let dx_data = series_data_x_offset(spec);
    let (dx_pt, dy_pt) = series_pt_offset(spec);
    let legacy_v1 = matches!(graph_spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);

    // 1. Fitted regression curve overlay & bands (always rendered even when `show_raw_data == false`)
    if let Some(ov) = &data.fitted_overlay {
        let curve_color = crate::fit_summary::resolved_series_curve_color(spec, data.default_color);
        render_fitted_curve_overlay(
            &mut scene.primitives,
            &mut scene.warnings,
            ov,
            spec,
            graph_spec.palette,
            OverlayDrawTarget { x_axis, y_axis, color: curve_color, clip, dx_data, dx_pt, dy_pt, legacy_v1 },
        );
        if ov.distribution.is_some() && ov.spec.result_sheet_id == spec.source_sheet_id {
            return;
        }
    }

    // 1b. Direct §6.2 theoretical distribution `ResultSheet` sourced via `analyzable_data`.
    if let Some((dist_meta, dist_pts)) = &data.direct_distribution {
        let curve_color = crate::fit_summary::resolved_series_curve_color(spec, data.default_color);
        render_distribution_overlay(
            &mut scene.primitives,
            &mut scene.warnings,
            dist_pts,
            dist_meta,
            spec,
            graph_spec.palette,
            OverlayDrawTarget { x_axis, y_axis, color: curve_color, clip, dx_data, dx_pt, dy_pt, legacy_v1 },
        );
        return;
    }

    if !spec.show_raw_data {
        return;
    }

    // 2. Collect domain-valid data runs (preserving off-scale vertices for analytic clipping),
    //    suppress off-scale markers, and count hidden points for structured warnings.
    let markers_emit_replicates = marker_opt.is_some() && !data.replicates.is_empty() && spec.y_error_bars.is_none();
    let track_replicates_for_hidden = !data.replicates.is_empty() && (is_spaghetti || markers_emit_replicates);
    let CollectedXyRuns { data_runs, summary_markers } = collect_xy_runs_and_hidden_warnings(
        &XyRunCollectCtx { override_idx, x_axis, y_axis, offsets: (dx_data, dx_pt, dy_pt), track_replicates_for_hidden, legacy_v1 },
        spec,
        data,
        &mut scene.warnings,
    );

    // 2b. Vertical bars when series GDO is `BarWithReplicates`
    let mut bars_emitted_points = false;
    if is_bar {
        bars_emitted_points = render_xy_bars(scene, data, &summary_markers, &XyBarRenderCtx { override_idx, spec, y_axis, dy_pt, clip, legacy_v1 });
    }

    // 3. Area fill under connecting lines
    if let Some(af) = area_opt {
        emit_xy_area_fill(scene, af, line_opt, &data_runs, (x_axis, y_axis), (dx_pt, dy_pt), clip);
    }

    // 4. Connecting lines (either per-replicate longitudinal trajectories or summary-center polyline)
    if is_spaghetti && !data.replicates.is_empty() {
        let line_style = line_opt.unwrap_or(curvebook_doc::ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.25,
            color: data.default_color,
        });
        render_replicate_trajectories(
            scene,
            override_idx,
            data,
            &ReplicateTrajectoryCtx {
                x_axis,
                y_axis,
                line_style: &line_style,
                offsets: (dx_data, dx_pt, dy_pt),
                emit_meta: !markers_emit_replicates,
                clip,
            },
        );
    } else if let Some(line_style) = line_opt {
        let stroke = stroke_with_dash(line_style.color, line_style.stroke_width_pt, line_style.dash_style);
        let cell_paths = build_clipped_xy_cell_paths(&data_runs, x_axis, y_axis, line_style.kind, (dx_pt, dy_pt), clip);
        for (_, cell_clip, path) in cell_paths {
            scene.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(stroke), clip: Some(cell_clip) });
        }
    }

    // 5. Error bars (Y vertical, X horizontal)
    emit_xy_error_bars(scene, override_idx, spec, data, (x_axis, y_axis), (dx_data, dx_pt, dy_pt), clip);

    let first_series_point = scene.plotted_points.len();
    // 6. Markers (either raw individual replicates when y_error_bars is None, or summarized centers)
    if let Some(marker) = marker_opt {
        let ctx = XyMarkerCtx {
            override_idx,
            x_axis,
            y_axis,
            marker,
            marker_sizing: MarkerSizingMode::from_profile(graph_spec.figure_style.profile),
            clip,
            use_replicates: !data.replicates.is_empty() && spec.y_error_bars.is_none(),
            dx_data,
            dx_pt,
            dy_pt,
        };
        emit_xy_markers(scene, data, &summary_markers, &ctx);
    } else if line_opt.is_some() && !is_spaghetti && !bars_emitted_points {
        for &(pt, row, vx, vy) in &summary_markers {
            push_xy_point_meta(scene, data, pt, 6.0, (row, 0, vx, vy));
        }
    }
    emit_rout_outlier_markers(scene, data, &RoutOutlierCtx { x_axis, y_axis, first_series_point, dx_data, dx_pt, dy_pt });
    if crate::should_draw_excluded_points(graph_spec) && !data.excluded_points.is_empty() {
        let excl_size = marker_opt.map_or(5.0, |m| m.size_pt);
        let excl_marker = crate::excluded_point_marker_style(excl_size);
        for &(ex, ey) in &data.excluded_points {
            if let (Some((_, px)), Some((_, py))) = (x_axis.map_value(ex + dx_data), y_axis.map_value(ey)) {
                emit_marker(&mut scene.primitives, PointPt::new(px + dx_pt, py + dy_pt), &excl_marker, Some(clip));
            }
        }
    }
}

struct XyBarRenderCtx<'a> {
    override_idx: &'a crate::PointOverrideIndex<'a>,
    spec: &'a SeriesSpec,
    y_axis: &'a SegmentedAxis,
    dy_pt: f64,
    clip: RectPt,
    legacy_v1: bool,
}

fn render_xy_bars(
    scene: &mut ChartScene,
    data: &ExtractedXySeries,
    summary_markers: &[(PointPt, usize, f64, f64)],
    ctx: &XyBarRenderCtx<'_>,
) -> bool {
    let &XyBarRenderCtx { override_idx, spec, y_axis, dy_pt, clip, legacy_v1 } = ctx;
    let GraphicalDataObject::BarWithReplicates { fill_color, border_color, border_width_pt, replicate_overlay, .. } = spec.gdo else {
        return false;
    };
    let bar_w_pt = if let Some(w) = spec.bar_width_override_pt.filter(|v| v.is_finite() && *v > 0.0) {
        w
    } else {
        let mut xs: Vec<f64> = summary_markers.iter().map(|m| m.0.x).collect();
        xs.sort_by(f64::total_cmp);
        let min_dx = xs
            .windows(2)
            .filter_map(|w| match w {
                [a, b] => Some((b - a).abs()),
                _ => None,
            })
            .filter(|d| *d > 1e-3)
            .fold(f64::INFINITY, f64::min);
        if min_dx.is_finite() { crate::clamp_f64_safe(min_dx * 0.65, 4.0, 28.0) } else { 14.0 }
    };

    let base_data = y_axis.segments.first().map_or(0.0, |seg| {
        if is_log_like(seg.scale) {
            seg.domain_min
        } else if seg.domain_min <= 0.0 && seg.domain_max >= 0.0 {
            0.0
        } else {
            seg.domain_min
        }
    });
    let (_, raw_base_py, _) = y_axis.map_clamped_to_nearest(base_data);
    let base_py = raw_base_py + dy_pt;
    let border = (border_width_pt.is_finite() && border_width_pt > 0.0).then(|| StrokePaint::solid(border_color, border_width_pt));

    for &(pt, row, vx, vy) in summary_markers {
        let y0 = base_py.min(pt.y);
        let y1 = base_py.max(pt.y);
        let bar_rect = RectPt::new(pt.x - 0.5 * bar_w_pt, y0, bar_w_pt, (y1 - y0).max(0.5));
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(bar_rect),
            fill: Some(FillPaint::solid(fill_color)),
            stroke: border,
            clip: Some(clip),
        });
        push_xy_point_meta(scene, data, pt, bar_w_pt.min(8.0), (row, 0, vx, vy));
    }

    if replicate_overlay.is_some() && !data.replicates.is_empty() {
        let (dot_stroke_color, dot_stroke_width) = if legacy_v1 { (Rgba8::WHITE, 0.4) } else { (Rgba8::BLACK, 0.5) };
        let dot_style = MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 3.4,
            fill_color: border_color,
            stroke_color: dot_stroke_color,
            stroke_width_pt: dot_stroke_width,
        };
        let row_x_pt: std::collections::HashMap<usize, f64> = summary_markers.iter().map(|&(pt, row, _, _)| (row, pt.x)).collect();
        for &(rx, ry, row, subcol) in &data.replicates {
            let Some(marker) = override_idx.resolve_marker_for_cell(data.series_index, row, Some(subcol), dot_style) else {
                continue;
            };
            let Some(&px) = row_x_pt.get(&row) else {
                continue;
            };
            let Some((_, py)) = y_axis.map_value(ry) else {
                continue;
            };
            let pt = PointPt::new(px, py + dy_pt);
            emit_marker(&mut scene.primitives, pt, &marker, Some(clip));
            push_xy_point_meta(scene, data, pt, marker.size_pt, (row, subcol, rx, ry));
        }
    }
    true
}

struct ReplicateTrajectoryCtx<'a> {
    x_axis: &'a SegmentedAxis,
    y_axis: &'a SegmentedAxis,
    line_style: &'a curvebook_doc::ConnectingLineStyle,
    offsets: (f64, f64, f64),
    emit_meta: bool,
    clip: RectPt,
}

fn render_replicate_trajectories(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    data: &ExtractedXySeries,
    ctx: &ReplicateTrajectoryCtx<'_>,
) {
    let &ReplicateTrajectoryCtx { x_axis, y_axis, line_style, offsets, emit_meta, clip } = ctx;
    let (dx_data, dx_pt, dy_pt) = offsets;
    let mut subcols: Vec<usize> = data.replicates.iter().map(|&(_, _, _, sc)| sc).collect();
    subcols.sort_unstable();
    subcols.dedup();
    if subcols.is_empty() {
        return;
    }

    let mut cell_lookup: std::collections::BTreeMap<(usize, usize), (f64, f64)> = std::collections::BTreeMap::new();
    for &(rx, ry, row, subcol) in &data.replicates {
        if !override_idx.is_point_hidden(data.series_index, row, Some(subcol)) {
            cell_lookup.insert((row, subcol), (rx, ry));
        }
    }

    let mut ordered_rows = data.active_x_rows.clone();
    ordered_rows.sort_by(|a, b| (a.1 + dx_data).total_cmp(&(b.1 + dx_data)).then_with(|| a.0.cmp(&b.0)));

    let stroke = stroke_with_dash(line_style.color, line_style.stroke_width_pt.max(0.75), line_style.dash_style);
    for sc in subcols {
        let mut data_runs: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut current: Vec<(f64, f64)> = Vec::new();
        for &(row, _) in &ordered_rows {
            let Some(&(rx, ry)) = cell_lookup.get(&(row, sc)) else {
                flush_data_run(&mut current, &mut data_runs);
                continue;
            };
            let shifted_x = rx + dx_data;
            if !shifted_x.is_finite() || !ry.is_finite() || is_out_of_axis_domain(x_axis, shifted_x) || is_out_of_axis_domain(y_axis, ry) {
                flush_data_run(&mut current, &mut data_runs);
                continue;
            }
            current.push((shifted_x, ry));
            if emit_meta && let (Some((_, px)), Some((_, py))) = (x_axis.map_value(shifted_x), y_axis.map_value(ry)) {
                let pt = PointPt::new(px + dx_pt, py + dy_pt);
                push_xy_point_meta(scene, data, pt, 6.0, (row, sc, rx, ry));
            }
        }
        flush_data_run(&mut current, &mut data_runs);
        let cell_paths = build_clipped_xy_cell_paths(&data_runs, x_axis, y_axis, line_style.kind, (dx_pt, dy_pt), clip);
        for (_, cell_clip, path) in cell_paths {
            scene.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(stroke), clip: Some(cell_clip) });
        }
    }
}

fn translate_primitives(prims: &mut [ScenePrimitive], dx: f64, dy: f64) {
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    let shift = |p: &mut PointPt| {
        p.x += dx;
        p.y += dy;
    };
    for prim in prims {
        match prim {
            ScenePrimitive::Path { path, .. } => {
                for cmd in &mut path.commands {
                    match cmd {
                        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => shift(p),
                        PathCmd::QuadTo { control, to } => {
                            shift(control);
                            shift(to);
                        }
                        PathCmd::CubicTo { c1, c2, to } => {
                            shift(c1);
                            shift(c2);
                            shift(to);
                        }
                        PathCmd::Close => {}
                    }
                }
            }
            ScenePrimitive::Text(t) => shift(&mut t.anchor_pt),
            ScenePrimitive::RasterImage(img) => {
                img.bounds_pt.x += dx;
                img.bounds_pt.y += dy;
                if let Some(c) = &mut img.clip {
                    c.x += dx;
                    c.y += dy;
                }
            }
            ScenePrimitive::PushClip { rect } => {
                rect.x += dx;
                rect.y += dy;
            }
            ScenePrimitive::PopClip => {}
        }
    }
}

struct RoutOutlierCtx<'a> {
    x_axis: &'a SegmentedAxis,
    y_axis: &'a SegmentedAxis,
    first_series_point: usize,
    dx_data: f64,
    dx_pt: f64,
    dy_pt: f64,
}

fn emit_rout_outlier_markers(scene: &mut ChartScene, data: &ExtractedXySeries, ctx: &RoutOutlierCtx<'_>) {
    let &RoutOutlierCtx { x_axis, y_axis, first_series_point, dx_data, dx_pt, dy_pt } = ctx;
    let marker = MarkerStyle { shape: MarkerShape::Cross, size_pt: 10.0, stroke_color: Rgba8::BLACK, stroke_width_pt: 1.5, ..MarkerStyle::default() };
    let first_outlier = scene.plotted_points.len();
    for point in &data.rout_outliers {
        let (Some((_, px)), Some((_, py))) = (x_axis.map_value(point.x + dx_data), y_axis.map_value(point.y)) else {
            continue;
        };
        let center_pt = PointPt::new(px + dx_pt, py + dy_pt);
        emit_marker(&mut scene.primitives, center_pt, &marker, Some(scene.plot_rect_pt));
        scene.plotted_points.push(PlottedPointMeta {
            center_pt,
            radius_pt: marker.size_pt * 0.5,
            source_cell: point.source.clone(),
            series_label: data.label.clone(),
            value_summary: format!("ROUT outlier — X={}, Y={}", format_point_value(point.x), format_point_value(point.y)),
        });
    }
    // Outlier badges take hover precedence over coincident markers in the same series.
    if let Some(series_points) = scene.plotted_points.get_mut(first_series_point..) {
        series_points.rotate_left(first_outlier - first_series_point);
    }
}

fn series_z_size(gdo: &GraphicalDataObject) -> (f64, f64) {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
            (marker.as_ref().map_or(0.0, |m| m.size_pt), line.as_ref().map_or(0.0, |l| l.stroke_width_pt))
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => (marker.size_pt, 0.0),
        GraphicalDataObject::BeforeAfterLines { marker, stroke_width_pt, .. } => (marker.as_ref().map_or(0.0, |m| m.size_pt), *stroke_width_pt),
        _ => (0.0, 0.0),
    }
}

struct XyMarkerCtx<'a> {
    override_idx: &'a crate::PointOverrideIndex<'a>,
    x_axis: &'a SegmentedAxis,
    y_axis: &'a SegmentedAxis,
    marker: MarkerStyle,
    marker_sizing: MarkerSizingMode,
    clip: RectPt,
    use_replicates: bool,
    dx_data: f64,
    dx_pt: f64,
    dy_pt: f64,
}

fn push_xy_point_meta(
    scene: &mut ChartScene,
    data: &ExtractedXySeries,
    center_pt: PointPt,
    marker_size_pt: f64,
    cell_info: (usize, usize, f64, f64),
) {
    let (row, subcol, vx, vy) = cell_info;
    scene.push_plotted_point(center_pt, (marker_size_pt * 0.5).max(3.0), || {
        (
            SourceCellId { sheet_id: data.sheet_id.clone(), row, col: data.col_index, subcol },
            data.label.clone(),
            super::format_xy_value_summary(vx, vy),
        )
    });
}

/// Quantization threshold above which `emit_xy_markers` drops exact 0.25 pt duplicate markers (`CB-1159`).
const XY_MARKER_DEDUP_THRESHOLD: usize = 16_384;

fn emit_xy_markers(scene: &mut ChartScene, data: &ExtractedXySeries, summary_markers: &[(PointPt, usize, f64, f64)], ctx: &XyMarkerCtx<'_>) {
    if ctx.use_replicates {
        let dedup = data.replicates.len() > XY_MARKER_DEDUP_THRESHOLD;
        let mut seen_q: std::collections::HashSet<(i64, i64)> =
            if dedup { std::collections::HashSet::with_capacity(data.replicates.len().min(65_536)) } else { std::collections::HashSet::new() };
        for &(rx, ry, row, subcol) in &data.replicates {
            let Some(marker) = ctx.override_idx.resolve_marker_for_cell(data.series_index, row, Some(subcol), ctx.marker) else {
                continue;
            };
            let shifted_x = rx + ctx.dx_data;
            let Some((_, px)) = ctx.x_axis.map_value(shifted_x) else {
                continue;
            };
            let Some((_, py)) = ctx.y_axis.map_value(ry) else {
                continue;
            };
            let pt = PointPt::new(px + ctx.dx_pt, py + ctx.dy_pt);
            if dedup && marker == ctx.marker && !seen_q.insert(((pt.x * 4.0).round() as i64, (pt.y * 4.0).round() as i64)) {
                continue;
            }
            emit_marker_with_mode(&mut scene.primitives, pt, &marker, Some(ctx.clip), ctx.marker_sizing);
            push_xy_point_meta(scene, data, pt, marker.size_pt, (row, subcol, rx, ry));
        }
    } else {
        let dedup = summary_markers.len() > XY_MARKER_DEDUP_THRESHOLD;
        let mut seen_q: std::collections::HashSet<(i64, i64)> =
            if dedup { std::collections::HashSet::with_capacity(summary_markers.len().min(65_536)) } else { std::collections::HashSet::new() };
        for &(pt, row, vx, vy) in summary_markers {
            let Some(marker) = ctx.override_idx.resolve_marker_for_cell(data.series_index, row, Some(0), ctx.marker) else {
                continue;
            };
            if dedup && marker == ctx.marker && !seen_q.insert(((pt.x * 4.0).round() as i64, (pt.y * 4.0).round() as i64)) {
                continue;
            }
            emit_marker_with_mode(&mut scene.primitives, pt, &marker, Some(ctx.clip), ctx.marker_sizing);
            push_xy_point_meta(scene, data, pt, marker.size_pt, (row, 0, vx, vy));
        }
    }
}

fn is_out_of_axis_domain(axis: &SegmentedAxis, val: f64) -> bool {
    axis.segments.iter().all(|s| scale_transform(s.scale, val).is_none())
}

#[derive(Debug, Clone, Copy)]
enum AxisMissKind {
    DomainRejected(&'static str, AxisScale),
    BreakGap,
    OutOfRange,
}

fn classify_axis_miss(axis: &SegmentedAxis, val: f64) -> AxisMissKind {
    if !val.is_finite() || is_out_of_axis_domain(axis, val) {
        let scale = axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
        let code = match scale {
            AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln => "non_positive_on_log_axis",
            AxisScale::Probit => "out_of_domain_probit",
            AxisScale::Logit(_) => "out_of_domain_logit",
            AxisScale::Reciprocal => "zero_on_reciprocal_axis",
            AxisScale::Linear => "invalid_axis_coordinate",
        };
        AxisMissKind::DomainRejected(code, scale)
    } else if axis.segments.windows(2).any(|w| matches!(w, [a, b] if val > a.domain_min.max(a.domain_max) && val < b.domain_min.min(b.domain_max))) {
        AxisMissKind::BreakGap
    } else {
        AxisMissKind::OutOfRange
    }
}

#[derive(Default)]
struct XyHiddenTracker {
    out_of_range_count: usize,
    break_gap_count: usize,
    domain_rejections: Vec<(&'static str, &'static str, AxisScale, usize)>,
}

impl XyHiddenTracker {
    fn record_domain_rejection(&mut self, code: &'static str, axis_label: &'static str, scale: AxisScale) {
        if let Some(entry) = self.domain_rejections.iter_mut().find(|e| e.0 == code && e.1 == axis_label) {
            entry.3 += 1;
        } else {
            self.domain_rejections.push((code, axis_label, scale, 1));
        }
    }

    fn record_miss(&mut self, x_axis: &SegmentedAxis, y_axis: &SegmentedAxis, x_val: f64, y_val: f64, x_ok: bool, y_ok: bool) {
        let x_miss = (!x_ok).then(|| classify_axis_miss(x_axis, x_val));
        let y_miss = (!y_ok).then(|| classify_axis_miss(y_axis, y_val));

        let mut recorded_domain = false;
        if let Some(AxisMissKind::DomainRejected(code, scale)) = x_miss {
            self.record_domain_rejection(code, "X", scale);
            recorded_domain = true;
        }
        if let Some(AxisMissKind::DomainRejected(code, scale)) = y_miss {
            self.record_domain_rejection(code, "Y", scale);
            recorded_domain = true;
        }
        if recorded_domain {
            return;
        }
        if matches!(x_miss, Some(AxisMissKind::BreakGap)) || matches!(y_miss, Some(AxisMissKind::BreakGap)) {
            self.break_gap_count += 1;
        } else {
            self.out_of_range_count += 1;
        }
    }

    fn emit_warnings(&self, series_label: &str, warnings: &mut Vec<ChartWarning>) {
        for &(code, axis_label, scale, count) in &self.domain_rejections {
            warnings.push(ChartWarning::new(
                code,
                format!("omitted {count} {axis_label} coordinate(s) in '{series_label}' outside {scale:?} axis domain"),
            ));
        }
        if self.break_gap_count > 0 {
            warnings.push(ChartWarning::new(
                "axis_break_gap_skipped",
                format!("{} point(s) in '{series_label}' hidden inside broken-axis gap", self.break_gap_count),
            ));
        }
        if self.out_of_range_count > 0 {
            warnings.push(ChartWarning::new(
                "axis_segment_out_of_range",
                format!("{} off-scale point(s) in '{series_label}' hidden outside axis range", self.out_of_range_count),
            ));
        }
    }
}

fn flush_data_run(current: &mut Vec<(f64, f64)>, runs: &mut Vec<Vec<(f64, f64)>>) {
    if !current.is_empty() {
        runs.push(std::mem::take(current));
    }
}

fn append_clipped_segment(path: &mut Path2D, last_pt: &mut Option<PointPt>, p0: PointPt, p1: PointPt) {
    let same_start = last_pt.is_some_and(|prev| (prev.x - p0.x).abs() <= 1e-4 && (prev.y - p0.y).abs() <= 1e-4);
    if !same_start {
        path.commands.push(PathCmd::MoveTo(p0));
    }
    path.commands.push(PathCmd::LineTo(p1));
    *last_pt = Some(p1);
}

fn clip_edge_with_pt_offset(
    p0: (f64, f64),
    p1: (f64, f64),
    x_seg: &ResolvedSegment,
    y_seg: &ResolvedSegment,
    pt_offset: (f64, f64),
    plot_clip: RectPt,
) -> Option<(PointPt, PointPt)> {
    let (c0, c1) = clip_edge_to_segment_cell(p0, p1, x_seg, y_seg)?;
    if pt_offset.0 == 0.0 && pt_offset.1 == 0.0 {
        return Some((c0, c1));
    }
    let s0 = PointPt::new(c0.x + pt_offset.0, c0.y + pt_offset.1);
    let s1 = PointPt::new(c1.x + pt_offset.0, c1.y + pt_offset.1);
    clip_point_segment_to_rect(s0, s1, plot_clip)
}

fn point_inside_rect(p: PointPt, r: RectPt) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.x >= r.x - 1e-6 && p.x <= r.right() + 1e-6 && p.y >= r.y - 1e-6 && p.y <= r.bottom() + 1e-6
}

fn eval_cubic(p0: PointPt, c1: PointPt, c2: PointPt, p1: PointPt, t: f64) -> PointPt {
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let t2 = t * t;
    let w0 = mt2 * mt;
    let w1 = 3.0 * mt2 * t;
    let w2 = 3.0 * mt * t2;
    let w3 = t2 * t;
    PointPt::new(w0 * p0.x + w1 * c1.x + w2 * c2.x + w3 * p1.x, w0 * p0.y + w1 * c1.y + w2 * c2.y + w3 * p1.y)
}

fn project_run_unclamped_for_spline(
    run: &[(f64, f64)],
    x_seg: &ResolvedSegment,
    y_seg: &ResolvedSegment,
    pt_offset: (f64, f64),
) -> Option<Vec<PointPt>> {
    const MAX_SPLINE_COORD_PT: f64 = 1e6;
    let x_map = x_seg.mapping();
    let y_map = y_seg.mapping();
    let mut out = Vec::with_capacity(run.len());
    for &(xv, yv) in run {
        if x_seg.scale == AxisScale::Reciprocal {
            let anchor = if x_seg.domain_min != 0.0 { x_seg.domain_min } else { x_seg.domain_max };
            if xv == 0.0 || (anchor != 0.0 && xv.signum() != anchor.signum()) {
                return None;
            }
        }
        if y_seg.scale == AxisScale::Reciprocal {
            let anchor = if y_seg.domain_min != 0.0 { y_seg.domain_min } else { y_seg.domain_max };
            if yv == 0.0 || (anchor != 0.0 && yv.signum() != anchor.signum()) {
                return None;
            }
        }
        let px = x_map.map_value(xv, x_seg.span_start_pt, x_seg.span_end_pt)? + pt_offset.0;
        let py = y_map.map_value(yv, y_seg.span_start_pt, y_seg.span_end_pt)? + pt_offset.1;
        if !px.is_finite() || !py.is_finite() || px.abs() > MAX_SPLINE_COORD_PT || py.abs() > MAX_SPLINE_COORD_PT {
            return None;
        }
        out.push(PointPt::new(px, py));
    }
    Some(out)
}

struct CollectedXyRuns {
    data_runs: Vec<Vec<(f64, f64)>>,
    summary_markers: Vec<(PointPt, usize, f64, f64)>,
}

struct XyRunCollectCtx<'a> {
    override_idx: &'a crate::PointOverrideIndex<'a>,
    x_axis: &'a SegmentedAxis,
    y_axis: &'a SegmentedAxis,
    offsets: (f64, f64, f64),
    track_replicates_for_hidden: bool,
    legacy_v1: bool,
}

fn collect_xy_runs_and_hidden_warnings(
    ctx: &XyRunCollectCtx<'_>,
    spec: &SeriesSpec,
    data: &ExtractedXySeries,
    warnings: &mut Vec<ChartWarning>,
) -> CollectedXyRuns {
    let XyRunCollectCtx { override_idx, x_axis, y_axis, offsets, track_replicates_for_hidden, legacy_v1 } = *ctx;
    let (dx_data, dx_pt, dy_pt) = offsets;
    let mut data_runs: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut current_data_run: Vec<(f64, f64)> = Vec::new();
    let mut summary_markers: Vec<(PointPt, usize, f64, f64)> = Vec::new();
    let mut hidden_tracker = XyHiddenTracker::default();

    let process_point = |pt: &XyDatum,
                         current_data_run: &mut Vec<(f64, f64)>,
                         data_runs: &mut Vec<Vec<(f64, f64)>>,
                         summary_markers: &mut Vec<(PointPt, usize, f64, f64)>,
                         hidden_tracker: &mut XyHiddenTracker| {
        let shifted_x = pt.x_center + dx_data;
        let x_mapped = x_axis.map_value(shifted_x);
        let y_mapped = y_axis.map_value(pt.y_center);

        if !shifted_x.is_finite()
            || !pt.y_center.is_finite()
            || is_out_of_axis_domain(x_axis, shifted_x)
            || is_out_of_axis_domain(y_axis, pt.y_center)
        {
            flush_data_run(current_data_run, data_runs);
            if !track_replicates_for_hidden {
                hidden_tracker.record_miss(x_axis, y_axis, shifted_x, pt.y_center, x_mapped.is_some(), y_mapped.is_some());
            }
            return;
        }

        current_data_run.push((shifted_x, pt.y_center));

        if let (Some((_, px)), Some((_, py))) = (x_mapped, y_mapped) {
            let mapped_pt = PointPt::new(px + dx_pt, py + dy_pt);
            summary_markers.push((mapped_pt, pt.row, pt.x_center, pt.y_center));
        } else if !track_replicates_for_hidden {
            hidden_tracker.record_miss(x_axis, y_axis, shifted_x, pt.y_center, x_mapped.is_some(), y_mapped.is_some());
        }
    };

    if legacy_v1 || data.active_x_rows.is_empty() {
        for pt in &data.points {
            if is_xy_summary_row_hidden(override_idx, spec, data, pt.row) {
                if !legacy_v1 {
                    flush_data_run(&mut current_data_run, &mut data_runs);
                }
                continue;
            }
            process_point(pt, &mut current_data_run, &mut data_runs, &mut summary_markers, &mut hidden_tracker);
        }
    } else {
        let mut pt_idx = 0_usize;
        for &(row, _x) in &data.active_x_rows {
            while let Some(pt) = data.points.get(pt_idx)
                && pt.row < row
            {
                pt_idx += 1;
            }
            let Some(pt) = data.points.get(pt_idx).filter(|pt| pt.row == row) else {
                // Missing or excluded Y cell at this active X row breaks the connecting line (`F4.9`).
                flush_data_run(&mut current_data_run, &mut data_runs);
                continue;
            };
            pt_idx += 1;
            if is_xy_summary_row_hidden(override_idx, spec, data, pt.row) {
                flush_data_run(&mut current_data_run, &mut data_runs);
                continue;
            }
            process_point(pt, &mut current_data_run, &mut data_runs, &mut summary_markers, &mut hidden_tracker);
        }
    }
    flush_data_run(&mut current_data_run, &mut data_runs);

    if track_replicates_for_hidden {
        for &(rx, ry, row, subcol) in &data.replicates {
            if override_idx.is_point_hidden(data.series_index, row, Some(subcol)) {
                continue;
            }
            let shifted_x = rx + dx_data;
            let x_ok = x_axis.map_value(shifted_x).is_some();
            let y_ok = y_axis.map_value(ry).is_some();
            if !x_ok || !y_ok {
                hidden_tracker.record_miss(x_axis, y_axis, shifted_x, ry, x_ok, y_ok);
            }
        }
    }
    hidden_tracker.emit_warnings(&data.label, warnings);
    CollectedXyRuns { data_runs, summary_markers }
}

#[derive(Clone, Copy)]
struct SplineCellClipCtx<'a> {
    x_seg: &'a ResolvedSegment,
    y_seg: &'a ResolvedSegment,
    kind: LineConnectionKind,
    pt_offset: (f64, f64),
    seg_rect: RectPt,
    plot_clip: RectPt,
}

fn clip_and_offset_point_segment(
    from: PointPt,
    to: PointPt,
    seg_rect: RectPt,
    pt_offset: (f64, f64),
    plot_clip: RectPt,
) -> Option<(PointPt, PointPt)> {
    let (c0, c1) = clip_point_segment_to_rect(from, to, seg_rect)?;
    if pt_offset.0 == 0.0 && pt_offset.1 == 0.0 {
        return Some((c0, c1));
    }
    let s0 = PointPt::new(c0.x + pt_offset.0, c0.y + pt_offset.1);
    let s1 = PointPt::new(c1.x + pt_offset.0, c1.y + pt_offset.1);
    clip_point_segment_to_rect(s0, s1, plot_clip)
}

fn append_clipped_spline_run(cell_path: &mut Path2D, last_pt: &mut Option<PointPt>, run: &[(f64, f64)], ctx: SplineCellClipCtx<'_>) {
    let SplineCellClipCtx { x_seg, y_seg, kind, pt_offset, seg_rect, plot_clip } = ctx;
    let has_pt_offset = pt_offset.0 != 0.0 || pt_offset.1 != 0.0;
    // Fast path: when every vertex in the run lies inside this segment cell, emit native CubicTo directly.
    if !has_pt_offset
        && run.iter().all(|&(xv, yv)| x_seg.map_strict(xv).is_some() && y_seg.map_strict(yv).is_some())
        && let Some(pts) = project_run_unclamped_for_spline(run, x_seg, y_seg, (0.0, 0.0))
        && let Some(path) = build_connecting_path(&pts, kind)
    {
        cell_path.commands.extend(path.commands);
        *last_pt = None;
        return;
    }

    // Always project without page-space offset, clip to `seg_rect` first, then apply `pt_offset`
    // and clip to `plot_clip` so broken-axis cells never project duplicate traces across gaps.
    if let Some(proj) = project_run_unclamped_for_spline(run, x_seg, y_seg, (0.0, 0.0))
        && let Some(raw_path) = build_connecting_path(&proj, kind)
    {
        let mut cur: Option<PointPt> = None;
        for cmd in raw_path.commands {
            match cmd {
                PathCmd::MoveTo(p) => {
                    cur = Some(p);
                    *last_pt = None;
                }
                PathCmd::LineTo(to) => {
                    if let Some(from) = cur {
                        if let Some((c0, c1)) = clip_and_offset_point_segment(from, to, seg_rect, pt_offset, plot_clip) {
                            append_clipped_segment(cell_path, last_pt, c0, c1);
                        } else {
                            *last_pt = None;
                        }
                    }
                    cur = Some(to);
                }
                PathCmd::CubicTo { c1, c2, to } => {
                    if let Some(from) = cur {
                        if point_inside_rect(from, seg_rect)
                            && point_inside_rect(c1, seg_rect)
                            && point_inside_rect(c2, seg_rect)
                            && point_inside_rect(to, seg_rect)
                        {
                            let s_from = PointPt::new(from.x + pt_offset.0, from.y + pt_offset.1);
                            let s_c1 = PointPt::new(c1.x + pt_offset.0, c1.y + pt_offset.1);
                            let s_c2 = PointPt::new(c2.x + pt_offset.0, c2.y + pt_offset.1);
                            let s_to = PointPt::new(to.x + pt_offset.0, to.y + pt_offset.1);
                            if !has_pt_offset
                                || (point_inside_rect(s_from, plot_clip)
                                    && point_inside_rect(s_c1, plot_clip)
                                    && point_inside_rect(s_c2, plot_clip)
                                    && point_inside_rect(s_to, plot_clip))
                            {
                                let same_start = last_pt.is_some_and(|prev| (prev.x - s_from.x).abs() <= 1e-4 && (prev.y - s_from.y).abs() <= 1e-4);
                                if !same_start {
                                    cell_path.commands.push(PathCmd::MoveTo(s_from));
                                }
                                cell_path.commands.push(PathCmd::CubicTo { c1: s_c1, c2: s_c2, to: s_to });
                                *last_pt = Some(s_to);
                            } else {
                                const STEPS: usize = 24;
                                let mut prev_s = s_from;
                                for step in 1..=STEPS {
                                    let t = (step as f64) / (STEPS as f64);
                                    let next_s = eval_cubic(s_from, s_c1, s_c2, s_to, t);
                                    if let Some((a, b)) = clip_point_segment_to_rect(prev_s, next_s, plot_clip) {
                                        append_clipped_segment(cell_path, last_pt, a, b);
                                    } else {
                                        *last_pt = None;
                                    }
                                    prev_s = next_s;
                                }
                            }
                        } else {
                            const STEPS: usize = 24;
                            let mut prev_s = from;
                            for step in 1..=STEPS {
                                let t = (step as f64) / (STEPS as f64);
                                let next_s = eval_cubic(from, c1, c2, to, t);
                                if let Some((a, b)) = clip_and_offset_point_segment(prev_s, next_s, seg_rect, pt_offset, plot_clip) {
                                    append_clipped_segment(cell_path, last_pt, a, b);
                                } else {
                                    *last_pt = None;
                                }
                                prev_s = next_s;
                            }
                        }
                    }
                    cur = Some(to);
                }
                PathCmd::QuadTo { to, .. } => {
                    cur = Some(to);
                }
                PathCmd::Close => {}
            }
        }
        return;
    }

    // Extreme outlier or domain-incompatible segment: fall back to overflow-safe analytic line clipping.
    for pair in run.windows(2) {
        let &[p0, p1] = pair else { continue };
        if let Some((c0, c1)) = clip_edge_with_pt_offset(p0, p1, x_seg, y_seg, pt_offset, plot_clip) {
            append_clipped_segment(cell_path, last_pt, c0, c1);
        } else {
            *last_pt = None;
        }
    }
}

/// Streaming 0.5 pt X-column min/max polyline decimator (`CB-1159`).
///
/// Within each contiguous run of points falling in the same 0.5 pt X bucket, retains only
/// `(first, min_y, max_y, last)` in chronological order, collapsing 10^6-vertex dense time series
/// to O(plot_width_pt) vertices while preserving exact visual envelope and any X reversals.
struct MinMaxXDecimator {
    bucket: Option<XColumnBucket>,
    last_emitted: Option<PointPt>,
}

struct XColumnBucket {
    bx: i64,
    first: PointPt,
    min_pt: PointPt,
    min_ord: usize,
    max_pt: PointPt,
    max_ord: usize,
    last: PointPt,
    count: usize,
}

impl MinMaxXDecimator {
    fn new() -> Self {
        Self { bucket: None, last_emitted: None }
    }

    fn push_segment(&mut self, path: &mut Path2D, c0: PointPt, c1: PointPt) {
        let contiguous = self
            .bucket
            .as_ref()
            .is_some_and(|b| (b.last.x - c0.x).abs() <= 1e-6 && (b.last.y - c0.y).abs() <= 1e-6);
        if !contiguous {
            self.flush_and_break(path);
            self.push_point(path, c0);
        }
        self.push_point(path, c1);
    }

    fn push_point(&mut self, path: &mut Path2D, pt: PointPt) {
        let bx = (pt.x * 2.0).floor() as i64;
        if let Some(ref mut b) = self.bucket {
            if b.bx == bx {
                let ord = b.count;
                if pt.y < b.min_pt.y {
                    b.min_pt = pt;
                    b.min_ord = ord;
                }
                if pt.y > b.max_pt.y {
                    b.max_pt = pt;
                    b.max_ord = ord;
                }
                b.last = pt;
                b.count += 1;
                return;
            }
            self.flush_bucket(path);
        }
        self.bucket = Some(XColumnBucket {
            bx,
            first: pt,
            min_pt: pt,
            min_ord: 0,
            max_pt: pt,
            max_ord: 0,
            last: pt,
            count: 1,
        });
    }

    fn flush_bucket(&mut self, path: &mut Path2D) {
        let Some(b) = self.bucket.take() else { return };
        let mut emit = |pt: PointPt| match self.last_emitted {
            None => {
                path.commands.push(PathCmd::MoveTo(pt));
                self.last_emitted = Some(pt);
            }
            Some(prev) => {
                if (prev.x - pt.x).abs() > 1e-6 || (prev.y - pt.y).abs() > 1e-6 {
                    path.commands.push(PathCmd::LineTo(pt));
                    self.last_emitted = Some(pt);
                }
            }
        };
        emit(b.first);
        if b.count > 2 {
            if b.min_ord <= b.max_ord {
                emit(b.min_pt);
                emit(b.max_pt);
            } else {
                emit(b.max_pt);
                emit(b.min_pt);
            }
        }
        emit(b.last);
    }

    fn flush_and_break(&mut self, path: &mut Path2D) {
        self.flush_bucket(path);
        self.last_emitted = None;
    }
}

/// Analytically clip XY connecting line runs per `(x_seg, y_seg)` cell, returning `(y_seg_idx, clip_rect, path)`.
fn build_clipped_xy_cell_paths(
    data_runs: &[Vec<(f64, f64)>],
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    kind: LineConnectionKind,
    pt_offset: (f64, f64),
    plot_clip: RectPt,
) -> Vec<(usize, RectPt, Path2D)> {
    let mut out = Vec::new();
    let has_pt_offset = pt_offset.0 != 0.0 || pt_offset.1 != 0.0;
    for x_seg in &x_axis.segments {
        for (yi, y_seg) in y_axis.segments.iter().enumerate() {
            let seg_rect = segment_cell_rect(x_seg, y_seg);
            let cell_clip = if has_pt_offset { plot_clip } else { seg_rect };
            let decimate_threshold = ((seg_rect.width.max(1.0) * 4.0) as usize).max(2_048);
            for run in data_runs {
                if run.len() < 2 {
                    continue;
                }
                let mut run_path = Path2D::new();
                let mut last_pt: Option<PointPt> = None;
                let use_decimator = run.len() > decimate_threshold;
                match kind {
                    LineConnectionKind::PointToPoint => {
                        if use_decimator {
                            let mut dec = MinMaxXDecimator::new();
                            for pair in run.windows(2) {
                                let &[p0, p1] = pair else { continue };
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(p0, p1, x_seg, y_seg, pt_offset, plot_clip) {
                                    dec.push_segment(&mut run_path, c0, c1);
                                } else {
                                    dec.flush_and_break(&mut run_path);
                                }
                            }
                            dec.flush_and_break(&mut run_path);
                        } else {
                            for pair in run.windows(2) {
                                let &[p0, p1] = pair else { continue };
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(p0, p1, x_seg, y_seg, pt_offset, plot_clip) {
                                    append_clipped_segment(&mut run_path, &mut last_pt, c0, c1);
                                } else {
                                    last_pt = None;
                                }
                            }
                        }
                    }
                    LineConnectionKind::Staircase => {
                        if use_decimator {
                            let mut dec = MinMaxXDecimator::new();
                            for pair in run.windows(2) {
                                let &[p0, p1] = pair else { continue };
                                let corner = (p1.0, p0.1);
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(p0, corner, x_seg, y_seg, pt_offset, plot_clip) {
                                    dec.push_segment(&mut run_path, c0, c1);
                                } else {
                                    dec.flush_and_break(&mut run_path);
                                }
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(corner, p1, x_seg, y_seg, pt_offset, plot_clip) {
                                    dec.push_segment(&mut run_path, c0, c1);
                                } else {
                                    dec.flush_and_break(&mut run_path);
                                }
                            }
                            dec.flush_and_break(&mut run_path);
                        } else {
                            for pair in run.windows(2) {
                                let &[p0, p1] = pair else { continue };
                                let corner = (p1.0, p0.1);
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(p0, corner, x_seg, y_seg, pt_offset, plot_clip) {
                                    append_clipped_segment(&mut run_path, &mut last_pt, c0, c1);
                                } else {
                                    last_pt = None;
                                }
                                if let Some((c0, c1)) = clip_edge_with_pt_offset(corner, p1, x_seg, y_seg, pt_offset, plot_clip) {
                                    append_clipped_segment(&mut run_path, &mut last_pt, c0, c1);
                                } else {
                                    last_pt = None;
                                }
                            }
                        }
                    }
                    LineConnectionKind::MonotonicCubicSpline | LineConnectionKind::AkimaSpline => {
                        append_clipped_spline_run(
                            &mut run_path,
                            &mut last_pt,
                            run,
                            SplineCellClipCtx { x_seg, y_seg, kind, pt_offset, seg_rect, plot_clip },
                        );
                    }
                }
                if !run_path.is_empty() {
                    out.push((yi, cell_clip, run_path));
                }
            }
        }
    }
    out
}

fn append_area_polyline(path: &mut Path2D, last_pt: &mut Option<PointPt>, pts: &[PointPt]) {
    if pts.len() < 2 {
        *last_pt = None;
        return;
    }
    for pair in pts.windows(2) {
        let &[p0, p1] = pair else { continue };
        append_clipped_segment(path, last_pt, p0, p1);
    }
}

fn append_clipped_spline_area_top(
    cell_path: &mut Path2D,
    last_pt: &mut Option<PointPt>,
    run: &[(f64, f64)],
    x_seg: &ResolvedSegment,
    y_seg: &ResolvedSegment,
    kind: LineConnectionKind,
    seg_rect: RectPt,
) {
    if let Some(proj) = project_run_unclamped_for_spline(run, x_seg, y_seg, (0.0, 0.0))
        && let Some(raw_path) = build_connecting_path(&proj, kind)
    {
        let mut cur: Option<PointPt> = None;
        for cmd in raw_path.commands {
            match cmd {
                PathCmd::MoveTo(p) => {
                    cur = Some(p);
                    *last_pt = None;
                }
                PathCmd::LineTo(to) => {
                    if let Some(from) = cur {
                        let pts = clip_point_segment_for_area_top(from, to, seg_rect);
                        append_area_polyline(cell_path, last_pt, &pts);
                    }
                    cur = Some(to);
                }
                PathCmd::CubicTo { c1, c2, to } => {
                    if let Some(from) = cur {
                        if point_inside_rect(from, seg_rect)
                            && point_inside_rect(c1, seg_rect)
                            && point_inside_rect(c2, seg_rect)
                            && point_inside_rect(to, seg_rect)
                        {
                            let same_start = last_pt.is_some_and(|prev| (prev.x - from.x).abs() <= 1e-4 && (prev.y - from.y).abs() <= 1e-4);
                            if !same_start {
                                cell_path.commands.push(PathCmd::MoveTo(from));
                            }
                            cell_path.commands.push(PathCmd::CubicTo { c1, c2, to });
                            *last_pt = Some(to);
                        } else {
                            const STEPS: usize = 24;
                            let mut prev_s = from;
                            for step in 1..=STEPS {
                                let t = (step as f64) / (STEPS as f64);
                                let next_s = eval_cubic(from, c1, c2, to, t);
                                let pts = clip_point_segment_for_area_top(prev_s, next_s, seg_rect);
                                append_area_polyline(cell_path, last_pt, &pts);
                                prev_s = next_s;
                            }
                        }
                    }
                    cur = Some(to);
                }
                PathCmd::QuadTo { to, .. } => {
                    cur = Some(to);
                }
                PathCmd::Close => {}
            }
        }
        return;
    }

    for pair in run.windows(2) {
        let &[p0, p1] = pair else { continue };
        let pts = clip_edge_for_area_top(p0, p1, x_seg, y_seg);
        append_area_polyline(cell_path, last_pt, &pts);
    }
}

/// Build per-cell area-fill upper boundary paths by clipping each run to the cell's X interval
/// and clamping its Y trajectory to the cell's Y interval (so an entirely off-scale upper curve
/// still produces the visible filled polygon between the baseline and the plot border).
fn build_clipped_xy_area_cell_paths(
    data_runs: &[Vec<(f64, f64)>],
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    kind: LineConnectionKind,
    pt_offset: (f64, f64),
    plot_clip: RectPt,
) -> Vec<(usize, RectPt, Path2D)> {
    let mut out = Vec::new();
    let has_pt_offset = pt_offset.0 != 0.0 || pt_offset.1 != 0.0;
    for x_seg in &x_axis.segments {
        for (yi, y_seg) in y_axis.segments.iter().enumerate() {
            let seg_rect = segment_cell_rect(x_seg, y_seg);
            let cell_clip = if has_pt_offset { plot_clip } else { seg_rect };
            for run in data_runs {
                if run.len() < 2 {
                    continue;
                }
                let mut run_path = Path2D::new();
                let mut last_pt: Option<PointPt> = None;
                match kind {
                    LineConnectionKind::PointToPoint => {
                        for pair in run.windows(2) {
                            let &[p0, p1] = pair else { continue };
                            let pts = clip_edge_for_area_top(p0, p1, x_seg, y_seg);
                            append_area_polyline(&mut run_path, &mut last_pt, &pts);
                        }
                    }
                    LineConnectionKind::Staircase => {
                        for pair in run.windows(2) {
                            let &[p0, p1] = pair else { continue };
                            let corner = (p1.0, p0.1);
                            let pts0 = clip_edge_for_area_top(p0, corner, x_seg, y_seg);
                            append_area_polyline(&mut run_path, &mut last_pt, &pts0);
                            let pts1 = clip_edge_for_area_top(corner, p1, x_seg, y_seg);
                            append_area_polyline(&mut run_path, &mut last_pt, &pts1);
                        }
                    }
                    LineConnectionKind::MonotonicCubicSpline | LineConnectionKind::AkimaSpline => {
                        append_clipped_spline_area_top(&mut run_path, &mut last_pt, run, x_seg, y_seg, kind, seg_rect);
                    }
                }
                if !run_path.is_empty() {
                    out.push((yi, cell_clip, run_path));
                }
            }
        }
    }
    out
}

fn build_area_polygon_from_path(mut top_path: Path2D, baseline_py: f64) -> Option<Path2D> {
    // Skip degenerate polygons where the entire clamped boundary coincides with the baseline
    // (e.g. both the curve and baseline lie on the same side outside this Y segment).
    let has_visible_height = top_path.commands.iter().any(|cmd| match *cmd {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => (p.y - baseline_py).abs() > 1e-6,
        PathCmd::QuadTo { control, to } => (control.y - baseline_py).abs() > 1e-6 || (to.y - baseline_py).abs() > 1e-6,
        PathCmd::CubicTo { c1, c2, to } => {
            (c1.y - baseline_py).abs() > 1e-6 || (c2.y - baseline_py).abs() > 1e-6 || (to.y - baseline_py).abs() > 1e-6
        }
        PathCmd::Close => false,
    });
    if !has_visible_height {
        return None;
    }
    // Convert interior MoveTo commands (from clipped peak exit/re-entry) into LineTo along the border
    // so the area under an off-scale peak remains continuously filled to the plot boundary.
    let mut seen_first = false;
    for cmd in &mut top_path.commands {
        if let PathCmd::MoveTo(p) = *cmd {
            if seen_first {
                *cmd = PathCmd::LineTo(p);
            } else {
                seen_first = true;
            }
        }
    }
    let (first, last) = path_start_and_end(&top_path)?;
    top_path.commands.push(PathCmd::LineTo(PointPt::new(last.x, baseline_py)));
    top_path.commands.push(PathCmd::LineTo(PointPt::new(first.x, baseline_py)));
    top_path.commands.push(PathCmd::Close);
    Some(top_path)
}

pub(super) fn build_connecting_path(run: &[PointPt], kind: LineConnectionKind) -> Option<Path2D> {
    let [first, rest @ ..] = run else {
        return None;
    };
    if rest.is_empty() {
        return None;
    }
    let mut commands = Vec::with_capacity(run.len() * 2);
    match kind {
        LineConnectionKind::PointToPoint => {
            commands.push(PathCmd::MoveTo(*first));
            for &p in rest {
                commands.push(PathCmd::LineTo(p));
            }
        }
        LineConnectionKind::Staircase => {
            commands.push(PathCmd::MoveTo(*first));
            for win in run.windows(2) {
                let &[p0, p1] = win else { continue };
                commands.push(PathCmd::LineTo(PointPt::new(p1.x, p0.y)));
                commands.push(PathCmd::LineTo(p1));
            }
        }
        LineConnectionKind::MonotonicCubicSpline => {
            append_hermite_path(&mut commands, run, false);
        }
        LineConnectionKind::AkimaSpline => {
            append_hermite_path(&mut commands, run, true);
        }
    }
    Some(Path2D { commands })
}

fn path_start_and_end(path: &Path2D) -> Option<(PointPt, PointPt)> {
    let first = match path.commands.first()? {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::QuadTo { to: p, .. } | PathCmd::CubicTo { to: p, .. } => *p,
        PathCmd::Close => return None,
    };
    let last = path.commands.iter().rev().find_map(|cmd| match cmd {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::QuadTo { to: p, .. } | PathCmd::CubicTo { to: p, .. } => Some(*p),
        PathCmd::Close => None,
    })?;
    Some((first, last))
}

/// Append a `MoveTo` + cubic Hermite spline segments (Fritsch & Carlson, *SIAM J. Numer. Anal.*
/// 17(2):238–246, 1980; Akima, *J. ACM* 17(4):589–602, 1970).
///
/// Supports strictly increasing scene `x`, strictly decreasing scene `x` (reversed X axes), and
/// unsorted runs with distinct `x` coordinates. Falls back deterministically to straight `LineTo`
/// segments when `n == 2` or when any two points have tied scene `x` (`|dx| <= 1e-9`).
fn append_hermite_path(commands: &mut Vec<PathCmd>, pts: &[PointPt], use_akima: bool) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    if let &[p0, p1] = pts {
        commands.push(PathCmd::MoveTo(p0));
        commands.push(PathCmd::LineTo(p1));
        return;
    }

    if pts.windows(2).all(|w| matches!(w, [a, b] if b.x > a.x + 1e-9)) {
        let tangents = compute_spline_slopes_increasing(pts, use_akima);
        emit_cubic_hermite_run(commands, pts, &tangents);
        return;
    }

    if pts.windows(2).all(|w| matches!(w, [a, b] if b.x < a.x - 1e-9)) {
        let rev_pts: Vec<PointPt> = pts.iter().copied().rev().collect();
        let mut tangents = compute_spline_slopes_increasing(&rev_pts, use_akima);
        tangents.reverse();
        emit_cubic_hermite_run(commands, pts, &tangents);
        return;
    }

    let mut sorted = pts.to_vec();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x));
    if sorted.windows(2).all(|w| matches!(w, [a, b] if b.x > a.x + 1e-9)) {
        let tangents = compute_spline_slopes_increasing(&sorted, use_akima);
        emit_cubic_hermite_run(commands, &sorted, &tangents);
    } else if let [first, rest @ ..] = pts {
        commands.push(PathCmd::MoveTo(*first));
        for &p in rest {
            commands.push(PathCmd::LineTo(p));
        }
    }
}

fn compute_spline_slopes_increasing(pts: &[PointPt], use_akima: bool) -> Vec<f64> {
    if use_akima { akima_slopes(pts) } else { fritsch_carlson_slopes(pts) }
}

fn emit_cubic_hermite_run(commands: &mut Vec<PathCmd>, pts: &[PointPt], tangents: &[f64]) {
    let Some(&first) = pts.first() else {
        return;
    };
    commands.push(PathCmd::MoveTo(first));
    for i in 0..(pts.len().saturating_sub(1)) {
        let (Some(&p0), Some(&p1), Some(&m0), Some(&m1)) = (pts.get(i), pts.get(i + 1), tangents.get(i), tangents.get(i + 1)) else {
            continue;
        };
        let dx = p1.x - p0.x;
        let c1 = PointPt::new(p0.x + dx / 3.0, p0.y + m0 * dx / 3.0);
        let c2 = PointPt::new(p1.x - dx / 3.0, p1.y - m1 * dx / 3.0);
        commands.push(PathCmd::CubicTo { c1, c2, to: p1 });
    }
}

fn fritsch_carlson_slopes(pts: &[PointPt]) -> Vec<f64> {
    let n = pts.len();
    if n < 2 {
        return vec![0.0; n];
    }
    let delta: Vec<f64> = pts
        .windows(2)
        .filter_map(|w| match w {
            [p0, p1] => {
                let dx = (p1.x - p0.x).max(1e-9);
                Some((p1.y - p0.y) / dx)
            }
            _ => None,
        })
        .collect();
    let mut m = vec![0.0; n];
    if let (Some(first_m), Some(&first_d)) = (m.first_mut(), delta.first()) {
        *first_m = first_d;
    }
    if let (Some(last_m), Some(&last_d)) = (m.last_mut(), delta.last()) {
        *last_m = last_d;
    }
    for i in 1..(n - 1) {
        let (Some(&d_prev), Some(&d_cur)) = (delta.get(i - 1), delta.get(i)) else { continue };
        let Some(slot) = m.get_mut(i) else { continue };
        if d_prev * d_cur <= 0.0 {
            *slot = 0.0;
        } else if let (Some(&p_prev), Some(&p_cur), Some(&p_next)) = (pts.get(i - 1), pts.get(i), pts.get(i + 1)) {
            let h0 = p_cur.x - p_prev.x;
            let h1 = p_next.x - p_cur.x;
            let w1 = 2.0 * h1 + h0;
            let w2 = h1 + 2.0 * h0;
            *slot = (w1 + w2) / (w1 / d_prev + w2 / d_cur);
        }
    }
    // Enforce Fritsch-Carlson overshoot cap
    for (i, &d) in delta.iter().enumerate() {
        let Some([mi, mi1]) = m.get_mut(i..=i + 1) else { continue };
        if d.abs() < 1e-12 {
            *mi = 0.0;
            *mi1 = 0.0;
        } else {
            let alpha = *mi / d;
            let beta = *mi1 / d;
            let sq = alpha * alpha + beta * beta;
            if sq > 9.0 {
                let tau = 3.0 / sq.sqrt();
                *mi = tau * alpha * d;
                *mi1 = tau * beta * d;
            }
        }
    }
    m
}

fn akima_slopes(pts: &[PointPt]) -> Vec<f64> {
    let n = pts.len();
    if n < 2 {
        return vec![0.0; n];
    }
    let m_len = n - 1;
    let mut s = Vec::with_capacity(m_len + 4);
    s.push(0.0);
    s.push(0.0);
    for win in pts.windows(2) {
        if let &[p0, p1] = win {
            let dx = (p1.x - p0.x).max(1e-9);
            s.push((p1.y - p0.y) / dx);
        }
    }
    s.push(0.0);
    s.push(0.0);
    // Boundary chord extensions per Akima (1970)
    let s_at = |buf: &[f64], idx: usize| buf.get(idx).copied().unwrap_or(0.0);
    let s1 = 2.0 * s_at(&s, 2) - s_at(&s, 3.min(m_len + 1));
    if let Some(slot) = s.get_mut(1) {
        *slot = s1;
    }
    let s0 = 2.0 * s1 - s_at(&s, 2);
    if let Some(slot) = s.first_mut() {
        *slot = s0;
    }
    let sm2 = 2.0 * s_at(&s, m_len + 1) - s_at(&s, m_len.max(2));
    if let Some(slot) = s.get_mut(m_len + 2) {
        *slot = sm2;
    }
    let sm3 = 2.0 * sm2 - s_at(&s, m_len + 1);
    if let Some(slot) = s.get_mut(m_len + 3) {
        *slot = sm3;
    }

    let mut out = vec![0.0; n];
    for (slot, win) in out.iter_mut().zip(s.windows(4)) {
        let &[sm2_v, sm1_v, s0_v, sp1_v] = win else { continue };
        let w1 = (sp1_v - s0_v).abs();
        let w2 = (sm1_v - sm2_v).abs();
        let denom = w1 + w2;
        *slot = if denom > 1e-12 { (w1 * sm1_v + w2 * s0_v) / denom } else { 0.5 * (sm1_v + s0_v) };
    }
    out
}
