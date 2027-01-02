//! Export-readiness preflight checks and primitive bounding-box helpers for [`ChartScene`].

use curvebook_palette::Rgba8;
use curvebook_text::{
    ExportTypography, RICH_TEXT_LINE_HEIGHT_MULT, effective_span_scale, measure_text_pt_with_typography, metrics::split_rich_text_lines,
};

use super::{ChartScene, Path2D, PathCmd, PointPt, PositionedText, PreflightIssue, RectPt, ScenePrimitive, SceneRasterImage, TextAnchor};

fn intersect_clip_rect(a: RectPt, b: RectPt) -> RectPt {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    RectPt::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// Compute axis-aligned bounding box of a [`PositionedText`] in PostScript points.
#[must_use]
pub(crate) fn text_primitive_bounds_pt(t: &PositionedText, typography: &ExportTypography) -> Option<RectPt> {
    if !t.anchor_pt.x.is_finite() || !t.anchor_pt.y.is_finite() || !t.font_size_pt.is_finite() || t.font_size_pt <= 0.0 {
        return None;
    }
    let lines = split_rich_text_lines(&t.rich);
    let line_step = t.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
    let rad = if t.rotation_deg.is_finite() { t.rotation_deg.to_radians() } else { 0.0 };
    let (sin_a, cos_a) = rad.sin_cos();

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for (line_idx, line) in lines.iter().enumerate() {
        if line.plain_text().trim().is_empty() {
            continue;
        }
        let m = measure_text_pt_with_typography(line, t.font_size_pt, typography, None);
        let anchor_dx = t.anchor.horizontal_offset_pt(m.width_pt);
        let baseline_y = (line_idx as f64) * line_step;
        let x0 = anchor_dx;
        let x1 = anchor_dx + m.width_pt;
        let y0 = baseline_y - m.ascent_pt;
        let y1 = baseline_y + m.descent_pt;

        for lx in [x0, x1] {
            for ly in [y0, y1] {
                let wx = t.anchor_pt.x + lx * cos_a - ly * sin_a;
                let wy = t.anchor_pt.y + lx * sin_a + ly * cos_a;
                min_x = min_x.min(wx);
                max_x = max_x.max(wx);
                min_y = min_y.min(wy);
                max_y = max_y.max(wy);
            }
        }
    }

    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some(RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)))
    } else {
        None
    }
}

/// Inspect a compiled [`ChartScene`] for typography or stroke violations at print dimensions (`QOL-8`).
#[must_use]
pub fn preflight_check_scene(scene: &ChartScene) -> Vec<PreflightIssue> {
    preflight_check_scene_with_typography(scene, ExportTypography::global_default())
}

fn push_unique_edge(edges: &mut Vec<&'static str>, edge: &'static str) {
    if !edges.contains(&edge) {
        edges.push(edge);
    }
}

fn check_rect_against_bounds(tb: RectPt, min_x: f64, min_y: f64, max_x: f64, max_y: f64, edges: &mut Vec<&'static str>) {
    if tb.x < min_x {
        push_unique_edge(edges, "left");
    }
    if tb.right() > max_x {
        push_unique_edge(edges, "right");
    }
    if tb.y < min_y {
        push_unique_edge(edges, "top");
    }
    if tb.bottom() > max_y {
        push_unique_edge(edges, "bottom");
    }
}

fn normalize_clip_rect(rect: RectPt) -> RectPt {
    RectPt::new(rect.x, rect.y, rect.width, rect.height)
}

fn effective_primitive_clip(clip_stack: &[RectPt], local_clip: Option<RectPt>) -> Option<RectPt> {
    let local = local_clip.map(normalize_clip_rect);
    match (clip_stack.last().copied(), local) {
        (Some(s), Some(l)) => Some(intersect_clip_rect(s, l)),
        (Some(s), None) => Some(s),
        (None, Some(l)) => Some(l),
        (None, None) => None,
    }
}

fn text_is_visible(t: &PositionedText) -> bool {
    t.rich.spans.iter().any(|span| !span.text.trim().is_empty() && span.color.unwrap_or(t.color).a > 0)
}

enum PrimitiveBounds {
    Empty,
    NonFinite,
    Rect(RectPt),
}

