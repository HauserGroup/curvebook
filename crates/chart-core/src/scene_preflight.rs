//! Export-readiness preflight checks and primitive bounding-box helpers for [`ChartScene`].

use curvebook_text::{
    ExportTypography, RICH_TEXT_LINE_HEIGHT_MULT, effective_span_scale, measure_text_pt_with_typography, metrics::split_rich_text_lines,
};

use super::{ChartScene, Path2D, PathCmd, PositionedText, PreflightIssue, RectPt, ScenePrimitive, SceneRasterImage};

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
    if !t.anchor_pt.x.is_finite() || !t.anchor_pt.y.is_finite() {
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

fn format_clipped_label_sample(t: &PositionedText, edges: &[&'static str]) -> String {
    let raw = t.rich.plain_text();
    let compact = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let snippet = if compact.chars().count() > 36 {
        let prefix: String = compact.chars().take(35).collect();
        format!("{prefix}…")
    } else {
        compact
    };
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
                if t.font_size_pt > 0.0 {
                    let eff_base = t.font_size_pt * export_scale;
                    if eff_base < 5.0 {
                        min_font_found = Some(min_font_found.map_or(eff_base, |m| m.min(eff_base)));
                    }
                    for span in &t.rich.spans {
                        if !span.text.trim().is_empty() && span.color.unwrap_or(t.color).a > 0 {
                            let eff_pt = eff_base * effective_span_scale(span);
                            if eff_pt > 0.0 && eff_pt < 5.0 {
                                min_font_found = Some(min_font_found.map_or(eff_pt, |m| m.min(eff_pt)));
                            }
                        }
                    }
                }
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
    issues
}
