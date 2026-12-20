//! Model equation box rendering, line wrapping, scene primitive emission, and hit-bounds resolution.
//!
//! Renders 2D math [`super::layout::LayoutBox`] trees (built per Knuth, D. E. (1984),
//! *The TeXbook*, Addison-Wesley, Chapter 17 & Appendix G) into [`crate::scene::ChartScene`]
//! primitives with span coalescing and auto-sized bordered/borderless annotation frames.

use curvebook_doc::ProjectDocument;
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use curvebook_text::{ExportTypography, RichSpan, RichText, SpanSlope, SpanWeight, measure_text_pt_with_typography, parse_markup};

use super::layout::{BoxOp, LayoutBox, LayoutCtx, MathStyle, layout_nodes, layout_single_node};
use super::parser::{DelimKind, MathNode, parse_math_nodes};
use super::{DEFAULT_FONT_SIZE_PT, ModelEquationParams, ResolvedEquation, resolve_model_equation};
use crate::scene::{ChartScene, FillPaint, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor};

/// Compile and append primitives for a `GraphAnnotation::ModelEquation` into `scene`.
pub fn render_model_equation_annotation(scene: &mut ChartScene, doc: &ProjectDocument, params: &ModelEquationParams<'_>) {
    render_model_equation_annotation_with_typography(scene, doc, params, ExportTypography::bundled_only());
}

/// Compile and append primitives for a `GraphAnnotation::ModelEquation` into `scene` using `typography`.
pub(crate) fn render_model_equation_annotation_with_typography(
    scene: &mut ChartScene,
    doc: &ProjectDocument,
    params: &ModelEquationParams<'_>,
    typography: &ExportTypography,
) {
    let safe_font = sanitize_font_size(params.font_size_pt);
    let bounds = RectPt::from(params.bounds_pt);

    match resolve_model_equation(doc, params.result_sheet_id, params.data_set_index, params.mode) {
        ResolvedEquation::Empty => {}
        ResolvedEquation::Placeholder(label) => {
            let _ = render_placeholder_box(scene, bounds, &label, safe_font, params.bordered, typography);
        }
        ResolvedEquation::Tex(tex) => {
            if tex.trim().is_empty() {
                return;
            }
            let _ = render_tex_box(scene, bounds, &tex, safe_font, params.bordered, typography);
        }
    }
}

/// Directly compile and append 2D TeX math primitives for `tex` into `scene` inside `bounds_pt`.
///
/// Uses the same Knuth Appendix G two-dimensional mathematical layout engine as
/// [`render_model_equation_annotation`].
pub fn render_tex_equation_box(scene: &mut ChartScene, bounds_pt: curvebook_doc::RectPt, tex: &str, font_size_pt: f64, bordered: bool) {
    render_tex_equation_box_with_typography(scene, bounds_pt, tex, font_size_pt, bordered, ExportTypography::bundled_only());
}

pub(crate) fn render_tex_equation_box_with_typography(
    scene: &mut ChartScene,
    bounds_pt: curvebook_doc::RectPt,
    tex: &str,
    font_size_pt: f64,
    bordered: bool,
    typography: &ExportTypography,
) {
    if tex.trim().is_empty() {
        return;
    }
    let _ = render_tex_box(scene, RectPt::from(bounds_pt), tex, sanitize_font_size(font_size_pt), bordered, typography);
}

/// Resolve the effective hit-test bounding box for a [`curvebook_doc::GraphAnnotation::ModelEquation`].
///
/// When either `bounds_pt.width` or `bounds_pt.height` is non-positive (auto-sized equation box),
/// recovers the compiled box dimensions from `scene.primitives` (background box, overflow clip rect,
/// or laid-out equation runs anchored at `(bounds_pt.x, bounds_pt.y)`).
#[must_use]
pub fn resolve_model_equation_hit_bounds(scene: &ChartScene, bounds_pt: curvebook_doc::RectPt, font_size_pt: f64, bordered: bool) -> Option<RectPt> {
    resolve_model_equation_hit_bounds_with_typography(scene, bounds_pt, font_size_pt, bordered, ExportTypography::bundled_only())
}

