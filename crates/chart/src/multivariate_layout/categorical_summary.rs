//! Categorical × Continuous summary figure builder for multiple-variables tables.

use std::collections::HashMap;

use curvebook_doc::{
    ErrorBarDirection, ErrorBarMetric, GraphSheet, GraphicalDataObject, MultivariateGraphEncoding, ProjectDocument, ReplicateOverlayStyle,
    SummaryMeasure,
};
use curvebook_math::AxisScale;
use curvebook_palette::{FillPattern, LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};

use crate::column_grouped::{
    BoxWhiskerRenderCfg, FloatingBarRenderCfg, RaincloudRenderCfg, RawObs, ReplicateDotCtx, ViolinRenderCfg, emit_replicate_dots_oriented,
    render_box_whisker_obs, render_floating_bar_bounds, render_raincloud_obs, render_violin_obs, warn_hidden_summary,
};
use crate::scene::{ChartError, ChartScene, ChartWarning, Path2D, PointPt, RectPt, ScenePrimitive, SourceCellId};
use crate::survival_cat::{
    PlotMarginConfig, SegmentedFrameSpec, draw_empty_open_frame, layout_and_render_segmented_chrome, path_line, path_move, solid_stroke,
};
use crate::xy::{AxisErrorTarget, SegmentedAxis, compute_central_tendency, compute_raw_error_bounds, emit_directional_error_bar, is_log_like};

use super::multivariate::{cell_token_str, column_categorical_levels, draw_excluded_xy_marks};

// Categorical × Continuous Summary (Gap G7)

struct CatSlotComputed {
    sorted_obs: Vec<RawObs>,
    center_opt: Option<f64>,
    err_bounds: Option<(f64, f64)>,
    cached_unclipped_kde: Option<Vec<(f64, f64)>>,
}

struct CatSlotDraw<'a> {
    override_idx: &'a crate::PointOverrideIndex<'a>,
    override_series_index: Option<usize>,
    level_label: &'a str,
    gdo: &'a GraphicalDataObject,
    y_error_bars: Option<curvebook_doc::ErrorBarSpec>,
    color: Rgba8,
    fill_pattern: FillPattern,
    cx: f64,
    box_w: f64,
    y_axis: &'a SegmentedAxis,
    legacy_v1: bool,
    declared_ratio: bool,
    style: &'a crate::ResolvedFigureStyle,
}

fn resolve_categorical_cld_overlay(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    levels: &[String],
    slots: &[CatSlotComputed],
    warnings: &mut Vec<ChartWarning>,
) -> Option<crate::column_grouped::ResolvedCldLabels> {
    let level_means: Vec<Option<f64>> = slots
        .iter()
        .map(|s| {
            s.center_opt
                .or_else(|| (!s.sorted_obs.is_empty()).then(|| s.sorted_obs.iter().map(|o| o.value).sum::<f64>() / (s.sorted_obs.len() as f64)))
        })
        .collect();
    let cld_slots: Vec<crate::column_grouped::CldSlotMeta<'_>> = levels
        .iter()
        .zip(&level_means)
        .enumerate()
        .map(|(i, (lvl, &summary_value))| crate::column_grouped::CldSlotMeta {
            group_key: i,
            match_label: lvl.as_str(),
            alt_label: lvl.as_str(),
            row_label: None,
            col_label: lvl.as_str(),
            summary_value,
            x_pos: i as f64,
        })
        .collect();
    crate::column_grouped::resolve_cld_overlay(graph, doc, &cld_slots, warnings)
}

