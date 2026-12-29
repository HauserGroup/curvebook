use std::collections::BTreeMap;

use curvebook_doc::{
    AnalysisKind, AxisSegment, AxisSpec, BootstrapCiSpec, CartesianOrientation, DataSheet, EstimationComparisonMode, EstimationEffectSize,
    GraphSheet, PairedTrimmedEstimand, ProjectDocument, ResultSheet, TableArchetype, TwoGroupMethod, VariableRole,
};
use curvebook_math::sum::SummaryMoments;
use curvebook_math::{ConfidenceLevel, SafeClamp, sorted_finite, varies_only_by_rounding};
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_stats::bootstrap::{BootstrapDensityCurve, two_group_cliffs_delta_stat};
use curvebook_stats::column::summarize_trimmed_mean;
use curvebook_stats::common::quartiles_hinge;
use curvebook_stats::two_group::{
    lognormal_unpaired_t_test, lognormal_welch_t_test, mann_whitney_u, paired_sign_test, ratio_paired_t_test, wilcoxon_matched_pairs,
};
use curvebook_text::LocaleNumberPolicy;

use super::super::super::multivariate::{cell_token, column_categorical_levels};
use super::super::scatter_common::{diag_circle_marker, emit_empty_diagnostic, emit_vertical_whisker};
use super::super::{
    collect_ds_active_values_with_sources, find_matching_result_where_checked, has_blocked_matching_result, resolve_analysis_source_data_sheet,
    resolve_source_data_sheet_checked,
};
use super::shared::{
    BootstrapQuery, ObsPoint, TrimmedContrastQuery, effective_paired_lines, resolve_bootstrap_distribution, resolve_trimmed_contrast,
    sanitize_ci_bounds,
};
use crate::column_grouped::{HalfViolinSpec, emit_half_violin_polygon};
use crate::markers::emit_marker;
use crate::scene::{ChartError, ChartScene, ChartWarning, FillPaint, Path2D, PointPt, RectPt, ScenePrimitive, SourceCellId, StrokePaint};
use crate::survival_cat::{PlotMarginConfig, solid_stroke, update_plot_rect_for_labels};
use crate::xy::{ChromeAxes, SegmentedAxis, render_cartesian_chrome_full};

// ============================================================================
// Cumming Multi-Group & Standardized Contrast Estimation Layout (R26.7)
// ============================================================================

struct CummingGroup {
    label: String,
    col_index: usize,
    obs: Vec<ObsPoint>,
    center: f64,
    spread_lo: f64,
    spread_hi: f64,
    x_pos: f64,
    color: Rgba8,
}

struct CummingContrast {
    /// Index into `groups` beneath which this contrast's half-violin & CI whisker sits.
    plot_group_idx: usize,
    estimate: f64,
    ci: Option<(f64, f64)>,
    density: Option<BootstrapDensityCurve>,
    color: Rgba8,
}

struct CummingData {
    groups: Vec<CummingGroup>,
    contrasts: Vec<CummingContrast>,
    /// Paired line polylines (list of `(group_idx, value)` segments for each matched subject).
    paired_trajectories: Vec<Vec<(usize, f64)>>,
    effect: EstimationEffectSize,
    is_lognormal: bool,
    is_hodges_lehmann: bool,
    is_trimmed: bool,
    is_adjacent: bool,
    paired: bool,
    draw_paired_lines: bool,
    x_bounds: (f64, f64),
    cat_coords: Vec<(f64, String)>,
}

fn compute_cumming_bounds(data: &CummingData) -> ((f64, f64), (f64, f64), String) {
    let mut raw_min = f64::INFINITY;
    let mut raw_max = f64::NEG_INFINITY;
    for g in &data.groups {
        for o in &g.obs {
            raw_min = raw_min.min(o.value);
            raw_max = raw_max.max(o.value);
        }
        raw_min = raw_min.min(g.spread_lo).min(g.center);
        raw_max = raw_max.max(g.spread_hi).max(g.center);
    }
    if !raw_min.is_finite() || !raw_max.is_finite() {
        raw_min = if data.is_lognormal { 0.1 } else { 0.0 };
        raw_max = 1.0;
    }
    let raw_span = raw_max - raw_min;
    let raw_scale = raw_min.abs().max(raw_max.abs());
    let raw_pad = if raw_span > 16.0 * f64::EPSILON * raw_scale {
        raw_span * 0.12
    } else if raw_scale > 0.0 {
        raw_scale * 0.15
    } else {
        0.15
    };
    let raw_bounds = if data.is_lognormal {
        ((raw_min / 1.15).max(f64::MIN_POSITIVE), (raw_max * 1.15).max(raw_min * 1.25))
    } else {
        (raw_min - raw_pad, raw_max + raw_pad)
    };

    let baseline = if data.is_lognormal { 1.0_f64 } else { 0.0_f64 };
    let mut eff_min = baseline;
    let mut eff_max = baseline;
    for c in &data.contrasts {
        eff_min = eff_min.min(c.estimate);
        eff_max = eff_max.max(c.estimate);
        if let Some((lo, hi)) = c.ci {
            eff_min = eff_min.min(lo);
            eff_max = eff_max.max(hi);
        }
        if let Some(ref d) = c.density {
            eff_min = eff_min.min(d.support_min);
            eff_max = eff_max.max(d.support_max);
        }
    }
    let mut eff_bounds = if data.is_lognormal {
        ((eff_min / 1.15).max(f64::MIN_POSITIVE), (eff_max * 1.15).max(eff_min * 1.25))
    } else {
        let eff_span = eff_max - eff_min;
        let eff_pad = if eff_span > 0.0 {
            eff_span * 0.14
        } else if eff_min != 0.0 {
            eff_min.abs() * 0.14
        } else {
            0.5
        };
        (eff_min - eff_pad, eff_max + eff_pad)
    };
    if data.effect == EstimationEffectSize::CliffsDelta {
        eff_bounds.0 = eff_bounds.0.clamp_or_lo(-1.05, -0.05);
        eff_bounds.1 = eff_bounds.1.clamp_or_lo(0.05, 1.05);
    }

    let base_title = if data.is_lognormal {
        if data.paired { "Ratio of paired geometric means" } else { "Ratio of geometric means" }
    } else if data.is_hodges_lehmann {
        if data.paired { "Hodges\u{2013}Lehmann shift" } else { "Hodges\u{2013}Lehmann diff." }
    } else if data.is_trimmed {
        if data.paired { "Paired trimmed mean diff." } else { "Trimmed mean difference" }
    } else {
        match (data.effect, data.paired) {
            (EstimationEffectSize::MeanDifference, true) => "Paired mean difference",
            (EstimationEffectSize::MeanDifference, false) => "Mean difference",
            (EstimationEffectSize::MedianDifference, true) => "Paired median difference",
            (EstimationEffectSize::MedianDifference, false) => "Median difference",
            (EstimationEffectSize::HedgesG, true) => "Hedges' g_z",
            (EstimationEffectSize::HedgesG, false) => "Hedges' g",
            (EstimationEffectSize::CliffsDelta, _) => "Cliff's \u{03b4}",
        }
    };
    let dir_suffix = if let [g0, g1] = data.groups.as_slice() {
        let op = if data.is_lognormal { "/" } else { "\u{2212}" };
        format!(" ({} {op} {})", g1.label, g0.label)
    } else if !data.is_adjacent
        && let Some(g0) = data.groups.first()
    {
        format!(" (vs. {})", g0.label)
    } else if data.is_lognormal {
        String::from(" (test / control)")
    } else {
        String::from(" (test \u{2212} control)")
    };
    (raw_bounds, eff_bounds, format!("{base_title}{dir_suffix}"))
}