#[must_use]
pub(crate) fn resolve_model_equation_hit_bounds_with_typography(
    scene: &ChartScene,
    bounds_pt: curvebook_doc::RectPt,
    font_size_pt: f64,
    bordered: bool,
    typography: &ExportTypography,
) -> Option<RectPt> {
    let b = RectPt::from(bounds_pt);
    if b.width > 0.0 && b.height > 0.0 {
        return Some(clamp_eq_box_to_canvas(b, b.width, b.height, scene.width_pt, scene.height_pt));
    }
    let safe_font = sanitize_font_size(font_size_pt);
    let (pad_x, pad_y) = sanitize_padding(safe_font);
    let matches_fixed = |r: RectPt| -> bool {
        if r.width <= 0.0 || r.height <= 0.0 {
            return false;
        }
        let expected = clamp_eq_box_to_canvas(b, r.width, r.height, scene.width_pt, scene.height_pt);
        (r.x - expected.x).abs() <= 0.5
            && (r.y - expected.y).abs() <= 0.5
            && (r.width - expected.width).abs() <= 0.5
            && (r.height - expected.height).abs() <= 0.5
    };

    for prim in scene.primitives.iter().rev() {
        match prim {
            ScenePrimitive::PushClip { rect } if matches_fixed(*rect) => return Some(*rect),
            ScenePrimitive::Path { path, fill: Some(fill), stroke: Some(stroke), clip: None }
                if bordered && fill.color == Rgba8::WHITE && stroke.color == Rgba8::BLACK && (stroke.width_pt - 0.8).abs() <= 1e-2 =>
            {
                if path.commands.len() == 5
                    && let Some(r) = path.bbox_pt()
                    && matches_fixed(r)
                {
                    return Some(r);
                }
            }
            _ => {}
        }
    }

    let min_font = 0.45 * safe_font;
    let max_font = safe_font + 0.05;
    let scan_from_origin = |ox: f64, oy: f64| -> Option<RectPt> {
        let max_start_y = if b.height > 0.0 { oy + b.height + pad_y } else { oy + pad_y + 3.0 * safe_font };
        let is_eq_text = |t: &PositionedText| -> bool {
            t.anchor == TextAnchor::Start
                && t.rotation_deg.abs() <= 1e-6
                && (min_font..=max_font).contains(&t.font_size_pt)
                && t.anchor_pt.x >= ox + pad_x - 0.5
                && t.anchor_pt.y >= oy + pad_y * 0.4
        };
        let start_i = scene.primitives.iter().position(|prim| match prim {
            ScenePrimitive::Text(t) => is_eq_text(t) && t.anchor_pt.x <= ox + pad_x + 4.0 * safe_font && t.anchor_pt.y <= max_start_y,
            _ => false,
        })?;

        let mut max_x = ox + pad_x;
        let mut max_y = oy + pad_y;
        let scan_from = if let Some(prev_i) = start_i.checked_sub(1)
            && matches!(
                scene.primitives.get(prev_i),
                Some(ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None })
                    if path.bbox_pt().is_some_and(|r| r.x >= ox + pad_x - 0.5 && r.y >= oy)
            ) {
            prev_i
        } else {
            start_i
        };

        for prim in scene.primitives.get(scan_from..).unwrap_or_default() {
            match prim {
                ScenePrimitive::Text(t) if is_eq_text(t) => {
                    if let Some(tb) = crate::scene::text_primitive_bounds_pt(t, typography) {
                        max_x = max_x.max(tb.right());
                        max_y = max_y.max(tb.bottom());
                    } else {
                        max_x = max_x.max(t.anchor_pt.x);
                        max_y = max_y.max(t.anchor_pt.y);
                    }
                }
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } => {
                    let Some(pb) = path.bbox_pt() else { break };
                    if pb.x < ox + pad_x - 0.5 || pb.y < oy {
                        break;
                    }
                    max_x = max_x.max(pb.right());
                    max_y = max_y.max(pb.bottom());
                }
                _ => break,
            }
        }

        let box_w = if b.width > 0.0 { b.width } else { (max_x + pad_x - ox).max(2.0 * pad_x) };
        let box_h = if b.height > 0.0 { b.height } else { (max_y + pad_y - oy).max(2.0 * pad_y) };
        Some(clamp_eq_box_to_canvas(b, box_w, box_h, scene.width_pt, scene.height_pt))
    };

    let clamped_min_x = b.x.max(2.0);
    let clamped_min_y = b.y.max(2.0);
    if let Some(found) = scan_from_origin(clamped_min_x, clamped_min_y) {
        return Some(found);
    }

    // Fallback for right/bottom edge-clamped borderless auto-sized boxes whose origin shifted inward.
    let mut i = scene.primitives.len();
    while i > 0 {
        i -= 1;
        let Some(ScenePrimitive::Text(t)) = scene.primitives.get(i) else { continue };
        if t.anchor != TextAnchor::Start || t.rotation_deg.abs() > 1e-6 || !(min_font..=max_font).contains(&t.font_size_pt) {
            continue;
        }
        // Walk back to the beginning of this contiguous equation primitive run.
        let mut run_start = i;
        while run_start > 0 {
            let prev = scene.primitives.get(run_start - 1);
            let is_member = match prev {
                Some(ScenePrimitive::Text(pt)) => {
                    pt.anchor == TextAnchor::Start && pt.rotation_deg.abs() <= 1e-6 && (min_font..=max_font).contains(&pt.font_size_pt)
                }
                Some(ScenePrimitive::Path { fill: None, stroke: Some(_), clip: None, .. }) => true,
                _ => false,
            };
            if is_member {
                run_start -= 1;
            } else {
                break;
            }
        }
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for prim in scene.primitives.get(run_start..=i).unwrap_or_default() {
            match prim {
                ScenePrimitive::Text(pt) => {
                    min_x = min_x.min(pt.anchor_pt.x);
                    if let Some(tb) = crate::scene::text_primitive_bounds_pt(pt, typography) {
                        min_y = min_y.min(tb.y);
                        max_x = max_x.max(tb.right());
                        max_y = max_y.max(tb.bottom());
                    } else {
                        min_y = min_y.min(pt.anchor_pt.y - pt.font_size_pt * 0.8);
                        max_x = max_x.max(pt.anchor_pt.x);
                        max_y = max_y.max(pt.anchor_pt.y);
                    }
                }
                ScenePrimitive::Path { path, .. } => {
                    if let Some(pb) = path.bbox_pt() {
                        min_x = min_x.min(pb.x);
                        min_y = min_y.min(pb.y);
                        max_x = max_x.max(pb.right());
                        max_y = max_y.max(pb.bottom());
                    }
                }
                _ => {}
            }
        }
        if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
            let cand_x = min_x - pad_x;
            let cand_y = min_y - pad_y;
            let cand_w = if b.width > 0.0 { b.width } else { (max_x + pad_x - cand_x).max(2.0 * pad_x) };
            let cand_h = if b.height > 0.0 { b.height } else { (max_y + pad_y - cand_y).max(2.0 * pad_y) };
            let expected = clamp_eq_box_to_canvas(b, cand_w, cand_h, scene.width_pt, scene.height_pt);
            if (cand_x - expected.x).abs() <= 2.5 && (cand_y - expected.y).abs() <= 4.5 {
                return Some(expected);
            }
        }
        i = run_start;
    }
    None
}

