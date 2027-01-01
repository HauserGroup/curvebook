use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AxisScale, AxisSegment, AxisSpec, BootstrapCiSpec, DataSheet, EstimationComparisonMode, EstimationEffectSize, GraphSheet,
    PairedTrimmedEstimand, ProjectDocument, ResultSheet, TwoGroupMethod,
};
use curvebook_math::{ConfidenceLevel, SafeClamp, varies_only_by_rounding};
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_stats::bootstrap::BootstrapDensityCurve;
use curvebook_stats::column::summarize_trimmed_mean;
use curvebook_stats::two_group::{lognormal_unpaired_t_test, lognormal_welch_t_test, mann_whitney_u, yuen_unpaired_test};
use curvebook_text::{LocaleNumberPolicy, RichText};

use super::super::scatter_common::{diag_circle_marker, emit_empty_diagnostic, emit_interval, emit_mapped_polyline, warn_hidden_marks};
use super::super::{
    find_matching_result_where_checked, has_blocked_matching_result, resolve_analysis_source_data_sheet, resolve_source_data_sheet_checked,
};
use super::paired::{
    EstimationStatsTuple, TwoGroupExtractOpts, extract_two_groups_from_sheet, retain_positive_lognormal_observations, summarize_paired_estimation,
};
use super::shared::{
    BootstrapQuery, EffectMode, ObsPoint, effective_paired_lines, group_geom_mean_ci, group_mean_ci, group_median_ci, linked_trimmed_bootstrap,
    resolve_bootstrap_distribution, sanitize_ci_bounds, unpaired_diff_ci,
};
use crate::column_grouped::{HalfViolinSpec, emit_half_violin_polygon, warn_hidden_summary};
use crate::markers::emit_marker;
use crate::scales::{compute_segment_tick_values, format_tick_series_rich};
use crate::scene::{
    ChartError, ChartScene, ChartWarning, FillPaint, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor,
};
use crate::survival_cat::{PlotMarginConfig, SegmentedFrameSpec, layout_and_render_segmented_chrome, solid_stroke, text_metrics};
use crate::xy::{SegmentedAxis, format_point_value, is_log_like};

struct EstimationGroup {
    label: String,
    obs: Vec<ObsPoint>,
    mean: f64,
    ci_lo: f64,
    ci_hi: f64,
}

struct EstimationData {
    group_a: EstimationGroup,
    group_b: EstimationGroup,
    /// Effect estimate comparing Group A vs Group B (matching the linked result sheet).
    diff: f64,
    diff_ci: Option<(f64, f64)>,
    diff_density: Option<BootstrapDensityCurve>,
    confidence: ConfidenceLevel,
    paired: bool,
    draw_paired_lines: bool,
    effect_mode: EffectMode,
    /// Matched `(y_a, y_b)` pairs when `paired == true`.
    paired_links: Vec<(f64, f64)>,
}

