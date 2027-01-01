//! Cartesian chrome rendering: axes, frames, ticks, break ornaments, thresholds, and titles.

use curvebook_doc::{AxisThreshold, BreakOrnament, FigureStyleProfile, FramePreset, GraphSheet, ProjectDocument, SheetId};
use curvebook_palette::Rgba8;
use curvebook_text::{ExportTypography, LocaleNumberPolicy, RichText};

use super::resolve_categorical_x_tick_layout;
use super::segmented_axis::{SegmentedAxis, expand_doc_text, primary_info_sheet_id, resolve_segmented_additional_ticks, stroke_with_dash};
use crate::scales::{
    AdditionalXTickLayout, AdditionalYTickLayout, DEFAULT_GRID_COLOR, ResolvedSegment, compute_segment_major_ticks_with_multiplier,
    emit_additional_tick_gridline_segments, emit_additional_x_tick_primitives, emit_additional_y_tick_primitives, tick_span_offsets,
};
use crate::scene::{ChartScene, ChartWarning, FillPaint, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor};

/// Horizontal offset of the rotated Y2 axis title from the plot's right edge; stays inside the 48 pt Y2 gutter so it never reaches an outside-right legend.
const Y2_TITLE_OFFSET_PT: f64 = 34.0;

/// Axis bundle with optional categorical X or Y tick lists for shared cartesian chrome emission.
#[doc(hidden)]
pub struct ChromeAxes<'a> {
    pub x: &'a SegmentedAxis,
    pub y: &'a SegmentedAxis,
    pub y2: Option<&'a SegmentedAxis>,
    pub cat_x: Option<&'a [(f64, String)]>,
    pub cat_y: Option<&'a [(f64, String)]>,
}

fn segmented_axis_domain_span(axis: &SegmentedAxis) -> Option<(f64, f64)> {
    let first = axis.segments.first()?;
    let last = axis.segments.last()?;
    let lo = first.domain_min.min(last.domain_min);
    let hi = first.domain_max.max(last.domain_max);
    (lo.is_finite() && hi.is_finite() && lo < hi).then_some((lo, hi))
}

/// Emit axes, frames, ticks (with optional X or Y categorical labels), break marks, thresholds, and titles.
#[doc(hidden)]
pub fn render_cartesian_chrome_full(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    axes: &ChromeAxes<'_>,
    typography: &ExportTypography,
) {
    let x_axis = axes.x;
    let y_axis = axes.y;
    let y2_axis = axes.y2;
    let r = scene.plot_rect_pt;
    let suppression = crate::scene::active_axis_label_suppression();
    scene.resolved_x_domain = segmented_axis_domain_span(x_axis);
    scene.resolved_y_domain = segmented_axis_domain_span(y_axis);
    let info_id = primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
    let primary_opt = Some(&graph.spec.primary_source_sheet_id);
    let policy = LocaleNumberPolicy::default();
    let grid_color = DEFAULT_GRID_COLOR;

    scene.warnings.extend(x_axis.warnings.iter().cloned());
    scene.warnings.extend(y_axis.warnings.iter().cloned());
    if let Some(y2) = y2_axis {
        scene.warnings.extend(y2.warnings.iter().cloned());
    }

    let style = crate::resolve_figure_style(doc, &graph.spec);
    let allow_mult = !matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let x_add = resolve_segmented_additional_ticks(x_axis, &graph.spec.x_axis, &policy, doc, primary_opt, allow_mult);
    let y_add = resolve_segmented_additional_ticks(y_axis, &graph.spec.y_axis, &policy, doc, primary_opt, allow_mult);
    let y2_add = match (y2_axis, graph.spec.y2_axis.as_ref()) {
        (Some(y2), Some(y2_spec)) => resolve_segmented_additional_ticks(y2, y2_spec, &policy, doc, primary_opt, allow_mult),
        _ => Vec::new(),
    };
    let x_spans: Vec<(f64, f64)> = x_axis.segments.iter().map(|s| (s.span_start_pt, s.span_end_pt)).collect();
    let y_spans: Vec<(f64, f64)> = y_axis.segments.iter().map(|s| (s.span_start_pt, s.span_end_pt)).collect();
    scene.with_group("grid", |scene| {
        emit_additional_tick_gridline_segments(&x_add, true, &y_spans, grid_color, style.grid_pt, &mut scene.primitives);
        emit_additional_tick_gridline_segments(&y_add, false, &x_spans, grid_color, style.grid_pt, &mut scene.primitives);
        emit_additional_tick_gridline_segments(&y2_add, false, &x_spans, grid_color, style.grid_pt, &mut scene.primitives);

        let thresh_ctx = ThresholdCtx { plot_rect: r, doc, info_id, style: &style, typography };
        emit_thresholds(&mut scene.primitives, &thresh_ctx, x_axis, &graph.spec.x_axis.thresholds, true);
        emit_thresholds(&mut scene.primitives, &thresh_ctx, y_axis, &graph.spec.y_axis.thresholds, false);
        if let (Some(y2), Some(y2_spec)) = (y2_axis, graph.spec.y2_axis.as_ref()) {
            emit_thresholds(&mut scene.primitives, &thresh_ctx, y2, &y2_spec.thresholds, false);
        }
    });

    let (x_spine_y, y_spine_x) = resolve_frame_spine_positions(r, graph.spec.frame_preset, x_axis, y_axis, &mut scene.warnings);

    let x_axis_draw = if suppression.suppress_x_tick_labels && x_axis.show_tick_labels {
        let mut cloned = x_axis.clone();
        cloned.show_tick_labels = false;
        std::borrow::Cow::Owned(cloned)
    } else {
        std::borrow::Cow::Borrowed(x_axis)
    };
    let y_axis_draw = if suppression.suppress_y_tick_labels && y_axis.show_tick_labels {
        let mut cloned = y_axis.clone();
        cloned.show_tick_labels = false;
        std::borrow::Cow::Owned(cloned)
    } else {
        std::borrow::Cow::Borrowed(y_axis)
    };

    let (x_major_pts, x_label_drop_pt, y_major_pts) = scene.with_group("ticks", |scene| {
        let x_ctx = XTickAxisCtx {
            plot_rect: r,
            canvas_size: (scene.width_pt, scene.height_pt),
            spine_y: x_spine_y,
            axis: &x_axis_draw,
            categorical_ticks: axes.cat_x,
            policy: &policy,
            style: &style,
            typography,
        };
        let (x_major_pts, x_label_drop_pt) = emit_x_ticks(&mut scene.primitives, &mut scene.warnings, &x_ctx);
        if !x_add.is_empty() {
            let tick_stroke = StrokePaint::solid(Rgba8::BLACK, x_axis.stroke_width_pt.max(0.75));
            emit_additional_x_tick_primitives(
                &x_add,
                AdditionalXTickLayout {
                    spine_y: x_spine_y,
                    tick_angle_deg: x_axis.tick_angle_deg,
                    tick_direction: x_axis.tick_direction,
                    show_labels: !suppression.suppress_x_tick_labels,
                    canvas_size: (scene.width_pt, scene.height_pt),
                },
                tick_stroke,
                &style,
                &mut scene.primitives,
            );
        }
        let left_y_ctx = YTickAxisCtx {
            plot_rect: r,
            canvas_size: (scene.width_pt, scene.height_pt),
            spine_x: y_spine_x,
            is_left: true,
            axis: &y_axis_draw,
            categorical_ticks: axes.cat_y,
            policy: &policy,
            style: &style,
            typography,
        };
        let y_major_pts = emit_y_ticks(&mut scene.primitives, &mut scene.warnings, &left_y_ctx);
        if !y_add.is_empty() {
            let tick_stroke = StrokePaint::solid(Rgba8::BLACK, y_axis.stroke_width_pt.max(0.75));
            emit_additional_y_tick_primitives(
                &y_add,
                AdditionalYTickLayout {
                    spine_x: y_spine_x,
                    is_left: true,
                    tick_angle_deg: y_axis.tick_angle_deg,
                    label_offset_pt: 6.5,
                    tick_direction: y_axis.tick_direction,
                    tick_length_pt: style.tick_length_pt,
                    tick_font_pt: style.tick_pt,
                    show_labels: !suppression.suppress_y_tick_labels,
                    canvas_size: (scene.width_pt, scene.height_pt),
                },
                tick_stroke,
                &mut scene.primitives,
            );
        }
        if let Some(y2) = y2_axis {
            let right_y_ctx = YTickAxisCtx {
                plot_rect: r,
                canvas_size: (scene.width_pt, scene.height_pt),
                spine_x: r.right(),
                is_left: false,
                axis: y2,
                categorical_ticks: None,
                policy: &policy,
                style: &style,
                typography,
            };
            let _ = emit_y_ticks(&mut scene.primitives, &mut scene.warnings, &right_y_ctx);
            if !y2_add.is_empty() {
                let tick_stroke = StrokePaint::solid(Rgba8::BLACK, y2.stroke_width_pt.max(0.75));
                emit_additional_y_tick_primitives(
                    &y2_add,
                    AdditionalYTickLayout {
                        spine_x: r.right(),
                        is_left: false,
                        tick_angle_deg: y2.tick_angle_deg,
                        label_offset_pt: 6.5,
                        tick_direction: y2.tick_direction,
                        tick_length_pt: style.tick_length_pt,
                        tick_font_pt: style.tick_pt,
                        show_labels: true,
                        canvas_size: (scene.width_pt, scene.height_pt),
                    },
                    tick_stroke,
                    &mut scene.primitives,
                );
            }
        }
        (x_major_pts, x_label_drop_pt, y_major_pts)
    });

    scene.with_group("axes", |scene| {
        emit_frame_spines(
            &mut scene.primitives,
            &FrameSpinesCtx {
                plot_rect: r,
                preset: graph.spec.frame_preset,
                profile: style.profile,
                x_axis,
                y_axis,
                y2_axis,
                spine_xy: (x_spine_y, y_spine_x),
                x_major_pts: &x_major_pts,
                y_major_pts: &y_major_pts,
            },
        );
    });

    scene.with_group("titles", |scene| {
        emit_cartesian_axis_titles(
            scene,
            graph,
            doc,
            &AxisTitlesCtx {
                info_id,
                x_axis,
                y_axis: &y_axis_draw,
                has_cat_y: axes.cat_y.is_some(),
                x_label_drop_pt,
                suppression,
                style: &style,
                typography,
            },
        );
    });
}