fn sanitize_font_size(font_size_pt: f64) -> f64 {
    if font_size_pt.is_finite() && font_size_pt > 0.0 { font_size_pt.clamp_or_lo(4.0, 96.0) } else { DEFAULT_FONT_SIZE_PT }
}

fn sanitize_padding(font_size: f64) -> (f64, f64) {
    let pad_x = (font_size * 0.6).clamp_or_lo(4.0, 10.0);
    let pad_y = (font_size * 0.45).clamp_or_lo(3.0, 8.0);
    (pad_x, pad_y)
}

fn emit_box_background(scene: &mut ChartScene, box_rect: RectPt) {
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(box_rect),
        fill: Some(FillPaint::solid(Rgba8::WHITE)),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.8)),
        clip: None,
    });
}

const MIN_EQ_FONT_SIZE_PT: f64 = 6.0;

fn clamp_eq_box_to_canvas(bounds: RectPt, natural_w: f64, natural_h: f64, canvas_w: f64, canvas_h: f64) -> RectPt {
    let pad = 2.0_f64;
    let max_cw = (canvas_w - 2.0 * pad).max(0.0);
    let max_ch = (canvas_h - 2.0 * pad).max(0.0);
    let raw_w = if bounds.width > 0.0 { bounds.width } else { natural_w };
    let raw_h = if bounds.height > 0.0 { bounds.height } else { natural_h };
    let box_w = raw_w.min(max_cw).max(0.0);
    let box_h = raw_h.min(max_ch).max(0.0);
    let bx = bounds.x.clamp_or_lo(pad, (canvas_w - pad - box_w).max(pad));
    let by = bounds.y.clamp_or_lo(pad, (canvas_h - pad - box_h).max(pad));
    RectPt::new(bx, by, box_w, box_h)
}