fn emit_cumming_paired_trajectories(
    scene: &mut ChartScene,
    data: &CummingData,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    is_horizontal: bool,
    clip: RectPt,
) {
    if !data.draw_paired_lines {
        return;
    }
    let slope_stroke = solid_stroke(Rgba8::rgba(95, 105, 118, 155), 0.85, LineDashStyle::Solid);
    for traj in &data.paired_trajectories {
        let mut pts = Vec::with_capacity(traj.len());
        for &(gi, v) in traj {
            let Some(group) = data.groups.get(gi) else { continue };
            let mapped = if is_horizontal {
                x_axis.map_value(v).zip(y_axis.map_value(group.x_pos))
            } else {
                x_axis.map_value(group.x_pos).zip(y_axis.map_value(v))
            };
            if let Some(((_, px), (_, py))) = mapped {
                pts.push(PointPt::new(px, py));
            }
        }
        for win in pts.windows(2) {
            let &[p0, p1] = win else { continue };
            scene.primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(slope_stroke), clip: Some(clip) });
        }
    }
}

fn emit_cumming_contrasts(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    data: &CummingData,
    eff_axes: (&SegmentedAxis, &SegmentedAxis),
    is_horizontal: bool,
    eff_rect: RectPt,
) {
    let (eff_x_axis, eff_y_axis) = eff_axes;
    let null_val = if data.is_lognormal { 1.0 } else { 0.0 };
    let zero_line = if is_horizontal {
        eff_x_axis.map_value(null_val).map(|(_, x0)| (PointPt::new(x0, eff_rect.y), PointPt::new(x0, eff_rect.bottom())))
    } else {
        eff_y_axis.map_value(null_val).map(|(_, y0)| (PointPt::new(eff_rect.x, y0), PointPt::new(eff_rect.right(), y0)))
    };
    if let Some((p0, p1)) = zero_line {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(p0, p1),
            fill: None,
            stroke: Some(solid_stroke(Rgba8::rgb(95, 105, 118), 0.9, LineDashStyle::Dashed)),
            clip: Some(eff_rect),
        });
    }

    let n_groups = data.groups.len().max(2) as f64;
    let max_half_extent = if is_horizontal {
        ((eff_rect.height / n_groups) * 0.42).clamp_or_lo(10.0, 26.0)
    } else {
        ((eff_rect.width / n_groups) * 0.42).clamp_or_lo(10.0, 28.0)
    };
    for c in &data.contrasts {
        let Some(group) = data.groups.get(c.plot_group_idx) else { continue };
        let group_x = group.x_pos;
        let Some((_, base_coord)) = (if is_horizontal { eff_y_axis.map_value(group_x) } else { eff_x_axis.map_value(group_x) }) else {
            continue;
        };
        let val_axis = if is_horizontal { eff_x_axis } else { eff_y_axis };
        if graph.spec.estimation.show_bootstrap_curve
            && let Some(ref dens) = c.density
            && dens.points.len() >= 2
        {
            emit_half_violin_polygon(
                scene,
                &HalfViolinSpec {
                    profile: &dens.points,
                    base_coord_pt: base_coord,
                    signed_max_width_pt: if is_horizontal { -max_half_extent } else { max_half_extent },
                    val_axis,
                    is_horizontal,
                    fill: FillPaint::solid(c.color.with_alpha(95)),
                    stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.85)),
                    clip: eff_rect,
                    legacy_v1: matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1),
                },
            );
        }
        if let Some((ci_lo, ci_hi)) = c.ci
            && ci_lo.is_finite()
            && ci_hi.is_finite()
            && ci_lo < ci_hi
            && let (Some((_, p_lo)), Some((_, p_hi))) = (val_axis.map_value(ci_lo), val_axis.map_value(ci_hi))
            && (p_hi - p_lo).abs() > 1e-6
        {
            if is_horizontal {
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(p_lo, base_coord), PointPt::new(p_hi, base_coord)),
                    fill: None,
                    stroke: Some(StrokePaint::solid(Rgba8::BLACK, 2.0)),
                    clip: Some(eff_rect),
                });
            } else {
                emit_vertical_whisker(scene, base_coord, p_lo, p_hi, 3.2, StrokePaint::solid(Rgba8::BLACK, 2.0), eff_rect);
            }
        }
        if let Some((_, p_est)) = val_axis.map_value(c.estimate) {
            let center = if is_horizontal { PointPt::new(p_est, base_coord) } else { PointPt::new(base_coord, p_est) };
            let marker = diag_circle_marker(&graph.spec, Rgba8::BLACK, 6.2, 0.85);
            emit_marker(&mut scene.primitives, center, &marker, Some(eff_rect));
        }
    }
}

