//! Shared style, hook expansion, segmented frame, path geometry, legend, colorbar, and sheet-grid helpers.

use curvebook_math::SafeClamp;
use std::f64::consts::PI;

use curvebook_doc::{DataSheet, GraphAnnotation, GraphSheet, ProjectDocument, SheetId};
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::{ExportTypography, LocaleNumberPolicy, RichText, TextMetricsPt, measure_text_pt_with_typography, parse_markup};

#[doc(hidden)]
pub use crate::cartesian::{PlotMarginConfig, update_plot_rect_for_labels};
use crate::scales::sanitize_linear_range;
use crate::scene::{ChartError, ChartScene, ChartWarning, FillPaint, Path2D, PathCmd, PointPt, ScenePrimitive, StrokePaint};
use crate::xy::{ChromeAxes, SegmentedAxis, render_cartesian_chrome_full};

/// Shared axis domain + margin specification rendered through `xy::SegmentedAxis` and
/// `xy::render_cartesian_chrome_full`.
#[doc(hidden)]
pub struct SegmentedFrameSpec<'a> {
    pub x_bounds: (f64, f64),
    pub y_bounds: (f64, f64),
    pub y2_bounds: Option<(f64, f64)>,
    pub cat_x: Option<&'a [(f64, String)]>,
    pub cat_y: Option<&'a [(f64, String)]>,
    pub margins: PlotMarginConfig,
}

// ============================================================================
// Shared Style, Hook, Axis & Geometry Primitives
// ============================================================================

#[doc(hidden)]
pub fn solid_stroke(color: Rgba8, width_pt: f64, dash: LineDashStyle) -> StrokePaint {
    let mut paint = StrokePaint::solid(color, if width_pt.is_finite() && width_pt > 0.0 { width_pt } else { 1.0 });
    paint.dash = dash;
    paint
}

#[doc(hidden)]
pub fn alpha_fill(color: Rgba8, alpha: u8) -> FillPaint {
    FillPaint::solid(Rgba8::rgba(color.r, color.g, color.b, alpha))
}

#[doc(hidden)]
pub fn draw_empty_open_frame(scene: &mut ChartScene) {
    let r = scene.plot_rect_pt;
    let axis_stroke = solid_stroke(Rgba8::BLACK, 1.0, LineDashStyle::Solid);
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(r.x, r.y), PointPt::new(r.x, r.bottom())),
        fill: None,
        stroke: Some(axis_stroke),
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(r.x, r.bottom()), PointPt::new(r.right(), r.bottom())),
        fill: None,
        stroke: Some(axis_stroke),
        clip: None,
    });
}

/// Expand `{{info:...}}` and `{{result:...}}` template hooks using `doc`, preferring `primary_info_id`.
#[doc(hidden)]
pub fn resolve_graph_text(raw: &str, doc: &ProjectDocument, primary_info_id: Option<&SheetId>) -> String {
    crate::scales::resolve_template_hooks_with_info(raw, doc, primary_info_id)
}

#[doc(hidden)]
pub fn sanitize_range(min_v: f64, max_v: f64, fallback: (f64, f64)) -> (f64, f64) {
    sanitize_linear_range(min_v, max_v, fallback)
}

/// Normalize a finite value `val` within `[lo, hi]` to `[0.0, 1.0]` without flooring small
/// non-constant domains (e.g. `1e-14`) or overflowing wide finite domains (e.g. `[-1e308, 1e308]`).
#[doc(hidden)]
pub fn normalize_domain_fraction(val: f64, lo: f64, hi: f64) -> f64 {
    if !val.is_finite() || !lo.is_finite() || !hi.is_finite() {
        return 0.0;
    }
    let (a, b) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    if a == b || val <= a {
        return 0.0;
    }
    if val >= b {
        return 1.0;
    }
    let span = b - a;
    if span.is_finite() && span > 0.0 {
        let num = val - a;
        if num.is_finite() {
            return crate::clamp_f64_safe(num / span, 0.0, 1.0);
        }
    }
    let half_span = b * 0.5 - a * 0.5;
    if !half_span.is_finite() || half_span <= 0.0 {
        return 0.0;
    }
    let half_num = val * 0.5 - a * 0.5;
    crate::clamp_f64_safe(half_num / half_span, 0.0, 1.0)
}