fn gdo_summary_measure(gdo: &GraphicalDataObject) -> Option<SummaryMeasure> {
    match gdo {
        GraphicalDataObject::BarWithReplicates { summary, .. } | GraphicalDataObject::AlignedDotPlot { summary, .. } => Some(*summary),
        GraphicalDataObject::FloatingBar { summary, .. } => *summary,
        GraphicalDataObject::ScatterAndLine { .. } | GraphicalDataObject::BeforeAfterLines { .. } => Some(SummaryMeasure::Mean),
        GraphicalDataObject::BoxAndWhisker { .. }
        | GraphicalDataObject::Violin { .. }
        | GraphicalDataObject::Raincloud { .. }
        | GraphicalDataObject::KaplanMeierStep { .. }
        | GraphicalDataObject::PartsOfWhole { .. } => None,
    }
}

fn emit_cat_slot_dots(
    scene: &mut ChartScene,
    obs: &[RawObs],
    draw: &CatSlotDraw<'_>,
    max_half_w: f64,
    style: ReplicateOverlayStyle,
    marker: &MarkerStyle,
) {
    let ctx = ReplicateDotCtx {
        override_idx: draw.override_idx,
        override_series_index: draw.override_series_index,
        cx: draw.cx,
        max_half_w,
        val_axis: draw.y_axis,
        style,
        marker,
        series_label: draw.level_label,
        is_horizontal: false,
    };
    let _ = emit_replicate_dots_oriented(scene, obs, &ctx);
}