pub(super) fn compile_gardner_altman(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let Some(data) = extract_estimation_data(graph, doc, &mut scene.warnings) else {
        return emit_empty_diagnostic(
            scene,
            "empty_estimation_plot",
            "insufficient two-group observations (need at least 2 finite values per group) for estimation plot",
        );
    };

    let mut frame_graph = graph.clone();
    if frame_graph.spec.y_axis.segments.len() > 1 {
        scene.warnings.push(ChartWarning::new(
            "estimation_plot_segmented_y_unsupported",
            "estimation plot requires a continuous single-segment Y axis; ignoring additional axis break segments",
        ));
        frame_graph.spec.y_axis.segments.truncate(1);
    }
    let requested_scale = frame_graph.spec.y_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
    let can_use_log = data.effect_mode == EffectMode::GeometricMeanRatio
        && is_log_like(requested_scale)
        && data.group_a.mean > 0.0
        && data.group_b.mean > 0.0
        && data.diff > 0.0
        && data.diff_ci.is_none_or(|(lo, _)| lo > 0.0)
        && data.diff_density.as_ref().is_none_or(|d| d.support_min > 0.0)
        && data.group_a.obs.iter().chain(data.group_b.obs.iter()).all(|o| o.value > 0.0);
    if !matches!(requested_scale, AxisScale::Linear) && !can_use_log {
        scene.warnings.push(ChartWarning::new(
            "estimation_plot_nonlinear_y_unsupported",
            format!("estimation plot floating effect axis is incompatible with {requested_scale:?} Y scale; rendered on Linear Y axis"),
        ));
        frame_graph.spec.y_axis.segments = vec![AxisSegment::default()];
    }
    let active_y_scale = frame_graph.spec.y_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
    let use_log_y = is_log_like(active_y_scale);

    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    let mut include_y = |v: f64| {
        if v.is_finite() && (!use_log_y || v > 0.0) {
            y_min = y_min.min(v);
            y_max = y_max.max(v);
        }
    };
    for o in data.group_a.obs.iter().chain(data.group_b.obs.iter()) {
        include_y(o.value);
    }
    let eff_anchor = effect_anchor_value(&data, data.diff);
    for v in [data.group_a.mean, data.group_a.ci_lo, data.group_a.ci_hi, data.group_b.mean, data.group_b.ci_lo, data.group_b.ci_hi, eff_anchor] {
        include_y(v);
    }
    if let Some((diff_ci_lo, diff_ci_hi)) = data.diff_ci {
        include_y(effect_anchor_value(&data, diff_ci_lo));
        include_y(effect_anchor_value(&data, diff_ci_hi));
    }
    if let Some(ref dens) = data.diff_density {
        include_y(effect_anchor_value(&data, dens.support_min));
        include_y(effect_anchor_value(&data, dens.support_max));
    }
    if !y_min.is_finite() || !y_max.is_finite() {
        y_min = if use_log_y { 0.1 } else { 0.0 };
        y_max = 1.0;
    }
    let y_bounds = if use_log_y || data.effect_mode == EffectMode::GeometricMeanRatio {
        let lo = (y_min / 1.15).max(f64::MIN_POSITIVE);
        let hi = (y_max * 1.15).max(lo * 1.25);
        (lo, hi)
    } else {
        let raw_span = y_max - y_min;
        let y_scale_ref = y_min.abs().max(y_max.abs());
        let y_pad = if raw_span > 16.0 * f64::EPSILON * y_scale_ref {
            raw_span * 0.12
        } else if y_scale_ref > 0.0 {
            y_scale_ref * 0.15
        } else {
            0.15
        };
        (y_min - y_pad, y_max + y_pad)
    };

    let right_budget_pt = crate::clamp_f64_safe(scene.width_pt * 0.36, 72.0, 165.0);
    frame_graph.spec.y2_axis = None;
    if frame_graph.spec.x_axis.title == "X" {
        frame_graph.spec.x_axis.title.clear();
    }
    if frame_graph.spec.y_axis.title == "Y" {
        frame_graph.spec.y_axis.title = String::from("Value");
    }

    let cat_x = vec![(0.0, data.group_a.label.clone()), (1.0, data.group_b.label.clone())];
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let frame = SegmentedFrameSpec {
        x_bounds: (-0.55, 1.55),
        y_bounds,
        y2_bounds: None,
        cat_x: Some(&cat_x),
        cat_y: None,
        margins: PlotMarginConfig { extra_right_pt: right_budget_pt, ..PlotMarginConfig::default() },
    };
    let drawn_before = (scene.primitives.len(), scene.warnings.len());
    let (mut x_axis, mut y_axis, _) = layout_and_render_segmented_chrome(scene, &frame_graph, doc, &frame, typography);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let mut delta_baseline_pt = None;
    if !legacy_v1 && delta_line_meets_names(scene, drawn_before.0, &data, &style, typography) {
        // Give the line with the difference its own place at the foot of the page.
        scene.primitives.truncate(drawn_before.0);
        scene.warnings.truncate(drawn_before.1);
        let page_h = scene.height_pt;
        let line_h = style.dense_pt + 3.0;
        scene.height_pt = (page_h - line_h).max(0.5 * page_h);
        (x_axis, y_axis, _) = layout_and_render_segmented_chrome(scene, &frame_graph, doc, &frame, typography);
        scene.height_pt = page_h;
        delta_baseline_pt = Some(page_h - 3.0);
    }

    let left_r = scene.plot_rect_pt;
    let Some((_, xa_pt)) = x_axis.map_value(0.0) else {
        return Ok(());
    };
    let Some((_, xb_pt)) = x_axis.map_value(1.0) else {
        return Ok(());
    };
    let slot_half_w = ((xb_pt - xa_pt).abs() * 0.28).clamp_or_lo(6.0, 22.0);
    let col_a = graph.spec.palette.color_at(0);
    let col_b = graph.spec.palette.color_at(1);

    if data.draw_paired_lines && !data.paired_links.is_empty() {
        let slope_stroke = solid_stroke(Rgba8::rgba(95, 105, 118, 165), 0.9, LineDashStyle::Solid);
        for &(va, vb) in &data.paired_links {
            emit_mapped_polyline(scene, &x_axis, &y_axis, [(0.0, va), (1.0, vb)].into_iter(), slope_stroke);
        }
    }

    let override_idx = crate::PointOverrideIndex::new(&graph.spec);
    super::shared::emit_estimation_obs_strip(
        scene,
        &super::shared::EstimationObsStrip {
            graph,
            override_idx: &override_idx,
            obs: &data.group_a.obs,
            group_label: &data.group_a.label,
            val_axis: &y_axis,
            center_coord: xa_pt,
            max_half_span: slot_half_w,
            clip: left_r,
            color: col_a,
            dot_r: 2.4,
            stroke_width_pt: 0.45, // design-token-exempt: estimation plot observation marker outline
            legacy_spacing_mult: 2.15,
            paired: data.draw_paired_lines,
            is_horizontal: false,
        },
    );
    super::shared::emit_estimation_obs_strip(
        scene,
        &super::shared::EstimationObsStrip {
            graph,
            override_idx: &override_idx,
            obs: &data.group_b.obs,
            group_label: &data.group_b.label,
            val_axis: &y_axis,
            center_coord: xb_pt,
            max_half_span: slot_half_w,
            clip: left_r,
            color: col_b,
            dot_r: 2.4,
            stroke_width_pt: 0.45, // design-token-exempt: estimation plot observation marker outline
            legacy_spacing_mult: 2.15,
            paired: data.draw_paired_lines,
            is_horizontal: false,
        },
    );

    let bar_offset = if data.draw_paired_lines {
        (slot_half_w * 0.72).clamp_or_lo(7.0, 14.0)
    } else if slot_half_w >= 14.0 {
        slot_half_w + 5.0
    } else {
        0.0
    };
    let mean_a_x = if data.draw_paired_lines { (xa_pt - bar_offset).max(left_r.x + 5.0) } else { xa_pt };
    let mean_b_x = if data.draw_paired_lines { (xb_pt + bar_offset).min(left_r.right() - 5.0) } else { xb_pt };
    emit_group_mean_ci(scene, &data.group_a, mean_a_x, &y_axis, left_r, col_a, data.draw_paired_lines);
    emit_group_mean_ci(scene, &data.group_b, mean_b_x, &y_axis, left_r, col_b, data.draw_paired_lines);

    let layout = FloatingAxisLayout { delta_baseline_pt, ..FloatingAxisLayout::beside(left_r, scene.width_pt) };
    let right_spine_x = layout.right_spine_x;

    let align_stroke = solid_stroke(Rgba8::rgb(90, 98, 108), 0.9, LineDashStyle::Dashed);
    let full_span_clip = RectPt::new(left_r.x, left_r.y, (right_spine_x - left_r.x).max(1.0) + 2.0, left_r.height);
    if let Some((_, y_zero_pt)) = y_axis.map_value(data.group_a.mean) {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(mean_a_x, y_zero_pt), PointPt::new(right_spine_x, y_zero_pt)),
            fill: None,
            stroke: Some(align_stroke),
            clip: Some(full_span_clip),
        });
    }
    if let Some((_, y_diff_pt)) = y_axis.map_value(eff_anchor) {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(mean_b_x, y_diff_pt), PointPt::new(right_spine_x, y_diff_pt)),
            fill: None,
            stroke: Some(align_stroke),
            clip: Some(full_span_clip),
        });
    }

    render_floating_difference_axis(scene, graph, &style, &data, &y_axis, layout, typography);

    Ok(())
}

struct FloatingAxisLayout {
    left_r: RectPt,
    effect_x: f64,
    right_spine_x: f64,
    right_avail_x1: f64,
    /// Baseline of the line with the difference, when it does not stand beside the group names.
    delta_baseline_pt: Option<f64>,
}

impl FloatingAxisLayout {
    fn beside(left_r: RectPt, page_w: f64) -> Self {
        let right_avail_x1 = (page_w - 4.0).max(0.0);
        let right_avail_x0 = (left_r.right() + 10.0).min((right_avail_x1 - 12.0).max(left_r.right() + 2.0)).min(right_avail_x1);
        let right_w = (right_avail_x1 - right_avail_x0).max(0.0);
        let tick_reserve = (right_w * 0.45).clamp_or_lo(26.0, 46.0).min((right_w * 0.65).max(8.0));
        let effect_x = (right_avail_x0 + (right_w * 0.22).clamp_or_lo(6.0, 26.0)).min((right_avail_x1 - tick_reserve - 6.0).max(right_avail_x0));
        let right_spine_x = (effect_x + (right_w * 0.28).clamp_or_lo(8.0, 32.0))
            .min((right_avail_x1 - tick_reserve).max(effect_x + 4.0))
            .min((right_avail_x1 - 4.0).max(effect_x));
        Self { left_r, effect_x, right_spine_x, right_avail_x1, delta_baseline_pt: None }
    }
}

/// The line that states the difference, and its interval when that is drawn.
fn delta_line_text(data: &EstimationData, with_ci: bool) -> String {
    let ci_suffix = if with_ci {
        let pct_raw = format!("{:.2}", data.confidence.percent());
        let pct = curvebook_math::format::trim_decimal_trailing_zeros(&pct_raw);
        format!(", {pct}% CI")
    } else {
        String::new()
    };
    let (prefix, op) = match data.effect_mode {
        EffectMode::GeometricMeanRatio => ("Ratio", "/"),
        EffectMode::SampleMedianDiff | EffectMode::HodgesLehmannMedianDiff => ("\u{0394} med", "\u{2212}"),
        EffectMode::TrimmedMeanDiff => ("\u{0394} trim", "\u{2212}"),
        EffectMode::ArithmeticMeanDiff => ("\u{0394}", "\u{2212}"),
    };
    format!("{prefix} = {} ({} {op} {}{ci_suffix})", format_point_value(data.diff), data.group_b.label, data.group_a.label)
}