fn resolve_frame_spine_positions(
    r: RectPt,
    preset: FramePreset,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    let offset = if matches!(preset, FramePreset::OffsetRangeTufte) { 4.0 } else { 0.0 };
    if matches!(preset, FramePreset::OriginCrossing) {
        let x_pos = match y_axis.map_value(0.0) {
            Some((_, pt)) => pt,
            None => {
                warnings.push(ChartWarning::new("origin_outside_y_domain", "Y=0 lies outside domain; crosshair X spine placed at plot bottom"));
                r.bottom()
            }
        };
        let y_pos = match x_axis.map_value(0.0) {
            Some((_, pt)) => pt,
            None => {
                warnings.push(ChartWarning::new("origin_outside_x_domain", "X=0 lies outside domain; crosshair Y spine placed at plot left"));
                r.x
            }
        };
        (x_pos, y_pos)
    } else {
        (r.bottom() + offset, r.x - offset)
    }
}

struct AxisTitlesCtx<'a> {
    info_id: Option<&'a SheetId>,
    x_axis: &'a SegmentedAxis,
    y_axis: &'a SegmentedAxis,
    has_cat_y: bool,
    x_label_drop_pt: f64,
    suppression: crate::scene::AxisLabelSuppression,
    style: &'a crate::ResolvedFigureStyle,
    typography: &'a ExportTypography,
}

fn emit_cartesian_axis_titles(scene: &mut ChartScene, graph: &GraphSheet, doc: &ProjectDocument, ctx: &AxisTitlesCtx<'_>) {
    let r = scene.plot_rect_pt;
    if !ctx.suppression.suppress_x_title && !graph.spec.x_axis.title.trim().is_empty() {
        let rich = expand_doc_text(&graph.spec.x_axis.title, doc, ctx.info_id);
        let default_title_off: f64 = if ctx.x_axis.tick_angle_deg.abs() > 15.0 { 36.0 } else { 26.0 };
        let dynamic_title_off = if ctx.x_label_drop_pt > 0.0 { ctx.x_label_drop_pt + ctx.style.axis_title_pt + 2.0 } else { 0.0 };
        let y_title = r.bottom() + default_title_off.max(dynamic_title_off);
        let positioned = PositionedText {
            rich,
            anchor_pt: PointPt::new(r.x + 0.5 * r.width, y_title.min(scene.height_pt - 4.0)),
            anchor: TextAnchor::Middle,
            font_size_pt: ctx.style.axis_title_pt,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        };
        if let Some(bounds_pt) = crate::scene::text_primitive_bounds_pt(&positioned, ctx.typography) {
            scene.text_hit_targets.push(crate::TextHitTarget {
                kind: crate::TextHitKind::XAxisTitle,
                bounds_pt,
                font_size_pt: positioned.font_size_pt,
                rotation_deg: positioned.rotation_deg,
            });
        }
        scene.primitives.push(ScenePrimitive::Text(positioned));
    }
    if !ctx.suppression.suppress_y_title && !graph.spec.y_axis.title.trim().is_empty() {
        let rich = expand_doc_text(&graph.spec.y_axis.title, doc, ctx.info_id);
        let (title_left_ext, title_right_ext) = crate::cartesian::y_title_horizontal_extents_pt(&rich, ctx.style.axis_title_pt, ctx.typography);
        let base_x: f64 = if ctx.has_cat_y { 11.0 } else { 14.0 };
        let min_x = (title_left_ext + 3.0).min(r.x * 0.5);
        let max_x = (r.x - title_right_ext - 2.0).max(min_x);
        let mut y_title_x = if ctx.has_cat_y { base_x.min(r.x * 0.25).max(min_x).min(max_x) } else { base_x.min(r.x * 0.35).max(min_x).min(max_x) };
        if crate::cartesian::effective_aspect_mode(&graph.spec, ctx.style.profile, None, None) != curvebook_doc::AspectMode::Auto {
            let policy = LocaleNumberPolicy::default();
            let y_lbls: Vec<(f64, String)> = ctx
                .y_axis
                .preview_tick_labels_with_multiplier(
                    &policy,
                    !matches!(ctx.style.profile, curvebook_doc::FigureStyleProfile::LegacyV1),
                    ctx.typography,
                )
                .into_iter()
                .enumerate()
                .map(|(i, s)| (i as f64, s))
                .collect();
            let (left_needed, _) = crate::cartesian::compute_y_left_margin_pt_with_style(
                &graph.spec,
                ctx.style,
                &y_lbls,
                Some(rich.plain_text().as_str()),
                ctx.y_axis.show_tick_labels,
                false,
                ctx.typography,
            );
            if r.x > left_needed {
                y_title_x = (y_title_x + (r.x - left_needed)).max(min_x).min(max_x);
            }
        }
        let positioned = PositionedText {
            rich,
            anchor_pt: PointPt::new(y_title_x, r.y + 0.5 * r.height),
            anchor: TextAnchor::Middle,
            font_size_pt: ctx.style.axis_title_pt,
            rotation_deg: -90.0,
            color: Rgba8::BLACK,
        };
        if let Some(bounds_pt) = crate::scene::text_primitive_bounds_pt(&positioned, ctx.typography) {
            scene.text_hit_targets.push(crate::TextHitTarget {
                kind: crate::TextHitKind::YAxisTitle,
                bounds_pt,
                font_size_pt: positioned.font_size_pt,
                rotation_deg: positioned.rotation_deg,
            });
        }
        scene.primitives.push(ScenePrimitive::Text(positioned));
    }
    if let Some(y2_spec) = &graph.spec.y2_axis
        && !y2_spec.title.trim().is_empty()
    {
        let rich = expand_doc_text(&y2_spec.title, doc, ctx.info_id);
        let y2_x = crate::cartesian::clamp_y2_title_x(r.right(), scene.width_pt, Y2_TITLE_OFFSET_PT, &rich, ctx.style.axis_title_pt, ctx.typography);
        let positioned = PositionedText {
            rich,
            anchor_pt: PointPt::new(y2_x, r.y + 0.5 * r.height),
            anchor: TextAnchor::Middle,
            font_size_pt: ctx.style.axis_title_pt,
            rotation_deg: 90.0,
            color: Rgba8::BLACK,
        };
        if let Some(bounds_pt) = crate::scene::text_primitive_bounds_pt(&positioned, ctx.typography) {
            scene.text_hit_targets.push(crate::TextHitTarget {
                kind: crate::TextHitKind::Y2AxisTitle,
                bounds_pt,
                font_size_pt: positioned.font_size_pt,
                rotation_deg: positioned.rotation_deg,
            });
        }
        scene.primitives.push(ScenePrimitive::Text(positioned));
    }
}