fn draw_categorical_summary_slot(scene: &mut ChartScene, slot: &CatSlotComputed, draw: &CatSlotDraw<'_>) -> f64 {
    let r = scene.plot_rect_pt;
    let cx = draw.cx;
    let box_w = draw.box_w;
    let y_axis = draw.y_axis;
    let color = draw.color;
    let (default_stroke_color, default_stroke_width) = if draw.legacy_v1 { (Rgba8::WHITE, 0.5) } else { (color, 0.0) };
    let default_dot = MarkerStyle {
        shape: MarkerShape::Circle,
        fill_mode: MarkerFillMode::Filled,
        size_pt: 4.5,
        fill_color: color,
        stroke_color: default_stroke_color,
        stroke_width_pt: default_stroke_width,
    };
    let max_obs_val = slot.sorted_obs.last().map(|o| o.value);
    let mut top_data_val = slot.center_opt.or(max_obs_val).unwrap_or(0.0);

    match draw.gdo {
        GraphicalDataObject::BarWithReplicates { border_color, border_width_pt, replicate_overlay, .. } => {
            if let Some(center_y) = slot.center_opt {
                let base_data = crate::xy::resolve_quantity_baseline(y_axis, draw.declared_ratio);
                let first_dom_min = y_axis.segments.first().map(|seg| (crate::xy::is_log_like(seg.scale), seg.domain_min.min(seg.domain_max)));
                if first_dom_min.is_some_and(|(is_log, dom_min)| (is_log || base_data > 0.0) && center_y < dom_min) {
                    scene.warnings.push(ChartWarning::new(
                        "bar_below_axis_min",
                        format!("bar for '{}' ({center_y:.4}) is below the Y-axis minimum ({base_data:.4}) and was omitted", draw.level_label),
                    ));
                } else {
                    let stroke = solid_stroke(*border_color, *border_width_pt, LineDashStyle::Solid);
                    warn_hidden_summary(&mut scene.warnings, y_axis, draw.level_label, center_y, "the end of its bar is");
                    for span in y_axis.bar_spans(base_data, center_y) {
                        let seg_clip = y_axis.segment_clip_rect(r, span.segment_index);
                        let rect = RectPt::new(cx - box_w * 0.5, span.start_pt.min(span.end_pt), box_w, (span.end_pt - span.start_pt).abs().max(0.5));
                        crate::hatching::emit_patterned_rect(
                            &mut scene.primitives,
                            rect,
                            color.with_alpha(185),
                            draw.fill_pattern,
                            Some(stroke),
                            Some(seg_clip),
                            crate::hatching::HatchMetrics::PLOT,
                        );
                    }
                }
            }
            if let Some(overlay_style) = *replicate_overlay {
                let (bar_stroke_color, bar_stroke_width) = if draw.legacy_v1 { (Rgba8::WHITE, 0.5) } else { (Rgba8::BLACK, 0.5) };
                let bar_dot = MarkerStyle {
                    fill_color: Rgba8::rgb(35, 35, 35),
                    stroke_color: bar_stroke_color,
                    stroke_width_pt: bar_stroke_width,
                    ..default_dot
                };
                emit_cat_slot_dots(scene, &slot.sorted_obs, draw, box_w * 0.30, overlay_style, &bar_dot);
                if let Some(max_v) = max_obs_val {
                    top_data_val = top_data_val.max(max_v);
                }
            }
        }
        GraphicalDataObject::BoxAndWhisker { whiskers, stroke_color, show_outliers, show_all_points, .. } => {
            let _ = render_box_whisker_obs(
                scene,
                &slot.sorted_obs,
                &BoxWhiskerRenderCfg {
                    override_idx: draw.override_idx,
                    override_series_index: draw.override_series_index,
                    cx,
                    box_w,
                    whiskers: *whiskers,
                    fill_color: color.with_alpha(175),
                    stroke_color: *stroke_color,
                    fill_pattern: draw.fill_pattern,
                    show_outliers: *show_outliers,
                    show_all_points: *show_all_points,
                    val_axis: y_axis,
                    series_label: draw.level_label,
                    is_horizontal: false,
                },
            );
            if let Some(max_v) = max_obs_val {
                top_data_val = max_v;
            }
        }
        GraphicalDataObject::Violin { stroke_color, clip_to_observed_range, show_median_and_quartiles, half_violin_with_points, .. } => {
            let _ = render_violin_obs(
                scene,
                &slot.sorted_obs,
                &ViolinRenderCfg {
                    override_idx: draw.override_idx,
                    override_series_index: draw.override_series_index,
                    cx,
                    half_max_w: box_w * 0.45,
                    fill_color: color.with_alpha(175),
                    stroke_color: *stroke_color,
                    fill_pattern: draw.fill_pattern,
                    clip_to_observed_range: *clip_to_observed_range,
                    show_median_and_quartiles: *show_median_and_quartiles,
                    half_violin_with_points: *half_violin_with_points,
                    show_all_points: false,
                    val_axis: y_axis,
                    series_label: draw.level_label,
                    is_horizontal: false,
                    legacy_v1: draw.legacy_v1,
                    cached_unclipped_kde: slot.cached_unclipped_kde.as_deref(),
                },
            );
            if let Some(max_v) = max_obs_val {
                top_data_val = max_v;
            }
        }
        GraphicalDataObject::Raincloud { fill_color: gdo_fill, stroke_color, whiskers, clip_to_observed_range, point_style, marker } => {
            let slot_marker = marker.map(|m| {
                let same_rgb = |a: Rgba8, b: Rgba8| a.r == b.r && a.g == b.g && a.b == b.b;
                MarkerStyle {
                    fill_color: if same_rgb(m.fill_color, *gdo_fill) { color.with_alpha(m.fill_color.a) } else { m.fill_color },
                    stroke_color: if same_rgb(m.stroke_color, *gdo_fill) { color.with_alpha(m.stroke_color.a) } else { m.stroke_color },
                    ..m
                }
            });
            let _ = render_raincloud_obs(
                scene,
                &slot.sorted_obs,
                &RaincloudRenderCfg {
                    override_idx: draw.override_idx,
                    override_series_index: draw.override_series_index,
                    cx,
                    half_max_w: box_w * 0.48,
                    fill_color: color.with_alpha(175),
                    stroke_color: *stroke_color,
                    fill_pattern: draw.fill_pattern,
                    whiskers: *whiskers,
                    clip_to_observed_range: *clip_to_observed_range,
                    point_style: *point_style,
                    marker: slot_marker,
                    val_axis: y_axis,
                    series_label: draw.level_label,
                    is_horizontal: false,
                    legacy_v1: draw.legacy_v1,
                    cached_unclipped_kde: slot.cached_unclipped_kde.as_deref(),
                },
            );
            if let Some(max_v) = max_obs_val {
                top_data_val = max_v;
            }
        }
        GraphicalDataObject::FloatingBar { border_color, border_width_pt, summary, .. } => {
            if let (Some(lo), Some(hi)) = (slot.sorted_obs.first().map(|o| o.value), max_obs_val) {
                top_data_val = hi;
                let _ = render_floating_bar_bounds(
                    scene,
                    lo,
                    hi,
                    summary.and(slot.center_opt),
                    &FloatingBarRenderCfg {
                        cx,
                        slot_w_pt: box_w,
                        fill_color: color.with_alpha(180),
                        border_color: *border_color,
                        fill_pattern: draw.fill_pattern,
                        border_width_pt: *border_width_pt,
                        val_axis: y_axis,
                        is_horizontal: false,
                    },
                );
            }
        }
        GraphicalDataObject::AlignedDotPlot { show_crossbar, marker, .. } => {
            emit_cat_slot_dots(scene, &slot.sorted_obs, draw, box_w * 0.325, ReplicateOverlayStyle::DeterministicBeeswarm, marker);
            if let Some(max_v) = max_obs_val {
                top_data_val = top_data_val.max(max_v);
            }
            if *show_crossbar
                && let Some(center_y) = slot.center_opt
                && let Some((_, ym)) = y_axis.map_value(center_y)
            {
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(cx - box_w * 0.45, ym), PointPt::new(cx + box_w * 0.45, ym)),
                    fill: None,
                    stroke: Some(solid_stroke(Rgba8::BLACK, 1.6, LineDashStyle::Solid)),
                    clip: Some(r),
                });
            }
        }
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
            if let Some(m) = marker.or_else(|| line.is_none().then_some(default_dot)) {
                emit_cat_slot_dots(scene, &slot.sorted_obs, draw, box_w * 0.325, ReplicateOverlayStyle::DeterministicBeeswarm, &m);
            }
            if let Some(max_v) = max_obs_val {
                top_data_val = top_data_val.max(max_v);
            }
        }
        GraphicalDataObject::BeforeAfterLines { marker, .. } => {
            if let Some(m) = marker {
                emit_cat_slot_dots(scene, &slot.sorted_obs, draw, box_w * 0.325, ReplicateOverlayStyle::DeterministicBeeswarm, m);
            }
            if let Some(max_v) = max_obs_val {
                top_data_val = top_data_val.max(max_v);
            }
        }
        _ => {
            emit_cat_slot_dots(scene, &slot.sorted_obs, draw, box_w * 0.325, ReplicateOverlayStyle::DeterministicBeeswarm, &default_dot);
            if let Some(max_v) = max_obs_val {
                top_data_val = top_data_val.max(max_v);
            }
        }
    }

    let error_bar = draw.y_error_bars.zip(slot.err_bounds);
    if let Some(center_y) = slot.center_opt {
        let marks_center = match draw.gdo {
            GraphicalDataObject::AlignedDotPlot { show_crossbar, .. } => *show_crossbar,
            GraphicalDataObject::ScatterAndLine { line, .. } => line.is_some(),
            GraphicalDataObject::BeforeAfterLines { .. } => true,
            _ => false,
        };
        let lost = match (marks_center, error_bar.is_some()) {
            (true, true) => Some("its summary line and that part of its error bar are"),
            (true, false) => Some("its summary line is"),
            (false, true) => Some("that part of its error bar is"),
            (false, false) => None,
        };
        if let Some(lost) = lost {
            warn_hidden_summary(&mut scene.warnings, y_axis, draw.level_label, center_y, lost);
        }
    }
    if let (Some((eb, (err_lo, err_hi))), Some(center_y)) = (error_bar, slot.center_opt) {
        scene.with_group("error-bars", |scene| {
            emit_directional_error_bar(
                scene,
                cx,
                center_y,
                err_lo,
                err_hi,
                AxisErrorTarget { axis: draw.y_axis, is_vertical: true, spec: &eb, default_color: Rgba8::BLACK, clip: r, style: draw.style },
            );
        });
        if !matches!(eb.direction, ErrorBarDirection::LowerOnly) {
            top_data_val = top_data_val.max(err_hi);
        }
    }
    top_data_val
}