/// True when the line with the difference has no room beside the names of the groups.
fn delta_line_meets_names(
    scene: &ChartScene,
    drawn_before: usize,
    data: &EstimationData,
    style: &crate::ResolvedFigureStyle,
    typography: &curvebook_text::ExportTypography,
) -> bool {
    let foot = scene.plot_rect_pt.bottom();
    let width = |t: &PositionedText| text_metrics(&t.rich.plain_text(), t.font_size_pt, typography).width_pt;
    let names_end = scene
        .primitives
        .iter()
        .skip(drawn_before)
        .filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t) } else { None })
        .filter(|t| t.anchor_pt.y > foot && t.anchor_pt.y < foot + 16.0)
        .map(|t| t.anchor_pt.x + if matches!(t.anchor, TextAnchor::Middle) { 0.5 * width(t) } else { 2.0 })
        .fold(0.0_f64, f64::max);
    let half = 0.5 * text_metrics(&delta_line_text(data, data.diff_ci.is_some()), style.dense_pt, typography).width_pt;
    let centre = FloatingAxisLayout::beside(scene.plot_rect_pt, scene.width_pt).effect_x;
    (centre - half).min(scene.width_pt - 2.0 - 2.0 * half) < names_end + 3.0
}

fn emit_group_mean_ci(scene: &mut ChartScene, group: &EstimationGroup, cx: f64, y_axis: &SegmentedAxis, clip: RectPt, color: Rgba8, paired: bool) {
    let ci_stroke = StrokePaint::solid(Rgba8::rgb(25, 28, 34), 1.5);
    emit_interval(scene, y_axis, (group.ci_lo, group.ci_hi), cx, 3.2, ci_stroke, clip);
    warn_hidden_summary(&mut scene.warnings, y_axis, &group.label, group.mean, "its mark is");
    if let Some((_, y_mean_pt)) = y_axis.map_value(group.mean) {
        if paired {
            let marker = MarkerStyle {
                shape: MarkerShape::Circle,
                fill_mode: MarkerFillMode::Filled,
                size_pt: 5.2,
                fill_color: color,
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: 0.9,
            };
            emit_marker(&mut scene.primitives, PointPt::new(cx, y_mean_pt), &marker, Some(clip));
        } else {
            let half_bar = 10.0;
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(cx - half_bar, y_mean_pt), PointPt::new(cx + half_bar, y_mean_pt)),
                fill: None,
                stroke: Some(StrokePaint::solid(Rgba8::BLACK, 2.0)),
                clip: Some(clip),
            });
        }
    }
}

fn effect_anchor_value(data: &EstimationData, v: f64) -> f64 {
    match data.effect_mode {
        EffectMode::GeometricMeanRatio => data.group_a.mean * v,
        EffectMode::ArithmeticMeanDiff | EffectMode::SampleMedianDiff | EffectMode::HodgesLehmannMedianDiff | EffectMode::TrimmedMeanDiff => {
            data.group_a.mean + v
        }
    }
}

