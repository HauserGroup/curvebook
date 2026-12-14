use std::fmt::Write;

use curvebook_chart::{PointPt, PositionedText, TextAnchor};
use curvebook_text::metrics::split_rich_text_lines;
use curvebook_text::{
    FontFallbackSource, GlyphOutlineCmd, RICH_TEXT_LINE_HEIGHT_MULT, RichText, SpanSlope, SpanWeight, effective_span_scale,
    outline_rich_text_with_typography, record_fallback_event, script_baseline_offset_pt, strip_invisible_chars,
};

use super::format::{escape_xml, format_opacity, format_pt, format_scalar, format_style_scalar, is_formatted_zero, write_opacity, write_scalar};
use super::{MAX_SVG_PATH_COMMANDS, SvgError, SvgRenderCtx};

pub(super) fn write_text_element(ctx: &mut SvgRenderCtx<'_>, text: &PositionedText) -> Result<(), SvgError> {
    if !text.anchor_pt.x.is_finite() || !text.anchor_pt.y.is_finite() || !text.font_size_pt.is_finite() || !text.rotation_deg.is_finite() {
        return Err(SvgError::InvalidScene { message: String::from("text position, size, and rotation must be finite") });
    }
    if text.font_size_pt < 0.0 {
        return Err(SvgError::InvalidScene { message: String::from("text font size must be non-negative") });
    }
    if text.rich.is_empty() || text.font_size_pt == 0.0 {
        return Ok(());
    }
    let has_visible = text.rich.spans.iter().any(|s| !s.text.is_empty() && s.color.unwrap_or(text.color).a > 0);
    if !has_visible {
        return Ok(());
    }

    if ctx.options.outline_text { write_outlined_text(ctx, text) } else { write_editable_text(ctx, text) }
}

fn write_editable_text(ctx: &mut SvgRenderCtx<'_>, text: &PositionedText) -> Result<(), SvgError> {
    let (x, y) = format_pt(text.anchor_pt, ctx.prec)?;
    let font_size = format_style_scalar(text.font_size_pt, ctx.prec, ctx.style_prec)?;
    let anchor = match text.anchor {
        TextAnchor::Start => "start",
        TextAnchor::Middle => "middle",
        TextAnchor::End => "end",
    };
    let color = text.color.to_hex_rgb();
    let lines = split_rich_text_lines(&text.rich);
    let preserve_space = needs_xml_space_preserve_lines(&lines);

    ctx.push_indent(0);
    let _ = write!(
        ctx.body,
        "<text x=\"{x}\" y=\"{y}\" font-family=\"{}\" font-size=\"{font_size}\" text-anchor=\"{anchor}\" fill=\"{color}\"",
        ctx.editable_font_family
    );
    if text.color.a < u8::MAX {
        ctx.body.push_str(" fill-opacity=\"");
        write_opacity(&mut ctx.body, text.color.a, ctx.opacity_prec)?;
        ctx.body.push('"');
    }
    let deg_str = format_scalar(text.rotation_deg, ctx.prec)?;
    if !is_formatted_zero(&deg_str) {
        let _ = write!(ctx.body, " transform=\"rotate({deg_str}, {x}, {y})\"");
    }
    if preserve_space {
        ctx.body.push_str(" xml:space=\"preserve\"");
    }
    ctx.body.push('>');

    let line_step = text.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
    let mut current_y_offset = 0.0_f64;
    for (line_idx, line) in lines.iter().enumerate() {
        let line_y = (line_idx as f64) * line_step;
        let mut need_line_x = line_idx > 0;
        for span in &line.spans {
            let clean_text = strip_invisible_chars(&span.text);
            if clean_text.is_empty() {
                continue;
            }
            if span.color.unwrap_or(text.color).a > 0 {
                ctx.record_style(span.weight, span.slope);
                if ctx.options.embed_fonts && !ctx.options.outline_text && ctx.typography.has_primary_face() {
                    let embedded_face = if ctx.is_style_embeddable(span.weight, span.slope) {
                        ctx.typography.primary_face_for_style(span.weight, span.slope)
                    } else {
                        None
                    };
                    if let Some(fallbacks) = ctx.fallbacks.as_deref_mut() {
                        for ch in clean_text.chars() {
                            if !ch.is_whitespace()
                                && !ch.is_control()
                                && embedded_face.as_ref().is_none_or(|face| face.glyph_id(ch).unwrap_or(0) == 0)
                            {
                                record_fallback_event(
                                    fallbacks,
                                    FontFallbackSource::HostSystemFont { face_name: String::from("viewer-substituted") },
                                    ch,
                                );
                            }
                        }
                    }
                }
            }
            let script_y_offset = script_baseline_offset_pt(span.script, text.font_size_pt);
            let target_y_offset = line_y + script_y_offset;
            let dy = target_y_offset - current_y_offset;
            current_y_offset = target_y_offset;

            let effective_scale = effective_span_scale(span);
            ctx.body.push_str("<tspan");
            if need_line_x {
                let _ = write!(ctx.body, " x=\"{x}\"");
                need_line_x = false;
            }

            let dy_str = format_scalar(dy, ctx.prec)?;
            if !is_formatted_zero(&dy_str) {
                let _ = write!(ctx.body, " dy=\"{dy_str}\"");
            }
            if (effective_scale - 1.0).abs() > 1e-6 {
                let span_size = format_style_scalar(text.font_size_pt * effective_scale, ctx.prec, ctx.style_prec)?;
                let _ = write!(ctx.body, " font-size=\"{span_size}\"");
            }
            if span.weight == SpanWeight::Bold {
                ctx.body.push_str(" font-weight=\"bold\"");
            }
            if span.slope == SpanSlope::Italic {
                ctx.body.push_str(" font-style=\"italic\"");
            }
            if span.underline {
                ctx.body.push_str(" text-decoration=\"underline\"");
            }
            if let Some(fam) = &span.font_family
                && !fam.is_empty()
            {
                let escaped_fam = escape_xml(fam);
                let _ = write!(ctx.body, " font-family=\"{escaped_fam}\"");
            }
            if let Some(c) = span.color {
                let span_hex = c.to_hex_rgb();
                let _ = write!(ctx.body, " fill=\"{span_hex}\"");
                if c.a != text.color.a {
                    let span_op = format_opacity(c.a, ctx.opacity_prec)?;
                    let _ = write!(ctx.body, " fill-opacity=\"{span_op}\"");
                }
            }
            let escaped_text = escape_xml(&clean_text);
            let _ = write!(ctx.body, ">{escaped_text}</tspan>");
        }
    }

    ctx.body.push_str("</text>");
    ctx.push_newline();
    Ok(())
}