fn build_categorical_slots(
    groups: Vec<Vec<RawObs>>,
    summary_for_center: Option<SummaryMeasure>,
    y_error_bars: Option<curvebook_doc::ErrorBarSpec>,
    is_log_y: bool,
    warnings: &mut Vec<ChartWarning>,
) -> (Vec<CatSlotComputed>, f64, f64) {
    let mut data_lo = f64::INFINITY;
    let mut data_hi = f64::NEG_INFINITY;
    let mut slots = Vec::with_capacity(groups.len());
    for mut obs in groups {
        obs.sort_by(|a, b| a.value.total_cmp(&b.value).then_with(|| a.source.row.cmp(&b.source.row)));
        let raw_vals: Vec<f64> = obs.iter().map(|o| o.value).collect();
        for &v in &raw_vals {
            if !is_log_y || v > 0.0 {
                data_lo = data_lo.min(v);
                data_hi = data_hi.max(v);
            }
        }
        let center_opt = summary_for_center.and_then(|s| compute_central_tendency(&raw_vals, s, warnings));
        let err_bounds = if let (Some(center), Some(eb)) = (center_opt, y_error_bars) {
            if eb.metric == ErrorBarMetric::ConfidenceInterval95 && raw_vals.len() < 2 {
                warnings.push(ChartWarning::new(
                    "insufficient_sample_size_for_ci",
                    format!("95% CI requires N >= 2 (got N = {}); error bar omitted", raw_vals.len()),
                ));
                None
            } else {
                let eff_summary = summary_for_center.unwrap_or(SummaryMeasure::Mean);
                let (raw_lo, raw_hi) = compute_raw_error_bounds(&raw_vals, center, eff_summary, eb.metric, 0.05, warnings);
                let eff_lo = if matches!(eb.direction, ErrorBarDirection::UpperOnly) { center } else { raw_lo.min(center) };
                let eff_hi = if matches!(eb.direction, ErrorBarDirection::LowerOnly) { center } else { raw_hi.max(center) };
                if !is_log_y || eff_lo > 0.0 {
                    data_lo = data_lo.min(eff_lo);
                }
                if !is_log_y || eff_hi > 0.0 {
                    data_hi = data_hi.max(eff_hi);
                }
                Some((eff_lo, eff_hi))
            }
        } else {
            None
        };
        slots.push(CatSlotComputed { sorted_obs: obs, center_opt, err_bounds, cached_unclipped_kde: None });
    }
    (slots, data_lo, data_hi)
}