fn path_bounds_pt(path: &Path2D, stroke_half_width: f64) -> PrimitiveBounds {
    if path.commands.is_empty() {
        return PrimitiveBounds::Empty;
    }
    let mut any = false;
    for cmd in &path.commands {
        let ok = match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                any = true;
                p.x.is_finite() && p.y.is_finite()
            }
            PathCmd::QuadTo { control, to } => {
                any = true;
                control.x.is_finite() && control.y.is_finite() && to.x.is_finite() && to.y.is_finite()
            }
            PathCmd::CubicTo { c1, c2, to } => {
                any = true;
                c1.x.is_finite() && c1.y.is_finite() && c2.x.is_finite() && c2.y.is_finite() && to.x.is_finite() && to.y.is_finite()
            }
            PathCmd::Close => true,
        };
        if !ok {
            return PrimitiveBounds::NonFinite;
        }
    }
    if !any {
        return PrimitiveBounds::Empty;
    }
    let Some(tight) = path.tight_bounds_pt() else {
        return PrimitiveBounds::NonFinite;
    };
    let pad = if stroke_half_width.is_finite() { stroke_half_width.max(0.0) } else { 0.0 };
    let x0 = tight.x - pad;
    let y0 = tight.y - pad;
    let w = tight.width + 2.0 * pad;
    let h = tight.height + 2.0 * pad;
    if !x0.is_finite() || !y0.is_finite() || !w.is_finite() || !h.is_finite() {
        return PrimitiveBounds::NonFinite;
    }
    PrimitiveBounds::Rect(RectPt::new(x0, y0, w.max(0.0), h.max(0.0)))
}

fn raster_image_bounds_pt(img: &SceneRasterImage) -> PrimitiveBounds {
    let b = img.bounds_pt;
    if !b.x.is_finite() || !b.y.is_finite() || !b.width.is_finite() || !b.height.is_finite() || !img.rotation_deg.is_finite() {
        return PrimitiveBounds::NonFinite;
    }
    if b.width <= 0.0 || b.height <= 0.0 {
        return PrimitiveBounds::Empty;
    }
    let Some(vis_doc) = img.crop.visible_rect(curvebook_doc::RectPt::from(b)) else {
        return PrimitiveBounds::Empty;
    };
    let vis = RectPt::from(vis_doc);
    if vis.width <= 0.0 || vis.height <= 0.0 {
        return PrimitiveBounds::Empty;
    }
    let cx = b.x + 0.5 * b.width;
    let cy = b.y + 0.5 * b.height;
    let (sin_t, cos_t) = img.rotation_deg.to_radians().sin_cos();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for vx in [vis.x, vis.right()] {
        for vy in [vis.y, vis.bottom()] {
            let dx = vx - cx;
            let dy = vy - cy;
            let wx = cx + dx * cos_t - dy * sin_t;
            let wy = cy + dx * sin_t + dy * cos_t;
            min_x = min_x.min(wx);
            max_x = max_x.max(wx);
            min_y = min_y.min(wy);
            max_y = max_y.max(wy);
        }
    }
    if !min_x.is_finite() || !min_y.is_finite() || !max_x.is_finite() || !max_y.is_finite() {
        return PrimitiveBounds::NonFinite;
    }
    PrimitiveBounds::Rect(RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)))
}

fn clipped_bounds_overflow_edges(bounds: PrimitiveBounds, scene: &ChartScene, eff_clip: Option<RectPt>, edges: &mut Vec<&'static str>) -> bool {
    let mut local_edges = Vec::new();
    match bounds {
        PrimitiveBounds::Empty => return false,
        PrimitiveBounds::NonFinite => {
            push_unique_edge(&mut local_edges, "non-finite");
        }
        PrimitiveBounds::Rect(tb) => {
            let vis = if let Some(c) = eff_clip {
                if c.width <= 0.0 || c.height <= 0.0 || tb.right() < c.x || tb.x > c.right() || tb.bottom() < c.y || tb.y > c.bottom() {
                    return false;
                }
                intersect_clip_rect(tb, c)
            } else {
                tb
            };
            check_rect_against_bounds(vis, -2.0, -2.0, scene.width_pt + 2.0, scene.height_pt + 2.0, &mut local_edges);
        }
    }
    for e in &local_edges {
        push_unique_edge(edges, e);
    }
    !local_edges.is_empty()
}

fn text_overflow_edges(t: &PositionedText, scene: &ChartScene, active_clip: Option<RectPt>, typography: &ExportTypography) -> Vec<&'static str> {
    let mut edges = Vec::new();
    if active_clip.is_some_and(|c| c.width <= 0.0 || c.height <= 0.0) {
        return edges;
    }
    if !t.anchor_pt.x.is_finite() || !t.anchor_pt.y.is_finite() || !t.font_size_pt.is_finite() {
        push_unique_edge(&mut edges, "non-finite");
        return edges;
    }
    let anchor_box = RectPt::new(t.anchor_pt.x, t.anchor_pt.y, 0.0, 0.0);
    check_rect_against_bounds(anchor_box, -2.0, -2.0, scene.width_pt + 2.0, scene.height_pt + 2.0, &mut edges);
    if let Some(tb) = text_primitive_bounds_pt(t, typography) {
        check_rect_against_bounds(tb, -2.0, -2.0, scene.width_pt + 2.0, scene.height_pt + 2.0, &mut edges);
        if let Some(c) = active_clip {
            check_rect_against_bounds(tb, c.x - 1.5, c.y - 1.5, c.right() + 1.5, c.bottom() + 1.5, &mut edges);
        }
    }
    edges
}