fn render_floating_difference_axis(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    style: &crate::ResolvedFigureStyle,
    data: &EstimationData,
    y_axis: &SegmentedAxis,
    layout: FloatingAxisLayout,
    typography: &curvebook_text::ExportTypography,
) {
    let FloatingAxisLayout { left_r, effect_x, right_spine_x, right_avail_x1, delta_baseline_pt } = layout;
    let y_scale = y_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
    let is_ratio = data.effect_mode == EffectMode::GeometricMeanRatio;
    let is_log = is_log_like(y_scale);
    let (dom_lo, dom_hi) = y_axis
        .segments
        .first()
        .map_or((data.group_a.mean - 1.0, data.group_a.mean + 1.0), |s| (s.domain_min.min(s.domain_max), s.domain_min.max(s.domain_max)));
    let (max_diff_lo, max_diff_hi) = if is_ratio {
        let lo = (dom_lo / data.group_a.mean).max(f64::MIN_POSITIVE);
        let hi = (dom_hi / data.group_a.mean).max(lo * 1.01);
        (lo, hi)
    } else {
        (dom_lo - data.group_a.mean, dom_hi - data.group_a.mean)
    };
    let baseline = if is_ratio { 1.0_f64 } else { 0.0_f64 };

    let mut d_lo = baseline.min(data.diff);
    let mut d_hi = baseline.max(data.diff);
    if let Some((diff_ci_lo, diff_ci_hi)) = data.diff_ci {
        d_lo = d_lo.min(diff_ci_lo);
        d_hi = d_hi.max(diff_ci_hi);
    }
    if let Some(ref dens) = data.diff_density {
        d_lo = d_lo.min(dens.support_min);
        d_hi = d_hi.max(dens.support_max);
    }
    if is_ratio {
        d_lo = (d_lo / 1.12).max(max_diff_lo);
        d_hi = (d_hi * 1.12).min(max_diff_hi);
    } else {
        let d_span = (d_hi - d_lo).abs();
        let max_diff_span = (max_diff_hi - max_diff_lo).abs();
        let d_pad = if d_span > 0.0 {
            d_span * 0.12
        } else if max_diff_span > 0.0 {
            max_diff_span * 0.12
        } else {
            0.12
        };
        d_lo = (d_lo - d_pad).max(max_diff_lo);
        d_hi = (d_hi + d_pad).min(max_diff_hi);
    }
    if d_hi <= d_lo {
        d_lo = max_diff_lo;
        d_hi = max_diff_hi;
    }

    let diff_scale = if is_ratio && is_log { y_scale } else { AxisScale::Linear };
    let mut diff_axis_spec = AxisSpec::linear(if is_ratio { "Geometric mean ratio" } else { "Mean difference" });
    diff_axis_spec.segments = vec![AxisSegment { scale: diff_scale, ..AxisSegment::default() }];
    let (_, y_d_lo_pt) = y_axis.map_value(effect_anchor_value(data, d_lo)).unwrap_or((0, left_r.bottom()));
    let (_, y_d_hi_pt) = y_axis.map_value(effect_anchor_value(data, d_hi)).unwrap_or((0, left_r.y));
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let diff_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &diff_axis_spec,
        crate::scales::AxisOrientation::Vertical,
        y_d_lo_pt,
        y_d_hi_pt,
        (d_lo, d_hi),
        legacy_v1,
    );

    let d_span = (d_hi - d_lo).abs();
    let bound_tol = 1e-9 * (max_diff_hi - max_diff_lo).abs();
    let mut tick_vals: Vec<f64> = Vec::new();
    let mut dummy_w = Vec::new();
    if let Some(seg) = diff_axis.segments.first() {
        let (majors, _) = compute_segment_tick_values(seg, None, false, &mut dummy_w);
        tick_vals.extend(majors.into_iter().filter(|&v| v >= max_diff_lo - bound_tol && v <= max_diff_hi + bound_tol));
    }
    if !tick_vals.iter().any(|&v| (v - baseline).abs() <= 1e-9 * d_span) && (max_diff_lo..=max_diff_hi).contains(&baseline) {
        tick_vals.push(baseline);
    }
    tick_vals.sort_by(f64::total_cmp);
    tick_vals.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * d_span);

    let spine_d_lo = tick_vals.first().copied().unwrap_or(d_lo).min(d_lo).max(max_diff_lo);
    let spine_d_hi = tick_vals.last().copied().unwrap_or(d_hi).max(d_hi).min(max_diff_hi);
    let (_, spine_bot_pt) = y_axis.map_value(effect_anchor_value(data, spine_d_lo)).unwrap_or((0, left_r.bottom()));
    let (_, spine_top_pt) = y_axis.map_value(effect_anchor_value(data, spine_d_hi)).unwrap_or((0, left_r.y));

    let axis_stroke = StrokePaint::solid(Rgba8::BLACK, graph.spec.y_axis.stroke_width_pt.max(0.9));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(right_spine_x, spine_top_pt), PointPt::new(right_spine_x, spine_bot_pt)),
        fill: None,
        stroke: Some(axis_stroke),
        clip: None,
    });

    let policy = LocaleNumberPolicy::default();
    let clean_vals: Vec<f64> = tick_vals.iter().map(|&tv| if !is_ratio && tv.abs() < 1e-12 * d_span { 0.0 } else { tv }).collect();
    let rich_labels = format_tick_series_rich(&clean_vals, diff_scale, graph.spec.y_axis.tick_format, &policy);
    let raw_max_lbl_w = rich_labels.iter().map(|r| text_metrics(&r.plain_text(), style.tick_pt, typography).width_pt).fold(0.0_f64, f64::max);
    let avail_tick_w = (right_avail_x1 - (right_spine_x + 6.5)).max(8.0);
    let tick_font_pt = if raw_max_lbl_w > avail_tick_w && raw_max_lbl_w > 0.0 {
        (style.tick_pt * (avail_tick_w / raw_max_lbl_w)).clamp_or_lo(5.0, style.tick_pt)
    } else {
        style.tick_pt
    };
    let mut max_lbl_w = 0.0_f64;
    for (clean_v, rich) in clean_vals.into_iter().zip(rich_labels) {
        if let Some((_, y_pt)) = y_axis.map_value(effect_anchor_value(data, clean_v)) {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(right_spine_x, y_pt), PointPt::new(right_spine_x + 4.0, y_pt)),
                fill: None,
                stroke: Some(axis_stroke),
                clip: None,
            });
            max_lbl_w = max_lbl_w.max(text_metrics(&rich.plain_text(), tick_font_pt, typography).width_pt);
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich,
                anchor_pt: PointPt::new(right_spine_x + 6.5, y_pt + 3.0),
                anchor: TextAnchor::Start,
                font_size_pt: tick_font_pt,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            }));
        }
    }

    let right_title = graph.spec.y2_axis.as_ref().map(|a| a.title.trim()).filter(|t| !t.is_empty()).map(String::from).unwrap_or_else(|| {
        match (data.effect_mode, data.paired) {
            (EffectMode::GeometricMeanRatio, true) => format!("Ratio of paired geometric means ({} / {})", data.group_b.label, data.group_a.label),
            (EffectMode::GeometricMeanRatio, false) => format!("Ratio of geometric means ({} / {})", data.group_b.label, data.group_a.label),
            (EffectMode::SampleMedianDiff, true) => {
                format!("Paired median difference ({} \u{2212} {})", data.group_b.label, data.group_a.label)
            }
            (EffectMode::SampleMedianDiff, false) => {
                format!("Median difference ({} \u{2212} {})", data.group_b.label, data.group_a.label)
            }
            (EffectMode::HodgesLehmannMedianDiff, true) => {
                format!("Hodges\u{2013}Lehmann shift ({} \u{2212} {})", data.group_b.label, data.group_a.label)
            }
            (EffectMode::HodgesLehmannMedianDiff, false) => {
                format!("Hodges\u{2013}Lehmann diff. ({} \u{2212} {})", data.group_b.label, data.group_a.label)
            }
            (EffectMode::TrimmedMeanDiff, true) => {
                format!("Paired trimmed mean diff. ({} \u{2212} {})", data.group_b.label, data.group_a.label)
            }
            (EffectMode::TrimmedMeanDiff, false) => {
                format!("Trimmed mean difference ({} \u{2212} {})", data.group_b.label, data.group_a.label)
            }
            (EffectMode::ArithmeticMeanDiff, true) => format!("Paired mean difference ({} \u{2212} {})", data.group_b.label, data.group_a.label),
            (EffectMode::ArithmeticMeanDiff, false) => format!("Mean difference ({} \u{2212} {})", data.group_b.label, data.group_a.label),
        }
    });
    // The title ends above the line with the difference.
    let title_foot =
        if legacy_v1 { scene.height_pt } else { delta_baseline_pt.unwrap_or(left_r.bottom() + 13.0).min(scene.height_pt) - style.dense_pt };
    let max_title_span = (title_foot - 8.0).max(12.0);
    let title_width = |t: &str, pt: f64| t.lines().map(|l| text_metrics(l, pt, typography).width_pt).fold(0.0_f64, f64::max);
    let too_small_on_one_line = style.tick_pt * max_title_span < super::multi_group::MIN_TITLE_PT * title_width(&right_title, style.tick_pt);
    let right_title = if legacy_v1 || !too_small_on_one_line {
        right_title
    } else {
        super::multi_group::break_title_to_panel(&right_title, max_title_span, style.tick_pt, typography)
    };
    let raw_title_w = title_width(&right_title, style.tick_pt);
    let title_font_pt = if raw_title_w > max_title_span && raw_title_w > 0.0 {
        (style.tick_pt * (max_title_span / raw_title_w)).clamp_or_lo(5.0, style.tick_pt)
    } else {
        style.tick_pt
    };
    let fitted_right_title = right_title
        .lines()
        .map(|l| crate::scales::truncate_plain_to_width_pt(l, max_title_span, title_font_pt, typography))
        .collect::<Vec<_>>()
        .join("\n");
    let half_title_h = 0.5 * title_width(&fitted_right_title, title_font_pt);
    // Further lines stand between the first one and the axis.
    let further_lines_pt = 1.2 * title_font_pt * (fitted_right_title.lines().count().saturating_sub(1) as f64);
    let title_x = (right_spine_x + 12.0 + max_lbl_w + 8.0 + further_lines_pt).min((right_avail_x1 - 0.5 * title_font_pt).max(0.0));
    let title_y_lo = (2.0 + half_title_h).min(title_foot * 0.5);
    let title_y_hi = (title_foot - 2.0 - half_title_h).max(title_y_lo);
    let title_y = (0.5 * (spine_top_pt + spine_bot_pt)).clamp_or_lo(title_y_lo, title_y_hi);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain(fitted_right_title),
        anchor_pt: PointPt::new(title_x, title_y),
        anchor: TextAnchor::Middle,
        font_size_pt: title_font_pt,
        rotation_deg: 90.0,
        color: Rgba8::BLACK,
    }));

    // Shaded bootstrap half-violin behind the BCa CI whisker and point dot (`R26.7`).
    let half_violin_w = (right_spine_x - effect_x - 3.0).clamp_or_lo(10.0, 26.0);
    let eff_clip = RectPt::new(effect_x - 14.0, left_r.y - 6.0, 14.0 + half_violin_w + 4.0, left_r.height + 12.0);
    if graph.spec.estimation.show_bootstrap_curve
        && let Some(ref dens) = data.diff_density
        && dens.points.len() >= 2
    {
        let mapped_profile: Vec<(f64, f64)> = dens.points.iter().map(|&(v, d)| (effect_anchor_value(data, v), d)).collect();
        let violin_col = graph.spec.palette.color_at(0);
        emit_half_violin_polygon(
            scene,
            &HalfViolinSpec {
                profile: &mapped_profile,
                base_coord_pt: effect_x,
                signed_max_width_pt: half_violin_w,
                val_axis: y_axis,
                is_horizontal: false,
                fill: FillPaint::solid(violin_col.with_alpha(95)),
                stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.85)),
                clip: eff_clip,
                legacy_v1: matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1),
            },
        );
    }

    let drew_diff_ci = data.diff_ci.is_some_and(|(lo, hi)| {
        let anchored = (effect_anchor_value(data, lo), effect_anchor_value(data, hi));
        emit_interval(scene, y_axis, anchored, effect_x, 3.5, StrokePaint::solid(Rgba8::BLACK, 2.0), eff_clip)
    });
    if let Some((_, y_eff_pt)) = y_axis.map_value(effect_anchor_value(data, data.diff)) {
        let eff_marker = diag_circle_marker(&graph.spec, Rgba8::BLACK, 6.8, 0.9);
        emit_marker(&mut scene.primitives, PointPt::new(effect_x, y_eff_pt), &eff_marker, Some(eff_clip));
    } else {
        warn_hidden_marks(scene, 1, "estimate of the difference");
    }

    let delta_lbl = delta_line_text(data, drew_diff_ci);
    let max_delta_w = (scene.width_pt - 4.0).max(12.0);
    let raw_delta_w = text_metrics(&delta_lbl, style.dense_pt, typography).width_pt;
    let delta_font_pt = if raw_delta_w > max_delta_w && raw_delta_w > 0.0 {
        (style.dense_pt * (max_delta_w / raw_delta_w)).clamp_or_lo(5.0, style.dense_pt)
    } else {
        style.dense_pt
    };
    let fitted_delta_lbl = crate::scales::truncate_plain_to_width_pt(&delta_lbl, max_delta_w, delta_font_pt, typography);
    let half_delta_w = 0.5 * text_metrics(&fitted_delta_lbl, delta_font_pt, typography).width_pt;
    let delta_x_lo = (2.0 + half_delta_w).min(scene.width_pt * 0.5);
    let delta_x_hi = (scene.width_pt - 2.0 - half_delta_w).max(delta_x_lo);
    let delta_x = effect_x.clamp_or_lo(delta_x_lo, delta_x_hi);
    let delta_y = delta_baseline_pt.unwrap_or_else(|| (left_r.bottom() + 13.0).min((scene.height_pt - 2.0).max(delta_font_pt)));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain(fitted_delta_lbl),
        anchor_pt: PointPt::new(delta_x, delta_y),
        anchor: TextAnchor::Middle,
        font_size_pt: delta_font_pt,
        rotation_deg: 0.0,
        color: Rgba8::rgb(45, 50, 58),
    }));
}

