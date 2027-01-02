use curvebook_doc::{AxisSegment, AxisSpec, CartesianOrientation, EstimationEffectSize, GraphSheet, ProjectDocument};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::LocaleNumberPolicy;

use super::super::scatter_common::{diag_circle_marker, emit_empty_diagnostic, emit_interval, emit_mapped_polyline};
use super::cumming_data::{CummingData, CummingGroup, extract_cumming_data};
use crate::column_grouped::{HalfViolinSpec, emit_half_violin_polygon, warn_hidden_summary};
use crate::markers::emit_marker;
use crate::scene::{ChartError, ChartScene, ChartWarning, FillPaint, Path2D, PointPt, RectPt, ScenePrimitive, StrokePaint};
use crate::survival_cat::{PlotMarginConfig, fit_names_under_axis, solid_stroke, text_metrics, update_plot_rect_for_labels};
use crate::xy::{ChromeAxes, SegmentedAxis, is_log_like, render_cartesian_chrome_full, warn_cut_error_bar};

// ============================================================================
// Cumming Multi-Group & Standardized Contrast Estimation Layout (R26.7)
// ============================================================================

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

    (raw_bounds, eff_bounds, cumming_effect_title(data))
}

/// Break `title` into two lines before one of its bracketed parts, when it is longer than the
/// `length_pt` of the panel it belongs to.
pub(super) fn break_title_to_panel(title: &str, length_pt: f64, font_pt: f64, typography: &curvebook_text::ExportTypography) -> String {
    let width = |s: &str| text_metrics(s, font_pt, typography).width_pt;
    if width(title) <= length_pt || title.contains('\n') {
        return title.to_owned();
    }
    title
        .match_indices(" (")
        .chain(title.match_indices(" ["))
        .filter_map(|(i, _)| Some((title.get(..i)?, title.get(i + 1..)?)))
        .map(|(a, b)| (width(a).max(width(b)), format!("{a}\n{b}")))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or_else(|| title.to_owned(), |(_, broken)| broken)
}

/// Smallest type for an axis title, before it is broken between any two words.
pub(super) const MIN_TITLE_PT: f64 = 6.5;

/// Fit `title` into `room_pt` without losing a word, and return it with its type size. It is broken
/// before its bracketed parts where that allows larger type.
fn fit_title(title: &str, room_pt: f64, font_pt: f64, typography: &curvebook_text::ExportTypography) -> (String, f64) {
    let smallest = font_pt.min(MIN_TITLE_PT);
    let room_pt = room_pt.max(30.0);
    let size_of = |t: &str| {
        let widest = t.lines().map(|l| text_metrics(l, font_pt, typography).width_pt).fold(0.0_f64, f64::max);
        if widest > room_pt { font_pt * room_pt / widest } else { font_pt }
    };
    let candidates = [title.to_owned(), break_title_to_panel(title, room_pt, font_pt, typography), title.replace(" (", "\n(").replace(" [", "\n[")];
    let best = candidates.into_iter().map(|t| (size_of(&t), t)).reduce(|a, b| if b.0 > a.0 + 1e-9 { b } else { a });
    match best {
        Some((pt, broken)) if pt >= smallest => (broken, pt),
        _ => (crate::scales::wrap_plain_lines_bounded(title, room_pt, 4, smallest, typography).join("\n"), smallest),
    }
}