fn compile_cumming_horizontal(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    data: &CummingData,
    bounds: ((f64, f64), (f64, f64), &str, &str),
    typography: &curvebook_text::ExportTypography,
) {
    let (raw_bounds, eff_bounds, raw_y_title, contrast_title) = bounds;
    let mut frame_cfg = graph.clone();
    frame_cfg.spec.y2_axis = None;
    frame_cfg.spec.y_axis.title.clear();
    frame_cfg.spec.x_axis.title = raw_y_title.to_owned();
    let _ = update_plot_rect_for_labels(scene, &frame_cfg.spec, &data.cat_coords, PlotMarginConfig::default(), typography);
    let union_r = scene.plot_rect_pt;
    let gap_pt = 16.0_f64.min((union_r.width * 0.16).max(2.0));
    let usable_w = (union_r.width - gap_pt).max(2.0);
    let min_raw = 40.0_f64.min(usable_w * 0.57);
    let min_eff = 36.0_f64.min(usable_w * 0.43);
    let raw_w = (usable_w * 0.57).clamp_or_lo(min_raw, (usable_w - min_eff).max(min_raw));
    let eff_w = (usable_w - raw_w).max(1.0);
    let raw_rect = RectPt::new(union_r.x, union_r.y, raw_w, union_r.height);
    let eff_rect = RectPt::new(raw_rect.right() + gap_pt, union_r.y, eff_w, union_r.height);

    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let mut left_graph = frame_cfg.clone();
    left_graph.spec.x_axis.segments = vec![AxisSegment::default()];
    left_graph.spec.y_axis.segments = vec![AxisSegment::default()];
    let raw_x_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &left_graph.spec.x_axis,
        crate::scales::AxisOrientation::Horizontal,
        raw_rect.x,
        raw_rect.right(),
        raw_bounds,
        legacy_v1,
    );
    let cat_y_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &left_graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        raw_rect.bottom(),
        raw_rect.y,
        data.x_bounds,
        legacy_v1,
    );
    scene.plot_rect_pt = raw_rect;
    render_cartesian_chrome_full(
        scene,
        &left_graph,
        doc,
        &ChromeAxes { x: &raw_x_axis, y: &cat_y_axis, y2: None, cat_x: None, cat_y: Some(&data.cat_coords) },
        typography,
    );

    let mut right_graph = frame_cfg;
    right_graph.spec.title.clear();
    right_graph.spec.x_axis.title = contrast_title.to_owned();
    right_graph.spec.x_axis.segments = vec![AxisSegment::default()];
    right_graph.spec.y_axis.segments = vec![AxisSegment::default()];
    right_graph.spec.y_axis.show_tick_labels = false;
    let eff_x_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &right_graph.spec.x_axis,
        crate::scales::AxisOrientation::Horizontal,
        eff_rect.x,
        eff_rect.right(),
        eff_bounds,
        legacy_v1,
    );
    let eff_y_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &right_graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        eff_rect.bottom(),
        eff_rect.y,
        data.x_bounds,
        legacy_v1,
    );
    scene.plot_rect_pt = eff_rect;
    render_cartesian_chrome_full(
        scene,
        &right_graph,
        doc,
        &ChromeAxes { x: &eff_x_axis, y: &eff_y_axis, y2: None, cat_x: None, cat_y: Some(&data.cat_coords) },
        typography,
    );

    emit_cumming_paired_trajectories(scene, data, &raw_x_axis, &cat_y_axis, true, raw_rect);
    let override_idx = crate::PointOverrideIndex::new(&graph.spec);
    let slot_h = if data.groups.len() >= 2 { ((raw_rect.height / (data.groups.len() as f64)) * 0.28).clamp_or_lo(5.0, 18.0) } else { 12.0 };
    for g in &data.groups {
        if let Some((_, cy)) = cat_y_axis.map_value(g.x_pos) {
            emit_cumming_raw_group(
                scene,
                &CummingRawGroupSlot {
                    graph,
                    override_idx: &override_idx,
                    group: g,
                    val_axis: &raw_x_axis,
                    center_coord: cy,
                    slot_half_span: slot_h,
                    clip: raw_rect,
                    paired: data.draw_paired_lines,
                    is_horizontal: true,
                },
            );
        }
    }
    emit_cumming_contrasts(scene, graph, data, (&eff_x_axis, &eff_y_axis), true, eff_rect);
    scene.plot_rect_pt = union_r;
}

