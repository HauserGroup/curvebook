//! Shared arrow (`F2.12`), geometric annotation shape, and diagnostic warning summary helpers.

use std::fmt::Write as _;

use curvebook_doc::AnnotationShapeKind;
use curvebook_palette::{LineDashStyle, Rgba8};

use super::annotations::rect_is_finite_nonneg;
use crate::markers::ellipse_path;
use crate::scene::{ChartScene, ChartWarning, FillPaint, LineCap, LineJoin, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, StrokePaint};

/// Draw a single-headed arrow from `start` to `end` using the shared `F2.12` proportions:
/// filled triangular head `5.5 × 4.5` stem widths (length at least `3.0 pt` and at most `60%` of
/// total length), with the stem terminated cleanly at the head base (`LineCap::Butt`) so zero stem
/// ink protrudes past the tip.
pub fn draw_arrow(
    primitives: &mut Vec<ScenePrimitive>,
    start: PointPt,
    end: PointPt,
    color: Rgba8,
    stem_width_pt: f64,
    dash: LineDashStyle,
    clip: Option<RectPt>,
) {
    if !start.x.is_finite() || !start.y.is_finite() || !end.x.is_finite() || !end.y.is_finite() {
        return;
    }
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let total_len = dx.hypot(dy);
    if !total_len.is_finite() || total_len <= 1e-6 {
        return;
    }
    let w = if stem_width_pt.is_finite() && stem_width_pt > 0.0 { stem_width_pt } else { 1.0 };
    let ux = dx / total_len;
    let uy = dy / total_len;
    let nx = -uy;
    let ny = ux;

    let head_len = (5.5 * w).max(3.0).min(0.60 * total_len);
    let half_w = 0.5 * (4.5 * w);
    let base = PointPt::new(end.x - ux * head_len, end.y - uy * head_len);

    if total_len > head_len + 1e-9 {
        let stroke = StrokePaint { color, width_pt: w, dash, cap: LineCap::Butt, join: LineJoin::Miter };
        primitives.push(ScenePrimitive::Path { path: Path2D::line(start, base), fill: None, stroke: Some(stroke), clip });
    }

    let head = Path2D {
        commands: vec![
            PathCmd::MoveTo(end),
            PathCmd::LineTo(PointPt::new(base.x + nx * half_w, base.y + ny * half_w)),
            PathCmd::LineTo(PointPt::new(base.x - nx * half_w, base.y - ny * half_w)),
            PathCmd::Close,
        ],
    };
    primitives.push(ScenePrimitive::Path { path: head, fill: Some(FillPaint::solid(color)), stroke: None, clip });
}

pub(super) struct LineOrArrowParams {
    pub(super) start_pt: (f64, f64),
    pub(super) end_pt: (f64, f64),
    pub(super) arrowhead: bool,
    pub(super) dash: LineDashStyle,
    pub(super) color: Rgba8,
    pub(super) width_pt: Option<f64>,
}

pub(super) fn render_line_or_arrow_annotation(params: &LineOrArrowParams, style: &crate::ResolvedFigureStyle, scene: &mut ChartScene) {
    let LineOrArrowParams { start_pt, end_pt, arrowhead, dash, color, width_pt } = *params;
    if !start_pt.0.is_finite() || !start_pt.1.is_finite() || !end_pt.0.is_finite() || !end_pt.1.is_finite() {
        scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped LineOrArrow annotation with non-finite coordinates"));
        return;
    }
    if width_pt.is_some_and(|w| !w.is_finite() || w <= 0.0) {
        scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped LineOrArrow annotation with invalid width_pt"));
        return;
    }
    let p0 = PointPt::new(start_pt.0, start_pt.1);
    let p1 = PointPt::new(end_pt.0, end_pt.1);
    let resolved_w = width_pt.unwrap_or(style.arrow_pt);

    if !arrowhead {
        let stroke = StrokePaint { color, width_pt: resolved_w, dash, cap: LineCap::Round, join: LineJoin::Round };
        scene.primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(stroke), clip: None });
        return;
    }

    if style.profile == curvebook_doc::FigureStyleProfile::LegacyV1 && width_pt.is_none() {
        // Preserve pre-R24.5 saved arrow geometry under F2.11.
        let stroke = StrokePaint { color, width_pt: style.arrow_pt, dash, cap: LineCap::Round, join: LineJoin::Round };
        scene.primitives.push(ScenePrimitive::Path { path: Path2D::line(p0, p1), fill: None, stroke: Some(stroke), clip: None });
        let dx = p1.x - p0.x;
        let dy = p1.y - p0.y;
        let len = dx.hypot(dy);
        if len > 1e-6 {
            let ux = dx / len;
            let uy = dy / len;
            let nx = -uy;
            let ny = ux;
            let head_len = 7.0_f64.min(len * 0.6);
            let half_w = 3.0_f64;
            let base_x = p1.x - ux * head_len;
            let base_y = p1.y - uy * head_len;
            let head = Path2D {
                commands: vec![
                    PathCmd::MoveTo(p1),
                    PathCmd::LineTo(PointPt::new(base_x + nx * half_w, base_y + ny * half_w)),
                    PathCmd::LineTo(PointPt::new(base_x - nx * half_w, base_y - ny * half_w)),
                    PathCmd::Close,
                ],
            };
            scene.primitives.push(ScenePrimitive::Path { path: head, fill: Some(FillPaint::solid(color)), stroke: None, clip: None });
        }
        return;
    }

    draw_arrow(&mut scene.primitives, p0, p1, color, resolved_w, dash, None);
}