fn summarize_unpaired_estimation(
    obs_a: &[ObsPoint],
    obs_b: &[ObsPoint],
    confidence: ConfidenceLevel,
    effect_mode: EffectMode,
    welch: bool,
    trim_proportion: f64,
) -> Option<EstimationStatsTuple> {
    if obs_a.len() < 2 || obs_b.len() < 2 {
        return None;
    }
    let vals_a: Vec<f64> = obs_a.iter().map(|o| o.value).collect();
    let vals_b: Vec<f64> = obs_b.iter().map(|o| o.value).collect();
    match effect_mode {
        EffectMode::GeometricMeanRatio => {
            let (ma, loa, hia) = group_geom_mean_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_geom_mean_ci(&vals_b, confidence)?;
            let res = if welch {
                lognormal_welch_t_test(&vals_b, &vals_a, true, confidence).ok()?
            } else {
                lognormal_unpaired_t_test(&vals_b, &vals_a, true, confidence).ok()?
            };
            let ratio = res.geometric_mean_ratio?;
            Some((ma, loa, hia, mb, lob, hib, ratio, sanitize_ci_bounds(res.geometric_mean_ratio_ci, true)))
        }
        EffectMode::SampleMedianDiff => {
            let (ma, loa, hia) = group_median_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_median_ci(&vals_b, confidence)?;
            let d = mb - ma;
            Some((ma, loa, hia, mb, lob, hib, d, None))
        }
        EffectMode::HodgesLehmannMedianDiff => {
            let (ma, loa, hia) = group_median_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_median_ci(&vals_b, confidence)?;
            let res = mann_whitney_u(&vals_b, &vals_a, true, confidence).ok()?;
            Some((ma, loa, hia, mb, lob, hib, res.hodges_lehmann_diff, sanitize_ci_bounds(res.hodges_lehmann_ci, false)))
        }
        EffectMode::TrimmedMeanDiff => {
            let tm_a = summarize_trimmed_mean(&vals_a, trim_proportion, confidence).ok()?;
            let tm_b = summarize_trimmed_mean(&vals_b, trim_proportion, confidence).ok()?;
            let (loa, hia) = if varies_only_by_rounding(&vals_a) {
                (tm_a.trimmed_mean, tm_a.trimmed_mean)
            } else {
                tm_a.trimmed_mean_ci.unwrap_or((tm_a.trimmed_mean, tm_a.trimmed_mean))
            };
            let (lob, hib) = if varies_only_by_rounding(&vals_b) {
                (tm_b.trimmed_mean, tm_b.trimmed_mean)
            } else {
                tm_b.trimmed_mean_ci.unwrap_or((tm_b.trimmed_mean, tm_b.trimmed_mean))
            };
            match yuen_unpaired_test(&vals_b, &vals_a, trim_proportion, AlternativeHypothesis::TwoSided, confidence) {
                Ok(res) => Some((tm_a.trimmed_mean, loa, hia, tm_b.trimmed_mean, lob, hib, res.difference, sanitize_ci_bounds(Some(res.ci), false))),
                Err(_) => Some((tm_a.trimmed_mean, loa, hia, tm_b.trimmed_mean, lob, hib, tm_b.trimmed_mean - tm_a.trimmed_mean, None)),
            }
        }
        EffectMode::ArithmeticMeanDiff => {
            let (ma, loa, hia) = group_mean_ci(&vals_a, confidence)?;
            let (mb, lob, hib) = group_mean_ci(&vals_b, confidence)?;
            let (d, ci_opt) = unpaired_diff_ci(&vals_b, &vals_a, confidence, welch)?;
            Some((ma, loa, hia, mb, lob, hib, d, ci_opt))
        }
    }
}

struct TwoGroupLinkContext<'a> {
    confidence: ConfidenceLevel,
    linked_method: Option<TwoGroupMethod>,
    linked_boot_spec: Option<BootstrapCiSpec>,
    linked_res_opt: Option<&'a ResultSheet>,
    stat_paired: Option<bool>,
    welch: bool,
    effect_mode: EffectMode,
    trim_proportion: f64,
    paired_trimmed_estimand: PairedTrimmedEstimand,
    preferred_cols: Option<(usize, usize)>,
    mv_group_col: Option<usize>,
    mv_resp_col: Option<usize>,
    subject_variable: Option<usize>,
    linked_control_col: Option<usize>,
    is_one_way_anova: bool,
    reverse_direction: bool,
    source_ds: Option<&'a DataSheet>,
}