pub(super) fn compile_cumming_estimation(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let Some(data) = extract_cumming_data(graph, doc, &mut scene.warnings) else {
        return emit_empty_diagnostic(
            scene,
            "empty_estimation_plot",
            "insufficient multi-group observations (need at least 2 finite values per group) for estimation plot",
        );
    };
    let (raw_bounds, eff_bounds, contrast_title) = compute_cumming_bounds(&data);
    let raw_y_title = if graph.spec.y_axis.title == "Y" || graph.spec.y_axis.title.trim().is_empty() {
        String::from("Value")
    } else {
        graph.spec.y_axis.title.clone()
    };

    if graph.spec.orientation == CartesianOrientation::Horizontal {
        compile_cumming_horizontal(graph, doc, scene, &data, (raw_bounds, eff_bounds, &raw_y_title, &contrast_title), typography);
        return Ok(());
    }

    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let policy = LocaleNumberPolicy::default();
    let mut preview_spec = graph.spec.clone();
    preview_spec.y2_axis = None;
    preview_spec.y_axis.title = raw_y_title.clone();
    preview_spec.x_axis.title.clear();
    let y_raw_preview = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &AxisSpec::linear(&raw_y_title),
        crate::scales::AxisOrientation::Vertical,
        scene.height_pt - 40.0,
        20.0,
        raw_bounds,
        legacy_v1,
    );
    let y_eff_preview = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &AxisSpec::linear(&contrast_title),
        crate::scales::AxisOrientation::Vertical,
        scene.height_pt - 40.0,
        20.0,
        eff_bounds,
        legacy_v1,
    );
    let y_preview_ticks: Vec<(f64, String)> = y_raw_preview
        .preview_tick_labels(&policy, typography)
        .into_iter()
        .chain(y_eff_preview.preview_tick_labels(&policy, typography))
        .map(|lbl| (0.0, lbl))
        .collect();
    let _ = update_plot_rect_for_labels(scene, &preview_spec, &y_preview_ticks, PlotMarginConfig::default(), typography);
    let union_r = scene.plot_rect_pt;

    let panel_gap = 16.0_f64.min((union_r.height * 0.16).max(2.0));
    let usable_h = (union_r.height - panel_gap).max(2.0);
    let min_raw = 36.0_f64.min(usable_h * 0.56);
    let min_eff = 32.0_f64.min(usable_h * 0.44);
    let raw_h = (usable_h * 0.56).clamp_or_lo(min_raw, (usable_h - min_eff).max(min_raw));
    let eff_h = (usable_h - raw_h).max(1.0);
    let raw_rect = RectPt::new(union_r.x, union_r.y, union_r.width, raw_h);
    let eff_rect = RectPt::new(union_r.x, raw_rect.bottom() + panel_gap, union_r.width, eff_h);

    let mut top_graph = graph.clone();
    top_graph.spec.y2_axis = None;
    top_graph.spec.y_axis.title = raw_y_title;
    top_graph.spec.y_axis.segments = vec![AxisSegment::default()];
    top_graph.spec.x_axis.title.clear();
    top_graph.spec.x_axis.show_tick_labels = false;
    top_graph.spec.x_axis.segments = vec![AxisSegment::default()];
    let top_x_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &top_graph.spec.x_axis,
        crate::scales::AxisOrientation::Horizontal,
        raw_rect.x,
        raw_rect.right(),
        data.x_bounds,
        legacy_v1,
    );
    let top_y_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &top_graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        raw_rect.bottom(),
        raw_rect.y,
        raw_bounds,
        legacy_v1,
    );
    scene.plot_rect_pt = raw_rect;
    render_cartesian_chrome_full(
        scene,
        &top_graph,
        doc,
        &ChromeAxes { x: &top_x_axis, y: &top_y_axis, y2: None, cat_x: Some(&data.cat_coords), cat_y: None },
        typography,
    );

    let mut bot_graph = graph.clone();
    bot_graph.spec.title.clear();
    bot_graph.spec.y2_axis = None;
    bot_graph.spec.y_axis.title = contrast_title;
    bot_graph.spec.y_axis.segments = vec![AxisSegment::default()];
    if bot_graph.spec.x_axis.title == "X" {
        bot_graph.spec.x_axis.title.clear();
    }
    bot_graph.spec.x_axis.segments = vec![AxisSegment::default()];
    let bot_x_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &bot_graph.spec.x_axis,
        crate::scales::AxisOrientation::Horizontal,
        eff_rect.x,
        eff_rect.right(),
        data.x_bounds,
        legacy_v1,
    );
    let bot_y_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &bot_graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        eff_rect.bottom(),
        eff_rect.y,
        eff_bounds,
        legacy_v1,
    );
    scene.plot_rect_pt = eff_rect;
    render_cartesian_chrome_full(
        scene,
        &bot_graph,
        doc,
        &ChromeAxes { x: &bot_x_axis, y: &bot_y_axis, y2: None, cat_x: Some(&data.cat_coords), cat_y: None },
        typography,
    );

    emit_cumming_paired_trajectories(scene, &data, &top_x_axis, &top_y_axis, false, raw_rect);
    let override_idx = crate::PointOverrideIndex::new(&graph.spec);
    let slot_half_w = ((raw_rect.width / (data.groups.len().max(2) as f64)) * 0.24).clamp_or_lo(5.0, 18.0);
    for g in &data.groups {
        if let Some((_, cx)) = top_x_axis.map_value(g.x_pos) {
            emit_cumming_raw_group(
                scene,
                &CummingRawGroupSlot {
                    graph,
                    override_idx: &override_idx,
                    group: g,
                    val_axis: &top_y_axis,
                    center_coord: cx,
                    slot_half_span: slot_half_w,
                    clip: raw_rect,
                    paired: data.draw_paired_lines,
                    is_horizontal: false,
                },
            );
        }
    }
    emit_cumming_contrasts(scene, graph, &data, (&bot_x_axis, &bot_y_axis), false, eff_rect);
    scene.plot_rect_pt = union_r;
    Ok(())
}

struct CummingRawGroupSlot<'a> {
    graph: &'a GraphSheet,
    override_idx: &'a crate::PointOverrideIndex<'a>,
    group: &'a CummingGroup,
    val_axis: &'a SegmentedAxis,
    center_coord: f64,
    slot_half_span: f64,
    clip: RectPt,
    paired: bool,
    is_horizontal: bool,
}

fn emit_cumming_raw_group(scene: &mut ChartScene, slot: &CummingRawGroupSlot<'_>) {
    super::shared::emit_estimation_obs_strip(
        scene,
        &super::shared::EstimationObsStrip {
            graph: slot.graph,
            override_idx: slot.override_idx,
            obs: &slot.group.obs,
            group_label: &slot.group.label,
            val_axis: slot.val_axis,
            center_coord: slot.center_coord,
            max_half_span: slot.slot_half_span,
            clip: slot.clip,
            color: slot.group.color,
            dot_r: 2.2,
            stroke_width_pt: 0.4, // design-token-exempt: estimation plot observation marker outline
            legacy_spacing_mult: 2.1,
            paired: slot.paired,
            is_horizontal: slot.is_horizontal,
        },
    );

    let gap_half = 2.2_f64;
    let bar_stroke = StrokePaint::solid(Rgba8::rgb(35, 40, 48), 1.4);
    let Some((_, v_c)) = slot.val_axis.map_value(slot.group.center) else {
        return;
    };
    let Some((_, v_lo)) = slot.val_axis.map_value(slot.group.spread_lo) else {
        return;
    };
    let Some((_, v_hi)) = slot.val_axis.map_value(slot.group.spread_hi) else {
        return;
    };
    if slot.is_horizontal {
        let bar_y = (slot.center_coord - if slot.paired { 7.0 } else { slot.slot_half_span + 4.0 }).max(slot.clip.y + 3.0);
        if v_lo < v_c - gap_half {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(v_lo, bar_y), PointPt::new(v_c - gap_half, bar_y)),
                fill: None,
                stroke: Some(bar_stroke),
                clip: Some(slot.clip),
            });
        }
        if v_hi > v_c + gap_half {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(v_c + gap_half, bar_y), PointPt::new(v_hi, bar_y)),
                fill: None,
                stroke: Some(bar_stroke),
                clip: Some(slot.clip),
            });
        }
    } else {
        let bar_x = (slot.center_coord + if slot.paired { 7.0 } else { slot.slot_half_span + 4.0 }).min(slot.clip.right() - 3.0);
        if v_hi < v_c - gap_half {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(bar_x, v_hi), PointPt::new(bar_x, v_c - gap_half)),
                fill: None,
                stroke: Some(bar_stroke),
                clip: Some(slot.clip),
            });
        }
        if v_lo > v_c + gap_half {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(bar_x, v_c + gap_half), PointPt::new(bar_x, v_lo)),
                fill: None,
                stroke: Some(bar_stroke),
                clip: Some(slot.clip),
            });
        }
    }
}