struct ThresholdCtx<'a> {
    plot_rect: RectPt,
    doc: &'a ProjectDocument,
    info_id: Option<&'a SheetId>,
    style: &'a crate::ResolvedFigureStyle,
    typography: &'a ExportTypography,
}

fn emit_thresholds(primitives: &mut Vec<ScenePrimitive>, ctx: &ThresholdCtx<'_>, axis: &SegmentedAxis, thresholds: &[AxisThreshold], is_x: bool) {
    let r = ctx.plot_rect;
    for th in thresholds {
        if let Some(end_val) = th.shade_to {
            let fill = FillPaint::solid(th.color.with_alpha(th.color.a.min(64)));
            for span in axis.map_interval(th.value, end_val) {
                let lo = span.start_pt.min(span.end_pt);
                let hi = span.start_pt.max(span.end_pt);
                if (hi - lo) <= 0.05 {
                    continue;
                }
                let seg_clip = axis.segment_clip_rect(r, span.segment_index);
                let rect = if is_x { RectPt::new(lo, r.y, hi - lo, r.height) } else { RectPt::new(r.x, lo, r.width, hi - lo) };
                primitives.push(ScenePrimitive::Path { path: Path2D::rect(rect), fill: Some(fill), stroke: None, clip: Some(seg_clip) });
            }
        }
        let Some((seg_idx, pos)) = axis.map_value(th.value) else {
            continue;
        };
        let seg_clip = axis.segment_clip_rect(r, seg_idx);
        let (p0, p1) =
            if is_x { (PointPt::new(pos, r.y), PointPt::new(pos, r.bottom())) } else { (PointPt::new(r.x, pos), PointPt::new(r.right(), pos)) };
        primitives.push(ScenePrimitive::Path {
            path: Path2D::line(p0, p1),
            fill: None,
            stroke: Some(stroke_with_dash(th.color, th.stroke_width_pt, th.dash_style)),
            clip: Some(seg_clip),
        });
        if let Some(label) = &th.label
            && !label.trim().is_empty()
        {
            let rich = expand_doc_text(label, ctx.doc, ctx.info_id);
            let (anchor_pt, anchor) = crate::cartesian::place_threshold_label(r, pos, is_x, &rich, ctx.style.threshold_label_pt, ctx.typography);
            primitives.push(ScenePrimitive::Text(PositionedText {
                rich,
                anchor_pt,
                anchor,
                font_size_pt: ctx.style.threshold_label_pt,
                rotation_deg: 0.0,
                color: th.color,
            }));
        }
    }
}

struct FrameSpinesCtx<'a> {
    plot_rect: RectPt,
    preset: FramePreset,
    profile: FigureStyleProfile,
    x_axis: &'a SegmentedAxis,
    y_axis: &'a SegmentedAxis,
    y2_axis: Option<&'a SegmentedAxis>,
    spine_xy: (f64, f64),
    x_major_pts: &'a [f64],
    y_major_pts: &'a [f64],
}

/// Outward half-stroke extensions applied only to the outer start/end endpoints of a spine so
/// meeting `LineCap::Butt` spines form flush square corners without altering interior break gaps.
#[derive(Debug, Clone, Copy, Default)]
struct SpineCornerExt {
    start_pt: f64,
    end_pt: f64,
}

impl SpineCornerExt {
    const NONE: Self = Self { start_pt: 0.0, end_pt: 0.0 };

    const fn new(start_pt: f64, end_pt: f64) -> Self {
        Self { start_pt, end_pt }
    }
}

fn half_corner_ext_pt(extend_corners: bool, perpendicular_stroke_width_pt: f64) -> f64 {
    if extend_corners && perpendicular_stroke_width_pt.is_finite() && perpendicular_stroke_width_pt > 0.0 {
        0.5 * perpendicular_stroke_width_pt
    } else {
        0.0
    }
}

