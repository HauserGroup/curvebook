//! Shared diagnostic scatter, axis-frame, reference-line, polyline, and whisker helpers.

use std::borrow::Cow;

use curvebook_doc::{DiagnosticPlotKind, GraphKind, GraphSheet, GraphSpec, ProjectDocument, TableArchetype};
use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_text::RichText;

use super::DiagPoint;
use crate::markers::emit_marker;
use crate::scales::segment_cell_rect;
use crate::scene::{ChartError, ChartScene, ChartWarning, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor};
use crate::survival_cat::{PlotMarginConfig, SegmentedFrameSpec, draw_empty_open_frame, layout_and_render_segmented_chrome};
use crate::xy::SegmentedAxis;

/// Scale-proportional axis padding that preserves sub-unit and nanomolar/picomolar ranges.
pub(in crate::multivariate_layout) fn proportional_axis_pad(_spec: &GraphSpec, min_v: f64, max_v: f64, frac: f64) -> f64 {
    let span = (max_v - min_v).abs();
    if span.is_finite() && span > 0.0 {
        span * frac
    } else {
        let anchor = min_v.abs().max(max_v.abs());
        if anchor.is_finite() && anchor > 0.0 { anchor * frac } else { frac }
    }
}

/// Format a diagnostic badge P-value using [`curvebook_math::format_checklist_p_clause`].
pub(super) fn format_diag_p_eq(p: f64) -> String {
    curvebook_math::format_checklist_p_clause("P", p)
}

/// Format a diagnostic readout (Bland–Altman bias/LoA, Forest plot CI) compactly: preserves `:.2`
/// for `0` and normal-scale values (`0.01 <= |v| < 1e6`) while switching to 3 significant digits
/// for sub-cent or huge magnitudes so small-scale assays never collapse to `0.00`.
pub(super) fn format_diag_compact_value(v: f64) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    let clean = curvebook_math::normalize_zero(v);
    let abs = clean.abs();
    if abs == 0.0 || (0.01..1e6).contains(&abs) { format!("{clean:.2}") } else { curvebook_math::format::format_significant_digits(clean, 3) }
}

pub(super) fn emit_empty_diagnostic(scene: &mut ChartScene, code: &'static str, message: &'static str) -> Result<(), ChartError> {
    scene.warnings.push(ChartWarning::new(code, message));
    draw_empty_open_frame(scene);
    Ok(())
}

/// Drop the X title that a new graph takes from its table when the plot draws something else on X
/// (quantiles, fitted values, effect sizes), so that the plot's own default title is used.
pub(in crate::multivariate_layout) fn without_inherited_x_title<'a>(graph: &'a GraphSheet, doc: &ProjectDocument) -> Cow<'a, GraphSheet> {
    let GraphKind::Diagnostic(kind) = graph.spec.kind else {
        return Cow::Borrowed(graph);
    };
    if matches!(kind, DiagnosticPlotKind::EstimationPlot | DiagnosticPlotKind::Heatmap | DiagnosticPlotKind::ParameterCorrelationHeatmap) {
        return Cow::Borrowed(graph);
    }
    let table_title = doc.resolve_source_data_sheet(&graph.spec.primary_source_sheet_id).and_then(|ds| match &ds.archetype {
        TableArchetype::Xy(xy) => Some(xy.x_title.as_str()),
        TableArchetype::Survival(s) => Some(s.time_title.as_str()),
        _ => None,
    });
    if table_title.is_none_or(|t| t.trim().is_empty() || t == "X" || t != graph.spec.x_axis.title) {
        return Cow::Borrowed(graph);
    }
    let mut own = graph.clone();
    own.spec.x_axis.title = String::from("X");
    Cow::Owned(own)
}

