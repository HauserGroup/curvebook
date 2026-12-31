//! Pure vector geometry builders for pairwise significance brackets.

use curvebook_doc::BracketStyle;
use curvebook_palette::Rgba8;

use super::brackets_cld::ResolvedBracket;
use crate::scene::{Path2D, PathCmd, PointPt, ScenePrimitive, StrokePaint};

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

pub(super) fn emit_bracket_geometry(primitives: &mut Vec<ScenePrimitive>, br: &ResolvedBracket, bar_y: f64, leg_scale: f64) {
    let leg_len = match br.style {
        BracketStyle::FlatLine => 0.0,
        BracketStyle::HalfTick => (2.5 * leg_scale).max(1.5),
        BracketStyle::Square => (5.0 * leg_scale).max(2.0),
        BracketStyle::CurlyBrace => (4.5 * leg_scale).max(2.0),
    };
    emit_bracket_geometry_with_leg_len(primitives, br, bar_y, leg_len);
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