fn summarize_group_center_spread(vals: &[f64], use_median: bool, ctx: &CummingLinkContext<'_>) -> (f64, f64, f64) {
    if ctx.is_lognormal {
        let pos: Vec<f64> = vals.iter().copied().filter(|&v| v.is_finite() && v > 0.0).collect();
        if !pos.is_empty() {
            let ln_vals: Vec<f64> = pos.iter().map(|v| v.ln()).collect();
            if let Ok(m) = SummaryMoments::from_slice(&ln_vals) {
                let gm = m.mean.exp();
                if varies_only_by_rounding(&pos) || !gm.is_finite() {
                    return (gm, gm, gm);
                }
                let sd = m.sample_sd().unwrap_or(0.0);
                let (lo, hi) = ((m.mean - sd).exp(), (m.mean + sd).exp());
                return if lo.is_finite() && hi.is_finite() && lo < hi { (gm, lo, hi) } else { (gm, gm, gm) };
            }
        }
    }
    if ctx.is_trimmed
        && let Ok(tm) = summarize_trimmed_mean(vals, ctx.trim_proportion, ctx.confidence)
    {
        let (lo, hi) = if varies_only_by_rounding(vals) {
            (tm.trimmed_mean, tm.trimmed_mean)
        } else {
            tm.trimmed_mean_ci.unwrap_or((tm.trimmed_mean, tm.trimmed_mean))
        };
        return (tm.trimmed_mean, lo, hi);
    }
    if use_median {
        let sorted = sorted_finite(vals);
        if let Some((q1, med, q3)) = quartiles_hinge(&sorted) {
            return if varies_only_by_rounding(&sorted) { (med, med, med) } else { (med, q1, q3) };
        }
    }
    if let Ok(m) = SummaryMoments::from_slice(vals) {
        if varies_only_by_rounding(vals) {
            return (m.mean, m.mean, m.mean);
        }
        let sd = m.sample_sd().unwrap_or(0.0);
        let (lo, hi) = (m.mean - sd, m.mean + sd);
        return if sd.is_finite() && lo.is_finite() && hi.is_finite() && lo < hi { (m.mean, lo, hi) } else { (m.mean, m.mean, m.mean) };
    }
    (0.0, 0.0, 0.0)
}

struct CummingLinkContext<'a> {
    confidence: ConfidenceLevel,
    linked_boot_spec: Option<BootstrapCiSpec>,
    linked_res_opt: Option<&'a ResultSheet>,
    linked_method: Option<TwoGroupMethod>,
    linked_two_group_paired: Option<bool>,
    is_lognormal: bool,
    is_hodges_lehmann: bool,
    is_sample_median: bool,
    is_trimmed: bool,
    trim_proportion: f64,
    paired_trimmed_estimand: PairedTrimmedEstimand,
    selected_cols: Option<Vec<usize>>,
    source_ds: Option<&'a DataSheet>,
}

fn resolve_cumming_link_context<'a>(
    graph: &GraphSheet,
    doc: &'a ProjectDocument,
    warnings: &mut Vec<ChartWarning>,
) -> Option<CummingLinkContext<'a>> {
    let mut ctx = CummingLinkContext {
        confidence: ConfidenceLevel::DEFAULT_95,
        linked_boot_spec: None,
        linked_res_opt: None,
        linked_method: None,
        linked_two_group_paired: None,
        is_lognormal: false,
        is_hodges_lehmann: false,
        is_sample_median: false,
        is_trimmed: false,
        trim_proportion: 0.20,
        paired_trimmed_estimand: PairedTrimmedEstimand::WithinPairDifferences,
        selected_cols: None,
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
                ctx.linked_two_group_paired = Some(tg.method.is_paired());
                ctx.trim_proportion = tg.trim_proportion;
                ctx.paired_trimmed_estimand = tg.paired_trimmed_estimand;
                if graph.spec.estimation.effect_size == EstimationEffectSize::MeanDifference {
                    ctx.is_lognormal =
                        matches!(tg.method, TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT | TwoGroupMethod::RatioPairedT);
                    ctx.is_sample_median = matches!(tg.method, TwoGroupMethod::PairedSignTest | TwoGroupMethod::ShiftFunction);
                    ctx.is_trimmed = matches!(tg.method, TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT);
                    ctx.is_hodges_lehmann = tg.bootstrap_ci.is_none()
                        && matches!(
                            tg.method,
                            TwoGroupMethod::MannWhitneyU
                                | TwoGroupMethod::BrunnerMunzel
                                | TwoGroupMethod::WilcoxonSignedRank
                                | TwoGroupMethod::KolmogorovSmirnov
                        );
                }
                if let [a, b, ..] = res.analysis.selected_data_sets.as_slice() {
                    ctx.selected_cols = Some(vec![*a, *b]);
                }
            }
            AnalysisKind::OneWayAnova(_) if !res.analysis.selected_data_sets.is_empty() => {
                ctx.selected_cols = Some(res.analysis.selected_data_sets.clone());
            }
            _ => {}
        }
        ctx.source_ds = resolve_analysis_source_data_sheet(res, graph, doc);
    } else if has_blocked_matching_result(graph, doc, |r| {
        matches!(r.analysis.kind, AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_))
    }) {
        return None;
    }
    Some(ctx)
}