fn text_snippet(t: &PositionedText) -> String {
    let raw = t.rich.plain_text();
    let compact = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() > 36 {
        let prefix: String = compact.chars().take(35).collect();
        format!("{prefix}…")
    } else {
        compact
    }
}

fn format_clipped_label_sample(t: &PositionedText, edges: &[&'static str]) -> String {
    let snippet = text_snippet(t);
    let edge_str = edges.join("/");
    let edge_noun = if edges.len() == 1 { "edge" } else { "edges" };
    format!("\"{snippet}\" ({edge_str} {edge_noun})")
}

/// Inspect a compiled [`ChartScene`] for typography or stroke violations using `typography`.
#[must_use]
pub fn preflight_check_scene_with_typography(scene: &ChartScene, typography: &ExportTypography) -> Vec<PreflightIssue> {
    preflight_check_scene_scaled(scene, typography, 1.0)
}

/// Inspect a compiled [`ChartScene`] at its resolved raster export print size (`F2.3`, `F2.4`, `FD12`).
///
/// For PNG, TIFF, and JPEG exports, the printed size is `width_px / dpi × height_px / dpi` inches
/// (`72 pt/in`), and the effective scale factor is `min(scale_x, scale_y)`. Every text size and
/// stroke width is multiplied by that scale before checking the `5.0 pt` text floor and `0.25 pt`
/// stroke floor.
#[must_use]
pub fn preflight_check_scene_for_raster(
    scene: &ChartScene,
    typography: &ExportTypography,
    width_px: u32,
    height_px: u32,
    dpi: u16,
) -> Vec<PreflightIssue> {
    let export_scale = if width_px > 0
        && height_px > 0
        && dpi > 0
        && scene.width_pt.is_finite()
        && scene.width_pt > 0.0
        && scene.height_pt.is_finite()
        && scene.height_pt > 0.0
    {
        let scale_x = (f64::from(width_px) / f64::from(dpi) * 72.0) / scene.width_pt;
        let scale_y = (f64::from(height_px) / f64::from(dpi) * 72.0) / scene.height_pt;
        let s = scale_x.min(scale_y);
        if s.is_finite() && s > 0.0 { s } else { 1.0 }
    } else {
        1.0
    };
    preflight_check_scene_scaled(scene, typography, export_scale)
}

fn track_min_font_size(t: &PositionedText, export_scale: f64, min_font_found: &mut Option<f64>) {
    if !t.font_size_pt.is_finite() || t.font_size_pt <= 0.0 {
        return;
    }
    let eff_base = t.font_size_pt * export_scale;
    if eff_base < 5.0 {
        *min_font_found = Some(min_font_found.map_or(eff_base, |m| m.min(eff_base)));
    }
    for span in &t.rich.spans {
        if !span.text.trim().is_empty() && span.color.unwrap_or(t.color).a > 0 {
            let eff_pt = eff_base * effective_span_scale(span);
            if eff_pt > 0.0 && eff_pt < 5.0 {
                *min_font_found = Some(min_font_found.map_or(eff_pt, |m| m.min(eff_pt)));
            }
        }
    }
}

fn preflight_check_scene_scaled(scene: &ChartScene, typography: &ExportTypography, export_scale: f64) -> Vec<PreflightIssue> {
    let mut issues = Vec::new();
    let mut min_font_found: Option<f64> = None;
    let mut min_stroke_found: Option<f64> = None;
    let mut clipped_text_count = 0_usize;
    let mut clipped_label_samples: Vec<String> = Vec::new();
    let mut clipped_path_count = 0_usize;
    let mut clipped_path_edges: Vec<&'static str> = Vec::new();
    let mut clipped_image_count = 0_usize;
    let mut clipped_image_edges: Vec<&'static str> = Vec::new();
    let mut clip_stack: Vec<RectPt> = Vec::new();

    for prim in &scene.primitives {
        match prim {
            ScenePrimitive::PushClip { rect } => {
                let norm = normalize_clip_rect(*rect);
                let effective = clip_stack.last().copied().map_or(norm, |prev| intersect_clip_rect(prev, norm));
                clip_stack.push(effective);
            }
            ScenePrimitive::PopClip => {
                clip_stack.pop();
            }
            ScenePrimitive::Text(t) if text_is_visible(t) => {
                if clip_stack.last().is_some_and(|c| c.width <= 0.0 || c.height <= 0.0) {
                    continue;
                }
                track_min_font_size(t, export_scale, &mut min_font_found);
                let edges = text_overflow_edges(t, scene, clip_stack.last().copied(), typography);
                if !edges.is_empty() {
                    clipped_text_count += 1;
                    if clipped_label_samples.len() < 3 {
                        clipped_label_samples.push(format_clipped_label_sample(t, &edges));
                    }
                }
            }
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                let has_fill = fill.is_some_and(|f| f.color.a > 0);
                let visible_stroke = stroke.filter(|s| s.color.a > 0 && s.width_pt.is_finite() && s.width_pt > 0.0);
                if !has_fill && visible_stroke.is_none() {
                    continue;
                }
                if let Some(s) = visible_stroke {
                    let eff_w = s.width_pt * export_scale;
                    if eff_w > 0.0 && eff_w < 0.25 {
                        min_stroke_found = Some(min_stroke_found.map_or(eff_w, |m| m.min(eff_w)));
                    }
                }
                let stroke_half_w = visible_stroke.map_or(0.0, |s| 0.5 * s.width_pt);
                let eff_clip = effective_primitive_clip(&clip_stack, *clip);
                if clipped_bounds_overflow_edges(path_bounds_pt(path, stroke_half_w), scene, eff_clip, &mut clipped_path_edges) {
                    clipped_path_count += 1;
                }
            }
            ScenePrimitive::RasterImage(img) => {
                let eff_clip = effective_primitive_clip(&clip_stack, img.clip);
                if clipped_bounds_overflow_edges(raster_image_bounds_pt(img), scene, eff_clip, &mut clipped_image_edges) {
                    clipped_image_count += 1;
                }
            }
            ScenePrimitive::Text(_) | ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup => {}
        }
    }

    if let Some(sz) = min_font_found {
        issues.push(PreflightIssue {
            code: String::from("min_font_size"),
            severity: String::from("warn"),
            message: format!("visible text size {sz:.2} pt is below recommended 5.0 pt journal print minimum"),
        });
    }
    if let Some(w) = min_stroke_found {
        issues.push(PreflightIssue {
            code: String::from("hairline_stroke"),
            severity: String::from("warn"),
            message: format!("stroke width {w:.3} pt is below recommended 0.25 pt hairline minimum"),
        });
    }
    if clipped_text_count > 0 {
        let sample_list = clipped_label_samples.join(", ");
        let more = clipped_text_count.saturating_sub(clipped_label_samples.len());
        let suffix = if more > 0 { format!(", and {more} more") } else { String::new() };
        let detail = if sample_list.is_empty() { String::new() } else { format!(": {sample_list}{suffix}") };
        let noun = if clipped_text_count == 1 { "label clips or extends" } else { "labels clip or extend" };
        issues.push(PreflightIssue {
            code: String::from("text_outside_canvas"),
            severity: String::from("warn"),
            message: format!("{clipped_text_count} {noun} outside canvas/clip bounds ({:.1}x{:.1} pt){detail}", scene.width_pt, scene.height_pt),
        });
    }
    if clipped_path_count > 0 {
        let edge_str = clipped_path_edges.join("/");
        let noun = if clipped_path_count == 1 { "path extends" } else { "paths extend" };
        issues.push(PreflightIssue {
            code: String::from("path_outside_canvas"),
            severity: String::from("warn"),
            message: format!("{clipped_path_count} {noun} outside canvas bounds ({:.1}x{:.1} pt) ({edge_str})", scene.width_pt, scene.height_pt),
        });
    }
    if clipped_image_count > 0 {
        let edge_str = clipped_image_edges.join("/");
        let noun = if clipped_image_count == 1 { "image extends" } else { "images extend" };
        issues.push(PreflightIssue {
            code: String::from("image_outside_canvas"),
            severity: String::from("warn"),
            message: format!("{clipped_image_count} {noun} outside canvas bounds ({:.1}x{:.1} pt) ({edge_str})", scene.width_pt, scene.height_pt),
        });
    }
    for w in &scene.warnings {
        if matches!(
            w.code.as_str(),
            "axis_break_gap_skipped"
                | "axis_segment_out_of_range"
                | "violin_tails_clamped"
                | "legend_text_shrunk"
                | "legend_overlaps_plot"
                | "legend_layout_overflow"
                | "layout_item_out_of_bounds"
                | "shared_legend_overlaps_panel"
        ) {
            issues.push(PreflightIssue { code: w.code.clone(), severity: String::from("warn"), message: w.message.clone() });
        }
    }
    if !scene.custom_bracket_labels.is_empty() {
        let quoted: Vec<String> = scene.custom_bracket_labels.iter().map(|s| format!("\"{s}\"")).collect();
        issues.push(PreflightIssue {
            code: String::from("custom_bracket_labels"),
            severity: String::from("info"),
            message: format!(
                "figure contains {} custom bracket label(s) (user-typed text, not live statistical result output): {}",
                scene.custom_bracket_labels.len(),
                quoted.join(", ")
            ),
        });
    }
    issues.extend(detect_text_overlaps(scene, typography));
    issues.extend(detect_text_lost_on_dark(scene, typography));
    issues.extend(detect_inlay_overlaps(scene));
    issues
}