#[doc(hidden)]
pub fn text_metrics(text: &str, font_size_pt: f64, typography: &ExportTypography) -> TextMetricsPt {
    let rich = if text.contains('<') { parse_markup(text) } else { RichText::plain(text) };
    measure_text_pt_with_typography(&rich, font_size_pt, typography, None)
}

/// Enlarge the margins of `scene.plot_rect_pt` until the names under the axis fit on the page at the
/// places they get. `names` holds them with the range of the axis.
#[doc(hidden)]
pub fn fit_names_under_axis(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    names: (&[(f64, String)], (f64, f64)),
    y_ticks: &[(f64, String)],
    mut margins: PlotMarginConfig,
    typography: &ExportTypography,
) {
    // Slanted names narrow the plot, and a narrower plot may turn them further.
    for _ in 0..5 {
        let plot = scene.plot_rect_pt;
        let axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
            &graph.spec.x_axis,
            crate::scales::AxisOrientation::Horizontal,
            0.0,
            plot.width,
            names.1,
            false,
        );
        let mapped: Vec<(f64, &str)> = names.0.iter().filter_map(|(v, name)| Some((axis.map_value(*v)?.1, name.as_str()))).collect();
        let need = crate::cartesian::mapped_categorical_x_margins_pt(graph, doc, plot.width, &mapped, typography);
        if need.extra_bottom_pt <= margins.extra_bottom_pt + 0.1 && need.min_left_pt <= plot.x + 0.1 {
            return;
        }
        margins.extra_bottom_pt = margins.extra_bottom_pt.max(need.extra_bottom_pt);
        margins.min_left_pt = margins.min_left_pt.max(need.min_left_pt);
        let _ = update_plot_rect_for_labels(scene, &graph.spec, y_ticks, margins, typography);
    }
}