fn emit_categorical_connecting_line(
    scene: &mut ChartScene,
    gdo: &GraphicalDataObject,
    line_centers: &[Option<(usize, f64, f64)>],
    clip_rect: RectPt,
) {
    let line_stroke_opt = match gdo {
        GraphicalDataObject::ScatterAndLine { line: Some(ls), .. } if ls.stroke_width_pt.is_finite() && ls.stroke_width_pt > 0.0 => {
            Some(solid_stroke(ls.color, ls.stroke_width_pt, ls.dash_style))
        }
        GraphicalDataObject::BeforeAfterLines { line_color, stroke_width_pt, .. } if stroke_width_pt.is_finite() && *stroke_width_pt > 0.0 => {
            Some(solid_stroke(*line_color, *stroke_width_pt, LineDashStyle::Solid))
        }
        _ => None,
    };
    if let Some(stroke) = line_stroke_opt
        && line_centers.len() >= 2
    {
        let mut p = Path2D::new();
        let mut run_start = 0usize;
        while run_start < line_centers.len() {
            let Some(Some((seg, x0, y0))) = line_centers.get(run_start).copied() else {
                run_start += 1;
                continue;
            };
            let mut run_end = run_start + 1;
            while matches!(line_centers.get(run_end), Some(Some((s, _, _))) if *s == seg) {
                run_end += 1;
            }
            if run_end - run_start >= 2 {
                path_move(&mut p, PointPt::new(x0, y0));
                for entry in line_centers.get(run_start + 1..run_end).unwrap_or_default() {
                    if let Some((_, x, y)) = *entry {
                        path_line(&mut p, PointPt::new(x, y));
                    }
                }
            }
            run_start = run_end;
        }
        if !p.is_empty() {
            scene.primitives.push(ScenePrimitive::Path { path: p, fill: None, stroke: Some(stroke), clip: Some(clip_rect) });
        }
    }
}