/// Compute the visible rendered bounding box of a contiguous primitive slice (e.g., one annotation).
#[must_use]
pub(crate) fn rendered_primitives_bounds_pt(primitives: &[ScenePrimitive], typography: &ExportTypography) -> Option<RectPt> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut clip_stack: Vec<RectPt> = Vec::new();

    let mut include_rect = |rect: RectPt, eff_clip: Option<RectPt>| {
        let vis = if let Some(c) = eff_clip {
            let i = intersect_clip_rect(rect, c);
            if i.width <= 0.0 || i.height <= 0.0 {
                return;
            }
            i
        } else {
            rect
        };
        if vis.x.is_finite() && vis.y.is_finite() && vis.right().is_finite() && vis.bottom().is_finite() {
            min_x = min_x.min(vis.x);
            min_y = min_y.min(vis.y);
            max_x = max_x.max(vis.right());
            max_y = max_y.max(vis.bottom());
        }
    };

    for prim in primitives {
        match prim {
            ScenePrimitive::PushClip { rect } => {
                let norm = normalize_clip_rect(*rect);
                let eff = clip_stack.last().copied().map_or(norm, |prev| intersect_clip_rect(prev, norm));
                clip_stack.push(eff);
            }
            ScenePrimitive::PopClip => {
                clip_stack.pop();
            }
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                let has_fill = fill.is_some_and(|f| f.color.a > 0);
                let vis_stroke = stroke.filter(|s| s.color.a > 0 && s.width_pt.is_finite() && s.width_pt > 0.0);
                if !has_fill && vis_stroke.is_none() {
                    continue;
                }
                let half_w = vis_stroke.map_or(0.0, |s| 0.5 * s.width_pt);
                if let PrimitiveBounds::Rect(tb) = path_bounds_pt(path, half_w) {
                    include_rect(tb, effective_primitive_clip(&clip_stack, *clip));
                }
            }
            ScenePrimitive::Text(t) if text_is_visible(t) => {
                if let Some(tb) = text_primitive_bounds_pt(t, typography) {
                    include_rect(tb, clip_stack.last().copied());
                }
            }
            ScenePrimitive::Text(_) | ScenePrimitive::RasterImage(_) | ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup => {}
        }
    }

    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some(RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)))
    } else {
        None
    }
}