fn render_placeholder_box(
    scene: &mut ChartScene,
    bounds: RectPt,
    label: &str,
    font_size: f64,
    bordered: bool,
    typography: &ExportTypography,
) -> RectPt {
    let rich = parse_markup(label);
    let (mut pad_x, mut pad_y) = sanitize_padding(font_size);
    let mut m = measure_text_pt_with_typography(&rich, font_size, typography, None);
    let nat_w = m.width_pt + 2.0 * pad_x;
    let nat_h = (m.ascent_pt + m.descent_pt).max(font_size) + 2.0 * pad_y;
    let box_rect = clamp_eq_box_to_canvas(bounds, nat_w, nat_h, scene.width_pt, scene.height_pt);

    let mut eff_font = font_size;
    let inner_w = (box_rect.width - 2.0 * pad_x).max(1.0);
    let inner_h = (box_rect.height - 2.0 * pad_y).max(1.0);
    let text_h = (m.ascent_pt + m.descent_pt).max(eff_font);
    if m.width_pt > inner_w + 0.5 || text_h > inner_h + 0.5 {
        let sx = if m.width_pt > 0.0 { inner_w / m.width_pt } else { 1.0 };
        let sy = if text_h > 0.0 { inner_h / text_h } else { 1.0 };
        let scale = sx.min(sy).clamp_or_lo(MIN_EQ_FONT_SIZE_PT / eff_font.max(MIN_EQ_FONT_SIZE_PT), 1.0);
        eff_font = (eff_font * scale).max(MIN_EQ_FONT_SIZE_PT);
        (pad_x, pad_y) = sanitize_padding(eff_font);
        m = measure_text_pt_with_typography(&rich, eff_font, typography, None);
    }

    if bordered {
        emit_box_background(scene, box_rect);
    }

    let overflow = m.width_pt + 2.0 * pad_x > box_rect.width + 0.5 || m.line_height_pt + 2.0 * pad_y > box_rect.height + 0.5;
    if overflow {
        scene.primitives.push(ScenePrimitive::PushClip { rect: box_rect });
    }

    let content_h = (m.ascent_pt + m.descent_pt).max(eff_font * 0.8);
    let top_y = box_rect.y + ((box_rect.height - content_h) * 0.5).max(pad_y);
    let baseline_y = top_y + m.ascent_pt;
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich,
        anchor_pt: PointPt::new(box_rect.x + pad_x, baseline_y),
        anchor: TextAnchor::Start,
        font_size_pt: eff_font,
        rotation_deg: 0.0,
        color: Rgba8::rgb(120, 120, 120),
    }));

    if overflow {
        scene.primitives.push(ScenePrimitive::PopClip);
    }
    box_rect
}