fn cumming_effect_title(data: &CummingData) -> String {
    let base_title = if data.is_rank_based {
        "Mean rank difference"
    } else if data.is_lognormal {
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
        let (ctrl, test) = if data.control_group_idx == 1 { (g1, g0) } else { (g0, g1) };
        let op = if data.is_lognormal { "/" } else { "\u{2212}" };
        format!(" ({} {op} {})", test.label, ctrl.label)
    } else if !data.is_adjacent
        && let Some(ctrl) = data.groups.get(data.control_group_idx).or_else(|| data.groups.first())
    {
        format!(" (vs. {})", ctrl.label)
    } else if data.is_lognormal {
        String::from(" (test / control)")
    } else {
        String::from(" (test \u{2212} control)")
    };
    let coverage_suffix = if let Some(cov) = data.contrasts.iter().find_map(|c| c.ci_coverage) {
        match cov {
            curvebook_doc::IntervalCoverage::Simultaneous => " [simultaneous CI]",
            curvebook_doc::IntervalCoverage::Marginal => " [marginal CI]",
            curvebook_doc::IntervalCoverage::Omitted => " [CI omitted]",
        }
    } else {
        ""
    };
    format!("{base_title}{dir_suffix}{coverage_suffix}")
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
    let val_axis = if is_horizontal { x_axis } else { y_axis };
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
                pts.push((gi, PointPt::new(px, py)));
            }
        }
        if pts.len() < traj.len() || val_axis.segments.len() > 1 {
            // A value off the axis ends the line at the edge of the panel.
            let coords: Vec<(usize, (f64, f64))> = traj
                .iter()
                .filter_map(|&(gi, v)| data.groups.get(gi).map(|g| (gi, if is_horizontal { (v, g.x_pos) } else { (g.x_pos, v) })))
                .collect();
            for win in coords.windows(2) {
                if let &[(g0, p0), (g1, p1)] = win
                    && g1 == g0 + 1
                {
                    emit_mapped_polyline(scene, x_axis, y_axis, [p0, p1].into_iter(), slope_stroke);
                }
            }
            continue;
        }
        // Break RM subject trajectory lines across missing intermediate conditions (`F4.9`).
        for win in pts.windows(2) {
            let &[(g0, p0), (g1, p1)] = win else { continue };
            if g1 == g0 + 1 {
                scene.primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(slope_stroke), clip: Some(clip) });
            }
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
        if let Some(ci) = c.ci {
            let cap_half = if is_horizontal { 0.0 } else { 3.2 };
            emit_interval(scene, val_axis, ci, base_coord, cap_half, StrokePaint::solid(Rgba8::BLACK, 2.0), eff_rect);
        }
        if let Some((_, p_est)) = val_axis.map_value(c.estimate) {
            let center = if is_horizontal { PointPt::new(p_est, base_coord) } else { PointPt::new(base_coord, p_est) };
            let marker = diag_circle_marker(&graph.spec, Rgba8::BLACK, 6.2, 0.85);
            emit_marker(&mut scene.primitives, center, &marker, Some(eff_rect));
        }
    }
}

/// Split the plot into the panel of the values and, to its right, the panel of the differences.
fn split_side_by_side(union_r: RectPt) -> (RectPt, RectPt) {
    let gap_pt = 16.0_f64.min((union_r.width * 0.16).max(2.0));
    let usable_w = (union_r.width - gap_pt).max(2.0);
    let min_raw = 40.0_f64.min(usable_w * 0.57);
    let min_eff = 36.0_f64.min(usable_w * 0.43);
    let raw_w = (usable_w * 0.57).clamp_or_lo(min_raw, (usable_w - min_eff).max(min_raw));
    let eff_w = (usable_w - raw_w).max(1.0);
    let raw_rect = RectPt::new(union_r.x, union_r.y, raw_w, union_r.height);
    (raw_rect, RectPt::new(raw_rect.right() + gap_pt, union_r.y, eff_w, union_r.height))
}