fn write_outlined_text(ctx: &mut SvgRenderCtx<'_>, text: &PositionedText) -> Result<(), SvgError> {
    let lines = split_rich_text_lines(&text.rich);
    let line_step = text.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
    let cos_sin = if text.rotation_deg != 0.0 {
        let rad = text.rotation_deg.to_radians();
        Some((rad.cos(), rad.sin()))
    } else {
        None
    };

    let mut line_glyphs = Vec::with_capacity(lines.len());
    let mut has_any_glyph = false;
    for (line_idx, line) in lines.iter().enumerate() {
        let y_line = (line_idx as f64) * line_step;
        let glyphs = outline_rich_text_with_typography(line, 0.0, y_line, text.font_size_pt, ctx.typography, ctx.fallbacks.as_deref_mut());
        let total_width: f64 = glyphs.iter().map(|g| if g.advance_x_pt.is_finite() { g.advance_x_pt } else { 0.0 }).sum();
        let dx_anchor = text.anchor.horizontal_offset_pt(total_width);
        if glyphs.iter().any(|g| !g.commands.is_empty()) {
            has_any_glyph = true;
        }
        line_glyphs.push((dx_anchor, glyphs));
    }
    if !has_any_glyph {
        return Ok(());
    }

    ctx.push_indent(0);
    ctx.body.push_str("<g>");
    ctx.push_newline();
    for (dx_anchor, glyphs) in &line_glyphs {
        for glyph in glyphs {
            let color = glyph.color.unwrap_or(text.color);
            if glyph.commands.is_empty() || color.a == 0 {
                continue;
            }
            ctx.total_path_commands = ctx
                .total_path_commands
                .checked_add(glyph.commands.len())
                .ok_or_else(|| SvgError::ResourceLimit { message: format!("SVG path command count overflows maximum {MAX_SVG_PATH_COMMANDS}") })?;
            if ctx.total_path_commands > MAX_SVG_PATH_COMMANDS {
                return Err(SvgError::ResourceLimit {
                    message: format!("SVG cumulative path command count {} exceeds maximum {MAX_SVG_PATH_COMMANDS}", ctx.total_path_commands),
                });
            }
            // Conservative per-glyph byte estimate (`<path d="..." fill=... />` plus ~24 bytes per command).
            ctx.check_output_budget(glyph.commands.len().saturating_mul(24).saturating_add(128))?;
            ctx.push_indent(1);
            ctx.body.push_str("<path d=\"");
            write_glyph_path_d_into(&mut ctx.body, &glyph.commands, *dx_anchor, text.anchor_pt, cos_sin, ctx.prec)?;
            let fill_hex = color.to_hex_rgb();
            let _ = write!(ctx.body, "\" fill=\"{fill_hex}\"");
            if color.a < u8::MAX {
                ctx.body.push_str(" fill-opacity=\"");
                write_opacity(&mut ctx.body, color.a, ctx.opacity_prec)?;
                ctx.body.push('"');
            }
            ctx.body.push_str(" fill-rule=\"nonzero\" stroke=\"none\"/>");
            ctx.push_newline();
            ctx.check_output_budget(0)?;
        }
    }
    ctx.push_indent(0);
    ctx.body.push_str("</g>");
    ctx.push_newline();
    Ok(())
}