pub(super) struct CatSummaryInput<'a> {
    pub(super) mv: &'a curvebook_doc::MultipleVariablesTable,
    pub(super) enc: &'a MultivariateGraphEncoding,
    pub(super) gdo: &'a GraphicalDataObject,
    pub(super) y_error_bars: Option<curvebook_doc::ErrorBarSpec>,
}

pub(super) fn compile_categorical_summary(
    graph: &GraphSheet,
    input: &CatSummaryInput<'_>,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let CatSummaryInput { mv, enc, gdo, y_error_bars } = *input;
    let (Some(x_col), Some(y_col)) = (mv.variables.get(enc.x_column), mv.variables.get(enc.y_column)) else {
        scene.warnings.push(ChartWarning::new("missing_mv_column", "categorical summary column index missing"));
        draw_empty_open_frame(scene);
        return Ok(());
    };
    let levels = column_categorical_levels(x_col, enc.x_level_order_override.as_ref());
    if levels.is_empty() {
        scene.warnings.push(ChartWarning::new("empty_categorical_levels", "no categorical levels found"));
        draw_empty_open_frame(scene);
        return Ok(());
    }

    let sheet_id = &graph.spec.primary_source_sheet_id;
    let override_series_index = crate::override_series_index_for_col(&graph.spec, sheet_id, enc.y_column);
    let level_index: HashMap<&str, usize> = levels.iter().enumerate().map(|(i, l)| (l.as_str(), i)).collect();
    let per_bucket = mv.row_count() / levels.len().max(1);
    let mut groups: Vec<Vec<RawObs>> = (0..levels.len()).map(|_| Vec::with_capacity(per_bucket)).collect();
    let mut excluded_by_group: Vec<Vec<f64>> = (0..levels.len()).map(|_| Vec::new()).collect();
    let draw_excluded = crate::should_draw_excluded_points(&graph.spec);
    let mut tok_scratch = String::new();
    for row in 0..mv.row_count() {
        let Some(tok) = cell_token_str(x_col, row, &mut tok_scratch) else { continue };
        let Some(&pos) = level_index.get(tok) else { continue };
        if let Some(yv) = y_col.cells.get(row).and_then(|c| c.active_number()).filter(|v| v.is_finite()) {
            if let Some(bucket) = groups.get_mut(pos) {
                bucket.push(RawObs { value: yv, source: SourceCellId { sheet_id: sheet_id.clone(), row, col: enc.y_column, subcol: 0 } });
            }
        } else if draw_excluded
            && let Some(yv) = y_col.cells.get(row).and_then(|c| c.excluded_number_value())
            && let Some(bucket) = excluded_by_group.get_mut(pos)
        {
            bucket.push(yv);
        }
    }

    let y_scale = graph.spec.y_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
    let is_log_y = is_log_like(y_scale);
    let summary_for_center = gdo_summary_measure(gdo).or_else(|| y_error_bars.map(|_| SummaryMeasure::Mean));
    let (mut slots, mut data_lo, mut data_hi) = build_categorical_slots(groups, summary_for_center, y_error_bars, is_log_y, &mut scene.warnings);
    if draw_excluded {
        extend_bounds_with_excluded(&excluded_by_group, is_log_y, &mut data_lo, &mut data_hi);
    }
    if matches!(
        gdo,
        GraphicalDataObject::Violin { clip_to_observed_range: false, .. } | GraphicalDataObject::Raincloud { clip_to_observed_range: false, .. }
    ) {
        for slot in &mut slots {
            let raw_vals: Vec<f64> = slot.sorted_obs.iter().map(|o| o.value).collect();
            if let Some(curve) = curvebook_stats::bootstrap::gaussian_kde_profile_sorted(&raw_vals, crate::column_grouped::KDE_SAMPLES, false, None) {
                if let Some(&(kde_lo, _)) = curve.points.first()
                    && (!is_log_y || kde_lo > 0.0)
                {
                    data_lo = data_lo.min(kde_lo);
                }
                if let Some(&(kde_hi, _)) = curve.points.last()
                    && (!is_log_y || kde_hi > 0.0)
                {
                    data_hi = data_hi.max(kde_hi);
                }
                slot.cached_unclipped_kde = Some(curve.points);
            }
        }
    }
    if !data_lo.is_finite() {
        draw_empty_open_frame(scene);
        return Ok(());
    }
    let declared_ratio = crate::xy::sheet_declares_ratio(doc, sheet_id);
    if matches!(gdo, GraphicalDataObject::BarWithReplicates { .. }) && !is_log_y {
        let anchor = if declared_ratio { 1.0 } else { 0.0 };
        data_lo = data_lo.min(anchor);
        data_hi = data_hi.max(anchor);
    }

    let resolved_cld = resolve_categorical_cld_overlay(graph, doc, &levels, &slots, &mut scene.warnings);
    let cld_top_margin = if resolved_cld.is_some() { crate::column_grouped::cld_reserved_top_margin_pt(&graph.spec) } else { 0.0 };
    let cld_bottom_margin = crate::column_grouped::cld_reserved_bottom_margin_pt(resolved_cld.is_some());
    let (dom_in_lo, dom_in_hi) = if is_log_y {
        (data_lo * 0.85, data_hi * if resolved_cld.is_some() { 1.35 } else { 1.15 })
    } else {
        let raw_span = (data_hi - data_lo).abs();
        let pad_base = if raw_span > 0.0 { raw_span } else { data_hi.abs().max(1.0) };
        let y_pad = pad_base * 0.12;
        let y_hi_pad = if resolved_cld.is_some() { pad_base * 0.18 } else { y_pad };
        let anchor = if declared_ratio { 1.0 } else { 0.0 };
        (data_lo - if matches!(gdo, GraphicalDataObject::BarWithReplicates { .. }) && data_lo >= anchor { 0.0 } else { y_pad }, data_hi + y_hi_pad)
    };
    let x_cats: Vec<(f64, String)> = levels.iter().enumerate().map(|(i, l)| ((i as f64) + 0.5, l.clone())).collect();
    let (x_axis, y_axis, _) = layout_and_render_segmented_chrome(
        scene,
        graph,
        doc,
        &SegmentedFrameSpec {
            x_bounds: (0.0, levels.len() as f64),
            y_bounds: (dom_in_lo, dom_in_hi),
            y2_bounds: None,
            cat_x: Some(&x_cats),
            cat_y: None,
            margins: PlotMarginConfig { extra_top_pt: cld_top_margin, extra_bottom_pt: cld_bottom_margin, ..PlotMarginConfig::default() },
        },
        typography,
    );

    let r = scene.plot_rect_pt;
    let override_idx = crate::PointOverrideIndex::new(&graph.spec);
    let mut line_centers: Vec<Option<(usize, f64, f64)>> = Vec::with_capacity(slots.len());
    let mut slot_bounds = Vec::with_capacity(slots.len());
    for (idx, slot) in slots.iter().enumerate() {
        if slot.sorted_obs.is_empty() {
            line_centers.push(None);
            continue;
        }
        let Some((_, cx)) = x_axis.map_value((idx as f64) + 0.5) else {
            line_centers.push(None);
            continue;
        };
        let slot_lo = x_axis.map_value(idx as f64).map_or(r.x, |(_, pt)| pt);
        let slot_hi = x_axis.map_value((idx + 1) as f64).map_or(r.right(), |(_, pt)| pt);
        let slot_w = (slot_hi - slot_lo).abs().max(8.0);
        let color = graph.spec.palette.color_at(idx);
        let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
        let explicit_pat = override_series_index
            .and_then(|si| graph.spec.series.get(si))
            .or_else(|| graph.spec.series.first())
            .map_or(FillPattern::Solid, |s| s.fill_pattern);
        let fill_pattern = crate::hatching::resolve_fill_pattern(explicit_pat, graph.spec.palette, idx, levels.len(), legacy_v1);
        let box_w = if matches!(gdo, GraphicalDataObject::BarWithReplicates { .. } | GraphicalDataObject::FloatingBar { .. }) {
            override_series_index
                .and_then(|si| graph.spec.series.get(si))
                .or_else(|| graph.spec.series.first())
                .and_then(|s| s.bar_width_override_pt)
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or_else(|| (slot_w * 0.56).min(38.0))
        } else {
            (slot_w * 0.56).min(38.0)
        };
        let Some(level_label) = levels.get(idx) else {
            line_centers.push(None);
            continue;
        };
        let style = crate::resolve_figure_style(doc, &graph.spec);
        let top_data_val = draw_categorical_summary_slot(
            scene,
            slot,
            &CatSlotDraw {
                override_idx: &override_idx,
                override_series_index,
                level_label,
                gdo,
                y_error_bars,
                color,
                fill_pattern,
                cx,
                box_w,
                y_axis: &y_axis,
                legacy_v1: matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1),
                declared_ratio,
                style: &style,
            },
        );
        let top_y_pt = y_axis.map_value(top_data_val).map_or(r.y, |(_, py)| crate::clamp_f64_safe(py, r.y, r.bottom()));
        slot_bounds.push(crate::column_grouped::RenderedSlotBound {
            cell: None,
            group_key: idx,
            label: level_label.clone(),
            alt_label: level_label.clone(),
            row_label: None,
            col_label: level_label.clone(),
            cat_pt: cx,
            val_ext_pt: top_y_pt,
        });
        let mapped_center = slot.center_opt.and_then(|center_y| y_axis.map_value(center_y)).map(|(y_seg, yc)| (y_seg, cx, yc));
        line_centers.push(mapped_center);
    }

    if let Some(cld) = &resolved_cld {
        crate::column_grouped::render_cld_labels(scene, graph, cld, &mut slot_bounds, typography);
    }
    emit_categorical_connecting_line(scene, gdo, &line_centers, r);

    if draw_excluded {
        let style = crate::resolve_figure_style(doc, &graph.spec);
        let pts: Vec<(f64, f64)> =
            excluded_by_group.iter().enumerate().flat_map(|(idx, vals)| vals.iter().map(move |&yv| ((idx as f64) + 0.5, yv))).collect();
        draw_excluded_xy_marks(scene, &pts, (&x_axis, &y_axis), style.marker_diameter_pt);
    }

    Ok(())
}

fn extend_bounds_with_excluded(excluded_by_group: &[Vec<f64>], is_log_y: bool, data_lo: &mut f64, data_hi: &mut f64) {
    for &ev in excluded_by_group.iter().flatten() {
        if ev.is_finite() && (!is_log_y || ev > 0.0) {
            *data_lo = (*data_lo).min(ev);
            *data_hi = (*data_hi).max(ev);
        }
    }
}