fn collect_cumming_raw_groups(graph: &GraphSheet, ds: &DataSheet, selected_cols: Option<&[usize]>) -> Option<Vec<(usize, String, Vec<ObsPoint>)>> {
    let mut raw_groups: Vec<(usize, String, Vec<ObsPoint>)> = Vec::new();
    match &ds.archetype {
        TableArchetype::Column(col) if col.data_sets.len() >= 2 => {
            let indices: Vec<usize> = selected_cols
                .map_or_else(|| (0..col.data_sets.len()).collect(), |s| s.iter().copied().filter(|&i| i < col.data_sets.len()).collect());
            for ci in indices {
                let (vals, lbl) = collect_ds_active_values_with_sources(ds, ci);
                let obs: Vec<ObsPoint> = vals.into_iter().map(|(value, source)| ObsPoint { value, source }).collect();
                if obs.len() >= 2 {
                    raw_groups.push((ci, lbl, obs));
                }
            }
        }
        TableArchetype::Grouped(g) if g.data_sets.len() >= 2 => {
            let indices: Vec<usize> =
                selected_cols.map_or_else(|| (0..g.data_sets.len()).collect(), |s| s.iter().copied().filter(|&i| i < g.data_sets.len()).collect());
            for ci in indices {
                let (vals, lbl) = collect_ds_active_values_with_sources(ds, ci);
                let obs: Vec<ObsPoint> = vals.into_iter().map(|(value, source)| ObsPoint { value, source }).collect();
                if obs.len() >= 2 {
                    raw_groups.push((ci, lbl, obs));
                }
            }
        }
        TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
            let cat_idx = graph
                .spec
                .multivariate
                .as_ref()
                .map(|m| m.x_column)
                .filter(|&i| mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
                .or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Categorical));
            if let Some(ci) = cat_idx {
                let ri = graph.spec.multivariate.as_ref().map(|m| m.y_column).filter(|&i| i < mv.variables.len() && i != ci).or_else(|| {
                    mv.variables
                        .iter()
                        .enumerate()
                        .position(|(i, v)| i != ci && matches!(v.role, VariableRole::Continuous | VariableRole::Calculated))
                })?;
                let cat_var = mv.variables.get(ci)?;
                let resp_var = mv.variables.get(ri)?;
                for (lvl_idx, lvl) in column_categorical_levels(cat_var, None).into_iter().enumerate() {
                    let mut obs = Vec::new();
                    for r in 0..mv.row_count() {
                        if cell_token(cat_var, r).as_deref() == Some(lvl.as_str())
                            && let Some(val) = resp_var.cells.get(r).and_then(|c| c.active_number()).filter(|v| v.is_finite())
                        {
                            obs.push(ObsPoint { value: val, source: SourceCellId { sheet_id: ds.id.clone(), row: r, col: ri, subcol: 0 } });
                        }
                    }
                    if obs.len() >= 2 {
                        raw_groups.push((lvl_idx, lvl, obs));
                    }
                }
            } else {
                for vi in 0..mv.variables.len() {
                    let (vals, lbl) = collect_ds_active_values_with_sources(ds, vi);
                    let obs: Vec<ObsPoint> = vals.into_iter().map(|(value, source)| ObsPoint { value, source }).collect();
                    if obs.len() >= 2 {
                        raw_groups.push((vi, lbl, obs));
                    }
                }
            }
        }
        _ => return None,
    }
    Some(raw_groups)
}