fn write_glyph_path_d_into(
    dst: &mut String,
    commands: &[GlyphOutlineCmd],
    dx_anchor: f64,
    anchor: PointPt,
    cos_sin: Option<(f64, f64)>,
    prec: usize,
) -> Result<(), SvgError> {
    for (idx, cmd) in commands.iter().enumerate() {
        if idx > 0 {
            dst.push(' ');
        }
        match *cmd {
            GlyphOutlineCmd::MoveTo { x_pt, y_pt } => {
                dst.push('M');
                write_transformed_pt(dst, x_pt, y_pt, dx_anchor, anchor, cos_sin, prec)?;
            }
            GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                dst.push('L');
                write_transformed_pt(dst, x_pt, y_pt, dx_anchor, anchor, cos_sin, prec)?;
            }
            GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                dst.push('Q');
                write_transformed_pt(dst, cx_pt, cy_pt, dx_anchor, anchor, cos_sin, prec)?;
                dst.push(' ');
                write_transformed_pt(dst, x_pt, y_pt, dx_anchor, anchor, cos_sin, prec)?;
            }
            GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                dst.push('C');
                write_transformed_pt(dst, c1x_pt, c1y_pt, dx_anchor, anchor, cos_sin, prec)?;
                dst.push(' ');
                write_transformed_pt(dst, c2x_pt, c2y_pt, dx_anchor, anchor, cos_sin, prec)?;
                dst.push(' ');
                write_transformed_pt(dst, x_pt, y_pt, dx_anchor, anchor, cos_sin, prec)?;
            }
            GlyphOutlineCmd::Close => dst.push('Z'),
        }
    }
    Ok(())
}

fn write_transformed_pt(
    dst: &mut String,
    lx: f64,
    ly: f64,
    dx_anchor: f64,
    anchor: PointPt,
    cos_sin: Option<(f64, f64)>,
    prec: usize,
) -> Result<(), SvgError> {
    if !lx.is_finite() || !ly.is_finite() {
        return Err(SvgError::InvalidScene { message: String::from("glyph outline point must be finite") });
    }
    let sx = lx + dx_anchor;
    let sy = ly;
    let (rx, ry) = match cos_sin {
        Some((cos_a, sin_a)) => (sx * cos_a - sy * sin_a, sx * sin_a + sy * cos_a),
        None => (sx, sy),
    };
    write_scalar(dst, anchor.x + rx, prec)?;
    dst.push(' ');
    write_scalar(dst, anchor.y + ry, prec)
}

fn needs_xml_space_preserve_lines(lines: &[RichText]) -> bool {
    for line in lines {
        let mut prev_space = false;
        for span in &line.spans {
            let clean = strip_invisible_chars(&span.text);
            if clean.is_empty() {
                continue;
            }
            // Inkscape strips leading/trailing spaces on inner <tspan> boundaries (e.g. after <sub>/<sup>)
            // unless xml:space="preserve" is set on the enclosing <text> element.
            if clean.starts_with(char::is_whitespace) || clean.ends_with(char::is_whitespace) {
                return true;
            }
            for ch in clean.chars() {
                if ch.is_whitespace() {
                    if prev_space || ch != ' ' {
                        return true;
                    }
                    prev_space = true;
                } else {
                    prev_space = false;
                }
            }
        }
        if prev_space {
            return true;
        }
    }
    false
}