/// Resolve segmented X/Y(/Y2) axes, adjust `scene.plot_rect_pt`, and emit full cartesian chrome.
#[doc(hidden)]
pub fn layout_and_render_segmented_chrome(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    frame: &SegmentedFrameSpec<'_>,
    typography: &ExportTypography,
) -> (SegmentedAxis, SegmentedAxis, Option<SegmentedAxis>) {
    let policy = LocaleNumberPolicy::default();
    let style = crate::resolve_figure_style(doc, &graph.spec);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let y_preview_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        scene.height_pt - 40.0,
        20.0,
        frame.y_bounds,
        legacy_v1,
    );
    let y_preview_ticks: Vec<(f64, String)> = if frame.margins.suppress_y_axis_labels {
        Vec::new()
    } else if let Some(cy) = frame.cat_y {
        cy.to_vec()
    } else {
        y_preview_axis
            .preview_tick_labels_with_multiplier(&policy, !legacy_v1, typography)
            .into_iter()
            .enumerate()
            .map(|(idx, lbl)| (idx as f64, lbl))
            .collect()
    };

    let mut margins = frame.margins;
    margins.style_override = Some(style);
    let est_plot_w = (scene.width_pt - 80.0).max(24.0);
    if let Some(cat_x) = frame.cat_x {
        let cat_margins = crate::cartesian::estimate_categorical_x_margins_pt(graph, doc, est_plot_w, cat_x, typography);
        margins.extra_bottom_pt = margins.extra_bottom_pt.max(cat_margins.extra_bottom_pt);
        if cat_margins.min_left_pt > 0.0 {
            margins.min_left_pt = margins.min_left_pt.max(cat_margins.min_left_pt);
        }
        if cat_margins.extra_right_pt > 0.0 {
            margins.min_right_pt = margins.min_right_pt.max(cat_margins.extra_right_pt + 2.0);
        }
        margins.x_ticks_measured = true;
    }
    let x_preview_for_ticks = (frame.cat_x.is_none() && graph.spec.x_axis.show_tick_labels).then(|| {
        SegmentedAxis::build_exact_with_legacy_v1_mode(
            &graph.spec.x_axis,
            crate::scales::AxisOrientation::Horizontal,
            0.0,
            est_plot_w,
            frame.x_bounds,
            legacy_v1,
        )
    });
    if let Some(x_preview_axis) = &x_preview_for_ticks {
        let x_labels = x_preview_axis.preview_tick_labels_with_multiplier(&policy, !legacy_v1, typography);
        if !x_labels.is_empty() {
            let n = x_labels.len();
            let mapped: Vec<(f64, &str)> = x_labels
                .iter()
                .enumerate()
                .map(|(i, lbl)| {
                    let frac = if n > 1 { (i as f64) / ((n - 1) as f64) } else { 0.5 };
                    (frac * est_plot_w, lbl.as_str())
                })
                .collect();
            let (over_l, over_r, extra_b) =
                crate::cartesian::measure_mapped_x_tick_margins_pt(&mapped, est_plot_w, graph.spec.x_axis.tick_angle_deg, style.tick_pt, typography);
            if over_l > 0.0 {
                margins.min_left_pt = margins.min_left_pt.max(over_l + 2.0);
            }
            if over_r > 0.0 {
                margins.min_right_pt = margins.min_right_pt.max(over_r + 2.0);
            }
            margins.extra_bottom_pt = margins.extra_bottom_pt.max(extra_b);
            margins.x_ticks_measured = true;
        }
    }
    let _ = update_plot_rect_for_labels(scene, &graph.spec, &y_preview_ticks, margins, typography);
    if let Some(cat_x) = frame.cat_x.filter(|_| !legacy_v1) {
        fit_names_under_axis(scene, graph, doc, (cat_x, frame.x_bounds), &y_preview_ticks, margins, typography);
    }

    let x_span_axis = x_preview_for_ticks.unwrap_or_else(|| {
        SegmentedAxis::build_exact_with_legacy_v1_mode(
            &graph.spec.x_axis,
            crate::scales::AxisOrientation::Horizontal,
            0.0,
            est_plot_w,
            frame.x_bounds,
            legacy_v1,
        )
    });
    let x_span = crate::cartesian::axis_aspect_span(&x_span_axis);
    let y_span = crate::cartesian::axis_aspect_span(&y_preview_axis);
    let eff_aspect = crate::cartesian::effective_aspect_mode(&graph.spec, style.profile, x_span, y_span);
    scene.plot_rect_pt = crate::cartesian::apply_aspect_mode_to_plot_rect(scene.plot_rect_pt, eff_aspect, x_span, y_span);

    let r = scene.plot_rect_pt;
    let x_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &graph.spec.x_axis,
        crate::scales::AxisOrientation::Horizontal,
        r.x,
        r.right(),
        frame.x_bounds,
        legacy_v1,
    );
    let y_axis = SegmentedAxis::build_exact_with_legacy_v1_mode(
        &graph.spec.y_axis,
        crate::scales::AxisOrientation::Vertical,
        r.bottom(),
        r.y,
        frame.y_bounds,
        legacy_v1,
    );
    let y2_axis = frame.y2_bounds.and_then(|b| {
        graph
            .spec
            .y2_axis
            .as_ref()
            .map(|y2| SegmentedAxis::build_exact_with_legacy_v1_mode(y2, crate::scales::AxisOrientation::Vertical, r.bottom(), r.y, b, legacy_v1))
    });
    render_cartesian_chrome_full(
        scene,
        graph,
        doc,
        &ChromeAxes { x: &x_axis, y: &y_axis, y2: y2_axis.as_ref(), cat_x: frame.cat_x, cat_y: frame.cat_y },
        typography,
    );
    (x_axis, y_axis, y2_axis)
}

#[doc(hidden)]
pub fn path_move(path: &mut Path2D, pt: PointPt) {
    path.commands.push(PathCmd::MoveTo(pt));
}