fn resolve_two_group_link_context<'a>(
    graph: &GraphSheet,
    doc: &'a ProjectDocument,
    want_paired_lines: bool,
    comp_mode: EstimationComparisonMode,
    warnings: &mut Vec<ChartWarning>,
) -> Option<TwoGroupLinkContext<'a>> {
    let mut ctx = TwoGroupLinkContext {
        confidence: ConfidenceLevel::DEFAULT_95,
        linked_method: None,
        linked_boot_spec: None,
        linked_res_opt: None,
        stat_paired: None,
        welch: false,
        effect_mode: EffectMode::ArithmeticMeanDiff,
        trim_proportion: 0.20,
        paired_trimmed_estimand: PairedTrimmedEstimand::default(),
        preferred_cols: None,
        mv_group_col: None,
        mv_resp_col: None,
        subject_variable: None,
        linked_control_col: None,
        is_one_way_anova: false,
        reverse_direction: false,
        source_ds: None,
    };

    if let Some(res) = find_matching_result_where_checked(graph, doc, warnings, |r| {
        matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_))
    }) {
        ctx.confidence = res.analysis.confidence_level;
        match &res.analysis.kind {
            AnalysisKind::TwoGroupComparison(tg) => {
                ctx.linked_res_opt = Some(res);
                ctx.linked_method = Some(tg.method);
                ctx.linked_boot_spec = tg.bootstrap_ci;
                ctx.trim_proportion = tg.trim_proportion;
                ctx.paired_trimmed_estimand = tg.paired_trimmed_estimand;
                let method_paired = tg.method.is_paired();
                ctx.stat_paired = Some(method_paired);
                if !method_paired && (want_paired_lines || comp_mode == EstimationComparisonMode::PairedRepeated) {
                    warnings.push(ChartWarning::new(
                        "paired_lines_ignored_for_unpaired_test",
                        format!("paired slope lines ignored because linked {:?} analysis is unpaired", tg.method),
                    ));
                }
                ctx.welch = matches!(tg.method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT);
                ctx.effect_mode = match tg.method {
                    TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT | TwoGroupMethod::RatioPairedT => {
                        EffectMode::GeometricMeanRatio
                    }
                    TwoGroupMethod::PairedSignTest | TwoGroupMethod::ShiftFunction => EffectMode::SampleMedianDiff,
                    TwoGroupMethod::MannWhitneyU
                    | TwoGroupMethod::BrunnerMunzel
                    | TwoGroupMethod::WilcoxonSignedRank
                    | TwoGroupMethod::KolmogorovSmirnov => EffectMode::HodgesLehmannMedianDiff,
                    TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT => EffectMode::TrimmedMeanDiff,
                    TwoGroupMethod::UnpairedT
                    | TwoGroupMethod::WelchT
                    | TwoGroupMethod::PairedT
                    | TwoGroupMethod::OneSampleT { .. }
                    | TwoGroupMethod::OneSampleWilcoxon { .. }
                    | TwoGroupMethod::OneSampleRatioT { .. } => EffectMode::ArithmeticMeanDiff,
                };
                if matches!(tg.method, TwoGroupMethod::KolmogorovSmirnov) {
                    warnings.push(ChartWarning::notice(
                        "estimation_plot_ks_median_shift",
                        "Kolmogorov-Smirnov tests distributional equality; floating difference axis displays Hodges-Lehmann median shift",
                    ));
                }
                ctx.mv_group_col = tg.mv_group_column;
                ctx.mv_resp_col = tg.mv_response_column;
                ctx.subject_variable = tg.subject_variable;
                ctx.reverse_direction = !tg.effective_difference_direction().is_reversed();
                if let [a, b, ..] = res.analysis.selected_data_sets.as_slice() {
                    ctx.preferred_cols = Some((*a, *b));
                }
            }
            AnalysisKind::OneWayAnova(anova) => {
                ctx.linked_res_opt = Some(res);
                ctx.is_one_way_anova = true;
                if matches!(
                    anova.method,
                    curvebook_doc::OneWayMethod::RepeatedMeasures { .. }
                        | curvebook_doc::OneWayMethod::LognormalRepeatedMeasures { .. }
                        | curvebook_doc::OneWayMethod::Friedman
                ) {
                    ctx.stat_paired = Some(true);
                }
                ctx.linked_control_col = anova.multiplicity.effective_control_column();
                if let [a, b, ..] = res.analysis.selected_data_sets.as_slice() {
                    ctx.preferred_cols = Some((*a, *b));
                }
            }
            _ => {}
        }
        ctx.source_ds = resolve_analysis_source_data_sheet(res, graph, doc);
    } else if has_blocked_matching_result(graph, doc, |r| {
        matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_))
    }) {
        return None;
    }

    if graph.spec.estimation.effect_size == EstimationEffectSize::MedianDifference
        && matches!(ctx.effect_mode, EffectMode::ArithmeticMeanDiff | EffectMode::HodgesLehmannMedianDiff)
    {
        ctx.effect_mode = EffectMode::SampleMedianDiff;
    }
    Some(ctx)
}