pub(super) fn apply_default_axis_titles(
    graph: &GraphSheet,
    default_x: impl Into<String>,
    default_y: impl Into<String>,
    replace_empty: bool,
) -> GraphSheet {
    let mut frame_graph = graph.clone();
    if frame_graph.spec.x_axis.title == "X" || (replace_empty && frame_graph.spec.x_axis.title.trim().is_empty()) {
        frame_graph.spec.x_axis.title = default_x.into();
    }
    if frame_graph.spec.y_axis.title == "Y" || (replace_empty && frame_graph.spec.y_axis.title.trim().is_empty()) {
        frame_graph.spec.y_axis.title = default_y.into();
    }
    frame_graph
}

pub(super) fn layout_diag_xy_frame(
    scene: &mut ChartScene,
    frame_graph: &GraphSheet,
    doc: &ProjectDocument,
    x_bounds: (f64, f64),
    y_bounds: (f64, f64),
    margins: PlotMarginConfig,
    typography: &curvebook_text::ExportTypography,
) -> (SegmentedAxis, SegmentedAxis) {
    let (x_axis, y_axis, _) = layout_and_render_segmented_chrome(
        scene,
        frame_graph,
        doc,
        &SegmentedFrameSpec { x_bounds, y_bounds, y2_bounds: None, cat_x: None, cat_y: None, margins },
        typography,
    );
    (x_axis, y_axis)
}

pub(super) fn diag_points_xy_extents(pts: &[DiagPoint]) -> ((f64, f64), (f64, f64)) {
    let (mut x_min, mut x_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut y_min, mut y_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in pts {
        x_min = x_min.min(p.x);
        x_max = x_max.max(p.x);
        y_min = y_min.min(p.y);
        y_max = y_max.max(p.y);
    }
    ((x_min, x_max), (y_min, y_max))
}

pub(super) fn diag_circle_marker(_spec: &GraphSpec, fill_color: Rgba8, size_pt: f64, _legacy_stroke_width_pt: f64) -> MarkerStyle {
    MarkerStyle {
        shape: MarkerShape::Circle,
        fill_mode: MarkerFillMode::Filled,
        size_pt,
        fill_color,
        stroke_color: fill_color,
        stroke_width_pt: 0.0, // design-token-exempt: unstroked filled diagnostic circle marker
    }
}

pub(super) struct DiagScatterStyle<'a> {
    pub(super) base_marker: MarkerStyle,
    pub(super) x_summary_label: &'a str,
    pub(super) y_summary_label: &'a str,
}

pub(super) fn emit_overridden_diag_point_lazy(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    pt: &DiagPoint,
    center_pt: PointPt,
    base_marker: MarkerStyle,
    build_summary: impl FnOnce() -> String,
) -> bool {
    let Some(marker) = override_idx.resolve_marker_for_col(&pt.source.sheet_id, pt.source.col, pt.source.row, Some(pt.source.subcol), base_marker)
    else {
        return false;
    };
    emit_marker(&mut scene.primitives, center_pt, &marker, Some(scene.plot_rect_pt));
    scene.push_plotted_point(center_pt, (marker.size_pt * 0.5).max(3.0), || (pt.source.clone(), pt.series_label.clone(), build_summary()));
    true
}

/// False for a point that the user has hidden.
fn is_kept(override_idx: &crate::PointOverrideIndex<'_>, pt: &DiagPoint) -> bool {
    let src = &pt.source;
    override_idx.resolve_marker_for_col(&src.sheet_id, src.col, src.row, Some(src.subcol), MarkerStyle::default()).is_some()
}

/// Say how many points have no place on the axes; `points` holds each with whether it has one.
pub(super) fn warn_hidden_diag_points<'a>(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    points: impl Iterator<Item = (&'a DiagPoint, bool)>,
) {
    warn_hidden_marks(scene, points.filter(|(p, on_axis)| !on_axis && is_kept(override_idx, p)).count(), "point");
}

/// Say how many marks have no place on the axes. `noun` is the singular name of the mark.
pub(super) fn warn_hidden_marks(scene: &mut ChartScene, hidden: usize, noun: &str) {
    warn_hidden_marks_of(scene, hidden, noun, "");
}