fn emit_frame_spines(primitives: &mut Vec<ScenePrimitive>, ctx: &FrameSpinesCtx<'_>) {
    let r = ctx.plot_rect;
    let (x_spine_y, y_spine_x) = ctx.spine_xy;
    let x_stroke = StrokePaint::solid(Rgba8::BLACK, ctx.x_axis.stroke_width_pt);
    let y_stroke = StrokePaint::solid(Rgba8::BLACK, ctx.y_axis.stroke_width_pt);
    let right_stroke = ctx.y2_axis.map_or(y_stroke, |y2| StrokePaint::solid(Rgba8::BLACK, y2.stroke_width_pt));
    let extend_corners = !matches!(ctx.profile, FigureStyleProfile::LegacyV1);
    let left_ext = half_corner_ext_pt(extend_corners, y_stroke.width_pt);
    let right_ext = half_corner_ext_pt(extend_corners, right_stroke.width_pt);

    match ctx.preset {
        FramePreset::OpenL => {
            draw_segmented_spine(primitives, x_spine_y, true, ctx.x_axis, x_stroke, None, SpineCornerExt::new(left_ext, 0.0));
            draw_segmented_spine(primitives, y_spine_x, false, ctx.y_axis, y_stroke, None, SpineCornerExt::NONE);
        }
        FramePreset::OffsetRangeTufte => {
            draw_segmented_spine(primitives, x_spine_y, true, ctx.x_axis, x_stroke, Some(ctx.x_major_pts), SpineCornerExt::NONE);
            draw_segmented_spine(primitives, y_spine_x, false, ctx.y_axis, y_stroke, Some(ctx.y_major_pts), SpineCornerExt::NONE);
        }
        FramePreset::PlainBoxed => {
            let h_ext = SpineCornerExt::new(left_ext, right_ext);
            draw_segmented_spine(primitives, r.bottom(), true, ctx.x_axis, x_stroke, None, h_ext);
            draw_segmented_spine(primitives, r.y, true, ctx.x_axis, x_stroke, None, h_ext);
            draw_segmented_spine(primitives, r.x, false, ctx.y_axis, y_stroke, None, SpineCornerExt::NONE);
            draw_segmented_spine(primitives, r.right(), false, ctx.y2_axis.unwrap_or(ctx.y_axis), right_stroke, None, SpineCornerExt::NONE);
        }
        FramePreset::DualYSecondaryRight => {
            let h_ext = SpineCornerExt::new(left_ext, right_ext);
            draw_segmented_spine(primitives, r.bottom(), true, ctx.x_axis, x_stroke, None, h_ext);
            draw_segmented_spine(primitives, r.x, false, ctx.y_axis, y_stroke, None, SpineCornerExt::NONE);
            draw_segmented_spine(primitives, r.right(), false, ctx.y2_axis.unwrap_or(ctx.y_axis), right_stroke, None, SpineCornerExt::NONE);
        }
        FramePreset::OriginCrossing => {
            draw_segmented_spine(primitives, x_spine_y, true, ctx.x_axis, x_stroke, None, SpineCornerExt::NONE);
            draw_segmented_spine(primitives, y_spine_x, false, ctx.y_axis, y_stroke, None, SpineCornerExt::NONE);
        }
    }
}

fn tufte_single_span(major_pts: &[f64], seg: &ResolvedSegment) -> (f64, f64) {
    let lo = major_pts.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = major_pts.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if lo.is_finite() && hi.is_finite() && (hi - lo).abs() > 1.0 {
        if seg.span_end_pt >= seg.span_start_pt { (lo, hi) } else { (hi, lo) }
    } else {
        (seg.span_start_pt, seg.span_end_pt)
    }
}

fn draw_segmented_spine(
    primitives: &mut Vec<ScenePrimitive>,
    fixed: f64,
    is_horizontal: bool,
    axis: &SegmentedAxis,
    stroke: StrokePaint,
    tufte_major_pts: Option<&[f64]>,
    corner_ext: SpineCornerExt,
) {
    let seg_count = axis.segments.len();
    let trim_single = tufte_major_pts.filter(|_| seg_count == 1);
    for (idx, seg) in axis.segments.iter().enumerate() {
        let (mut s0, mut s1) = trim_single.map_or((seg.span_start_pt, seg.span_end_pt), |pts| tufte_single_span(pts, seg));
        let dir = if s1 >= s0 { 1.0 } else { -1.0 };
        if idx == 0 && corner_ext.start_pt != 0.0 {
            s0 -= dir * corner_ext.start_pt;
        }
        if idx + 1 == seg_count && corner_ext.end_pt != 0.0 {
            s1 += dir * corner_ext.end_pt;
        }
        let (p0, p1) =
            if is_horizontal { (PointPt::new(s0, fixed), PointPt::new(s1, fixed)) } else { (PointPt::new(fixed, s0), PointPt::new(fixed, s1)) };
        primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(stroke), clip: None });
        if let Some(next) = axis.segments.get(idx + 1) {
            emit_break_ornament(primitives, fixed, is_horizontal, seg.span_end_pt, next.span_start_pt, axis.break_ornament, stroke);
        }
    }
}

fn emit_break_ornament(
    primitives: &mut Vec<ScenePrimitive>,
    fixed: f64,
    is_horizontal: bool,
    gap_a: f64,
    gap_b: f64,
    ornament: BreakOrnament,
    stroke: StrokePaint,
) {
    match ornament {
        BreakOrnament::BlankGap => {}
        BreakOrnament::DoubleSlash => {
            for edge in [gap_a, gap_b] {
                let (p0, p1) = if is_horizontal {
                    (PointPt::new(edge - 2.0, fixed + 4.0), PointPt::new(edge + 2.0, fixed - 4.0))
                } else {
                    (PointPt::new(fixed - 4.0, edge + 2.0), PointPt::new(fixed + 4.0, edge - 2.0))
                };
                primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(stroke), clip: None });
            }
        }
        BreakOrnament::Zigzag => {
            let mid = 0.5 * (gap_a + gap_b);
            let q1 = gap_a + 0.25 * (gap_b - gap_a);
            let q3 = gap_a + 0.75 * (gap_b - gap_a);
            let pts = if is_horizontal {
                [
                    PointPt::new(gap_a, fixed),
                    PointPt::new(q1, fixed - 3.5),
                    PointPt::new(mid, fixed),
                    PointPt::new(q3, fixed + 3.5),
                    PointPt::new(gap_b, fixed),
                ]
            } else {
                [
                    PointPt::new(fixed, gap_a),
                    PointPt::new(fixed - 3.5, q1),
                    PointPt::new(fixed, mid),
                    PointPt::new(fixed + 3.5, q3),
                    PointPt::new(fixed, gap_b),
                ]
            };
            let cmds =
                vec![PathCmd::MoveTo(pts[0]), PathCmd::LineTo(pts[1]), PathCmd::LineTo(pts[2]), PathCmd::LineTo(pts[3]), PathCmd::LineTo(pts[4])];
            primitives.push(ScenePrimitive::Path { path: Path2D { commands: cmds }, fill: None, stroke: Some(stroke), clip: None });
        }
    }
}

struct XTickAxisCtx<'a> {
    plot_rect: RectPt,
    canvas_size: (f64, f64),
    spine_y: f64,
    axis: &'a SegmentedAxis,
    categorical_ticks: Option<&'a [(f64, String)]>,
    policy: &'a LocaleNumberPolicy,
    style: &'a crate::ResolvedFigureStyle,
    typography: &'a ExportTypography,
}

/// Smallest `k` for which every `k`-th label clears the one before it (`F3.5`). Each label is given
/// as its centre and half its length along the axis. An interval the user typed is not thinned.
fn clear_label_stride(labels: &[(f64, f64)], gap_pt: f64) -> usize {
    (1..labels.len())
        .find(|&k| labels.iter().step_by(k).zip(labels.iter().step_by(k).skip(1)).all(|(a, b)| (b.0 - a.0).abs() >= a.1 + b.1 + gap_pt))
        .unwrap_or(labels.len().max(1))
}

/// One number under a horizontal axis.
struct XTickLabel {
    x_pt: f64,
    half_w: f64,
    rich: RichText,
    shown: bool,
}

