//! Cartesian chrome rendering: axes, frames, ticks, break ornaments, thresholds, and titles.

use curvebook_doc::{AxisThreshold, BreakOrnament, FramePreset, GraphSheet, ProjectDocument, SheetId};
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
    x_axis: &'a SegmentedAxis,
    y_axis: &'a SegmentedAxis,
    y2_axis: Option<&'a SegmentedAxis>,
    spine_xy: (f64, f64),
    x_major_pts: &'a [f64],
    y_major_pts: &'a [f64],
}

fn emit_frame_spines(primitives: &mut Vec<ScenePrimitive>, ctx: &FrameSpinesCtx<'_>) {
    let r = ctx.plot_rect;
    let (x_spine_y, y_spine_x) = ctx.spine_xy;
    let x_stroke = StrokePaint::solid(Rgba8::BLACK, ctx.x_axis.stroke_width_pt);
    let y_stroke = StrokePaint::solid(Rgba8::BLACK, ctx.y_axis.stroke_width_pt);

    match ctx.preset {
        FramePreset::OpenL => {
            draw_segmented_spine(primitives, x_spine_y, true, ctx.x_axis, x_stroke, None);
            draw_segmented_spine(primitives, y_spine_x, false, ctx.y_axis, y_stroke, None);
        }
        FramePreset::OffsetRangeTufte => {
            draw_segmented_spine(primitives, x_spine_y, true, ctx.x_axis, x_stroke, Some(ctx.x_major_pts));
            draw_segmented_spine(primitives, y_spine_x, false, ctx.y_axis, y_stroke, Some(ctx.y_major_pts));
        }
        FramePreset::PlainBoxed => {
            draw_segmented_spine(primitives, r.bottom(), true, ctx.x_axis, x_stroke, None);
            draw_segmented_spine(primitives, r.y, true, ctx.x_axis, x_stroke, None);
            draw_segmented_spine(primitives, r.x, false, ctx.y_axis, y_stroke, None);
            draw_segmented_spine(primitives, r.right(), false, ctx.y2_axis.unwrap_or(ctx.y_axis), y_stroke, None);
        }
        FramePreset::DualYSecondaryRight => {
            draw_segmented_spine(primitives, r.bottom(), true, ctx.x_axis, x_stroke, None);
            draw_segmented_spine(primitives, r.x, false, ctx.y_axis, y_stroke, None);
            draw_segmented_spine(primitives, r.right(), false, ctx.y2_axis.unwrap_or(ctx.y_axis), y_stroke, None);
        }
        FramePreset::OriginCrossing => {
            draw_segmented_spine(primitives, x_spine_y, true, ctx.x_axis, x_stroke, None);
            draw_segmented_spine(primitives, y_spine_x, false, ctx.y_axis, y_stroke, None);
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
) {
    let trim_single = tufte_major_pts.filter(|_| axis.segments.len() == 1);
    for (idx, seg) in axis.segments.iter().enumerate() {
        let (s0, s1) = trim_single.map_or((seg.span_start_pt, seg.span_end_pt), |pts| tufte_single_span(pts, seg));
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
        for (_, x_pt, rich) in majors {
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
        for (_, y_pt, rich) in majors {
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