fn rects_overlap_by(a: RectPt, b: RectPt) -> (f64, f64) {
    let ov_x = a.right().min(b.right()) - a.x.max(b.x);
    let ov_y = a.bottom().min(b.bottom()) - a.y.max(b.y);
    (ov_x, ov_y)
}

fn segment_intersects_rect(a: PointPt, b: PointPt, r: RectPt) -> bool {
    if !a.x.is_finite() || !a.y.is_finite() || !b.x.is_finite() || !b.y.is_finite() {
        return false;
    }
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;
    let checks = [(-dx, a.x - r.x), (dx, r.right() - a.x), (-dy, a.y - r.y), (dy, r.bottom() - a.y)];
    for (p, q) in checks {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                if t > t1 {
                    return false;
                }
                if t > t0 {
                    t0 = t;
                }
            } else {
                if t < t0 {
                    return false;
                }
                if t < t1 {
                    t1 = t;
                }
            }
        }
    }
    t0 <= t1
}

fn push_seg_in_plot(out: &mut Vec<(PointPt, PointPt)>, cap: usize, plot_rect: RectPt, p0: PointPt, p1: PointPt) {
    if out.len() < cap && segment_intersects_rect(p0, p1, plot_rect) {
        out.push((p0, p1));
    }
}

fn append_path_segments_in_plot(path: &Path2D, plot_rect: RectPt, out: &mut Vec<(PointPt, PointPt)>, cap: usize) {
    let mut cur: Option<PointPt> = None;
    let mut start: Option<PointPt> = None;
    for cmd in &path.commands {
        if out.len() >= cap {
            break;
        }
        match *cmd {
            PathCmd::MoveTo(p) => {
                cur = Some(p);
                start = Some(p);
            }
            PathCmd::LineTo(p) => {
                if let Some(c) = cur {
                    push_seg_in_plot(out, cap, plot_rect, c, p);
                }
                cur = Some(p);
            }
            PathCmd::QuadTo { control, to } => {
                if let Some(p0) = cur {
                    let mut prev = p0;
                    for step in 1..=4_usize {
                        let t = (step as f64) / 4.0;
                        let u = 1.0 - t;
                        let pt = PointPt::new(
                            u * u * p0.x + 2.0 * u * t * control.x + t * t * to.x,
                            u * u * p0.y + 2.0 * u * t * control.y + t * t * to.y,
                        );
                        push_seg_in_plot(out, cap, plot_rect, prev, pt);
                        prev = pt;
                    }
                }
                cur = Some(to);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                if let Some(p0) = cur {
                    let mut prev = p0;
                    for step in 1..=6_usize {
                        let t = (step as f64) / 6.0;
                        let u = 1.0 - t;
                        let pt = PointPt::new(
                            u * u * u * p0.x + 3.0 * u * u * t * c1.x + 3.0 * u * t * t * c2.x + t * t * t * to.x,
                            u * u * u * p0.y + 3.0 * u * u * t * c1.y + 3.0 * u * t * t * c2.y + t * t * t * to.y,
                        );
                        push_seg_in_plot(out, cap, plot_rect, prev, pt);
                        prev = pt;
                    }
                }
                cur = Some(to);
            }
            PathCmd::Close => {
                if let (Some(c), Some(s)) = (cur, start) {
                    push_seg_in_plot(out, cap, plot_rect, c, s);
                    cur = Some(s);
                }
            }
        }
    }
}

