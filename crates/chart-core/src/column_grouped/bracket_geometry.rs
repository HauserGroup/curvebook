//! Pure vector geometry builders for pairwise significance brackets.

use curvebook_doc::BracketStyle;
use curvebook_palette::Rgba8;
use curvebook_text::{ExportTypography, measure_text_pt_with_typography};

use super::RenderedSlotBound;
use super::brackets_cld::ResolvedBracket;
use crate::scene::{ChartScene, Path2D, PathCmd, PointPt, PositionedText, ScenePrimitive, StrokePaint, TextAnchor};

pub(super) fn render_horizontal_pairwise_brackets(
    scene: &mut ChartScene,
    bounds: &[RenderedSlotBound],
    resolved: Vec<ResolvedBracket>,
    max_bar_x: f64,
    typography: &ExportTypography,
) {
    // Each planned entry stores the bracket, its bar position and the right edge of its label.
    let mut planned: Vec<(ResolvedBracket, f64, f64)> = Vec::with_capacity(resolved.len());
    for br in resolved {
        let metrics = measure_text_pt_with_typography(&br.label, br.font_size_pt, typography, None);
        let data_right_x = bounds
            .iter()
            .filter(|b| b.cat_pt >= br.x_lo - 1.0 && b.cat_pt <= br.x_hi + 1.0)
            .map(|b| b.val_ext_pt)
            .fold(scene.plot_rect_pt.x, f64::max);
        let label_w = metrics.width_pt.max(br.font_size_pt);
        let mut bar_x = (data_right_x + 8.0).max(scene.plot_rect_pt.x + 8.0);
        for (placed, placed_x, placed_right) in &planned {
            if placed.x_hi >= br.x_lo - 2.0 && placed.x_lo <= br.x_hi + 2.0 {
                bar_x = bar_x.max(placed_x + br.step_pt).max(placed_right + bracket_leg_height(br.style) + 2.0);
            }
        }
        planned.push((br, bar_x, bar_x + 4.0 + label_w));
    }
    // Brackets that run out of room move closer together in the same order, never onto one line.
    let first_x = planned.iter().map(|(_, x, _)| *x).fold(f64::INFINITY, f64::min);
    let limit = |x: f64, right: f64| (max_bar_x - (right - x)).max(scene.plot_rect_pt.x + 8.0);
    let min_limit = planned.iter().map(|(_, x, right)| limit(*x, *right)).fold(f64::INFINITY, f64::min);
    let anchor_x = first_x.min(min_limit);
    let squeeze = planned
        .iter()
        .filter(|(_, x, right)| *x > limit(*x, *right) && *x > first_x)
        .map(|(_, x, right)| (limit(*x, *right) - anchor_x) / (x - first_x))
        .fold(1.0_f64, f64::min)
        .max(0.0);
    for (br, planned_x, _) in planned {
        let bar_x = anchor_x + (planned_x - first_x) * squeeze;
        emit_horizontal_bracket_geometry(&mut scene.primitives, &br, bar_x);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: br.label,
            anchor_pt: PointPt::new(bar_x + 4.0, 0.5 * (br.x_lo + br.x_hi) + br.font_size_pt * 0.35),
            anchor: TextAnchor::Start,
            font_size_pt: br.font_size_pt,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
}

pub(super) fn emit_horizontal_bracket_geometry(primitives: &mut Vec<ScenePrimitive>, br: &ResolvedBracket, bar_x: f64) {
    let stroke = StrokePaint::solid(Rgba8::BLACK, br.stroke_width_pt);
    let path = match br.style {
        BracketStyle::FlatLine => Path2D::line(PointPt::new(bar_x, br.x_lo), PointPt::new(bar_x, br.x_hi)),
        BracketStyle::HalfTick => bracket_legs_path(br.x_lo, br.x_hi, bar_x, 2.5, true),
        BracketStyle::Square => bracket_legs_path(br.x_lo, br.x_hi, bar_x, 4.0, true),
        BracketStyle::CurlyBrace => curly_brace_path(br.x_lo, br.x_hi, bar_x, 4.0, true),
    };
    primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(stroke), clip: None });
}

pub(super) fn bracket_leg_height(style: BracketStyle) -> f64 {
    match style {
        BracketStyle::FlatLine => 0.0,
        BracketStyle::HalfTick => 2.5,
        BracketStyle::Square => 5.0,
        BracketStyle::CurlyBrace => 4.5,
    }
}

pub(super) fn nominal_bracket_leg_len(style: BracketStyle, leg_scale: f64) -> f64 {
    match style {
        BracketStyle::FlatLine => 0.0,
        BracketStyle::HalfTick => (2.5 * leg_scale).max(1.2),
        BracketStyle::Square => (4.5 * leg_scale).max(1.6),
        BracketStyle::CurlyBrace => (4.0 * leg_scale).max(1.6),
    }
}

pub(super) fn emit_bracket_geometry_with_leg_len(primitives: &mut Vec<ScenePrimitive>, br: &ResolvedBracket, bar_y: f64, leg_len: f64) {
    let stroke = StrokePaint::solid(Rgba8::BLACK, br.stroke_width_pt);
    let clamped = leg_len.max(0.0);
    let path = match br.style {
        BracketStyle::FlatLine => Path2D::line(PointPt::new(br.x_lo, bar_y), PointPt::new(br.x_hi, bar_y)),
        BracketStyle::HalfTick | BracketStyle::Square => bracket_legs_path(br.x_lo, br.x_hi, bar_y, clamped, false),
        BracketStyle::CurlyBrace => curly_brace_path(br.x_lo, br.x_hi, bar_y, clamped, false),
    };
    primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(stroke), clip: None });
}

fn bracket_legs_path(a0: f64, a1: f64, bar: f64, tick_len: f64, horizontal: bool) -> Path2D {
    let pt = |along: f64, perp: f64| if horizontal { PointPt::new(perp, along) } else { PointPt::new(along, perp) };
    let tip = if horizontal { bar - tick_len } else { bar + tick_len };
    Path2D { commands: vec![PathCmd::MoveTo(pt(a0, tip)), PathCmd::LineTo(pt(a0, bar)), PathCmd::LineTo(pt(a1, bar)), PathCmd::LineTo(pt(a1, tip))] }
}

fn curly_brace_path(a0: f64, a1: f64, bar: f64, amp: f64, horizontal: bool) -> Path2D {
    let pt = |along: f64, perp: f64| if horizontal { PointPt::new(perp, along) } else { PointPt::new(along, perp) };
    let mid = 0.5 * (a0 + a1);
    let (base, peak) = if horizontal { (bar - amp, bar + 1.5) } else { (bar + amp, bar - 1.5) };
    Path2D {
        commands: vec![
            PathCmd::MoveTo(pt(a0, base)),
            PathCmd::CubicTo { c1: pt(a0, bar), c2: pt(mid, base), to: pt(mid, peak) },
            PathCmd::CubicTo { c1: pt(mid, base), c2: pt(a1, bar), to: pt(a1, base) },
        ],
    }
}