#[doc(hidden)]
pub fn path_line(path: &mut Path2D, pt: PointPt) {
    path.commands.push(PathCmd::LineTo(pt));
}

pub(crate) fn path_cubic(path: &mut Path2D, c1: PointPt, c2: PointPt, to: PointPt) {
    path.commands.push(PathCmd::CubicTo { c1, c2, to });
}

#[doc(hidden)]
pub fn path_close(path: &mut Path2D) {
    path.commands.push(PathCmd::Close);
}

#[doc(hidden)]
pub fn polygon_path(pts: &[(f64, f64)]) -> Path2D {
    Path2D::polygon_xy(pts)
}

/// Build an annular or full wedge path from `start_rad` to `end_rad` using cubic Beziers.
pub(crate) fn wedge_path(cx: f64, cy: f64, r_outer: f64, r_inner: f64, start_rad: f64, end_rad: f64) -> Path2D {
    let sweep = end_rad - start_rad;
    if sweep.abs() < 1e-6 || r_outer <= 0.0 {
        return Path2D::new();
    }
    let segments = ((sweep.abs() / (PI * 0.5)).ceil() as usize).clamp_or_lo(1, 8);
    let mut path = Path2D::new();
    let x0 = cx + r_outer * start_rad.cos();
    let y0 = cy + r_outer * start_rad.sin();

    if r_inner <= 1e-4 {
        path_move(&mut path, PointPt::new(cx, cy));
        path_line(&mut path, PointPt::new(x0, y0));
        append_arc_beziers(&mut path, cx, cy, r_outer, start_rad, end_rad, segments);
        path_close(&mut path);
    } else {
        path_move(&mut path, PointPt::new(x0, y0));
        append_arc_beziers(&mut path, cx, cy, r_outer, start_rad, end_rad, segments);
        let xi_end = cx + r_inner * end_rad.cos();
        let yi_end = cy + r_inner * end_rad.sin();
        path_line(&mut path, PointPt::new(xi_end, yi_end));
        append_arc_beziers(&mut path, cx, cy, r_inner, end_rad, start_rad, segments);
        path_close(&mut path);
    }
    path
}

fn append_arc_beziers(path: &mut Path2D, cx: f64, cy: f64, r: f64, a_start: f64, a_end: f64, segments: usize) {
    let dt = (a_end - a_start) / (segments as f64);
    let k = (4.0 / 3.0) * (dt * 0.25).tan();
    for i in 0..segments {
        let a0 = a_start + (i as f64) * dt;
        let a1 = a0 + dt;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let p1 = PointPt::new(cx + r * (c0 - k * s0), cy + r * (s0 + k * c0));
        let p2 = PointPt::new(cx + r * (c1 + k * s1), cy + r * (s1 - k * c1));
        let p3 = PointPt::new(cx + r * c1, cy + r * s1);
        path_cubic(path, p1, p2, p3);
    }
}

#[doc(hidden)]
pub fn draw_graph_annotations(
    scene: &mut ChartScene,
    annotations: &[GraphAnnotation],
    doc: &ProjectDocument,
    primary_info_id: Option<&SheetId>,
    typography: &ExportTypography,
) -> Result<(), ChartError> {
    let mut budget = crate::scales::AnnotationBudget::default();
    let style = crate::resolve_layout_figure_style(doc);
    crate::scales::render_annotations_with_budget(annotations, doc, primary_info_id, &style, &mut budget, scene, typography)
}

/// Resolve a [`DataSheet`] from `id`, refusing to read stale `Dirty`, `Failed`, or imported
/// intermediate [`curvebook_doc::ResultSheet`]s and emitting an explicit [`ChartWarning`] when blocked.
pub(super) fn resolve_fresh_data_sheet_or_upstream<'a>(
    doc: &'a ProjectDocument,
    id: &SheetId,
    warnings: &mut Vec<ChartWarning>,
) -> Option<&'a DataSheet> {
    crate::resolve_data_sheet_or_upstream_with_warnings(doc, id, Some(warnings))
}