fn is_chrome_or_inlay_group(id: &str) -> bool {
    matches!(id, "background" | "grid" | "ticks" | "axes" | "titles" | "annotations" | "legend" | "fit-summary")
}

fn is_data_group(id: &str) -> bool {
    id.starts_with("series-")
        || id.starts_with("regression")
        || id.starts_with("data")
        || id.starts_with("curve")
        || id.starts_with("fit-")
        || id == "error-bars"
}

/// Corners of the ink of each line of a text: capitals and digits, without the empty space above
/// and below them, turned with the text.
fn text_line_corners(t: &PositionedText, typography: &ExportTypography) -> Vec<[PointPt; 4]> {
    let (sin, cos) = t.rotation_deg.to_radians().sin_cos();
    let line_step = t.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
    let mut out = Vec::new();
    for (i, line) in split_rich_text_lines(&t.rich).iter().enumerate() {
        let width = measure_text_pt_with_typography(line, t.font_size_pt, typography, None).width_pt;
        let x0 = match t.anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => -0.5 * width,
            TextAnchor::End => -width,
        };
        let bottom = (i as f64) * line_step;
        let top = bottom - 0.72 * t.font_size_pt;
        let corners = [(x0, top), (x0 + width, top), (x0 + width, bottom), (x0, bottom)]
            .map(|(x, y)| PointPt::new(t.anchor_pt.x + x * cos - y * sin, t.anchor_pt.y + x * sin + y * cos));
        if width > 0.0 && corners.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
            out.push(corners);
        }
    }
    out
}

/// Smallest shift that separates two turned boxes, or a value `<= 0` when they are apart.
fn corners_overlap_depth(a: &[PointPt; 4], b: &[PointPt; 4]) -> f64 {
    let mut depth = f64::INFINITY;
    for [p0, p1, p2, _] in [a, b] {
        for (from, to) in [(p0, p1), (p1, p2)] {
            let (nx, ny) = (to.y - from.y, from.x - to.x);
            let len = nx.hypot(ny);
            if len <= 1e-9 {
                return 0.0;
            }
            let span = |q: &[PointPt; 4]| {
                q.iter().map(|p| (p.x * nx + p.y * ny) / len).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
            };
            let ((a_lo, a_hi), (b_lo, b_hi)) = (span(a), span(b));
            depth = depth.min(a_hi.min(b_hi) - a_lo.max(b_lo));
        }
    }
    depth
}

/// `top` painted on an opaque colour.
fn painted_over(top: Rgba8, under: Rgba8) -> Rgba8 {
    let alpha = f64::from(top.a) / 255.0;
    let mix = |t: u8, u: u8| (f64::from(t) * alpha + f64::from(u) * (1.0 - alpha)).round() as u8;
    Rgba8::rgb(mix(top.r, under.r), mix(top.g, under.g), mix(top.b, under.b))
}

fn path_is_rect(path: &Path2D) -> bool {
    let [PathCmd::MoveTo(a), PathCmd::LineTo(b), PathCmd::LineTo(c), PathCmd::LineTo(d), PathCmd::Close] = path.commands.as_slice() else {
        return false;
    };
    let same = |p: f64, q: f64| (p - q).abs() < 1e-6;
    same(a.y, b.y) && same(b.x, c.x) && same(c.y, d.y) && same(d.x, a.x)
}