fn extract_estimation_data(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<EstimationData> {
    let want_paired_lines = effective_paired_lines(graph);
    let comp_mode = graph.spec.estimation.comparison_mode;
    let ctx = resolve_two_group_link_context(graph, doc, want_paired_lines, comp_mode, warnings)?;
    let confidence = ctx.confidence;
    let linked_method = ctx.linked_method;
    let linked_boot_spec = ctx.linked_boot_spec;
    let linked_res_opt = ctx.linked_res_opt;
    let welch = ctx.welch;
    let mut effect_mode = ctx.effect_mode;
    let trim_proportion = ctx.trim_proportion;
    let paired_trimmed_estimand = ctx.paired_trimmed_estimand;

    let is_paired = ctx.stat_paired.unwrap_or(match comp_mode {
        EstimationComparisonMode::PairedRepeated => true,
        EstimationComparisonMode::Auto => want_paired_lines,
        EstimationComparisonMode::SharedControl | EstimationComparisonMode::AdjacentPairs => false,
    });
    let draw_paired_lines = is_paired && (want_paired_lines || comp_mode == EstimationComparisonMode::PairedRepeated);

    let ds = ctx.source_ds.or_else(|| resolve_source_data_sheet_checked(graph, doc, warnings))?;
    let extract_opts = TwoGroupExtractOpts {
        preferred_cols: ctx.preferred_cols,
        mv_group_col: ctx.mv_group_col,
        mv_resp_col: ctx.mv_resp_col,
        subject_variable: ctx.subject_variable,
        linked_control_col: ctx.linked_control_col,
        is_one_way_anova: ctx.is_one_way_anova,
        paired: is_paired,
        reverse_direction: ctx.reverse_direction,
    };
    let (label_a, mut obs_a, label_b, mut obs_b, mut paired_links) = extract_two_groups_from_sheet(ds, graph, &extract_opts, warnings)?;

    if effect_mode == EffectMode::GeometricMeanRatio {
        retain_positive_lognormal_observations(&mut obs_a, &mut obs_b, &mut paired_links, is_paired, warnings);
    }

    let (center_a, ci_a_lo, ci_a_hi, center_b, ci_b_lo, ci_b_hi, mut diff, mut diff_ci) = if is_paired {
        summarize_paired_estimation(&paired_links, confidence, effect_mode, linked_method, trim_proportion, paired_trimmed_estimand)?
    } else {
        summarize_unpaired_estimation(&obs_a, &obs_b, confidence, effect_mode, welch, trim_proportion)?
    };

    let allow_median_override = graph.spec.estimation.effect_size == EstimationEffectSize::MedianDifference
        && effect_mode == EffectMode::SampleMedianDiff
        && linked_method != Some(TwoGroupMethod::PairedSignTest);
    let use_bootstrap = linked_boot_spec.is_some()
        || linked_res_opt.is_none()
        || matches!(linked_method, Some(TwoGroupMethod::ShiftFunction))
        || allow_median_override;

    let mut diff_density: Option<BootstrapDensityCurve> = None;
    match (use_bootstrap, effect_mode) {
        (true, EffectMode::TrimmedMeanDiff) => {
            let bootstrap = linked_res_opt
                .and_then(|result| linked_trimmed_bootstrap(result, &label_a, &label_b, obs_a.first()?.source.col, obs_b.first()?.source.col));
            (diff, diff_ci) = bootstrap.map_or_else(
                || {
                    warnings.push(ChartWarning::new(
                        "estimation_bootstrap_degenerate",
                        "Linked studentized bootstrap-t interval unavailable for the plotted groups. Showing the analytic interval when available.",
                    ));
                    (diff, diff_ci)
                },
                |(estimate, interval)| (estimate, Some(interval)),
            );
        }
        (true, _) => {
            let boot_spec = linked_boot_spec.unwrap_or(graph.spec.estimation.bootstrap);
            let is_lognormal = effect_mode == EffectMode::GeometricMeanRatio;
            let (vals_a, vals_b): (Vec<f64>, Vec<f64>) = if is_paired {
                (paired_links.iter().map(|&(a, _)| a).collect(), paired_links.iter().map(|&(_, b)| b).collect())
            } else {
                (obs_a.iter().map(|o| o.value).collect(), obs_b.iter().map(|o| o.value).collect())
            };
            let eff_kind = if graph.spec.estimation.effect_size == EstimationEffectSize::MedianDifference
                || matches!(effect_mode, EffectMode::SampleMedianDiff | EffectMode::HodgesLehmannMedianDiff)
            {
                EstimationEffectSize::MedianDifference
            } else {
                EstimationEffectSize::MeanDifference
            };
            let (ctrl_col, test_col) = match (obs_a.first(), obs_b.first()) {
                (Some(oa), Some(ob)) if oa.source.col != ob.source.col => (Some(oa.source.col), Some(ob.source.col)),
                _ => {
                    let (p0, p1) = ctx.preferred_cols.unwrap_or((0, 1));
                    if ctx.reverse_direction { (Some(p1), Some(p0)) } else { (Some(p0), Some(p1)) }
                }
            };
            let query = BootstrapQuery {
                linked_res: linked_res_opt,
                ctrl_col,
                test_col,
                a: &vals_b,
                b: &vals_a,
                paired: is_paired,
                effect: eff_kind,
                is_lognormal,
                confidence,
                spec: boot_spec,
            };
            match resolve_bootstrap_distribution(&query) {
                Ok(dist) => {
                    // Only override parametric CI and attach bootstrap density when bootstrap CI was
                    // explicitly requested on the linked analysis, the graph is unlinked, or the
                    // graph explicitly overrides an analytic test to SampleMedianDiff.
                    if linked_boot_spec.is_some()
                        || linked_res_opt.is_none()
                        || matches!(linked_method, Some(TwoGroupMethod::ShiftFunction))
                        || allow_median_override
                    {
                        diff = dist.ci.estimate;
                        diff_ci = Some((dist.ci.lower, dist.ci.upper));
                        if effect_mode == EffectMode::HodgesLehmannMedianDiff {
                            effect_mode = EffectMode::SampleMedianDiff;
                        }
                        diff_density = dist.density;
                    }
                }
                Err(reason) => {
                    warnings.push(ChartWarning::new("estimation_bootstrap_degenerate", format!("bootstrap CI unavailable: {reason}")));
                }
            }
        }
        (false, _) => {}
    }

    diff_ci = sanitize_ci_bounds(diff_ci, effect_mode == EffectMode::GeometricMeanRatio);

    if diff_ci.is_none() {
        if !warnings.iter().any(|w| w.code == "estimation_bootstrap_degenerate") {
            let is_const = |obs: &[ObsPoint]| {
                let vals: Vec<f64> = obs.iter().map(|o| o.value).collect();
                varies_only_by_rounding(&vals)
            };
            let zero_var_groups = is_const(&obs_a) && is_const(&obs_b);
            if zero_var_groups {
                warnings.push(ChartWarning::new("estimation_bootstrap_degenerate", "zero-variance groups: confidence interval omitted"));
            }
        }
        warnings.push(ChartWarning::new(
            "estimation_plot_ci_unavailable",
            format!(
                "confidence interval could not be computed for the effect estimate at {:.0}% confidence; omitting CI whisker",
                confidence.percent()
            ),
        ));
    }

    Some(EstimationData {
        group_a: EstimationGroup { label: label_a, obs: obs_a, mean: center_a, ci_lo: ci_a_lo, ci_hi: ci_a_hi },
        group_b: EstimationGroup { label: label_b, obs: obs_b, mean: center_b, ci_lo: ci_b_lo, ci_hi: ci_b_hi },
        diff,
        diff_ci,
        diff_density,
        confidence,
        paired: is_paired,
        draw_paired_lines,
        effect_mode,
        paired_links: if is_paired { paired_links } else { Vec::new() },
    })
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        Cell, ColumnDesignHint, ColumnTable, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, ProjectDocument, SheetId, SizePt, TableArchetype,
    };
    use curvebook_text::{ExportTypography, measure_text_pt_with_typography};

    use crate::{ScenePrimitive, TextAnchor, compile_graph};

    #[test]
    fn two_group_estimation_narrow_short_canvas_keeps_labels_inside_bounds() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).expect("col");
        col.data_sets[0].title = "Vehicle Control Baseline".into();
        col.data_sets[1].title = "High-Dose Treatment Group".into();
        for (r, (a, b)) in [(10.0, 14.0), (11.0, 16.0), (9.5, 15.5), (10.5, 14.8), (11.2, 16.2)].into_iter().enumerate() {
            col.data_sets[0].cells[r][0] = Cell::number(a);
            col.data_sets[1].cells[r][0] = Cell::number(b);
        }
        let ds = DataSheet::new(SheetId::new("est-2g"), "Est2g", TableArchetype::Column(col)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-est-2g"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
        gs.spec.canvas_size_pt = SizePt { width: 220.0, height: 150.0 };
        let scene = compile_graph(&gs, &doc).expect("compile");
        let typo = ExportTypography::default();
        for p in &scene.primitives {
            if let ScenePrimitive::Text(t) = p {
                let w = measure_text_pt_with_typography(&t.rich, t.font_size_pt, &typo, None).width_pt;
                if (t.rotation_deg - 90.0).abs() < 1e-6 {
                    assert!(t.anchor_pt.y - 0.5 * w >= -0.5, "right title clipped top: {}", t.rich.plain_text());
                    assert!(t.anchor_pt.y + 0.5 * w <= scene.height_pt + 0.5, "right title clipped bottom: {}", t.rich.plain_text());
                } else if t.rotation_deg == 0.0 && t.rich.plain_text().starts_with('\u{0394}') {
                    let (x0, x1) = match t.anchor {
                        TextAnchor::Middle => (t.anchor_pt.x - 0.5 * w, t.anchor_pt.x + 0.5 * w),
                        TextAnchor::Start => (t.anchor_pt.x, t.anchor_pt.x + w),
                        TextAnchor::End => (t.anchor_pt.x - w, t.anchor_pt.x),
                    };
                    assert!(x0 >= -0.5 && x1 <= scene.width_pt + 0.5, "delta label clipped: [{x0}, {x1}]");
                }
            }
        }
    }

    #[test]
    fn constant_and_rounding_constant_group_omits_zero_height_whisker() {
        use curvebook_palette::Rgba8;

        use crate::PathCmd;

        let group_ci_color = Rgba8::rgb(25, 28, 34);
        for (tag, vals_a, vals_b) in [
            ("exact_const", &[5.0, 5.0, 5.0, 5.0][..], &[8.0, 9.0, 10.0, 11.0][..]),
            ("ulp_const", &[0.3, 0.1 + 0.2, 0.3, 0.3][..], &[0.6, 0.7, 0.8, 0.9][..]),
        ] {
            let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, vals_a.len()).expect("col");
            col.data_sets[0].title = "Const".into();
            col.data_sets[1].title = "Var".into();
            for (r, (&a, &b)) in vals_a.iter().zip(vals_b).enumerate() {
                col.data_sets[0].cells[r][0] = Cell::number(a);
                col.data_sets[1].cells[r][0] = Cell::number(b);
            }
            let ds = DataSheet::new(SheetId::new(format!("est-{tag}")), "Est", TableArchetype::Column(col)).expect("ds");
            let mut doc = ProjectDocument::default();
            doc.add_data_sheet(ds.clone()).expect("add ds");
            let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{tag}")), &ds).expect("gs");
            gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
            let scene = compile_graph(&gs, &doc).expect("compile");

            let group_ci_paths: Vec<_> = scene
                .primitives
                .iter()
                .filter_map(|p| match p {
                    ScenePrimitive::Path { path, stroke: Some(st), .. } if st.color == group_ci_color && (st.width_pt - 1.5).abs() < 0.05 => {
                        match path.commands.as_slice() {
                            [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] => Some((*p0, *p1)),
                            _ => None,
                        }
                    }
                    _ => None,
                })
                .collect();
            // Only the variable group should emit a whisker (1 vertical stem + 2 caps = 3 paths).
            assert_eq!(group_ci_paths.len(), 3, "{tag}: constant group must not emit zero-height whisker/caps: {group_ci_paths:?}");
            let has_zero_len_stem = group_ci_paths.iter().any(|(p0, p1)| (p0.x - p1.x).abs() < 1e-6 && (p1.y - p0.y).abs() <= 1e-6);
            assert!(!has_zero_len_stem, "{tag}: zero-height vertical whisker stem must not be emitted");
        }
    }

    fn compile_linked_two_group(
        tag: &str,
        hint: ColumnDesignHint,
        method: curvebook_doc::TwoGroupMethod,
        vals_a: &[f64],
        vals_b: &[f64],
    ) -> crate::ChartScene {
        use curvebook_doc::{AnalysisKind, AnalysisSpec, ResultSheet, ResultStatus, TwoGroupSpec};

        let mut col = ColumnTable::new(hint, 2, vals_a.len().max(vals_b.len())).expect("col");
        col.data_sets[0].title = "A".into();
        col.data_sets[1].title = "B".into();
        for (r, &a) in vals_a.iter().enumerate() {
            col.data_sets[0].cells[r][0] = Cell::number(a);
        }
        for (r, &b) in vals_b.iter().enumerate() {
            col.data_sets[1].cells[r][0] = Cell::number(b);
        }
        let ds = DataSheet::new(SheetId::new(format!("ds-{tag}")), "Ext", TableArchetype::Column(col)).expect("ds");
        let spec = AnalysisSpec::new(
            SheetId::new(format!("res-{tag}")),
            ds.id.clone(),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..TwoGroupSpec::default() }),
        )
        .expect("spec");
        let mut rs = ResultSheet::new(spec).expect("rs");
        rs.status = ResultStatus::UpToDate;
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{tag}")), &ds).expect("gs");
        gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
        gs.spec.primary_source_sheet_id = rs.id.clone();

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add ds");
        doc.add_result_sheet(rs).expect("add rs");
        compile_graph(&gs, &doc).expect("compile")
    }

    #[test]
    fn linked_unpaired_estimation_extreme_scales_render_finite_ci_without_spurious_omission() {
        use curvebook_doc::TwoGroupMethod;

        use crate::PathCmd;

        for (tag, scale, method) in [
            ("tiny_student", 1e-165_f64, TwoGroupMethod::UnpairedT),
            ("tiny_welch", 1e-165_f64, TwoGroupMethod::WelchT),
            ("huge_student", 1e160_f64, TwoGroupMethod::UnpairedT),
            ("huge_welch", 1e160_f64, TwoGroupMethod::WelchT),
        ] {
            let scene = compile_linked_two_group(
                tag,
                ColumnDesignHint::UnpairedReplicates,
                method,
                &[1.0 * scale, 2.0 * scale, 3.0 * scale],
                &[4.0 * scale, 5.0 * scale, 6.0 * scale],
            );
            assert!(
                !scene.warnings.iter().any(|w| w.code == "estimation_plot_ci_unavailable"),
                "{tag}: noisy scaled data must not omit diff CI: {:?}",
                scene.warnings
            );
            let has_ci_text = scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("95% CI")));
            assert!(has_ci_text, "{tag}: expected 95% CI footer text");
            let has_effect_whisker = scene.primitives.iter().any(|p| match p {
                ScenePrimitive::Path { path, stroke: Some(st), clip: Some(_), .. } if (st.width_pt - 2.0).abs() < 0.05 => {
                    matches!(path.commands.as_slice(), [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] if (p0.x - p1.x).abs() < 1e-6 && (p1.y - p0.y).abs() > 1.0)
                }
                _ => false,
            });
            assert!(has_effect_whisker, "{tag}: expected non-zero effect CI whisker");
        }
    }

    #[test]
    fn paired_and_overflow_estimation_plots_omit_degenerate_cis_and_preserve_large_offset_variation() {
        use curvebook_doc::TwoGroupMethod;

        // 1. 1-ULP-constant paired differences (`b - a ~ 0.1` with float rounding) must omit diff CI and "95% CI".
        let sc_pconst = compile_linked_two_group(
            "pconst",
            ColumnDesignHint::PairedRepeatedMeasures,
            TwoGroupMethod::PairedT,
            &[1.0, 2.0, 3.0, 4.0],
            &[1.1, 2.1, 3.1, 4.1],
        );
        assert!(sc_pconst.warnings.iter().any(|w| w.code == "estimation_plot_ci_unavailable"), "warnings: {:?}", sc_pconst.warnings);
        assert!(!sc_pconst.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("95% CI"))));

        // 2. Genuine variation (`SD = 1.0`) on large offset (`1e14`) must NOT be falsely rejected as zero-variance.
        let sc_off = compile_linked_two_group(
            "poff",
            ColumnDesignHint::PairedRepeatedMeasures,
            TwoGroupMethod::PairedT,
            &[1e14, 1e14, 1e14],
            &[1e14 + 1.0, 1e14 + 2.0, 1e14 + 3.0],
        );
        assert!(!sc_off.warnings.iter().any(|w| w.code == "estimation_plot_ci_unavailable"), "warnings: {:?}", sc_off.warnings);
        assert!(sc_off.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("95% CI"))));

        // When group A is 0 and group B is 1e14 + {1,2,3}, diff CI is mathematically computed (no
        // `estimation_plot_ci_unavailable` warning), while a sub-pixel (<1e-6 pt) whisker is not drawn
        // and its caption stays honest by omitting ", 95% CI".
        let sc_subpx = compile_linked_two_group(
            "psubpx",
            ColumnDesignHint::PairedRepeatedMeasures,
            TwoGroupMethod::PairedT,
            &[0.0, 0.0, 0.0],
            &[1e14 + 1.0, 1e14 + 2.0, 1e14 + 3.0],
        );
        assert!(!sc_subpx.warnings.iter().any(|w| w.code == "estimation_plot_ci_unavailable"), "warnings: {:?}", sc_subpx.warnings);
        assert!(!sc_subpx.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("95% CI"))));

        // 3. Overflowing unpaired diff CI (`[-1.5e308, 1.5e308]` vs `[0, 0]`) must omit whisker and NOT print "95% CI".
        let sc_ovf =
            compile_linked_two_group("ovf", ColumnDesignHint::UnpairedReplicates, TwoGroupMethod::UnpairedT, &[0.0, 0.0], &[-1.5e308, 1.5e308]);
        assert!(sc_ovf.warnings.iter().any(|w| w.code == "estimation_plot_ci_unavailable"));
        assert!(!sc_ovf.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("95% CI"))));
    }
}