pub(super) fn render_shape_annotation(
    kind: AnnotationShapeKind,
    rect: RectPt,
    stroke_color: Rgba8,
    stroke_width_pt: f64,
    dash: LineDashStyle,
    fill_color: Option<Rgba8>,
    scene: &mut ChartScene,
) {
    if !rect_is_finite_nonneg(rect) || !stroke_width_pt.is_finite() || stroke_width_pt < 0.0 {
        scene.warnings.push(ChartWarning::new("non_finite_annotation", "skipped Shape annotation with non-finite geometry"));
        return;
    }
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    let path = match kind {
        AnnotationShapeKind::Rectangle => Path2D::rect(rect),
        AnnotationShapeKind::RoundedRectangle => rounded_rect_path(rect),
        AnnotationShapeKind::Ellipse => ellipse_path(rect),
    };
    let fill = fill_color.map(FillPaint::solid);
    let stroke = (stroke_width_pt.is_finite() && stroke_width_pt > 0.0).then_some(StrokePaint {
        color: stroke_color,
        width_pt: stroke_width_pt,
        dash,
        cap: LineCap::Butt,
        join: LineJoin::Miter,
    });
    scene.primitives.push(ScenePrimitive::Path { path, fill, stroke, clip: None });
}

fn rounded_rect_path(r: RectPt) -> Path2D {
    let max_rad = crate::clamp_f64_safe(0.5 * r.width.min(r.height), 0.0, 8.0);
    let rad = crate::clamp_f64_safe(r.width.min(r.height) * 0.15, 0.0, max_rad);
    let x0 = r.x;
    let x1 = r.right();
    let y0 = r.y;
    let y1 = r.bottom();
    Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(x0 + rad, y0)),
            PathCmd::LineTo(PointPt::new(x1 - rad, y0)),
            PathCmd::QuadTo { control: PointPt::new(x1, y0), to: PointPt::new(x1, y0 + rad) },
            PathCmd::LineTo(PointPt::new(x1, y1 - rad)),
            PathCmd::QuadTo { control: PointPt::new(x1, y1), to: PointPt::new(x1 - rad, y1) },
            PathCmd::LineTo(PointPt::new(x0 + rad, y1)),
            PathCmd::QuadTo { control: PointPt::new(x0, y1), to: PointPt::new(x0, y1 - rad) },
            PathCmd::LineTo(PointPt::new(x0, y0 + rad)),
            PathCmd::QuadTo { control: PointPt::new(x0, y0), to: PointPt::new(x0 + rad, y0) },
            PathCmd::Close,
        ],
    }
}

/// Format an arbitrary slice of [`ChartWarning`] entries into a deterministic diagnostic report line.
#[must_use]
pub fn summarize_warnings(warnings: &[ChartWarning]) -> String {
    let mut out = String::new();
    for (idx, w) in warnings.iter().enumerate() {
        if idx > 0 {
            out.push_str("; ");
        }
        let _ = write!(out, "[{}] {}", w.code, w.message);
    }
    out
}