fn layout_tex_at_font(
    nodes: &[MathNode],
    font_size: f64,
    wrap_width_pt: Option<f64>,
    typography: &ExportTypography,
    text_ctx: &std::cell::RefCell<curvebook_text::TextLayoutContext>,
) -> (Vec<LayoutBox>, f64, f64, f64, f64, f64) {
    let ctx = LayoutCtx { style: MathStyle::Display, base_font: font_size, color: Rgba8::BLACK, depth: 0, typography, text_ctx };
    let (pad_x, pad_y) = sanitize_padding(font_size);
    let measured_lines = if let Some(max_w) = wrap_width_pt {
        layout_wrapped_math_lines(nodes, ctx, (max_w - 2.0 * pad_x).max(1.0))
    } else {
        vec![layout_nodes(nodes, ctx)]
    };
    let line_gap = (font_size * 0.35).clamp_or_lo(2.0, 6.0);
    let max_row_w = measured_lines.iter().map(|r| r.width).fold(0.0_f64, f64::max);
    let total_h: f64 = measured_lines.iter().map(|r| r.height + r.depth).sum::<f64>() + (measured_lines.len().saturating_sub(1) as f64) * line_gap;
    (measured_lines, pad_x, pad_y, line_gap, max_row_w, total_h)
}

fn render_tex_box(
    scene: &mut ChartScene,
    bounds: RectPt,
    tex: &str,
    font_size: f64,
    bordered: bool,
    typography: &ExportTypography,
) -> Option<RectPt> {
    let nodes = parse_math_nodes(tex);
    if nodes.is_empty() {
        return None;
    }

    let text_ctx = std::cell::RefCell::new(curvebook_text::TextLayoutContext::new());
    let max_canvas_w = (scene.width_pt - 4.0).max(1.0);
    let initial_wrap_w = if bounds.width > 0.0 { Some(bounds.width.min(max_canvas_w)) } else { None };
    let mut eff_font = font_size;
    let (mut measured_lines, mut pad_x, mut pad_y, mut line_gap, mut max_row_w, mut total_h) =
        layout_tex_at_font(&nodes, eff_font, initial_wrap_w, typography, &text_ctx);

    // If auto-sized exceeds canvas width, re-wrap to canvas width before clamping.
    if bounds.width <= 0.0 && max_row_w + 2.0 * pad_x > max_canvas_w + 0.5 {
        (measured_lines, pad_x, pad_y, line_gap, max_row_w, total_h) =
            layout_tex_at_font(&nodes, eff_font, Some(max_canvas_w), typography, &text_ctx);
    }

    let box_rect = clamp_eq_box_to_canvas(bounds, max_row_w + 2.0 * pad_x, total_h + 2.0 * pad_y, scene.width_pt, scene.height_pt);

    // Scale down font_size to fit overflowing fixed or canvas-clamped boxes before falling back to clipping.
    for _ in 0..3 {
        let over_w = max_row_w + 2.0 * pad_x > box_rect.width + 0.5;
        let over_h = total_h + 2.0 * pad_y > box_rect.height + 0.5;
        if (!over_w && !over_h) || eff_font <= MIN_EQ_FONT_SIZE_PT + 1e-6 {
            break;
        }
        let inner_w = (box_rect.width - 2.0 * pad_x).max(1.0);
        let inner_h = (box_rect.height - 2.0 * pad_y).max(1.0);
        let sx = if over_w && max_row_w > 0.0 { inner_w / max_row_w } else { 1.0 };
        let sy = if over_h && total_h > 0.0 { inner_h / total_h } else { 1.0 };
        let next_font = (eff_font * sx.min(sy) * 0.96).max(MIN_EQ_FONT_SIZE_PT);
        if (eff_font - next_font).abs() < 0.05 {
            break;
        }
        eff_font = next_font;
        (measured_lines, pad_x, pad_y, line_gap, max_row_w, total_h) =
            layout_tex_at_font(&nodes, eff_font, Some(box_rect.width), typography, &text_ctx);
    }

    if bordered {
        emit_box_background(scene, box_rect);
    }

    let overflow = max_row_w + 2.0 * pad_x > box_rect.width + 0.5 || total_h + 2.0 * pad_y > box_rect.height + 0.5;
    if overflow {
        scene.primitives.push(ScenePrimitive::PushClip { rect: box_rect });
    }

    let mut top_y = box_rect.y + ((box_rect.height - total_h) * 0.5).max(pad_y);
    let start_x = box_rect.x + pad_x;
    for row in &measured_lines {
        let baseline_y = top_y + row.height;
        emit_layout_box(scene, row, start_x, baseline_y);
        top_y += row.height + row.depth + line_gap;
    }

    if overflow {
        scene.primitives.push(ScenePrimitive::PopClip);
    }
    Some(box_rect)
}