/// Leave out a number that runs into the one on the other side of an axis break.
///
/// The number after the break stays when it can, because it says where the axis goes on. A part of
/// the axis keeps at least one number.
fn clear_labels_across_breaks(segments: &mut [Vec<XTickLabel>]) {
    for k in 1..segments.len() {
        let (before, after) = segments.split_at_mut(k);
        let (Some(before), Some(after)) = (before.last_mut(), after.first_mut()) else { continue };
        let count = |labels: &[XTickLabel]| labels.iter().filter(|l| l.shown).count();
        let (n_before, n_after) = (count(before), count(after));
        let (Some(last), Some(first)) = (before.iter_mut().rev().find(|l| l.shown), after.iter_mut().find(|l| l.shown)) else { continue };
        if (first.x_pt - last.x_pt).abs() >= first.half_w + last.half_w + 1.0 {
            continue;
        }
        if n_before > 1 {
            last.shown = false;
        } else if n_after > 1 {
            first.shown = false;
        }
    }
}

fn emit_x_ticks(primitives: &mut Vec<ScenePrimitive>, warnings: &mut Vec<ChartWarning>, ctx: &XTickAxisCtx<'_>) -> (Vec<f64>, f64) {
    let XTickAxisCtx { plot_rect, canvas_size, spine_y, axis, categorical_ticks, policy, style, typography } = *ctx;
    let tick_stroke = StrokePaint::solid(Rgba8::BLACK, axis.stroke_width_pt.max(0.75));
    let major_span = tick_span_offsets(axis.tick_direction, style.tick_length_pt, 1.0);
    let minor_span = tick_span_offsets(axis.tick_direction, 2.2, 1.0);
    let mut major_pts = Vec::new();
    if let Some(ticks) = categorical_ticks {
        let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
        let mut mapped_cats: Vec<(f64, &str)> = Vec::with_capacity(ticks.len());
        for (pos_val, label) in ticks {
            if let Some((_, x_pt)) = axis.map_value(*pos_val) {
                mapped_cats.push((x_pt, label.as_str()));
            }
        }
        let (eff_angle, drop_pt) =
            resolve_categorical_x_tick_layout(axis.tick_angle_deg, axis.show_tick_labels, &mapped_cats, style.tick_pt, legacy_v1, typography);
        let rotated = eff_angle.abs() > 15.0;
        let anchor = if rotated { TextAnchor::End } else { TextAnchor::Middle };
        let label_y = if rotated { spine_y + 10.0 } else { spine_y + 13.0 };
        for (x_pt, label) in mapped_cats {
            major_pts.push(x_pt);
            if let Some((o0, o1)) = major_span {
                primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(x_pt, spine_y + o0), PointPt::new(x_pt, spine_y + o1)),
                    fill: None,
                    stroke: Some(tick_stroke),
                    clip: None,
                });
            }
            if axis.show_tick_labels {
                primitives.push(ScenePrimitive::Text(PositionedText {
                    rich: RichText::plain(label),
                    anchor_pt: PointPt::new(x_pt, label_y),
                    anchor,
                    font_size_pt: style.tick_pt,
                    rotation_deg: eff_angle,
                    color: Rgba8::BLACK,
                }));
            }
        }
        return (major_pts, if rotated { drop_pt } else { 0.0 });
    }

    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let allow_mult = !legacy_v1 && axis.segments.len() == 1 && axis.show_tick_labels;
    let mut max_num_drop = 0.0_f64;
    let mut max_tick_right_pt = plot_rect.right();
    let mut emitted_mult = None;
    let num_rotated = axis.tick_angle_deg.abs() > 15.0;
    let num_y_off = if num_rotated { 10.0 } else { 13.0 };
    let mut segment_labels: Vec<Vec<XTickLabel>> = Vec::with_capacity(axis.segments.len());
    for seg in &axis.segments {
        let label_spec = crate::scales::SegmentTickLabelSpec {
            is_horizontal: true,
            tick_angle_deg: axis.tick_angle_deg,
            tick_format: axis.tick_format,
            policy,
            auto_log_minor_ticks: true,
        };
        let (majors, minors, mult_opt) = compute_segment_major_ticks_with_multiplier(seg, &label_spec, allow_mult, warnings, typography);
        if emitted_mult.is_none() {
            emitted_mult = mult_opt;
        }
        if let Some((o0, o1)) = minor_span {
            for m in minors {
                if let Some(x_pt) = seg.map_strict(m) {
                    primitives.push(ScenePrimitive::Path {
                        path: Path2D::line(PointPt::new(x_pt, spine_y + o0), PointPt::new(x_pt, spine_y + o1)),
                        fill: None,
                        stroke: Some(tick_stroke),
                        clip: None,
                    });
                }
            }
        }
        let half_w = |rich: &RichText| 0.5 * curvebook_text::measure_text_pt_with_typography(rich, style.tick_pt, typography, None).width_pt;
        let mut labels: Vec<XTickLabel> =
            majors.into_iter().map(|(_, x_pt, rich)| XTickLabel { x_pt, half_w: half_w(&rich), rich, shown: true }).collect();
        if !legacy_v1 && seg.major_tick_interval.is_none() && axis.tick_angle_deg == 0.0 {
            let stride = clear_label_stride(&labels.iter().map(|l| (l.x_pt, l.half_w)).collect::<Vec<_>>(), 1.0);
            labels.iter_mut().enumerate().for_each(|(i, l)| l.shown = i % stride == 0);
        }
        segment_labels.push(labels);
    }
    if !legacy_v1 && axis.tick_angle_deg == 0.0 {
        clear_labels_across_breaks(&mut segment_labels);
    }
    for labels in segment_labels {
        for XTickLabel { x_pt, rich, shown, .. } in labels {
            major_pts.push(x_pt);
            if let Some((o0, o1)) = major_span {
                primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(x_pt, spine_y + o0), PointPt::new(x_pt, spine_y + o1)),
                    fill: None,
                    stroke: Some(tick_stroke),
                    clip: None,
                });
            }
            if axis.show_tick_labels && shown {
                let anchor = if num_rotated { TextAnchor::End } else { TextAnchor::Middle };
                let (_, right_ext, drop_ext) =
                    crate::cartesian::x_tick_extents_pt(&rich, style.tick_pt, axis.tick_angle_deg, anchor, num_y_off, typography);
                max_tick_right_pt = max_tick_right_pt.max(x_pt + right_ext);
                if num_rotated {
                    max_num_drop = max_num_drop.max(drop_ext);
                }
                primitives.push(ScenePrimitive::Text(PositionedText {
                    rich,
                    anchor_pt: PointPt::new(x_pt, spine_y + num_y_off),
                    anchor,
                    font_size_pt: style.tick_pt,
                    rotation_deg: axis.tick_angle_deg,
                    color: Rgba8::BLACK,
                }));
            }
        }
    }
    if let Some(mult) = emitted_mult {
        let extra_drop = crate::cartesian::emit_axis_end_scientific_multiplier(
            primitives,
            &mult.rich,
            crate::cartesian::AxisEndMultiplierLayout {
                plot_rect,
                spine_coord_pt: spine_y,
                is_horizontal: true,
                is_left: true,
                last_tick_right_pt: max_tick_right_pt,
                tick_drop_pt: max_num_drop.max(13.0),
                font_size_pt: style.tick_pt,
                canvas_size,
            },
            typography,
        );
        max_num_drop = max_num_drop.max(extra_drop);
    }
    (major_pts, max_num_drop)
}