/// Place both panels together, with room for the group names under the lower one. Returns `true` when
/// those names are slanted, so that they also take the corner below the axis title.
fn layout_vertical_panels(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    (spec, data): (&curvebook_doc::GraphSpec, &CummingData),
    y_ticks: &[(f64, String)],
    typography: &curvebook_text::ExportTypography,
) -> bool {
    let _ = update_plot_rect_for_labels(scene, spec, y_ticks, PlotMarginConfig::default(), typography);
    let foot = scene.plot_rect_pt.bottom();
    if !matches!(spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1) {
        let mut preview = graph.clone();
        preview.spec = spec.clone();
        preview.spec.x_axis.segments = vec![AxisSegment::default()];
        fit_names_under_axis(scene, &preview, doc, (&data.cat_coords, data.x_bounds), y_ticks, PlotMarginConfig::default(), typography);
    }
    scene.plot_rect_pt.bottom() < foot - 1.0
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
    let (mut raw_rect, mut eff_rect) = split_side_by_side(scene.plot_rect_pt);
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let mut contrast_title = contrast_title.to_owned();
    let mut contrast_title_pt = crate::resolve_figure_style(doc, &graph.spec).axis_title_pt;
    if !legacy_v1 {
        // Each title stands under its own panel; break them where they would meet or leave the page.
        let font_pt = contrast_title_pt;
        let centre = |r: RectPt| r.x + 0.5 * r.width;
        let room_right = 2.0 * (scene.width_pt - 2.0 - centre(eff_rect));
        let between = centre(eff_rect) - centre(raw_rect) - 4.0;
        let widest = |title: &str| title.lines().map(|l| text_metrics(l, font_pt, typography).width_pt).fold(0.0_f64, f64::max);
        let (raw_title, _) = fit_title(raw_y_title, raw_rect.width, font_pt, typography);
        (contrast_title, contrast_title_pt) = fit_title(&contrast_title, room_right.min(2.0 * between - widest(&raw_title)), font_pt, typography);
        frame_cfg.spec.x_axis.title = raw_title.clone();
        if contrast_title.lines().count() > raw_title.lines().count() {
            let mut taller = frame_cfg.spec.clone();
            taller.x_axis.title = contrast_title.clone();
            let _ = update_plot_rect_for_labels(scene, &taller, &data.cat_coords, PlotMarginConfig::default(), typography);
        } else {
            let _ = update_plot_rect_for_labels(scene, &frame_cfg.spec, &data.cat_coords, PlotMarginConfig::default(), typography);
        }
        (raw_rect, eff_rect) = split_side_by_side(scene.plot_rect_pt);
    }
    let union_r = scene.plot_rect_pt;
    let mut left_graph = frame_cfg.clone();
    left_graph.spec.x_axis.segments = value_segments(graph);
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
    right_graph.spec.x_axis.title = contrast_title;
    if !legacy_v1 {
        right_graph.spec.figure_style.type_roles.axis_title_pt = Some(contrast_title_pt);
    }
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

/// True when the user set the limits, the scale or a break of `axis`.
fn is_customized(axis: &AxisSpec) -> bool {
    axis.segments.len() > 1 || axis.segments.iter().any(|s| s.min.is_some() || s.max.is_some() || s.scale != AxisSegment::default().scale)
}

/// Limits, scale and breaks of the panel with the values. Older figures always show all values.
fn value_segments(graph: &GraphSheet) -> Vec<AxisSegment> {
    let axis = if graph.spec.orientation == CartesianOrientation::Horizontal { &graph.spec.x_axis } else { &graph.spec.y_axis };
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    if legacy_v1 || !is_customized(axis) { vec![AxisSegment::default()] } else { axis.segments.clone() }
}

/// The panels always show all groups, and the differences have an automatic axis. Say so when the user
/// asked for something else.
fn warn_ignored_axis_settings(graph: &GraphSheet, scene: &mut ChartScene) {
    let (x, y) = (&graph.spec.x_axis, &graph.spec.y_axis);
    let message = if matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1) {
        if !is_customized(x) && !is_customized(y) {
            return;
        }
        "two-panel estimation plot always shows all values on automatic linear axes; ignoring the axis limits, scale or breaks"
    } else {
        let groups = if graph.spec.orientation == CartesianOrientation::Horizontal { y } else { x };
        if !is_customized(groups) {
            return;
        }
        "two-panel estimation plot always shows all groups; ignoring the limits, scale or breaks of the group axis"
    };
    scene.warnings.push(ChartWarning::new("estimation_plot_axis_settings_ignored", message));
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
    warn_ignored_axis_settings(graph, scene);
    let (mut raw_bounds, eff_bounds, contrast_title) = compute_cumming_bounds(&data);
    if value_segments(graph).iter().any(|s| is_log_like(s.scale)) && raw_bounds.0 <= 0.0 {
        let positive = data.groups.iter().flat_map(|g| &g.obs).map(|o| o.value).filter(|v| *v > 0.0);
        raw_bounds.0 = positive.fold(raw_bounds.1, f64::min) / 1.15;
    }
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
        &AxisSpec { segments: value_segments(graph), ..AxisSpec::linear(&raw_y_title) },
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
    let slanted = layout_vertical_panels(scene, graph, doc, (&preview_spec, &data), &y_preview_ticks, typography);
    let mut union_r = scene.plot_rect_pt;

    let panel_gap = 16.0_f64.min((union_r.height * 0.16).max(2.0));
    let usable_h = (union_r.height - panel_gap).max(2.0);
    let min_raw = 36.0_f64.min(usable_h * 0.56);
    let min_eff = 32.0_f64.min(usable_h * 0.44);
    let raw_h = (usable_h * 0.56).clamp_or_lo(min_raw, (usable_h - min_eff).max(min_raw));
    let eff_h = (usable_h - raw_h).max(1.0);
    let mut raw_rect = RectPt::new(union_r.x, union_r.y, union_r.width, raw_h);
    let axis_title_pt = crate::resolve_figure_style(doc, &graph.spec).axis_title_pt;
    let mut contrast_title = if legacy_v1 { contrast_title } else { break_title_to_panel(&contrast_title, eff_h, axis_title_pt, typography) };
    let mut contrast_title_pt = axis_title_pt;
    if slanted {
        // The names take the corner below, so the title has the height of its own panel only.
        (contrast_title, contrast_title_pt) = fit_title(&contrast_title.replace('\n', " "), eff_h + 6.0, axis_title_pt, typography);
    }
    if contrast_title.contains('\n') {
        // Make room for the second line to the left of both panels.
        preview_spec.y_axis.title = contrast_title.clone();
        let _ = layout_vertical_panels(scene, graph, doc, (&preview_spec, &data), &y_preview_ticks, typography);
        let wide = scene.plot_rect_pt;
        (raw_rect.x, raw_rect.width) = (wide.x, wide.width);
        (union_r.x, union_r.width) = (wide.x, wide.width);
    }
    let eff_rect = RectPt::new(raw_rect.x, raw_rect.bottom() + panel_gap, raw_rect.width, eff_h);

    let mut top_graph = graph.clone();
    top_graph.spec.y2_axis = None;
    top_graph.spec.y_axis.title = raw_y_title;
    top_graph.spec.y_axis.segments = value_segments(graph);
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
    if !legacy_v1 {
        // The title is centred on the lower panel; keep its longer line on the page.
        let longest = contrast_title.lines().map(|l| text_metrics(l, contrast_title_pt, typography).width_pt).fold(0.0_f64, f64::max);
        let room = 2.0 * (scene.height_pt - 2.0 - (eff_rect.y + 0.5 * eff_rect.height));
        if longest > room && room > 0.0 {
            contrast_title_pt = (contrast_title_pt * room / longest).max(contrast_title_pt.min(7.0));
        }
        if contrast_title_pt < axis_title_pt {
            bot_graph.spec.figure_style.type_roles.axis_title_pt = Some(contrast_title_pt);
        }
    }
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
    let CummingGroup { label, center, spread_lo, spread_hi, .. } = slot.group;
    let center_pt = slot.val_axis.map_value(*center).map(|(_, v)| v);
    warn_hidden_summary(&mut scene.warnings, slot.val_axis, label, *center, "its mark is");
    if [spread_lo, spread_hi].into_iter().any(|v| v.is_finite() && slot.val_axis.map_value(*v).is_none()) {
        warn_cut_error_bar(&mut scene.warnings);
    }
    let cross_pt = if slot.is_horizontal {
        (slot.center_coord - if slot.paired { 7.0 } else { slot.slot_half_span + 4.0 }).max(slot.clip.y + 3.0)
    } else {
        (slot.center_coord + if slot.paired { 7.0 } else { slot.slot_half_span + 4.0 }).min(slot.clip.right() - 3.0)
    };
    let at = |along: f64| if slot.is_horizontal { PointPt::new(along, cross_pt) } else { PointPt::new(cross_pt, along) };
    for span in slot.val_axis.map_interval(*spread_lo, *spread_hi) {
        let (from, to) = (span.start_pt.min(span.end_pt), span.start_pt.max(span.end_pt));
        // The gap in the line marks the centre of the group.
        let parts = match center_pt.filter(|c| *c >= from && *c <= to) {
            Some(c) => vec![(from, c - gap_half), (c + gap_half, to)],
            None => vec![(from, to)],
        };
        for (p0, p1) in parts.into_iter().filter(|(p0, p1)| p1 > p0) {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(at(p0), at(p1)),
                fill: None,
                stroke: Some(bar_stroke),
                clip: Some(slot.clip),
            });
        }
    }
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