/// As [`warn_hidden_marks`], with words that follow the noun ("in 'Control'").
pub(super) fn warn_hidden_marks_of(scene: &mut ChartScene, hidden: usize, noun: &str, which: &str) {
    if hidden > 0 {
        let plural = if hidden == 1 { "" } else { "s" };
        let space = if which.is_empty() { "" } else { " " };
        let message = format!("{hidden} {noun}{plural}{space}{which} hidden outside axis range");
        scene.warnings.push(ChartWarning::new("axis_segment_out_of_range", message));
    }
}

pub(super) fn emit_diag_scatter_points(
    scene: &mut ChartScene,
    spec: &GraphSpec,
    pts: &[DiagPoint],
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    style: &DiagScatterStyle<'_>,
) {
    let override_idx = crate::PointOverrideIndex::new(spec);
    let scatter_start = scene.primitives.len();
    let mut emitted_count = 0_usize;
    let mut hidden = 0_usize;
    for pt in pts {
        if let (Some((_, px)), Some((_, py))) = (x_axis.map_value(pt.x), y_axis.map_value(pt.y)) {
            emitted_count += usize::from(emit_overridden_diag_point_lazy(scene, &override_idx, pt, PointPt::new(px, py), style.base_marker, || {
                crate::xy::format_labeled_xy_summary(style.x_summary_label, pt.x, style.y_summary_label, pt.y)
            }));
        } else {
            hidden += usize::from(is_kept(&override_idx, pt));
        }
    }
    warn_hidden_marks(scene, hidden, "point");
    scene.record_scatter_layer_if_dense(spec, "diag-scatter", scatter_start, emitted_count, scene.plot_rect_pt, Some(scene.plot_rect_pt));
}

pub(super) fn emit_horizontal_ref_line(
    scene: &mut ChartScene,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    y_val: f64,
    stroke: StrokePaint,
) -> Option<f64> {
    let (y_seg_idx, yp) = y_axis.map_value(y_val)?;
    let y_seg = y_axis.segments.get(y_seg_idx)?;
    for seg_x in &x_axis.segments {
        let x0 = seg_x.span_start_pt.min(seg_x.span_end_pt);
        let x1 = seg_x.span_start_pt.max(seg_x.span_end_pt);
        let cell_clip = segment_cell_rect(seg_x, y_seg);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(x0, yp), PointPt::new(x1, yp)),
            fill: None,
            stroke: Some(stroke),
            clip: Some(cell_clip),
        });
    }
    Some(yp)
}

pub(super) fn emit_vertical_ref_line(
    scene: &mut ChartScene,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    x_val: f64,
    stroke: StrokePaint,
) -> Option<f64> {
    let (x_seg_idx, xp) = x_axis.map_value(x_val)?;
    let x_seg = x_axis.segments.get(x_seg_idx)?;
    for seg_y in &y_axis.segments {
        let y0 = seg_y.span_start_pt.min(seg_y.span_end_pt);
        let y1 = seg_y.span_start_pt.max(seg_y.span_end_pt);
        let cell_clip = segment_cell_rect(x_seg, seg_y);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(xp, y0), PointPt::new(xp, y1)),
            fill: None,
            stroke: Some(stroke),
            clip: Some(cell_clip),
        });
    }
    Some(xp)
}

pub(super) fn emit_segmented_line_pairs(
    scene: &mut ChartScene,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    stroke: StrokePaint,
    endpoints: impl Fn(f64, f64, f64, f64) -> Option<(f64, f64, f64, f64)>,
) {
    for seg_x in &x_axis.segments {
        for seg_y in &y_axis.segments {
            let sx_lo = seg_x.domain_min.min(seg_x.domain_max);
            let sx_hi = seg_x.domain_min.max(seg_x.domain_max);
            let sy_lo = seg_y.domain_min.min(seg_y.domain_max);
            let sy_hi = seg_y.domain_min.max(seg_y.domain_max);
            let Some((x0, x1, y0, y1)) = endpoints(sx_lo, sx_hi, sy_lo, sy_hi) else {
                continue;
            };
            if let (Some(px0), Some(px1), Some(py0), Some(py1)) = (
                seg_x.mapping().map_value(x0, seg_x.span_start_pt, seg_x.span_end_pt),
                seg_x.mapping().map_value(x1, seg_x.span_start_pt, seg_x.span_end_pt),
                seg_y.mapping().map_value(y0, seg_y.span_start_pt, seg_y.span_end_pt),
                seg_y.mapping().map_value(y1, seg_y.span_start_pt, seg_y.span_end_pt),
            ) {
                let cell_clip = RectPt::new(
                    seg_x.span_start_pt.min(seg_x.span_end_pt),
                    seg_y.span_start_pt.min(seg_y.span_end_pt),
                    (seg_x.span_end_pt - seg_x.span_start_pt).abs(),
                    (seg_y.span_end_pt - seg_y.span_start_pt).abs(),
                );
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(px0, py0), PointPt::new(px1, py1)),
                    fill: None,
                    stroke: Some(stroke),
                    clip: Some(cell_clip),
                });
            }
        }
    }
}