struct YTickAxisCtx<'a> {
    plot_rect: RectPt,
    canvas_size: (f64, f64),
    spine_x: f64,
    is_left: bool,
    axis: &'a SegmentedAxis,
    categorical_ticks: Option<&'a [(f64, String)]>,
    policy: &'a LocaleNumberPolicy,
    style: &'a crate::ResolvedFigureStyle,
    typography: &'a ExportTypography,
}

fn emit_y_ticks(primitives: &mut Vec<ScenePrimitive>, warnings: &mut Vec<ChartWarning>, ctx: &YTickAxisCtx<'_>) -> Vec<f64> {
    let spine_x = ctx.spine_x;
    let is_left = ctx.is_left;
    let axis = ctx.axis;
    let tick_stroke = StrokePaint::solid(Rgba8::BLACK, axis.stroke_width_pt.max(0.75));
    let dir = if is_left { -1.0 } else { 1.0 };
    let anchor = if is_left { TextAnchor::End } else { TextAnchor::Start };
    let major_span = tick_span_offsets(axis.tick_direction, ctx.style.tick_length_pt, dir);
    let minor_span = tick_span_offsets(axis.tick_direction, 2.2, dir);
    let mut major_pts = Vec::new();

    if let Some(ticks) = ctx.categorical_ticks {
        for (pos_val, label) in ticks {
            if let Some((_, y_pt)) = axis.map_value(*pos_val) {
                major_pts.push(y_pt);
                if let Some((o0, o1)) = major_span {
                    primitives.push(ScenePrimitive::Path {
                        path: Path2D::line(PointPt::new(spine_x + o0, y_pt), PointPt::new(spine_x + o1, y_pt)),
                        fill: None,
                        stroke: Some(tick_stroke),
                        clip: None,
                    });
                }
                if axis.show_tick_labels {
                    primitives.push(ScenePrimitive::Text(PositionedText {
                        rich: RichText::plain(label),
                        anchor_pt: PointPt::new(spine_x + dir * 6.5, y_pt + 3.0),
                        anchor,
                        font_size_pt: ctx.style.tick_pt,
                        rotation_deg: axis.tick_angle_deg,
                        color: Rgba8::BLACK,
                    }));
                }
            }
        }
        return major_pts;
    }

    let legacy_v1 = matches!(ctx.style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let allow_mult = !legacy_v1 && axis.segments.len() == 1 && axis.show_tick_labels;
    let mut emitted_mult = None;
    for seg in &axis.segments {
        let label_spec = crate::scales::SegmentTickLabelSpec {
            is_horizontal: false,
            tick_angle_deg: axis.tick_angle_deg,
            tick_format: axis.tick_format,
            policy: ctx.policy,
            auto_log_minor_ticks: true,
        };
        let (majors, minors, mult_opt) = compute_segment_major_ticks_with_multiplier(seg, &label_spec, allow_mult, warnings, ctx.typography);
        if emitted_mult.is_none() {
            emitted_mult = mult_opt;
        }
        if let Some((o0, o1)) = minor_span {
            for m in minors {
                if let Some(y_pt) = seg.map_strict(m) {
                    primitives.push(ScenePrimitive::Path {
                        path: Path2D::line(PointPt::new(spine_x + o0, y_pt), PointPt::new(spine_x + o1, y_pt)),
                        fill: None,
                        stroke: Some(tick_stroke),
                        clip: None,
                    });
                }
            }
        }
        let stride = if legacy_v1 || seg.major_tick_interval.is_some() || axis.tick_angle_deg != 0.0 {
            1
        } else {
            // Digits are about 0.72 em tall.
            let half_h = 0.36 * ctx.style.tick_pt;
            clear_label_stride(&majors.iter().map(|(_, y_pt, _)| (*y_pt, half_h)).collect::<Vec<_>>(), 1.0)
        };
        for (i, (_, y_pt, rich)) in majors.into_iter().enumerate() {
            major_pts.push(y_pt);
            if let Some((o0, o1)) = major_span {
                primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(spine_x + o0, y_pt), PointPt::new(spine_x + o1, y_pt)),
                    fill: None,
                    stroke: Some(tick_stroke),
                    clip: None,
                });
            }
            if axis.show_tick_labels && i % stride == 0 {
                primitives.push(ScenePrimitive::Text(PositionedText {
                    rich,
                    anchor_pt: PointPt::new(spine_x + dir * 6.5, y_pt + 3.0),
                    anchor,
                    font_size_pt: ctx.style.tick_pt,
                    rotation_deg: axis.tick_angle_deg,
                    color: Rgba8::BLACK,
                }));
            }
        }
    }
    if let Some(mult) = emitted_mult {
        let _ = crate::cartesian::emit_axis_end_scientific_multiplier(
            primitives,
            &mult.rich,
            crate::cartesian::AxisEndMultiplierLayout {
                plot_rect: ctx.plot_rect,
                spine_coord_pt: spine_x,
                is_horizontal: false,
                is_left,
                last_tick_right_pt: 0.0,
                tick_drop_pt: 0.0,
                font_size_pt: ctx.style.tick_pt,
                canvas_size: ctx.canvas_size,
            },
            ctx.typography,
        );
    }
    major_pts
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AxisSegment, AxisSpec, BreakOrnament, Cell, DataSheet, FigureStyle, FigureStyleProfile, FramePreset, GraphSheet, ProjectDocument, SheetId,
        SizePt, SubcolumnMode, TableArchetype, XyTable,
    };

    use super::*;
    use crate::scales::AxisOrientation;
    use crate::scene::LineCap;

    const EPS: f64 = 1e-9;

    #[derive(Debug, Clone, Copy)]
    struct SpineSeg {
        p0: PointPt,
        p1: PointPt,
        width_pt: f64,
        cap: LineCap,
    }

    fn extract_axes_group_lines(scene: &ChartScene) -> Vec<SpineSeg> {
        let mut in_axes = false;
        let mut out = Vec::new();
        for prim in &scene.primitives {
            match prim {
                ScenePrimitive::PushGroup { id } if id.ends_with("-axes") || id == "axes" => in_axes = true,
                ScenePrimitive::PopGroup if in_axes => in_axes = false,
                ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: None } if in_axes && path.commands.len() == 2 => {
                    if let (Some(PathCmd::MoveTo(p0)), Some(PathCmd::LineTo(p1))) = (path.commands.first(), path.commands.get(1)) {
                        out.push(SpineSeg { p0: *p0, p1: *p1, width_pt: st.width_pt, cap: st.cap });
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn build_xy_fixture(profile: FigureStyleProfile, preset: FramePreset, with_y2: bool) -> (ProjectDocument, GraphSheet) {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
        for (i, (x, y)) in [(-2.0, -4.0), (0.0, 0.0), (4.0, 6.0)].into_iter().enumerate() {
            xy.x_cells[i] = vec![Cell::number(x)];
            xy.data_sets[0].cells[i] = vec![Cell::number(y)];
        }
        let ds = DataSheet::new(SheetId::new("ds-spine"), "Data", TableArchetype::Xy(xy)).expect("ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-spine"), &ds).expect("gs");
        gs.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
        gs.spec.figure_style = match profile {
            FigureStyleProfile::LegacyV1 => FigureStyle::legacy_v1(),
            FigureStyleProfile::UnifiedV1 => FigureStyle::unified_v1(),
        };
        gs.spec.frame_preset = preset;
        gs.spec.x_axis.segments[0].min = Some(-4.0);
        gs.spec.x_axis.segments[0].max = Some(6.0);
        gs.spec.y_axis.segments[0].min = Some(-5.0);
        gs.spec.y_axis.segments[0].max = Some(10.0);
        gs.spec.x_axis.stroke_width_pt = 1.5;
        gs.spec.y_axis.stroke_width_pt = 2.4;
        if with_y2 {
            let mut y2 = AxisSpec::linear("Y2");
            y2.segments[0].min = Some(0.0);
            y2.segments[0].max = Some(100.0);
            y2.stroke_width_pt = 0.8;
            gs.spec.y2_axis = Some(y2);
        }
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add ds");
        doc.add_graph_sheet(gs.clone()).expect("add gs");
        (doc, gs)
    }

    fn assert_near(actual: f64, expected: f64, label: &str) {
        assert!((actual - expected).abs() <= EPS, "{label}: expected {expected:.6}, got {actual:.6}");
    }

    #[test]
    fn all_frame_presets_corner_crispness_unified_v1_and_asymmetric_strokes() {
        let x_w = 1.5;
        let y_w = 2.4;
        let y2_w = 0.8;

        // 1. OpenL: bottom X extends left by 0.5 * y_w, right by 0.0; left Y unextended.
        let (doc, gs) = build_xy_fixture(FigureStyleProfile::UnifiedV1, FramePreset::OpenL, false);
        let sc = crate::compile_graph(&gs, &doc).expect("compile OpenL");
        let r = sc.plot_rect_pt;
        let lines = extract_axes_group_lines(&sc);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].cap, LineCap::Butt);
        assert_eq!(lines[1].cap, LineCap::Butt);
        assert_near(lines[0].width_pt, x_w, "OpenL x width");
        assert_near(lines[0].p0.x, r.x - 0.5 * y_w, "OpenL bottom X p0.x");
        assert_near(lines[0].p1.x, r.right(), "OpenL bottom X p1.x");
        assert_near(lines[0].p0.y, r.bottom(), "OpenL bottom X y");
        assert_near(lines[1].width_pt, y_w, "OpenL y width");
        assert_near(lines[1].p0.x, r.x, "OpenL left Y x");
        assert_near(lines[1].p0.y, r.bottom(), "OpenL left Y p0.y");
        assert_near(lines[1].p1.y, r.y, "OpenL left Y p1.y");

        // 2a. PlainBoxed without y2: right spine uses y_w; both X spines extend by (0.5*y_w, 0.5*y_w).
        let (doc, gs) = build_xy_fixture(FigureStyleProfile::UnifiedV1, FramePreset::PlainBoxed, false);
        let sc = crate::compile_graph(&gs, &doc).expect("compile PlainBoxed");
        let r = sc.plot_rect_pt;
        let lines = extract_axes_group_lines(&sc);
        assert_eq!(lines.len(), 4);
        for (idx, exp_y) in [(0, r.bottom()), (1, r.y)] {
            assert_near(lines[idx].width_pt, x_w, "PlainBoxed H width");
            assert_near(lines[idx].p0.x, r.x - 0.5 * y_w, "PlainBoxed H p0.x");
            assert_near(lines[idx].p1.x, r.right() + 0.5 * y_w, "PlainBoxed H p1.x");
            assert_near(lines[idx].p0.y, exp_y, "PlainBoxed H y");
        }
        assert_near(lines[2].width_pt, y_w, "PlainBoxed left Y width");
        assert_near(lines[3].width_pt, y_w, "PlainBoxed right Y width");

        // 2b. PlainBoxed with distinct y2 stroke width: right spine uses y2_w and right corners extend by 0.5*y2_w.
        let (doc, gs) = build_xy_fixture(FigureStyleProfile::UnifiedV1, FramePreset::PlainBoxed, true);
        let sc = crate::compile_graph(&gs, &doc).expect("compile PlainBoxed+Y2");
        let r = sc.plot_rect_pt;
        let lines = extract_axes_group_lines(&sc);
        assert_eq!(lines.len(), 4);
        for (idx, exp_y) in [(0, r.bottom()), (1, r.y)] {
            assert_near(lines[idx].p0.x, r.x - 0.5 * y_w, "PlainBoxed+Y2 H p0.x");
            assert_near(lines[idx].p1.x, r.right() + 0.5 * y2_w, "PlainBoxed+Y2 H p1.x");
            assert_near(lines[idx].p0.y, exp_y, "PlainBoxed+Y2 H y");
        }
        assert_near(lines[2].p0.y, r.bottom(), "PlainBoxed+Y2 left Y p0.y");
        assert_near(lines[2].p1.y, r.y, "PlainBoxed+Y2 left Y p1.y");
        assert_near(lines[3].width_pt, y2_w, "PlainBoxed+Y2 right Y2 width");
        assert_near(lines[3].p0.x, r.right(), "PlainBoxed+Y2 right Y2 x");
        assert_near(lines[3].p0.y, r.bottom(), "PlainBoxed+Y2 right Y2 p0.y");
        assert_near(lines[3].p1.y, r.y, "PlainBoxed+Y2 right Y2 p1.y");

        // 3. DualYSecondaryRight: bottom X extends (0.5*y_w, 0.5*y2_w), right spine uses y2_w.
        let (doc, gs) = build_xy_fixture(FigureStyleProfile::UnifiedV1, FramePreset::DualYSecondaryRight, true);
        let sc = crate::compile_graph(&gs, &doc).expect("compile DualY");
        let r = sc.plot_rect_pt;
        let lines = extract_axes_group_lines(&sc);
        assert_eq!(lines.len(), 3);
        assert_near(lines[0].p0.x, r.x - 0.5 * y_w, "DualY bottom X p0.x");
        assert_near(lines[0].p1.x, r.right() + 0.5 * y2_w, "DualY bottom X p1.x");
        assert_near(lines[1].width_pt, y_w, "DualY left Y width");
        assert_near(lines[2].width_pt, y2_w, "DualY right Y2 width");

        // 4. OffsetRangeTufte: spines offset by 4pt and trimmed to ticks with zero corner extension.
        let (doc, gs) = build_xy_fixture(FigureStyleProfile::UnifiedV1, FramePreset::OffsetRangeTufte, false);
        let sc = crate::compile_graph(&gs, &doc).expect("compile Tufte");
        let r = sc.plot_rect_pt;
        let lines = extract_axes_group_lines(&sc);
        assert_eq!(lines.len(), 2);
        assert_near(lines[0].p0.y, r.bottom() + 4.0, "Tufte X spine y");
        assert!(lines[0].p0.x >= r.x - EPS && lines[0].p1.x <= r.right() + EPS, "Tufte X must not extend past plot_rect");
        assert_near(lines[1].p0.x, r.x - 4.0, "Tufte Y spine x");
        assert!(lines[1].p0.y <= r.bottom() + EPS && lines[1].p1.y >= r.y - EPS, "Tufte Y must not extend past plot_rect");

        // 5. OriginCrossing: unextended crosshairs at exact [r.x, r.right()] and [r.bottom(), r.y].
        let (doc, gs) = build_xy_fixture(FigureStyleProfile::UnifiedV1, FramePreset::OriginCrossing, false);
        let sc = crate::compile_graph(&gs, &doc).expect("compile OriginCrossing");
        let r = sc.plot_rect_pt;
        let lines = extract_axes_group_lines(&sc);
        assert_eq!(lines.len(), 2);
        assert_near(lines[0].p0.x, r.x, "OriginCrossing X p0.x");
        assert_near(lines[0].p1.x, r.right(), "OriginCrossing X p1.x");
        assert_near(lines[1].p0.y, r.bottom(), "OriginCrossing Y p0.y");
        assert_near(lines[1].p1.y, r.y, "OriginCrossing Y p1.y");
    }

    #[test]
    fn legacy_v1_preserves_zero_corner_extension_across_all_frame_presets() {
        for (preset, with_y2, expected_h_count) in [
            (FramePreset::OpenL, false, 1usize),
            (FramePreset::PlainBoxed, true, 2),
            (FramePreset::DualYSecondaryRight, true, 1),
            (FramePreset::OriginCrossing, false, 1),
            (FramePreset::OffsetRangeTufte, false, 1),
        ] {
            let (doc, gs) = build_xy_fixture(FigureStyleProfile::LegacyV1, preset, with_y2);
            let sc = crate::compile_graph(&gs, &doc).expect("compile LegacyV1");
            let r = sc.plot_rect_pt;
            let lines = extract_axes_group_lines(&sc);
            let horiz: Vec<SpineSeg> = lines.iter().copied().filter(|s| (s.p0.y - s.p1.y).abs() <= EPS).collect();
            assert_eq!(horiz.len(), expected_h_count, "LegacyV1 {preset:?} horizontal spine count");
            for seg in horiz {
                if preset != FramePreset::OffsetRangeTufte {
                    assert_near(seg.p0.x, r.x, &format!("LegacyV1 {preset:?} p0.x"));
                    assert_near(seg.p1.x, r.right(), &format!("LegacyV1 {preset:?} p1.x"));
                } else {
                    assert!(seg.p0.x >= r.x - EPS && seg.p1.x <= r.right() + EPS);
                }
            }
        }
    }

    #[test]
    fn segmented_axis_break_gap_extends_only_outer_corners() {
        let mut x_spec = AxisSpec::linear("Broken X");
        x_spec.stroke_width_pt = 1.2;
        x_spec.gap_width_pt = 10.0;
        x_spec.break_ornament = BreakOrnament::DoubleSlash;
        x_spec.segments = vec![
            AxisSegment { min: Some(0.0), max: Some(10.0), length_share: 1.0, ..AxisSegment::default() },
            AxisSegment { min: Some(20.0), max: Some(30.0), length_share: 1.0, ..AxisSegment::default() },
            AxisSegment { min: Some(40.0), max: Some(50.0), length_share: 1.0, ..AxisSegment::default() },
        ];
        let mut y_spec = AxisSpec::linear("Y");
        y_spec.stroke_width_pt = 2.0;
        let mut y2_spec = AxisSpec::linear("Y2");
        y2_spec.stroke_width_pt = 3.0;

        let plot = RectPt::new(50.0, 20.0, 220.0, 140.0);
        let x_axis = SegmentedAxis::build_exact(&x_spec, AxisOrientation::Horizontal, plot.x, plot.right(), (0.0, 50.0));
        let y_axis = SegmentedAxis::build_exact(&y_spec, AxisOrientation::Vertical, plot.bottom(), plot.y, (0.0, 10.0));
        let y2_axis = SegmentedAxis::build_exact(&y2_spec, AxisOrientation::Vertical, plot.bottom(), plot.y, (0.0, 100.0));
        assert_eq!(x_axis.segments.len(), 3);

        let mut prims = Vec::new();
        emit_frame_spines(
            &mut prims,
            &FrameSpinesCtx {
                plot_rect: plot,
                preset: FramePreset::PlainBoxed,
                profile: FigureStyleProfile::UnifiedV1,
                x_axis: &x_axis,
                y_axis: &y_axis,
                y2_axis: Some(&y2_axis),
                spine_xy: (plot.bottom(), plot.x),
                x_major_pts: &[],
                y_major_pts: &[],
            },
        );

        let bottom_segs: Vec<(PointPt, PointPt)> = prims
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, .. } if path.commands.len() == 2 => {
                    let (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) = (path.commands.first(), path.commands.get(1)) else {
                        return None;
                    };
                    ((a.y - plot.bottom()).abs() <= EPS && (b.y - plot.bottom()).abs() <= EPS).then_some((*a, *b))
                }
                _ => None,
            })
            .collect();
        assert_eq!(bottom_segs.len(), 3, "expected 3 horizontal bottom segments");

        // Segment 0: left outer corner extended by 0.5 * y_w = 1.0, right gap edge untouched.
        assert_near(bottom_segs[0].0.x, x_axis.segments[0].span_start_pt - 1.0, "seg0 outer left");
        assert_near(bottom_segs[0].1.x, x_axis.segments[0].span_end_pt, "seg0 interior break edge");
        // Segment 1 (middle): both interior break edges completely untouched.
        assert_near(bottom_segs[1].0.x, x_axis.segments[1].span_start_pt, "seg1 interior left");
        assert_near(bottom_segs[1].1.x, x_axis.segments[1].span_end_pt, "seg1 interior right");
        // Segment 2 (last): left gap edge untouched, right outer corner extended by 0.5 * y2_w = 1.5.
        assert_near(bottom_segs[2].0.x, x_axis.segments[2].span_start_pt, "seg2 interior break edge");
        assert_near(bottom_segs[2].1.x, x_axis.segments[2].span_end_pt + 1.5, "seg2 outer right");

        // DoubleSlash break ornaments sit at the exact unmodified gap edges (2 gaps * 2 slashes * 2 horizontal spines = 8 slashes).
        let slash_centers: Vec<f64> = prims
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, .. } if path.commands.len() == 2 => {
                    let (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) = (path.commands.first(), path.commands.get(1)) else {
                        return None;
                    };
                    ((a.y - (plot.bottom() + 4.0)).abs() <= EPS && (b.y - (plot.bottom() - 4.0)).abs() <= EPS).then_some(0.5 * (a.x + b.x))
                }
                _ => None,
            })
            .collect();
        assert_eq!(slash_centers.len(), 4);
        assert_near(slash_centers[0], x_axis.segments[0].span_end_pt, "gap0 slash a");
        assert_near(slash_centers[1], x_axis.segments[1].span_start_pt, "gap0 slash b");
        assert_near(slash_centers[2], x_axis.segments[1].span_end_pt, "gap1 slash a");
        assert_near(slash_centers[3], x_axis.segments[2].span_start_pt, "gap1 slash b");

        // Non-finite / non-positive perpendicular stroke widths produce zero extension.
        assert_near(half_corner_ext_pt(true, f64::NAN), 0.0, "NaN width");
        assert_near(half_corner_ext_pt(true, f64::INFINITY), 0.0, "Inf width");
        assert_near(half_corner_ext_pt(true, -2.0), 0.0, "negative width");
        assert_near(half_corner_ext_pt(false, 2.0), 0.0, "LegacyV1 disabled");
    }
}