fn build_cumming_contrasts(
    groups: &[CummingGroup],
    contrast_pairs: &[(usize, usize, usize)],
    is_paired: bool,
    effective_effect: EstimationEffectSize,
    ctx: &CummingLinkContext<'_>,
    boot_spec: BootstrapCiSpec,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<CummingContrast> {
    let use_median = matches!(effective_effect, EstimationEffectSize::MedianDifference | EstimationEffectSize::CliffsDelta);
    let mut contrasts = Vec::with_capacity(contrast_pairs.len());
    for &(ctrl_idx, test_idx, plot_idx) in contrast_pairs {
        let (Some(ctrl_group), Some(test_group), Some(plot_group)) = (groups.get(ctrl_idx), groups.get(test_idx), groups.get(plot_idx)) else {
            continue;
        };
        let (vals_test, vals_ctrl): (Vec<f64>, Vec<f64>) = if is_paired {
            let mut ctrl_by_row: BTreeMap<usize, f64> = BTreeMap::new();
            for o in &ctrl_group.obs {
                ctrl_by_row.insert(o.source.row, o.value);
            }
            let (mut vt, mut vc) = (Vec::new(), Vec::new());
            for o in &test_group.obs {
                if let Some(&cv) = ctrl_by_row.get(&o.source.row) {
                    vt.push(o.value);
                    vc.push(cv);
                }
            }
            (vt, vc)
        } else {
            (test_group.obs.iter().map(|o| o.value).collect(), ctrl_group.obs.iter().map(|o| o.value).collect())
        };

        if vals_test.len() < 2 || vals_ctrl.len() < 2 {
            warnings.push(ChartWarning::new(
                "estimation_bootstrap_degenerate",
                format!("insufficient matched observations for contrast {} vs {}", test_group.label, ctrl_group.label),
            ));
            continue;
        }

        if ctx.is_lognormal && ctx.linked_res_opt.is_some() && ctx.linked_boot_spec.is_none() {
            let ratio_res = match ctx.linked_method {
                Some(TwoGroupMethod::LognormalWelchT) => lognormal_welch_t_test(&vals_test, &vals_ctrl, true, ctx.confidence)
                    .ok()
                    .map(|r| (r.geometric_mean_ratio, r.geometric_mean_ratio_ci)),
                Some(TwoGroupMethod::RatioPairedT) => ratio_paired_t_test(&vals_test, &vals_ctrl, true, ctx.confidence)
                    .ok()
                    .map(|r| (r.geometric_mean_ratio, r.geometric_mean_ratio_ci)),
                _ => lognormal_unpaired_t_test(&vals_test, &vals_ctrl, true, ctx.confidence)
                    .ok()
                    .map(|r| (r.geometric_mean_ratio, r.geometric_mean_ratio_ci)),
            };
            if let Some((Some(est), ci_opt)) = ratio_res {
                contrasts.push(CummingContrast {
                    plot_group_idx: plot_idx,
                    estimate: est,
                    ci: sanitize_ci_bounds(ci_opt, true),
                    density: None,
                    color: plot_group.color,
                });
                continue;
            }
        }

        if ctx.is_hodges_lehmann
            && ctx.linked_res_opt.is_some()
            && ctx.linked_boot_spec.is_none()
            && effective_effect == EstimationEffectSize::MeanDifference
        {
            let hl_res = match ctx.linked_method {
                Some(TwoGroupMethod::WilcoxonSignedRank) => wilcoxon_matched_pairs(&vals_test, &vals_ctrl, true, ctx.confidence, false)
                    .ok()
                    .map(|r| (r.hodges_lehmann_pseudomedian, r.hodges_lehmann_ci)),
                Some(TwoGroupMethod::MannWhitneyU | TwoGroupMethod::BrunnerMunzel | TwoGroupMethod::KolmogorovSmirnov) => {
                    if is_paired {
                        wilcoxon_matched_pairs(&vals_test, &vals_ctrl, true, ctx.confidence, false)
                            .ok()
                            .map(|r| (r.hodges_lehmann_pseudomedian, r.hodges_lehmann_ci))
                    } else {
                        mann_whitney_u(&vals_test, &vals_ctrl, true, ctx.confidence).ok().map(|r| (r.hodges_lehmann_diff, r.hodges_lehmann_ci))
                    }
                }
                _ => None,
            };
            if let Some((est, ci_opt)) = hl_res {
                contrasts.push(CummingContrast {
                    plot_group_idx: plot_idx,
                    estimate: est,
                    ci: sanitize_ci_bounds(ci_opt, false),
                    density: None,
                    color: plot_group.color,
                });
                continue;
            }
        }

        if ctx.is_trimmed && ctx.linked_res_opt.is_some() && effective_effect == EstimationEffectSize::MeanDifference {
            let (est, ci) = resolve_trimmed_contrast(
                &TrimmedContrastQuery {
                    ctrl_label: &ctrl_group.label,
                    test_label: &test_group.label,
                    ctrl_col: ctrl_group.col_index,
                    test_col: test_group.col_index,
                    ctrl_center: ctrl_group.center,
                    test_center: test_group.center,
                    vals_test: &vals_test,
                    vals_ctrl: &vals_ctrl,
                    is_paired,
                    trim_proportion: ctx.trim_proportion,
                    paired_estimand: ctx.paired_trimmed_estimand,
                    confidence: ctx.confidence,
                    use_bootstrap: ctx.linked_boot_spec.is_some(),
                    linked_res: (groups.len() == 2).then_some(ctx.linked_res_opt).flatten(),
                },
                warnings,
            );
            contrasts.push(CummingContrast {
                plot_group_idx: plot_idx,
                estimate: est,
                ci: sanitize_ci_bounds(ci, false),
                density: None,
                color: plot_group.color,
            });
            continue;
        }

        if ctx.is_sample_median
            && ctx.linked_method == Some(TwoGroupMethod::PairedSignTest)
            && ctx.linked_res_opt.is_some()
            && ctx.linked_boot_spec.is_none()
            && let Ok(res) = paired_sign_test(&vals_test, &vals_ctrl, true, ctx.confidence)
        {
            contrasts.push(CummingContrast {
                plot_group_idx: plot_idx,
                estimate: res.median_difference,
                ci: sanitize_ci_bounds(res.ci, false),
                density: None,
                color: plot_group.color,
            });
            continue;
        }

        let use_linked_res = if groups.len() == 2 { ctx.linked_res_opt } else { None };
        let query = BootstrapQuery {
            linked_res: use_linked_res,
            ctrl_col: Some(ctrl_group.col_index),
            test_col: Some(test_group.col_index),
            a: &vals_test,
            b: &vals_ctrl,
            paired: is_paired,
            effect: effective_effect,
            is_lognormal: ctx.is_lognormal,
            confidence: ctx.confidence,
            spec: boot_spec,
        };
        match resolve_bootstrap_distribution(&query) {
            Ok(dist) => contrasts.push(CummingContrast {
                plot_group_idx: plot_idx,
                estimate: dist.ci.estimate,
                ci: sanitize_ci_bounds(Some((dist.ci.lower, dist.ci.upper)), ctx.is_lognormal),
                density: dist.density,
                color: plot_group.color,
            }),
            Err(reason) => {
                warnings.push(ChartWarning::new(
                    "estimation_bootstrap_degenerate",
                    format!("bootstrap CI unavailable for {} vs {}: {reason}", test_group.label, ctrl_group.label),
                ));
                let fallback_est = if effective_effect == EstimationEffectSize::CliffsDelta {
                    two_group_cliffs_delta_stat(&vals_test, &vals_ctrl).unwrap_or(f64::NAN)
                } else if ctx.is_lognormal {
                    let lt = SummaryMoments::from_slice(&vals_test.iter().map(|v| v.ln()).collect::<Vec<_>>()).map(|m| m.mean).unwrap_or(0.0);
                    let lc = SummaryMoments::from_slice(&vals_ctrl.iter().map(|v| v.ln()).collect::<Vec<_>>()).map(|m| m.mean).unwrap_or(0.0);
                    (lt - lc).exp()
                } else if use_median {
                    test_group.center - ctrl_group.center
                } else {
                    let mt = SummaryMoments::from_slice(&vals_test).map(|m| m.mean).unwrap_or(0.0);
                    let mc = SummaryMoments::from_slice(&vals_ctrl).map(|m| m.mean).unwrap_or(0.0);
                    mt - mc
                };
                if fallback_est.is_finite() && effective_effect != EstimationEffectSize::HedgesG {
                    contrasts.push(CummingContrast {
                        plot_group_idx: plot_idx,
                        estimate: fallback_est,
                        ci: None,
                        density: None,
                        color: plot_group.color,
                    });
                }
            }
        }
    }
    contrasts
}

fn extract_cumming_data(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<CummingData> {
    let est_spec = &graph.spec.estimation;
    let ctx = resolve_cumming_link_context(graph, doc, warnings)?;
    let ds = ctx.source_ds.or_else(|| resolve_source_data_sheet_checked(graph, doc, warnings))?;
    let mut raw_groups = collect_cumming_raw_groups(graph, ds, ctx.selected_cols.as_deref())?;
    if ctx.is_lognormal {
        let mut dropped = 0_usize;
        for (_, _, obs) in &mut raw_groups {
            let orig = obs.len();
            obs.retain(|o| o.value > 0.0);
            dropped += orig.saturating_sub(obs.len());
        }
        if dropped > 0 {
            warnings.push(ChartWarning::new(
                "non_positive_lognormal_value",
                format!("excluded {dropped} non-positive observation(s) from ratio/lognormal estimation plot"),
            ));
        }
        raw_groups.retain(|(_, _, obs)| obs.len() >= 2);
    }
    if raw_groups.len() < 2 {
        return None;
    }

    let mode = est_spec.comparison_mode;
    let is_adjacent = mode == EstimationComparisonMode::AdjacentPairs;
    if is_adjacent && raw_groups.len() % 2 == 1 {
        warnings.push(ChartWarning::new("estimation_adjacent_trailing_column", "adjacent-pairs mode ignored trailing unpaired column"));
        raw_groups.pop();
    }
    if raw_groups.len() < 2 {
        return None;
    }

    let want_paired_lines = effective_paired_lines(graph);
    let is_paired = match ctx.linked_two_group_paired {
        Some(linked_paired) => {
            if !linked_paired && (want_paired_lines || mode == EstimationComparisonMode::PairedRepeated) {
                warnings.push(ChartWarning::new(
                    "paired_lines_ignored_for_unpaired_test",
                    format!(
                        "paired slope lines ignored because linked {:?} analysis is unpaired",
                        ctx.linked_method.unwrap_or(TwoGroupMethod::UnpairedT)
                    ),
                ));
            }
            linked_paired
        }
        None => match mode {
            EstimationComparisonMode::PairedRepeated => true,
            EstimationComparisonMode::Auto => want_paired_lines,
            EstimationComparisonMode::SharedControl | EstimationComparisonMode::AdjacentPairs => false,
        },
    };
    let draw_paired_lines = is_paired && (want_paired_lines || mode == EstimationComparisonMode::PairedRepeated);

    let use_median =
        matches!(est_spec.effect_size, EstimationEffectSize::MedianDifference | EstimationEffectSize::CliffsDelta) || ctx.is_sample_median;
    let mut x_positions: Vec<f64> = Vec::with_capacity(raw_groups.len());
    let mut cur_x = 0.0_f64;
    for idx in 0..raw_groups.len() {
        if idx > 0 {
            cur_x += if is_adjacent && idx % 2 == 0 { 1.45 } else { 1.0 };
        }
        x_positions.push(cur_x);
    }

    let mut groups: Vec<CummingGroup> = Vec::with_capacity(raw_groups.len());
    let mut cat_coords: Vec<(f64, String)> = Vec::with_capacity(raw_groups.len());
    for (idx, ((col_index, label, obs), &x_pos)) in raw_groups.into_iter().zip(&x_positions).enumerate() {
        let vals: Vec<f64> = obs.iter().map(|o| o.value).collect();
        let (center, spread_lo, spread_hi) = summarize_group_center_spread(&vals, use_median, &ctx);
        let color = if is_adjacent { graph.spec.palette.color_at(idx / 2) } else { graph.spec.palette.color_at(idx) };
        cat_coords.push((x_pos, label.clone()));
        groups.push(CummingGroup { label, col_index, obs, center, spread_lo, spread_hi, x_pos, color });
    }
    let x_bounds = (-0.55, x_positions.last().copied().unwrap_or(1.0) + 0.55);

    let contrast_pairs: Vec<(usize, usize, usize)> = if is_adjacent {
        (0..(groups.len() / 2)).map(|m| (2 * m, 2 * m + 1, 2 * m + 1)).collect()
    } else {
        (1..groups.len()).map(|j| (0, j, j)).collect()
    };

    let mut paired_trajectories: Vec<Vec<(usize, f64)>> = Vec::new();
    if is_paired {
        let mut by_row: BTreeMap<usize, Vec<(usize, f64)>> = BTreeMap::new();
        for (gi, g) in groups.iter().enumerate() {
            for o in &g.obs {
                by_row.entry(o.source.row).or_default().push((gi, o.value));
            }
        }
        for (_, mut segs) in by_row {
            if segs.len() >= 2 {
                segs.sort_by_key(|&(gi, _)| gi);
                paired_trajectories.push(segs);
            }
        }
    }

    let mut effective_effect = if ctx.is_sample_median { EstimationEffectSize::MedianDifference } else { est_spec.effect_size };
    if is_paired && effective_effect == EstimationEffectSize::CliffsDelta {
        warnings.push(ChartWarning::new(
            "cliffs_delta_unpaired_only",
            "Cliff's delta requires an unpaired comparison; falling back to paired median difference",
        ));
        effective_effect = EstimationEffectSize::MedianDifference;
    }

    let contrasts = build_cumming_contrasts(
        &groups,
        &contrast_pairs,
        is_paired,
        effective_effect,
        &ctx,
        ctx.linked_boot_spec.unwrap_or(est_spec.bootstrap),
        warnings,
    );
    if contrasts.is_empty() {
        return None;
    }

    Some(CummingData {
        groups,
        contrasts,
        paired_trajectories,
        effect: effective_effect,
        is_lognormal: ctx.is_lognormal,
        is_hodges_lehmann: ctx.is_hodges_lehmann,
        is_trimmed: ctx.is_trimmed,
        is_adjacent,
        paired: is_paired,
        draw_paired_lines,
        x_bounds,
        cat_coords,
    })
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        CartesianOrientation, Cell, ColumnDesignHint, ColumnTable, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, ProjectDocument, SheetId,
        SizePt, TableArchetype,
    };

    use crate::compile_graph;

    #[test]
    fn multi_group_estimation_scales_panels_on_narrow_and_short_canvases() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("col");
        for (c, vals) in [[1.0, 2.0, 1.5, 2.5], [3.0, 4.0, 3.5, 4.5], [5.0, 6.0, 5.5, 6.5]].into_iter().enumerate() {
            col.data_sets[c].title = format!("G{c}");
            for (r, v) in vals.into_iter().enumerate() {
                col.data_sets[c].cells[r][0] = Cell::number(v);
            }
        }
        let ds = DataSheet::new(SheetId::new("est-mg"), "EstMg", TableArchetype::Column(col)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");

        for (orientation, size) in [
            (CartesianOrientation::Horizontal, SizePt { width: 140.0, height: 150.0 }),
            (CartesianOrientation::Vertical, SizePt { width: 220.0, height: 120.0 }),
        ] {
            let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-est-mg"), &ds).expect("gs");
            gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
            gs.spec.orientation = orientation;
            gs.spec.canvas_size_pt = size;
            let scene = compile_graph(&gs, &doc).expect("compile");
            assert!(scene.plot_rect_pt.right() <= scene.width_pt + 0.5, "eff_rect right overflow for {orientation:?}");
            assert!(scene.plot_rect_pt.bottom() <= scene.height_pt + 0.5, "eff_rect bottom overflow for {orientation:?}");
        }
    }
}