// ---------------------------------------------------------------------------
// Line Wrapping & ScenePrimitive Emission
// ---------------------------------------------------------------------------

fn layout_wrapped_math_lines(nodes: &[MathNode], ctx: LayoutCtx<'_>, max_width: f64) -> Vec<LayoutBox> {
    let whole = layout_nodes(nodes, ctx);
    if whole.width <= max_width {
        return vec![whole];
    }

    let d = ctx.dimens();
    let flat = flatten_for_wrap(nodes, ctx);
    let mut lines: Vec<LayoutBox> = Vec::new();
    let mut current: Vec<LayoutBox> = Vec::new();
    let mut current_w = 0.0_f64;
    let mut pending_spaces: Vec<LayoutBox> = Vec::new();
    let mut pending_w = 0.0_f64;

    for token in flat {
        let token_box = layout_single_node(&token, ctx);
        let tw = token_box.width;
        if let MathNode::Space { .. } = token {
            pending_w += tw;
            pending_spaces.push(token_box);
            continue;
        }
        let stick_prev = matches!(token, MathNode::ThinSpace);
        if !stick_prev && !current.is_empty() && current_w + pending_w + tw > max_width {
            lines.push(LayoutBox::from_horizontal(std::mem::take(&mut current), d.em));
            current_w = 0.0;
            pending_spaces.clear();
            pending_w = 0.0;
        } else if !pending_spaces.is_empty() {
            current.append(&mut pending_spaces);
            current_w += pending_w;
            pending_w = 0.0;
        }
        current.push(token_box);
        current_w += tw;
    }

    if !current.is_empty() {
        lines.push(LayoutBox::from_horizontal(current, d.em));
    }
    if lines.is_empty() { vec![whole] } else { lines }
}