/// The colour behind a point: the last opaque area drawn there. `None` when a shape other than a
/// rectangle may cover the point.
fn ground_at(at: PointPt, paper: Rgba8, areas: &[(RectPt, Rgba8, bool)]) -> Option<Rgba8> {
    let inside = |r: &RectPt| at.x >= r.x && at.x <= r.right() && at.y >= r.y && at.y <= r.bottom();
    let mut ground = Some(paper);
    for (_, color, is_rect) in areas.iter().filter(|(r, ..)| inside(r)) {
        ground = match ground {
            _ if *is_rect && color.a == 255 => Some(*color),
            Some(under) if *is_rect => Some(painted_over(*color, under)),
            _ => None,
        };
    }
    ground
}

/// Report texts that hardly stand out from dark paper or a dark panel (`text_on_dark_background`).
fn detect_text_lost_on_dark(scene: &ChartScene, typography: &ExportTypography) -> Option<PreflightIssue> {
    let paper = scene.background.filter(|c| c.a > 0).map_or(Rgba8::WHITE, |c| painted_over(c, Rgba8::WHITE));
    let mut areas: Vec<(RectPt, Rgba8, bool)> = Vec::new();
    let (mut count, mut sample) = (0_usize, None);
    for prim in &scene.primitives {
        match prim {
            ScenePrimitive::Path { path, fill: Some(fill), .. } if fill.color.a > 0 => {
                if let PrimitiveBounds::Rect(bounds) = path_bounds_pt(path, 0.0) {
                    areas.push((bounds, fill.color, path_is_rect(path)));
                }
            }
            ScenePrimitive::Text(t) if text_is_visible(t) => {
                let Some(line) = text_line_corners(t, typography).into_iter().next() else { continue };
                let mid = PointPt::new(0.5 * (line[0].x + line[2].x), 0.5 * (line[0].y + line[2].y));
                let Some(ground) = ground_at(mid, paper, &areas) else { continue };
                let is_dark = Rgba8::WHITE.contrast_ratio(ground) > Rgba8::BLACK.contrast_ratio(ground);
                let lost = |c: Rgba8| c.a > 0 && !painted_over(c, ground).meets_wcag_aa_large(ground);
                if is_dark && t.rich.spans.iter().any(|s| !s.text.trim().is_empty() && lost(s.color.unwrap_or(t.color))) {
                    count += 1;
                    sample.get_or_insert_with(|| text_snippet(t));
                }
            }
            _ => {}
        }
    }
    let sample = sample?;
    let noun = if count == 1 { "label hardly stands" } else { "labels hardly stand" };
    Some(PreflightIssue {
        code: String::from("text_on_dark_background"),
        severity: String::from("warn"),
        message: format!("{count} {noun} out from the dark background, for example \"{sample}\"; choose a lighter background colour"),
    })
}

/// Report texts drawn over each other (`text_overlap`).
fn detect_text_overlaps(scene: &ChartScene, typography: &ExportTypography) -> Option<PreflightIssue> {
    const MIN_DEPTH_PT: f64 = 1.5;
    let mut texts: Vec<(f64, f64, [PointPt; 4], &PositionedText)> = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Text(t) = prim
            && text_is_visible(t)
        {
            for corners in text_line_corners(t, typography) {
                let (lo, hi) = corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
                texts.push((lo, hi, corners, t));
            }
        }
    }
    texts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut count = 0_usize;
    let mut sample = None;
    for (i, (_, hi, corners, t)) in texts.iter().enumerate() {
        for (_, _, other_corners, other) in texts.iter().skip(i + 1).take_while(|o| o.0 < *hi) {
            if corners_overlap_depth(corners, other_corners) > MIN_DEPTH_PT {
                count += 1;
                sample.get_or_insert_with(|| format!("\"{}\" and \"{}\"", text_snippet(t), text_snippet(other)));
            }
        }
    }
    let sample = sample?;
    let noun = if count == 1 { "pair of labels is" } else { "pairs of labels are" };
    Some(PreflightIssue {
        code: String::from("text_overlap"),
        severity: String::from("warn"),
        message: format!("{count} {noun} drawn over each other, for example {sample}"),
    })
}

