//! Shared diagnostic scatter, axis-frame, reference-line, polyline, and whisker helpers.

use curvebook_doc::{GraphSheet, GraphSpec, ProjectDocument};
use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_text::RichText;

use super::DiagPoint;
use crate::markers::emit_marker;
use crate::scene::{ChartError, ChartScene, ChartWarning, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor};
use crate::survival_cat::{PlotMarginConfig, SegmentedFrameSpec, draw_empty_open_frame, layout_and_render_segmented_chrome, path_line, path_move};
use crate::xy::SegmentedAxis;

pub(super) fn emit_empty_diagnostic(scene: &mut ChartScene, code: &'static str, message: &'static str) -> Result<(), ChartError> {
    scene.warnings.push(ChartWarning::new(code, message));
    draw_empty_open_frame(scene);
    Ok(())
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

pub(super) fn diag_circle_marker(spec: &GraphSpec, fill_color: Rgba8, size_pt: f64, legacy_stroke_width_pt: f64) -> MarkerStyle {
    let legacy_v1 = matches!(spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let (stroke_color, stroke_width_pt) = if legacy_v1 { (Rgba8::WHITE, legacy_stroke_width_pt) } else { (fill_color, 0.0) };
    MarkerStyle { shape: MarkerShape::Circle, fill_mode: MarkerFillMode::Filled, size_pt, fill_color, stroke_color, stroke_width_pt }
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
    for pt in pts {
        if let (Some((_, px)), Some((_, py))) = (x_axis.map_value(pt.x), y_axis.map_value(pt.y))
            && emit_overridden_diag_point_lazy(scene, &override_idx, pt, PointPt::new(px, py), style.base_marker, || {
                crate::xy::format_labeled_xy_summary(style.x_summary_label, pt.x, style.y_summary_label, pt.y)
            })
        {
            emitted_count += 1;
        }
    }
    scene.record_scatter_layer_if_dense(spec, "diag-scatter", scatter_start, emitted_count, scene.plot_rect_pt, Some(scene.plot_rect_pt));
}

pub(super) fn emit_horizontal_ref_line(scene: &mut ChartScene, y_axis: &SegmentedAxis, y_val: f64, stroke: StrokePaint) -> Option<f64> {
    let r = scene.plot_rect_pt;
    let (_, yp) = y_axis.map_value(y_val)?;
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(r.x, yp), PointPt::new(r.right(), yp)),
        fill: None,
        stroke: Some(stroke),
        clip: Some(r),
    });
    Some(yp)
}

pub(super) fn emit_vertical_ref_line(scene: &mut ChartScene, x_axis: &SegmentedAxis, x_val: f64, stroke: StrokePaint) -> Option<f64> {
    let r = scene.plot_rect_pt;
    let (_, xp) = x_axis.map_value(x_val)?;
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(xp, r.y), PointPt::new(xp, r.bottom())),
        fill: None,
        stroke: Some(stroke),
        clip: Some(r),
    });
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

pub(super) fn emit_mapped_polyline(
    scene: &mut ChartScene,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    coords: impl Iterator<Item = (f64, f64)>,
    stroke: StrokePaint,
) {
    let mut path = Path2D::new();
    let mut started = false;
    for (xv, yv) in coords {
        if let (Some((_, px)), Some((_, py))) = (x_axis.map_value(xv), y_axis.map_value(yv)) {
            let p = PointPt::new(px, py);
            if !started {
                path_move(&mut path, p);
                started = true;
            } else {
                path_line(&mut path, p);
            }
        }
    }
    if started {
        scene.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(stroke), clip: Some(scene.plot_rect_pt) });
    }
}

pub(super) fn emit_vertical_whisker(scene: &mut ChartScene, cx: f64, y_lo_pt: f64, y_hi_pt: f64, cap_half: f64, stroke: StrokePaint, clip: RectPt) {
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(cx, y_lo_pt), PointPt::new(cx, y_hi_pt)),
        fill: None,
        stroke: Some(stroke),
        clip: Some(clip),
    });
    for y_end in [y_lo_pt, y_hi_pt] {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(cx - cap_half, y_end), PointPt::new(cx + cap_half, y_end)),
            fill: None,
            stroke: Some(stroke),
            clip: Some(clip),
        });
    }
}