fn flatten_for_wrap(nodes: &[MathNode], ctx: LayoutCtx<'_>) -> Vec<MathNode> {
    enum FlattenItem<'a> {
        Node(&'a MathNode, usize),
        Literal(&'static str),
    }

    let mut out = Vec::new();
    let mut stack: Vec<FlattenItem<'_>> = nodes.iter().rev().map(|n| FlattenItem::Node(n, ctx.depth)).collect();
    while let Some(item) = stack.pop() {
        match item {
            FlattenItem::Literal(text) => {
                if !text.is_empty() {
                    out.push(MathNode::Text { text: text.to_owned(), weight: SpanWeight::Regular, slope: SpanSlope::Upright, is_single_char: true });
                }
            }
            FlattenItem::Node(node, depth) => match node {
                MathNode::Group(inner) if depth < super::MAX_TEX_DEPTH => {
                    stack.extend(inner.iter().rev().map(|n| FlattenItem::Node(n, depth + 1)));
                }
                MathNode::Delimited { left, inner, right, explicit: false } if depth < super::MAX_TEX_DEPTH => {
                    let inner_ctx = LayoutCtx { depth: depth + 1, ..ctx };
                    let d = ctx.dimens();
                    let inner_box = layout_nodes(inner, inner_ctx);
                    let delta = (inner_box.height - d.axis).max(0.0).max((inner_box.depth + d.axis).max(0.0));
                    if 2.0 * delta <= 1.25 * d.em {
                        let l_text = match left {
                            DelimKind::Paren => "(",
                            DelimKind::Bracket => "[",
                            DelimKind::Brace => "{",
                            DelimKind::Pipe => "|",
                            DelimKind::DoublePipe => "\u{2016}",
                            DelimKind::Null => "",
                        };
                        let r_text = match right {
                            DelimKind::Paren => ")",
                            DelimKind::Bracket => "]",
                            DelimKind::Brace => "}",
                            DelimKind::Pipe => "|",
                            DelimKind::DoublePipe => "\u{2016}",
                            DelimKind::Null => "",
                        };
                        stack.push(FlattenItem::Literal(r_text));
                        stack.extend(inner.iter().rev().map(|n| FlattenItem::Node(n, depth + 1)));
                        stack.push(FlattenItem::Literal(l_text));
                    } else {
                        out.push(node.clone());
                    }
                }
                _ => out.push(node.clone()),
            },
        }
    }
    out
}

struct PendingText {
    start_x: f64,
    end_x: f64,
    baseline_y: f64,
    font_size: f64,
    color: Rgba8,
    spans: Vec<RichSpan>,
}

fn emit_layout_box(scene: &mut ChartScene, layout: &LayoutBox, origin_x: f64, baseline_y: f64) {
    let mut pending: Option<PendingText> = None;

    for op in &layout.ops {
        match op {
            BoxOp::Text { x, baseline_y: rel_y, width, span, font_size, color } => {
                let ax = origin_x + x;
                let ay = baseline_y + rel_y;
                if let Some(p) = &mut pending
                    && (ay - p.baseline_y).abs() < 1e-4
                    && (*font_size - p.font_size).abs() < 1e-4
                    && *color == p.color
                    && (ax - p.end_x).abs() < 1e-3
                {
                    push_coalesced_span(&mut p.spans, span.clone());
                    p.end_x = ax + width;
                    continue;
                }
                flush_pending_text(scene, &mut pending);
                pending = Some(PendingText {
                    start_x: ax,
                    end_x: ax + width,
                    baseline_y: ay,
                    font_size: *font_size,
                    color: *color,
                    spans: vec![span.clone()],
                });
            }
            BoxOp::Path { path, fill, stroke } => {
                flush_pending_text(scene, &mut pending);
                scene.primitives.push(ScenePrimitive::Path { path: path.translated(origin_x, baseline_y), fill: *fill, stroke: *stroke, clip: None });
            }
        }
    }
    flush_pending_text(scene, &mut pending);
}

fn push_coalesced_span(spans: &mut Vec<RichSpan>, span: RichSpan) {
    if span.text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.weight == span.weight
        && last.slope == span.slope
        && last.script == span.script
        && last.color == span.color
        && last.font_family == span.font_family
        && (last.scale - span.scale).abs() < 1e-9
    {
        last.text.push_str(&span.text);
        return;
    }
    spans.push(span);
}

fn flush_pending_text(scene: &mut ChartScene, pending: &mut Option<PendingText>) {
    if let Some(p) = pending.take()
        && !p.spans.is_empty()
        && p.spans.iter().any(|s| !s.text.trim().is_empty())
    {
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText { spans: p.spans },
            anchor_pt: PointPt::new(p.start_x, p.baseline_y),
            anchor: TextAnchor::Start,
            font_size_pt: p.font_size,
            rotation_deg: 0.0,
            color: p.color,
        }));
    }
}