/// Detect pairwise inlay-on-inlay overlaps (`inlay_overlap`) and inlays colliding with plotted
/// points or series/regression curves inside `scene.plot_rect_pt` (`inlay_overlaps_data`).
#[must_use]
pub fn detect_inlay_overlaps(scene: &ChartScene) -> Vec<PreflightIssue> {
    let mut issues = Vec::new();
    if scene.inlay_bounds.is_empty() {
        return issues;
    }

    // 1. Pairwise overlap across all recorded figure inlays.
    for (i, a) in scene.inlay_bounds.iter().enumerate() {
        for b in scene.inlay_bounds.iter().skip(i + 1) {
            let (ov_x, ov_y) = rects_overlap_by(a.bounds_pt, b.bounds_pt);
            if ov_x > 0.5 && ov_y > 0.5 {
                issues.push(PreflightIssue {
                    code: String::from("inlay_overlap"),
                    severity: String::from("warn"),
                    message: format!("inlays `{}` and `{}` overlap by {ov_x:.1}x{ov_y:.1} pt", a.label, b.label),
                });
            }
        }
    }

    // 2. Inlays intersecting their plot area checked against plotted points and series/curve geometry.
    let plot_inlays: Vec<(&super::SceneInlayBounds, RectPt)> = scene
        .inlay_bounds
        .iter()
        .filter_map(|inlay| {
            let plot_rect = inlay.plot_rect_pt.unwrap_or(scene.plot_rect_pt);
            let (ox, oy) = rects_overlap_by(inlay.bounds_pt, plot_rect);
            (ox > 0.0 && oy > 0.0).then_some((inlay, plot_rect))
        })
        .collect();
    if plot_inlays.is_empty() {
        return issues;
    }

    let mut active_plot_rects: Vec<RectPt> = Vec::new();
    for &(_, pr) in &plot_inlays {
        if !active_plot_rects.contains(&pr) {
            active_plot_rects.push(pr);
        }
    }

    let mut data_segments: Vec<(PointPt, PointPt)> = Vec::new();
    let mut group_stack: Vec<&str> = Vec::new();
    let mut clip_stack: Vec<RectPt> = Vec::new();
    const MAX_DATA_SEGMENTS: usize = 64_000;

    for (idx, prim) in scene.primitives.iter().enumerate() {
        match prim {
            ScenePrimitive::PushGroup { id } => group_stack.push(id.as_str()),
            ScenePrimitive::PopGroup => {
                group_stack.pop();
            }
            ScenePrimitive::PushClip { rect } => {
                let norm = normalize_clip_rect(*rect);
                let eff = clip_stack.last().copied().map_or(norm, |prev| intersect_clip_rect(prev, norm));
                clip_stack.push(eff);
            }
            ScenePrimitive::PopClip => {
                clip_stack.pop();
            }
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                if data_segments.len() >= MAX_DATA_SEGMENTS {
                    continue;
                }
                let has_fill = fill.is_some_and(|f| f.color.a > 0);
                let has_stroke = stroke.is_some_and(|s| s.color.a > 0 && s.width_pt.is_finite() && s.width_pt > 0.0);
                if !has_fill && !has_stroke {
                    continue;
                }
                if scene.annotation_spans.iter().any(|sp| sp.primitives.contains(&idx))
                    || scene.inlay_primitive_spans.iter().any(|r| r.contains(&idx))
                {
                    continue;
                }
                if group_stack.iter().any(|g| is_chrome_or_inlay_group(g)) {
                    continue;
                }
                let in_data_group = group_stack.iter().any(|g| is_data_group(g));
                let eff_clip = effective_primitive_clip(&clip_stack, *clip);
                for &pr in &active_plot_rects {
                    if data_segments.len() >= MAX_DATA_SEGMENTS {
                        break;
                    }
                    let clipped_to_plot = eff_clip.is_some_and(|c| {
                        let (ox, oy) = rects_overlap_by(c, pr);
                        ox > 0.0 && oy > 0.0
                    });
                    if in_data_group || clipped_to_plot {
                        let sample_rect = eff_clip.map_or(pr, |c| intersect_clip_rect(c, pr));
                        if sample_rect.width > 0.0 && sample_rect.height > 0.0 {
                            append_path_segments_in_plot(path, sample_rect, &mut data_segments, MAX_DATA_SEGMENTS);
                        }
                    }
                }
            }
            ScenePrimitive::Text(_) | ScenePrimitive::RasterImage(_) => {}
        }
    }

    for (inlay, _) in plot_inlays {
        let b = inlay.bounds_pt;
        let hit_point = scene.plotted_points.iter().any(|m| {
            m.center_pt.x.is_finite()
                && m.center_pt.y.is_finite()
                && m.center_pt.x >= b.x - 2.0
                && m.center_pt.x <= b.right() + 2.0
                && m.center_pt.y >= b.y - 2.0
                && m.center_pt.y <= b.bottom() + 2.0
        });
        let hit_curve = !hit_point && data_segments.iter().any(|&(p0, p1)| segment_intersects_rect(p0, p1, b));
        if hit_point || hit_curve {
            let target = if hit_point { "plotted data points" } else { "plotted series/curve geometry" };
            issues.push(PreflightIssue {
                code: String::from("inlay_overlaps_data"),
                severity: String::from("warn"),
                message: format!("inlay `{}` overlaps {target} inside plot area", inlay.label),
            });
        }
    }

    issues
}
