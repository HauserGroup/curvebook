//! XY scatter, bar, area, replicate trajectory, spline interpolation, and error-bar series compilation.

use curvebook_doc::{
    AxisSpec, DataSheet, ErrorBarMetric, ErrorBarSpec, FramePreset, GraphSheet, GraphSpec, GraphicalDataObject, GroupedArrangement,
    LineConnectionKind, ProjectDocument, ReplicateLineMode, SeriesSpec, SheetId, SubcolumnMode, SummaryMeasure, TableArchetype, XColumnMode, XyTable,
};
use curvebook_math::AxisScale;
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};

use super::distribution::{DistributionOverlayMeta, render_distribution_overlay, resolve_direct_distribution_meta};
use super::fit_overlay::{FittedOverlayData, OverlayDrawTarget, render_fitted_curve_overlay, resolve_fitted_overlay};
pub(super) use super::series_paths::build_connecting_path;
use super::series_paths::{build_area_polygon_from_path, build_clipped_xy_area_cell_paths, build_clipped_xy_cell_paths};
use super::{
    AxisErrorTarget, ChromeAxes, SegmentedAxis, YTickMarginLayout, configure_plot_rect_for_y_ticks, emit_directional_error_bar,
    estimate_y_preview_span, format_point_value, is_log_like, preview_y_ticks_for_axis, primary_info_sheet_id, render_cartesian_chrome_full,
    render_legend_and_annotations_with_offset, resolve_data_sheet, stroke_with_dash, summarize_xy_subcells,
};
use crate::markers::{MarkerSizingMode, emit_marker, emit_marker_with_mode};
use crate::scales::scale_transform;
use crate::scene::{
    ChartError, ChartScene, ChartWarning, FillPaint, PathCmd, PlottedPointMeta, PointPt, RectPt, ScenePrimitive, SourceCellId, StrokePaint,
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
    omitted_small_n_rows: std::collections::HashSet<usize>,
    excluded_points: Vec<(f64, f64)>,
    has_x_err: bool,
    has_y_err: bool,
    summarizes_replicates_unit: &'static str,
    declared_ratio: bool,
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
            curvebook_doc::ResultStatus::FrozenStale => {
                warnings.push(ChartWarning::new(
                    "frozen_stale_source_result",
                    format!("frozen source result sheet '{sheet_id}' is stale and has no analyzable snapshot; derived data omitted"),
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

#[doc(hidden)]
pub fn compile_xy_graph_with_options_and_typography(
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
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let info_id = primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
    let all_legend_labels = collect_xy_legend_labels(&graph.spec, &extracted);
    let legend_reserve = crate::scales::auto_legend_reserve(
        &graph.spec.legend,
        all_legend_labels.iter().map(String::as_str),
        doc,
        info_id,
        crate::scales::LegendReserveCanvas { canvas_w_pt: scene.width_pt, canvas_h_pt: scene.height_pt, has_y2, style: Some(style) },
        typography,
    );
    let fit_summary_w =
        crate::fit_summary::reserved_adjacent_fit_summary_width_pt(graph, doc, scene.width_pt, has_y2, &options.fit_summary, typography);
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let (x_vals, mut y_vals, mut y2_vals) = collect_xy_domain_values(&graph.spec, &extracted);
    let mut has_bar_y = false;
    let mut has_bar_y2 = false;
    for s in &graph.spec.series {
        if !s.show_raw_data {
            continue;
        }
        let ratio = crate::xy::sheet_declares_ratio(doc, &s.source_sheet_id);
        let anchor_opt = match &s.gdo {
            GraphicalDataObject::BarWithReplicates { .. } => Some(if ratio { 1.0 } else { 0.0 }),
            GraphicalDataObject::ScatterAndLine { area_fill: Some(af), .. } if !legacy_v1 => {
                if af.baseline_y == 0.0 {
                    Some(if ratio { 1.0 } else { 0.0 })
                } else {
                    af.baseline_y.is_finite().then_some(af.baseline_y)
                }
            }
            _ => None,
        };
        if let Some(anchor) = anchor_opt {
            if anchor == 0.0 {
                if s.bind_to_right_y2 {
                    has_bar_y2 = true;
                } else {
                    has_bar_y = true;
                }
            } else if s.bind_to_right_y2 {
                y2_vals.push(anchor);
            } else {
                y_vals.push(anchor);
            }
        }
    }
    let y_headroom = crate::scales::DEFAULT_AUTORANGE_HEADROOM.default_xy_top_headroom_frac;

    let (y_prev_bot, y_prev_top) = estimate_y_preview_span(graph, scene, 0.0);
    let y_preview_axis = SegmentedAxis::build_with_legacy_v1_mode(
        &graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        (y_prev_bot, y_prev_top),
        &y_vals,
        has_bar_y,
        y_headroom,
        legacy_v1,
    );
    let y_preview_ticks = preview_y_ticks_for_axis(graph, doc, &y_preview_axis, typography);
    configure_plot_rect_for_y_ticks(
        graph,
        Some(doc),
        scene,
        &YTickMarginLayout { has_y2, legend_reserve, fit_summary_w_pt: fit_summary_w, y_ticks: &y_preview_ticks, ..Default::default() },
        typography,
    );
    if graph.spec.aspect_mode != curvebook_doc::AspectMode::Auto {
        let r0 = scene.plot_rect_pt;
        let x_pre = SegmentedAxis::build_with_legacy_v1_mode(
            &graph.spec.x_axis,
            crate::scales::AxisOrientation::Horizontal,
            (r0.x, r0.right()),
            &x_vals,
            false,
            0.0,
            legacy_v1,
        );
        let x_span = crate::cartesian::axis_aspect_span(&x_pre);
        let y_span = crate::cartesian::axis_aspect_span(&y_preview_axis);
        scene.plot_rect_pt = crate::cartesian::apply_aspect_mode_to_plot_rect(r0, graph.spec.aspect_mode, x_span, y_span);
    }

    let r = scene.plot_rect_pt;
    let x_axis = SegmentedAxis::build_with_legacy_v1_mode(
        &graph.spec.x_axis,
        crate::scales::AxisOrientation::Horizontal,
        (r.x, r.right()),
        &x_vals,
        false,
        0.0,
        legacy_v1,
    );
    let y_axis = SegmentedAxis::build_with_legacy_v1_mode(
        &graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        (r.bottom(), r.y),
        &y_vals,
        has_bar_y,
        y_headroom,
        legacy_v1,
    );
    let y2_axis = if has_y2 {
        let y2_spec = graph.spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Y2"));
        let source = if y2_vals.is_empty() { &y_vals } else { &y2_vals };
        Some(SegmentedAxis::build_with_legacy_v1_mode(
            &y2_spec,
            crate::scales::AxisOrientation::Vertical,
            (r.bottom(), r.y),
            source,
            has_bar_y2,
            y_headroom,
            legacy_v1,
        ))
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
        let group_id = crate::cartesian::series_group_id(idx, &data.label);
        scene.with_group(group_id, |scene| {
            render_xy_series(scene, &graph.spec, &style, &override_idx, series_spec, data, (&x_axis, target_y));
        });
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

    let legend_items = build_xy_legend_items(&graph.spec, &extracted, &style);
    scene.legend_entries = legend_items.clone();
    let suppress_panel_legend = crate::scene::active_layout_overrides().suppress_panel_legend;
    let direct_placed = if !has_y2 && !suppress_panel_legend {
        collect_xy_direct_label_candidates(&graph.spec, &extracted, legend_items.len(), &x_axis, &y_axis, y2_axis.as_ref()).is_some_and(
            |candidates| {
                crate::scales::direct_labels::try_place_and_render_direct_labels(scene, &graph.spec, doc, info_id, &style, &candidates, typography)
            },
        )
    } else {
        false
    };

    let effective_legend_items: &[crate::scales::LegendEntry] = if direct_placed || suppress_panel_legend { &[] } else { &legend_items };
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

fn xy_series_shows_in_legend(graph_spec: &GraphSpec, spec: &SeriesSpec, data: &ExtractedXySeries) -> bool {
    let draws_anything = spec.show_raw_data || data.fitted_overlay.is_some() || data.direct_distribution.is_some();
    let explicit_empty = spec.legend_label.as_ref().is_some_and(|s| s.trim().is_empty());
    let lone_default_placeholder = !matches!(graph_spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1)
        && graph_spec.series.len() == 1
        && graph_spec.legend.position_pt.is_none()
        && spec.legend_label.is_none()
        && matches!(data.label.trim(), "" | "A");
    draws_anything && !explicit_empty && !lone_default_placeholder && !data.label.trim().is_empty()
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
        if !xy_series_shows_in_legend(spec, series_spec, data) {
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
        spec.series.iter().zip(extracted.iter()).filter(|(s, d)| xy_series_shows_in_legend(spec, s, d)).map(|(_, d)| d.label.clone()).collect();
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

fn xy_overlay_band_swatch(fitted_overlay: Option<&FittedOverlayData>, curve_color: Rgba8, legacy_v1: bool) -> (Option<Rgba8>, Option<LineDashStyle>) {
    if legacy_v1 {
        return (None, None);
    }
    let Some(ov) = fitted_overlay.filter(|ov| ov.curve.converged && ov.distribution.is_none()) else {
        return (None, None);
    };
    let has_ci = ov.spec.show_confidence_band
        && ov
            .curve
            .points
            .iter()
            .filter(|p| p.x.is_finite() && p.y.is_finite() && p.ci_lower.is_some_and(f64::is_finite) && p.ci_upper.is_some_and(f64::is_finite))
            .count()
            >= 2;
    let has_pred = ov.spec.show_prediction_band
        && ov
            .curve
            .points
            .iter()
            .filter(|p| p.x.is_finite() && p.y.is_finite() && p.pred_lower.is_some_and(f64::is_finite) && p.pred_upper.is_some_and(f64::is_finite))
            .count()
            >= 2;
    if !has_ci && !has_pred {
        return (None, None);
    }
    if ov.spec.shaded_ribbon {
        (Some(curve_color.with_alpha(if has_ci { 68 } else { 38 })), None)
    } else {
        (Some(curve_color.with_alpha(28)), Some(if has_ci { LineDashStyle::Dashed } else { LineDashStyle::Dotted }))
    }
}

fn build_xy_legend_items(spec: &GraphSpec, extracted: &[ExtractedXySeries], style: &crate::ResolvedFigureStyle) -> Vec<crate::scales::LegendEntry> {
    let mut legend_items = Vec::new();
    let legacy_v1 = matches!(spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let series_count = spec.series.len();
    for (idx, (series_spec, data)) in spec.series.iter().zip(extracted.iter()).enumerate() {
        if !xy_series_shows_in_legend(spec, series_spec, data) {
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
        let slot_idx = series_spec.palette_slot.unwrap_or(idx);
        let marker = if is_shade_series || (is_continuous_dist && (data.direct_distribution.is_some() || !series_spec.show_raw_data)) {
            None
        } else {
            let raw = match &series_spec.gdo {
                GraphicalDataObject::ScatterAndLine { marker, .. } => *marker,
                GraphicalDataObject::AlignedDotPlot { marker, .. } => Some(*marker),
                _ => None,
            };
            raw.map(|m| style.resolve_marker_style(m, Some(slot_idx), series_spec.style_overrides))
        };
        let has_raw_line = series_spec.show_raw_data && matches!(series_spec.gdo, GraphicalDataObject::ScatterAndLine { line: Some(_), .. });
        let has_converged_fit = data.fitted_overlay.as_ref().is_some_and(|ov| ov.curve.converged);
        let fit_is_ambiguous = data.fitted_overlay.as_ref().is_some_and(|ov| ov.curve.converged && ov.curve.ambiguous);
        let line_color = if is_shade_series || is_discrete_pmf_bar {
            None
        } else if has_raw_line {
            match &series_spec.gdo {
                GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => Some(l.color),
                _ => Some(curve_color),
            }
        } else if has_converged_fit || data.direct_distribution.is_some() {
            Some(curve_color)
        } else {
            None
        };
        let raw_line_dash = if has_raw_line {
            match &series_spec.gdo {
                GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => l.dash_style,
                _ => LineDashStyle::Solid,
            }
        } else if fit_is_ambiguous {
            LineDashStyle::Dashed
        } else {
            LineDashStyle::Solid
        };
        let line_dash = crate::hatching::resolve_line_dash_style(raw_line_dash, spec.palette, slot_idx, series_count, legacy_v1);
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
        let box_fill_pattern = if shade_swatch_color.is_some() {
            curvebook_palette::FillPattern::Solid
        } else {
            crate::hatching::resolve_fill_pattern(series_spec.fill_pattern, spec.palette, slot_idx, series_count, legacy_v1)
        };
        let (band_color, band_border_dash) = xy_overlay_band_swatch(data.fitted_overlay.as_ref(), curve_color, legacy_v1);
        let entry = if let Some(fill) = swatch_fill {
            crate::scales::LegendEntry {
                label: data.label.clone(),
                swatch_color: fill,
                stroke_color: swatch_border.or(line_color),
                marker_shape: marker.map(|m| m.shape),
                marker_fill_mode: marker.map_or(curvebook_palette::MarkerFillMode::Filled, |m| m.fill_mode),
                dash_style: None,
                is_box_swatch: true,
                fill_pattern: box_fill_pattern,
                band_color,
                band_border_dash,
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
                fill_pattern: curvebook_palette::FillPattern::Solid,
                band_color,
                band_border_dash,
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
                        fill_pattern: curvebook_palette::FillPattern::Solid,
                        band_color: None,
                        band_border_dash: None,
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
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    for (idx, series_spec) in graph.spec.series.iter().enumerate() {
        let color = palette.color_at(series_spec.palette_slot.unwrap_or(idx));
        let sheet_opt = resolve_data_sheet(doc, &series_spec.source_sheet_id);
        if sheet_opt.is_none() && series_spec.source_sheet_id != graph.spec.primary_source_sheet_id {
            push_unresolved_source_warning(doc, &series_spec.source_sheet_id, false, warnings);
        }

        let mut active_x_rows = Vec::new();
        let mut points = Vec::new();
        let mut replicates = Vec::new();
        let mut omitted_small_n_rows = std::collections::HashSet::new();
        let mut excluded_points = Vec::new();
        let mut fallback_label = format!("Series {}", idx + 1);
        let has_x_err = series_spec.x_error_bars.is_some();
        let has_y_err = series_spec.y_error_bars.is_some();
        let mut summarizes_replicates_unit = "observations";

        let sheet_id = sheet_opt.map_or_else(|| series_spec.source_sheet_id.clone(), |s| s.id.clone());
        if let Some(sheet) = sheet_opt
            && let TableArchetype::Xy(xy) = &sheet.archetype
        {
            if let Some(ds) = xy.data_sets.get(series_spec.data_set_index) {
                fallback_label = ds.title.clone();
                if has_y_err && matches!(xy.y_subcolumn_mode, SubcolumnMode::RawReplicates(n) if n > 1) {
                    summarizes_replicates_unit =
                        if series_spec.y_error_bars.is_some_and(|e| e.metric == ErrorBarMetric::InterquartileRange) { "medians" } else { "means" };
                }
                if series_spec.show_raw_data || series_spec.regression_overlay.is_none() {
                    extract_xy_table_series(
                        xy,
                        (series_spec, legacy_v1),
                        &mut active_x_rows,
                        &mut points,
                        XyReplicateSink { replicates: &mut replicates, omitted_small_n_rows: &mut omitted_small_n_rows },
                        &mut excluded_points,
                        warnings,
                    );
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
            } else if ov.curve.ambiguous {
                label_tags.push("Ambiguous");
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
        let declared_ratio = crate::xy::sheet_declares_ratio(doc, &sheet_id);
        out.push(ExtractedXySeries {
            series_index: idx,
            sheet_id,
            col_index: series_spec.data_set_index,
            active_x_rows,
            points,
            replicates,
            omitted_small_n_rows,
            excluded_points,
            has_x_err,
            has_y_err,
            summarizes_replicates_unit,
            declared_ratio,
            label,
            default_color: color,
            fitted_overlay,
            direct_distribution,
            rout_outliers,
        });
    }
    out
}

struct XyReplicateSink<'a> {
    replicates: &'a mut Vec<(f64, f64, usize, usize)>,
    omitted_small_n_rows: &'a mut std::collections::HashSet<usize>,
}

fn extract_xy_table_series(
    xy: &XyTable,
    (series_spec, legacy_v1): (&SeriesSpec, bool),
    active_x_rows: &mut Vec<(usize, f64)>,
    points: &mut Vec<XyDatum>,
    XyReplicateSink { replicates, omitted_small_n_rows }: XyReplicateSink<'_>,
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
        let Some((xc, xlo, xhi)) = extract_xy_x_row(xy, row, x_submode, series_spec.x_error_bars.as_ref(), legacy_v1, warnings) else {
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
        let row_omitted_small_n = !y_presummarized
            && series_spec.y_error_bars.as_ref().is_some_and(|eb| {
                let n = subcells.iter().filter(|c| c.active_number().is_some()).count();
                n >= 2 && crate::xy::should_omit_default_xy_small_n_error_bar(eb, n, legacy_v1)
            });
        if row_omitted_small_n {
            omitted_small_n_rows.insert(row);
        }
        if keep_replicates || row_omitted_small_n {
            for (subcol, cell) in subcells.iter().enumerate() {
                if let Some(yv) = cell.active_number() {
                    replicates.push((xc, yv, row, subcol));
                }
            }
        }
        if let Some((yc, ylo, yhi)) =
            summarize_xy_subcells(xy.y_subcolumn_mode, subcells, y_summary, series_spec.y_error_bars.as_ref(), legacy_v1, warnings)
        {
            points.push(XyDatum { row, x_center: xc, x_lo: xlo, x_hi: xhi, y_center: yc, y_lo: ylo, y_hi: yhi });
        }
    }
}

fn extract_xy_x_row(
    xy: &XyTable,
    row: usize,
    x_submode: SubcolumnMode,
    x_err: Option<&ErrorBarSpec>,
    legacy_v1: bool,
    warnings: &mut Vec<ChartWarning>,
) -> Option<(f64, f64, f64)> {
    if matches!(xy.x_mode, XColumnMode::Numbers { .. }) && (x_submode.is_pre_summarized() || matches!(x_submode, SubcolumnMode::RawReplicates(_))) {
        let cells = xy.x_cells.get(row)?;
        summarize_xy_subcells(x_submode, cells, SummaryMeasure::Mean, x_err, legacy_v1, warnings)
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
    let x_has_log_segment = spec.x_axis.segments.iter().any(|s| is_log_like(s.scale));
    for (s_spec, item) in spec.series.iter().zip(extracted.iter()) {
        let target_y = if s_spec.bind_to_right_y2 { &mut y2_vals } else { &mut y_vals };
        let dx = series_data_x_offset(s_spec);
        let mut series_min_pos_raw_x = f64::INFINITY;
        if s_spec.show_raw_data {
            for pt in &item.points {
                let xc = pt.x_center + dx;
                x_vals.push(xc);
                if xc.is_finite() && xc > 0.0 {
                    series_min_pos_raw_x = series_min_pos_raw_x.min(xc);
                }
                if item.has_x_err {
                    let xl = pt.x_lo + dx;
                    let xh = pt.x_hi + dx;
                    x_vals.push(xl);
                    x_vals.push(xh);
                    if xl.is_finite() && xl > 0.0 {
                        series_min_pos_raw_x = series_min_pos_raw_x.min(xl);
                    }
                    if xh.is_finite() && xh > 0.0 {
                        series_min_pos_raw_x = series_min_pos_raw_x.min(xh);
                    }
                }
                target_y.push(pt.y_center);
                if item.has_y_err {
                    target_y.push(pt.y_lo);
                    target_y.push(pt.y_hi);
                }
            }
            for &(rx, ry, _, _) in &item.replicates {
                let x = rx + dx;
                x_vals.push(x);
                if x.is_finite() && x > 0.0 {
                    series_min_pos_raw_x = series_min_pos_raw_x.min(x);
                }
                target_y.push(ry);
            }
            for point in &item.rout_outliers {
                let x = point.x + dx;
                x_vals.push(x);
                if x.is_finite() && x > 0.0 {
                    series_min_pos_raw_x = series_min_pos_raw_x.min(x);
                }
                target_y.push(point.y);
            }
            if crate::should_draw_excluded_points(spec) {
                for &(ex, ey) in &item.excluded_points {
                    let x = ex + dx;
                    x_vals.push(x);
                    if x.is_finite() && x > 0.0 {
                        series_min_pos_raw_x = series_min_pos_raw_x.min(x);
                    }
                    target_y.push(ey);
                }
            }
        }
        if let Some(ov) = &item.fitted_overlay {
            if ov.distribution.is_some() {
                target_y.push(0.0);
            }
            for cp in &ov.curve.points {
                let cx = cp.x + dx;
                // Do not let synthetic curve-bridge samples in (0, min_pos_raw_x) push a log X
                // axis below the smallest measured positive dose (`R33.21`).
                if !(x_has_log_segment && series_min_pos_raw_x.is_finite() && cx > 0.0 && cx < series_min_pos_raw_x) {
                    x_vals.push(cx);
                }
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
    let baseline_y = af.baseline_y;
    let kind = line_opt.map_or(LineConnectionKind::PointToPoint, |l| l.kind);
    let area_cells = build_clipped_xy_area_cell_paths(data_runs, x_axis, y_axis, kind, (dx_pt, dy_pt), clip);
    let mut warned_log_floor = false;
    for (y_seg_idx, cell_clip, top_path) in area_cells {
        let (raw_base_py, base_clipped) = y_axis.segments.get(y_seg_idx).map_or_else(
            || {
                let (_, p, c) = y_axis.map_clamped_to_nearest(baseline_y);
                (p, c)
            },
            |seg| seg.map_clamped(baseline_y),
        );
        if base_clipped && !warned_log_floor && y_axis.segments.iter().any(|s| is_log_like(s.scale)) && baseline_y <= 0.0 {
            warned_log_floor = true;
            scene
                .warnings
                .push(ChartWarning::new("log_axis_floor_clip", format!("area fill baseline {baseline_y} clipped to segment floor on log axis")));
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

/// Fill the area between a line through `points` and `baseline`, cut to the axis segments.
#[doc(hidden)]
pub fn emit_area_under_line(scene: &mut ChartScene, points: &[(f64, f64)], axes: (&SegmentedAxis, &SegmentedAxis), baseline: f64, fill_color: Rgba8) {
    let clip = scene.plot_rect_pt;
    let fill = curvebook_doc::AreaFillSpec { baseline_y: baseline, fill_color };
    let first = scene.primitives.len();
    emit_xy_area_fill(scene, fill, None, &[points.to_vec()], axes, (0.0, 0.0), clip);
    // Start each outline on the baseline, as the scenes of saved V1 figures do.
    for prim in scene.primitives.iter_mut().skip(first) {
        if let ScenePrimitive::Path { path, .. } = prim
            && let [PathCmd::MoveTo(top), .., PathCmd::LineTo(base), PathCmd::Close] = *path.commands.as_slice()
        {
            path.commands.truncate(path.commands.len() - 2);
            path.commands.splice(0..1, [PathCmd::MoveTo(base), PathCmd::LineTo(top)]);
            path.commands.push(PathCmd::Close);
        }
    }
}

struct XyErrorBarStyle<'a> {
    series_color: Rgba8,
    legacy_v1: bool,
    clip: RectPt,
    figure_style: &'a crate::ResolvedFigureStyle,
}

fn emit_xy_error_bars(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    spec: &SeriesSpec,
    data: &ExtractedXySeries,
    axes: (&SegmentedAxis, &SegmentedAxis),
    offsets: (f64, f64, f64),
    style: XyErrorBarStyle<'_>,
) {
    let (x_axis, y_axis) = axes;
    let (dx_data, dx_pt, dy_pt) = offsets;
    let err_default = if style.legacy_v1 { Rgba8::BLACK } else { style.series_color };
    let clip = style.clip;
    let fig_style = style.figure_style;
    scene.with_group("error-bars", |scene| {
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
                    AxisErrorTarget { axis: y_axis, is_vertical: true, spec: eb, default_color: err_default, clip, style: fig_style },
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
                    AxisErrorTarget { axis: x_axis, is_vertical: false, spec: eb, default_color: err_default, clip, style: fig_style },
                );
                if let Some(added) = scene.primitives.get_mut(start_idx..) {
                    translate_primitives(added, dx_pt, 0.0);
                }
            }
        }
    });
}

fn render_xy_series(
    scene: &mut ChartScene,
    graph_spec: &GraphSpec,
    style: &crate::ResolvedFigureStyle,
    override_idx: &crate::PointOverrideIndex<'_>,
    spec: &SeriesSpec,
    data: &ExtractedXySeries,
    axes: (&SegmentedAxis, &SegmentedAxis),
) {
    let declared_ratio = data.declared_ratio;
    let (x_axis, y_axis) = axes;
    let clip = scene.plot_rect_pt;
    let is_bar = matches!(spec.gdo, GraphicalDataObject::BarWithReplicates { .. });
    let series_pos = graph_spec.series.iter().position(|s| std::ptr::eq(s, spec)).unwrap_or(spec.data_set_index);
    let slot_idx = spec.palette_slot.unwrap_or(series_pos);
    let (raw_marker_opt, line_opt, area_opt, is_spaghetti) = match &spec.gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, area_fill, replicate_lines } => {
            (*marker, *line, *area_fill, *replicate_lines == ReplicateLineMode::IndividualReplicateTrajectories)
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => (Some(*marker), None, None, false),
        GraphicalDataObject::BarWithReplicates { .. } => (None, None, None, false),
        _ => (Some(MarkerStyle { fill_color: data.default_color, stroke_color: data.default_color, ..MarkerStyle::default() }), None, None, false),
    };
    let marker_opt = raw_marker_opt.map(|m| style.resolve_marker_style(m, Some(slot_idx), spec.style_overrides));

    let dx_data = series_data_x_offset(spec);
    let (dx_pt, dy_pt) = series_pt_offset(spec);
    let legacy_v1 = matches!(graph_spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let series_color = crate::fit_summary::resolved_series_curve_color(spec, data.default_color);
    let fit_curve_pt = style.resolve_xy_fit_curve_pt();

    // 1. Fitted regression curve overlay & bands (always rendered even when `show_raw_data == false`)
    if let Some(ov) = &data.fitted_overlay {
        let series_count = graph_spec.series.len().max(1);
        render_fitted_curve_overlay(
            &mut scene.primitives,
            &mut scene.warnings,
            ov,
            spec,
            graph_spec.palette,
            OverlayDrawTarget { x_axis, y_axis, color: series_color, clip, dx_data, dx_pt, dy_pt, legacy_v1, fit_curve_pt, slot_idx, series_count },
        );
        if ov.distribution.is_some() && ov.spec.result_sheet_id == spec.source_sheet_id {
            return;
        }
    }

    // 1b. Direct §6.2 theoretical distribution `ResultSheet` sourced via `analyzable_data`.
    if let Some((dist_meta, dist_pts)) = &data.direct_distribution {
        let series_count = graph_spec.series.len().max(1);
        render_distribution_overlay(
            &mut scene.primitives,
            &mut scene.warnings,
            dist_pts,
            dist_meta,
            spec,
            graph_spec.palette,
            OverlayDrawTarget { x_axis, y_axis, color: series_color, clip, dx_data, dx_pt, dy_pt, legacy_v1, fit_curve_pt, slot_idx, series_count },
        );
        return;
    }

    if !spec.show_raw_data {
        return;
    }

    // 2. Collect domain-valid data runs (preserving off-scale vertices for analytic clipping),
    //    suppress off-scale markers, and count hidden points for structured warnings.
    let markers_emit_replicates =
        marker_opt.is_some() && !data.replicates.is_empty() && (spec.y_error_bars.is_none() || !data.omitted_small_n_rows.is_empty());
    let track_replicates_for_hidden = !data.replicates.is_empty() && (is_spaghetti || markers_emit_replicates);
    let CollectedXyRuns { data_runs, summary_markers, y_hidden, mut active_accounting } = collect_xy_runs_and_hidden_warnings(
        &XyRunCollectCtx { override_idx, x_axis, y_axis, offsets: (dx_data, dx_pt, dy_pt), track_replicates_for_hidden, legacy_v1 },
        spec,
        data,
        &mut scene.warnings,
    );

    // 2b. Vertical bars when series GDO is `BarWithReplicates`
    let series_count = graph_spec.series.len();
    let mut bars_emitted_points = false;
    if is_bar {
        let fill_pattern = crate::hatching::resolve_fill_pattern(spec.fill_pattern, graph_spec.palette, slot_idx, series_count, legacy_v1);
        bars_emitted_points = render_xy_bars(
            scene,
            data,
            &summary_markers,
            &y_hidden,
            &XyBarRenderCtx { override_idx, spec, y_axis, dy_pt, clip, legacy_v1, declared_ratio, fill_pattern },
        );
    }

    // 3. Area fill under connecting lines
    if let Some(mut af) = area_opt {
        if declared_ratio && af.baseline_y == 0.0 {
            af.baseline_y = 1.0;
        }
        emit_xy_area_fill(scene, af, line_opt, &data_runs, (x_axis, y_axis), (dx_pt, dy_pt), clip);
    }

    // 4. Connecting lines (either per-replicate longitudinal trajectories or summary-center polyline)
    if is_spaghetti && !data.replicates.is_empty() {
        let mut line_style = line_opt.unwrap_or(curvebook_doc::ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.25,
            color: data.default_color,
        });
        if line_opt.is_none() && !legacy_v1 {
            line_style.stroke_width_pt = style.data_line_pt;
        }
        line_style.dash_style =
            crate::hatching::resolve_line_dash_style(line_style.dash_style, graph_spec.palette, slot_idx, series_count, legacy_v1);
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
        let dash = crate::hatching::resolve_line_dash_style(line_style.dash_style, graph_spec.palette, slot_idx, series_count, legacy_v1);
        let eff_line_w = style.resolve_data_line_pt(line_style.stroke_width_pt, 1.5, spec.style_overrides.line_stroke_width_pt);
        let stroke = stroke_with_dash(line_style.color, eff_line_w, dash);
        let cell_paths = build_clipped_xy_cell_paths(&data_runs, x_axis, y_axis, line_style.kind, (dx_pt, dy_pt), clip);
        for (_, cell_clip, path) in cell_paths {
            scene.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(stroke), clip: Some(cell_clip) });
        }
    }

    // 5. Error bars (Y vertical, X horizontal) — drawn before markers so markers sit cleanly above error stems.
    emit_xy_error_bars(
        scene,
        override_idx,
        spec,
        data,
        (x_axis, y_axis),
        (dx_data, dx_pt, dy_pt),
        XyErrorBarStyle { series_color, legacy_v1, clip, figure_style: style },
    );

    let first_series_point = scene.plotted_points.len();
    // 6. Markers (either raw individual replicates when y_error_bars is None, or summarized centers)
    let mut visible_active_count = 0_usize;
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
        let scatter_start = scene.primitives.len();
        let emitted_count = emit_xy_markers(scene, data, &summary_markers, &ctx);
        visible_active_count = emitted_count;
        scene.record_scatter_layer_if_dense(graph_spec, format!("xy-scatter-{}", data.series_index), scatter_start, emitted_count, clip, Some(clip));
    } else if line_opt.is_some() && !is_spaghetti && !bars_emitted_points {
        for &(pt, row, vx, vy) in &summary_markers {
            push_xy_point_meta(scene, data, pt, 6.0, (row, 0, vx, vy));
        }
        visible_active_count = summary_markers.len();
    } else if bars_emitted_points {
        visible_active_count = summary_markers.len();
    }
    active_accounting.visible_count = visible_active_count;
    if !markers_emit_replicates && spec.y_error_bars.is_some() {
        active_accounting.visible_unit = std::borrow::Cow::Borrowed(data.summarizes_replicates_unit);
    }
    scene.record_display_accounting(active_accounting);
    emit_rout_outlier_markers(scene, data, &RoutOutlierCtx { x_axis, y_axis, first_series_point, dx_data, dx_pt, dy_pt });
    if !data.excluded_points.is_empty() {
        let mut excl_accounting =
            crate::scene::SeriesDisplayAccounting::new(data.series_index, data.label.clone(), crate::scene::DisplayLayerKind::ExcludedPoints);
        if crate::should_draw_excluded_points(graph_spec) {
            let excl_size = marker_opt.map_or(style.marker_diameter_pt, |m| m.size_pt);
            let excl_marker = crate::excluded_point_marker_style(excl_size);
            let mut hidden_excluded = 0_usize;
            for &(ex, ey) in &data.excluded_points {
                let shifted_x = ex + dx_data;
                let x_mapped = x_axis.map_value(shifted_x);
                let y_mapped = y_axis.map_value(ey);
                if let (Some((_, px)), Some((_, py))) = (x_mapped, y_mapped) {
                    emit_marker(&mut scene.primitives, PointPt::new(px + dx_pt, py + dy_pt), &excl_marker, Some(clip));
                    excl_accounting.visible_count = excl_accounting.visible_count.saturating_add(1);
                } else {
                    hidden_excluded += 1;
                    let (reason, is_zero) = classify_primary_display_miss(x_axis, y_axis, shifted_x, ey, x_mapped.is_some(), y_mapped.is_some());
                    excl_accounting.record_omission(reason, is_zero);
                }
            }
            if hidden_excluded > 0 {
                scene.warnings.push(ChartWarning::new(
                    "excluded_points_outside_axis",
                    format!("{hidden_excluded} excluded point(s) in '{}' lie outside the visible axis range", data.label),
                ));
            }
        } else {
            for _ in &data.excluded_points {
                excl_accounting.record_omission(crate::scene::DisplayOmissionReason::ExcludedHidden, false);
            }
        }
        scene.record_display_accounting(excl_accounting);
    }
}

struct XyBarRenderCtx<'a> {
    override_idx: &'a crate::PointOverrideIndex<'a>,
    spec: &'a SeriesSpec,
    y_axis: &'a SegmentedAxis,
    dy_pt: f64,
    clip: RectPt,
    legacy_v1: bool,
    declared_ratio: bool,
    fill_pattern: curvebook_palette::FillPattern,
}

fn render_xy_bars(
    scene: &mut ChartScene,
    data: &ExtractedXySeries,
    summary_markers: &[(PointPt, usize, f64, f64)],
    y_hidden: &[(f64, f64)],
    ctx: &XyBarRenderCtx<'_>,
) -> bool {
    let &XyBarRenderCtx { override_idx, spec, y_axis, dy_pt, clip, legacy_v1, declared_ratio, fill_pattern } = ctx;
    let GraphicalDataObject::BarWithReplicates { fill_color, border_color, border_width_pt, replicate_overlay, .. } = spec.gdo else {
        return false;
    };
    let bar_w_pt = if let Some(w) = spec.bar_width_override_pt.filter(|v| v.is_finite() && *v > 0.0) {
        w
    } else {
        let mut xs: Vec<f64> = summary_markers.iter().map(|m| m.0.x).chain(y_hidden.iter().map(|h| h.0)).collect();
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

    let base_data = crate::xy::resolve_quantity_baseline(y_axis, declared_ratio);
    let border = (border_width_pt.is_finite() && border_width_pt > 0.0).then(|| StrokePaint::solid(border_color, border_width_pt));

    for (bar_x, vy) in summary_markers.iter().map(|m| (m.0.x, m.3)).chain(y_hidden.iter().copied()) {
        for span in y_axis.bar_spans(base_data, vy) {
            let p0 = span.start_pt + dy_pt;
            let p1 = span.end_pt + dy_pt;
            let y0 = p0.min(p1);
            let y1 = p0.max(p1);
            let seg_clip = if dy_pt == 0.0 { y_axis.segment_clip_rect(clip, span.segment_index) } else { clip };
            let bar_rect = RectPt::new(bar_x - 0.5 * bar_w_pt, y0, bar_w_pt, (y1 - y0).max(0.5));
            crate::hatching::emit_patterned_rect(
                &mut scene.primitives,
                bar_rect,
                fill_color,
                fill_pattern,
                border,
                Some(seg_clip),
                crate::hatching::HatchMetrics::PLOT,
            );
        }
    }
    for &(pt, row, vx, vy) in summary_markers {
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
            ScenePrimitive::PopClip | ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup => {}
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

fn emit_xy_markers(scene: &mut ChartScene, data: &ExtractedXySeries, summary_markers: &[(PointPt, usize, f64, f64)], ctx: &XyMarkerCtx<'_>) -> usize {
    let mut emitted_count = 0_usize;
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
            emitted_count += 1;
        }
    } else {
        let dedup = summary_markers.len() > XY_MARKER_DEDUP_THRESHOLD;
        let mut seen_q: std::collections::HashSet<(i64, i64)> =
            if dedup { std::collections::HashSet::with_capacity(summary_markers.len().min(65_536)) } else { std::collections::HashSet::new() };
        for &(pt, row, vx, vy) in summary_markers {
            if data.omitted_small_n_rows.contains(&row) {
                let rep_size = (ctx.marker.size_pt * 0.75).max(2.5);
                let rep_start = data.replicates.partition_point(|&(_, _, rrow, _)| rrow < row);
                for &(rx, ry, rrow, subcol) in data.replicates.get(rep_start..).unwrap_or_default().iter().take_while(|&&(_, _, rrow, _)| rrow == row)
                {
                    let Some(rep_base) = ctx.override_idx.resolve_marker_for_cell(data.series_index, rrow, Some(subcol), ctx.marker) else {
                        continue;
                    };
                    let shifted_x = rx + ctx.dx_data;
                    let Some((_, px)) = ctx.x_axis.map_value(shifted_x) else {
                        continue;
                    };
                    let Some((_, py)) = ctx.y_axis.map_value(ry) else {
                        continue;
                    };
                    let rpt = PointPt::new(px + ctx.dx_pt, py + ctx.dy_pt);
                    let rep_fill = rep_base.fill_color.with_alpha(rep_base.fill_color.a.min(150));
                    let rep_stroke = if rep_base.stroke_width_pt > 0.0 { rep_base.stroke_color } else { rep_base.fill_color };
                    let rep_marker = MarkerStyle {
                        size_pt: rep_size,
                        fill_color: rep_fill,
                        stroke_color: rep_stroke,
                        stroke_width_pt: rep_base.stroke_width_pt.max(0.75),
                        ..rep_base
                    };
                    if dedup && rep_base == ctx.marker && !seen_q.insert(((rpt.x * 4.0).round() as i64, (rpt.y * 4.0).round() as i64)) {
                        continue;
                    }
                    emit_marker_with_mode(&mut scene.primitives, rpt, &rep_marker, Some(ctx.clip), ctx.marker_sizing);
                    let pt_idx = scene.plotted_points.len();
                    push_xy_point_meta(scene, data, rpt, rep_marker.size_pt, (rrow, subcol, rx, ry));
                    scene.overplotting_mitigated_points.insert(pt_idx);
                    emitted_count += 1;
                }
                let half_bar = ctx.marker.size_pt * 0.7;
                let path = vec![PathCmd::MoveTo(PointPt::new(pt.x - half_bar, pt.y)), PathCmd::LineTo(PointPt::new(pt.x + half_bar, pt.y))];
                let stroke = stroke_with_dash(ctx.marker.stroke_color, 1.5, LineDashStyle::Solid);
                scene.primitives.push(ScenePrimitive::Path {
                    path: crate::scene::Path2D { commands: path },
                    fill: None,
                    stroke: Some(stroke),
                    clip: Some(ctx.clip),
                });
                continue;
            }
            let Some(marker) = ctx.override_idx.resolve_marker_for_cell(data.series_index, row, Some(0), ctx.marker) else {
                continue;
            };
            if dedup && marker == ctx.marker && !seen_q.insert(((pt.x * 4.0).round() as i64, (pt.y * 4.0).round() as i64)) {
                continue;
            }
            emit_marker_with_mode(&mut scene.primitives, pt, &marker, Some(ctx.clip), ctx.marker_sizing);
            push_xy_point_meta(scene, data, pt, marker.size_pt, (row, 0, vx, vy));
            emitted_count += 1;
        }
    }
    emitted_count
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
            AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => "invalid_axis_coordinate",
        };
        AxisMissKind::DomainRejected(code, scale)
    } else if axis.segments.windows(2).any(|w| matches!(w, [a, b] if val > a.domain_min.max(a.domain_max) && val < b.domain_min.min(b.domain_max))) {
        AxisMissKind::BreakGap
    } else {
        AxisMissKind::OutOfRange
    }
}

fn classify_primary_display_miss(
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    x_val: f64,
    y_val: f64,
    x_ok: bool,
    y_ok: bool,
) -> (crate::scene::DisplayOmissionReason, bool) {
    use crate::scene::DisplayOmissionReason as R;

    let x_miss = (!x_ok).then(|| (x_val, classify_axis_miss(x_axis, x_val)));
    let y_miss = (!y_ok).then(|| (y_val, classify_axis_miss(y_axis, y_val)));
    let mut best: Option<(u8, R)> = None;
    let mut is_zero_on_log = false;
    for (axis, miss_opt) in [(x_axis, x_miss), (y_axis, y_miss)] {
        let Some((val, miss)) = miss_opt else { continue };
        let (prio, reason) = match miss {
            AxisMissKind::DomainRejected(_, _) if !val.is_finite() => (0, R::NonFinite),
            AxisMissKind::DomainRejected("non_positive_on_log_axis", _) => {
                if val == 0.0 && !axis.segments.iter().any(|s| s.zero_dose_anchor) {
                    is_zero_on_log = true;
                }
                (1, R::NonPositiveOnLogAxis)
            }
            AxisMissKind::DomainRejected(_, _) => (2, R::OutOfScaleDomain),
            AxisMissKind::BreakGap => (3, R::AxisBreakGap),
            AxisMissKind::OutOfRange => (4, R::FrameClipped),
        };
        if best.is_none_or(|(p, _)| prio < p) {
            best = Some((prio, reason));
        }
    }
    let reason = best.map_or(R::FrameClipped, |(_, r)| r);
    (reason, reason == R::NonPositiveOnLogAxis && is_zero_on_log)
}

#[derive(Default)]
struct XyHiddenTracker {
    out_of_range_count: usize,
    break_gap_count: usize,
    omitted_zero_x_on_log_count: usize,
    domain_rejections: Vec<(&'static str, &'static str, AxisScale, usize)>,
    structured: Option<crate::scene::SeriesDisplayAccounting>,
}

impl XyHiddenTracker {
    fn new(series_index: usize, series_label: &str) -> Self {
        Self {
            structured: Some(crate::scene::SeriesDisplayAccounting::new(series_index, series_label, crate::scene::DisplayLayerKind::ActivePoints)),
            ..Self::default()
        }
    }

    fn record_point_hidden(&mut self) {
        if let Some(acc) = &mut self.structured {
            acc.record_omission(crate::scene::DisplayOmissionReason::PointHidden, false);
        }
    }

    fn record_domain_rejection(&mut self, code: &'static str, axis_label: &'static str, scale: AxisScale) {
        if let Some(entry) = self.domain_rejections.iter_mut().find(|e| e.0 == code && e.1 == axis_label) {
            entry.3 += 1;
        } else {
            self.domain_rejections.push((code, axis_label, scale, 1));
        }
    }

    fn record_miss(&mut self, x_axis: &SegmentedAxis, y_axis: &SegmentedAxis, x_val: f64, y_val: f64, x_ok: bool, y_ok: bool) {
        if let Some(acc) = &mut self.structured {
            let (reason, is_zero) = classify_primary_display_miss(x_axis, y_axis, x_val, y_val, x_ok, y_ok);
            acc.record_omission(reason, is_zero);
        }
        let x_miss = (!x_ok).then(|| classify_axis_miss(x_axis, x_val));
        let y_miss = (!y_ok).then(|| classify_axis_miss(y_axis, y_val));

        let mut recorded_domain = false;
        if let Some(AxisMissKind::DomainRejected(code, scale)) = x_miss {
            self.record_domain_rejection(code, "X", scale);
            if code == "non_positive_on_log_axis" && x_val == 0.0 && !x_axis.segments.iter().any(|s| s.zero_dose_anchor) {
                self.omitted_zero_x_on_log_count += 1;
            }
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
            let mut msg = format!("omitted {count} {axis_label} coordinate(s) in '{series_label}' outside {scale:?} axis domain");
            if code == "non_positive_on_log_axis" && axis_label == "X" && self.omitted_zero_x_on_log_count > 0 {
                msg.push_str(&format!(
                    " ({} exact X = 0 value(s) omitted; enable a broken zero-dose axis to display dose 0)",
                    self.omitted_zero_x_on_log_count
                ));
            }
            warnings.push(ChartWarning::new(code, msg));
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

struct CollectedXyRuns {
    data_runs: Vec<Vec<(f64, f64)>>,
    summary_markers: Vec<(PointPt, usize, f64, f64)>,
    /// X position and value of points that only the Y axis hides; a bar may still be partly visible.
    y_hidden: Vec<(f64, f64)>,
    active_accounting: crate::scene::SeriesDisplayAccounting,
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
    let mut y_hidden: Vec<(f64, f64)> = Vec::new();
    let mut hidden_tracker = XyHiddenTracker::new(data.series_index, &data.label);

    let mut process_point = |pt: &XyDatum,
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
        } else {
            if let Some((_, px)) = x_mapped {
                y_hidden.push((px + dx_pt, pt.y_center));
            }
            if !track_replicates_for_hidden {
                hidden_tracker.record_miss(x_axis, y_axis, shifted_x, pt.y_center, x_mapped.is_some(), y_mapped.is_some());
            }
        }
    };

    if legacy_v1 || data.active_x_rows.is_empty() {
        for pt in &data.points {
            if is_xy_summary_row_hidden(override_idx, spec, data, pt.row) {
                if !legacy_v1 {
                    flush_data_run(&mut current_data_run, &mut data_runs);
                }
                if !track_replicates_for_hidden {
                    hidden_tracker.record_point_hidden();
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
                if !track_replicates_for_hidden {
                    hidden_tracker.record_point_hidden();
                }
                continue;
            }
            process_point(pt, &mut current_data_run, &mut data_runs, &mut summary_markers, &mut hidden_tracker);
        }
    }
    flush_data_run(&mut current_data_run, &mut data_runs);

    if track_replicates_for_hidden {
        for &(rx, ry, row, subcol) in &data.replicates {
            if override_idx.is_point_hidden(data.series_index, row, Some(subcol)) {
                hidden_tracker.record_point_hidden();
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
    let active_accounting = hidden_tracker
        .structured
        .unwrap_or_else(|| crate::scene::SeriesDisplayAccounting::new(data.series_index, &data.label, crate::scene::DisplayLayerKind::ActivePoints));
    CollectedXyRuns { data_runs, summary_markers, y_hidden, active_accounting }
}