pub(super) fn emit_segmented_linear_ref_line(
    scene: &mut ChartScene,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    slope: f64,
    intercept: f64,
    stroke: StrokePaint,
) {
    emit_segmented_line_pairs(scene, x_axis, y_axis, stroke, |sx0, sx1, _, _| Some((sx0, sx1, intercept + slope * sx0, intercept + slope * sx1)));
}

pub(super) fn emit_diag_stat_badge(scene: &mut ChartScene, badge: String, y_pt: f64) {
    let r = scene.plot_rect_pt;
    if r.width >= 130.0 {
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(badge),
            anchor_pt: PointPt::new(r.right() - 6.0, y_pt),
            anchor: TextAnchor::End,
            font_size_pt: 7.5,
            rotation_deg: 0.0,
            color: Rgba8::rgb(45, 52, 64),
        }));
    }
}

/// Draw a line through `coords`, cut to the axes: a point off the axis ends the line at the axis
/// edge and not at the last visible point.
pub(super) fn emit_mapped_polyline(
    scene: &mut ChartScene,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    coords: impl Iterator<Item = (f64, f64)>,
    stroke: StrokePaint,
) {
    let pts: Vec<(f64, f64)> = coords.collect();
    let mut diag = crate::scales::ScaleDiagnostics::default();
    for part in crate::scales::split_polyline_across_segments(&pts, &x_axis.resolved, &y_axis.resolved, &mut diag) {
        scene.primitives.push(ScenePrimitive::Path { path: part.path, fill: None, stroke: Some(stroke), clip: Some(part.clip_rect) });
    }
}

/// Draw the interval `[lo, hi]` of `axis` at `cross_pt` on the other axis, with a cap at each end that
/// is on the axis. Returns whether any part of it is visible.
pub(super) fn emit_interval(
    scene: &mut ChartScene,
    axis: &SegmentedAxis,
    (lo, hi): (f64, f64),
    cross_pt: f64,
    cap_half: f64,
    stroke: StrokePaint,
    clip: RectPt,
) -> bool {
    if !lo.is_finite() || !hi.is_finite() || !cross_pt.is_finite() || lo >= hi {
        return false;
    }
    let vertical = axis.orientation == crate::scales::AxisOrientation::Vertical;
    let at = |along: f64, cross: f64| if vertical { PointPt::new(cross, along) } else { PointPt::new(along, cross) };
    let mut lines: Vec<(PointPt, PointPt)> = axis
        .map_interval(lo, hi)
        .iter()
        .filter(|s| (s.end_pt - s.start_pt).abs() > 1e-6)
        .map(|s| (at(s.start_pt, cross_pt), at(s.end_pt, cross_pt)))
        .collect();
    let visible = !lines.is_empty();
    if visible && cap_half > 0.0 {
        let caps = [lo, hi].into_iter().filter_map(|v| axis.map_value(v));
        lines.extend(caps.map(|(_, pv)| (at(pv, cross_pt - cap_half), at(pv, cross_pt + cap_half))));
    }
    for (p0, p1) in lines {
        scene.primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(stroke), clip: Some(clip) });
    }
    visible
}
