use std::fmt::Write;

use curvebook_chart::{PointPt, PositionedText, TextAnchor};
use curvebook_text::metrics::split_rich_text_lines;
use curvebook_text::{
    FontFallbackSource, GlyphOutlineCmd, PositionedGlyphOutline, RICH_TEXT_LINE_HEIGHT_MULT, RichText, SpanSlope, SpanWeight, effective_span_scale,
    outline_rich_text_with_typography_and_ctx, record_fallback_event, script_baseline_offset_pt, strip_invisible_chars,
};

use super::format::{
    escape_xml, escaped_xml_len, format_opacity, format_pt, format_scalar, format_style_scalar, is_formatted_zero, write_opacity, write_scalar,
};
use super::path::CompactPathWriter;
use super::{MAX_SVG_GLYPH_USES, MAX_SVG_PATH_COMMANDS, OutlinedGlyphKey, SvgError, SvgRenderCtx};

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
            let fam_bytes = span.font_family.as_deref().map_or(0, |f| if f.is_empty() { 0 } else { escaped_xml_len(f).saturating_add(16) });
            let min_span_bytes = escaped_xml_len(&clean_text).saturating_add(fam_bytes).saturating_add(15);
            ctx.check_output_budget(min_span_bytes)?;
            if span.color.unwrap_or(text.color).a > 0 {
                ctx.record_style_chars(span.weight, span.slope, &clean_text);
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
            ctx.check_output_budget(0)?;
        }
    }

    ctx.body.push_str("</text>");
    ctx.push_newline();
    Ok(())
}

fn write_outlined_text(ctx: &mut SvgRenderCtx<'_>, text: &PositionedText) -> Result<(), SvgError> {
    let lines = split_rich_text_lines(&text.rich);
    let line_step = text.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;

    let mut line_glyphs = Vec::with_capacity(lines.len());
    let mut has_any_glyph = false;
    for (line_idx, line) in lines.iter().enumerate() {
        let y_line = (line_idx as f64) * line_step;
        let glyphs = outline_rich_text_with_typography_and_ctx(
            line,
            (0.0, y_line),
            text.font_size_pt,
            ctx.typography,
            ctx.fallbacks.as_deref_mut(),
            &mut ctx.text_ctx,
        );
        let total_width: f64 = glyphs.iter().map(|g| if g.advance_x_pt.is_finite() { g.advance_x_pt } else { 0.0 }).sum();
        let dx_anchor = text.anchor.horizontal_offset_pt(total_width);
        if glyphs.iter().any(|g| !g.commands.is_empty() && g.color.unwrap_or(text.color).a > 0) {
            has_any_glyph = true;
        }
        line_glyphs.push((dx_anchor, glyphs));
    }
    if !has_any_glyph {
        return Ok(());
    }

    let plain_label = strip_invisible_chars(&text.rich.plain_text());
    let trimmed_label = plain_label.trim();
    let a11y_attrs = if trimmed_label.is_empty() {
        String::new()
    } else {
        ctx.check_output_budget(escaped_xml_len(trimmed_label).saturating_add(32))?;
        format!(" role=\"img\" aria-label=\"{}\"", escape_xml(trimmed_label))
    };

    let deg_str = format_scalar(text.rotation_deg, ctx.prec)?;
    ctx.push_indent(0);
    if !is_formatted_zero(&deg_str) {
        let (ax_str, ay_str) = format_pt(text.anchor_pt, ctx.prec)?;
        let _ = write!(ctx.body, "<g transform=\"rotate({deg_str}, {ax_str}, {ay_str})\"{a11y_attrs}>");
    } else {
        let _ = write!(ctx.body, "<g{a11y_attrs}>");
    }
    ctx.push_newline();

    for (dx_anchor, glyphs) in &line_glyphs {
        for glyph in glyphs {
            let color = glyph.color.unwrap_or(text.color);
            if glyph.commands.is_empty() || color.a == 0 {
                continue;
            }
            if !glyph.origin_x_pt.is_finite() || !glyph.origin_y_pt.is_finite() {
                return Err(SvgError::InvalidScene { message: String::from("glyph outline origin must be finite") });
            }
            let glyph_id = register_outlined_glyph_def(ctx, glyph)?;
            ctx.total_glyph_uses = ctx
                .total_glyph_uses
                .checked_add(1)
                .ok_or_else(|| SvgError::ResourceLimit { message: format!("SVG glyph <use> count overflows maximum {MAX_SVG_GLYPH_USES}") })?;
            if ctx.total_glyph_uses > MAX_SVG_GLYPH_USES {
                return Err(SvgError::ResourceLimit {
                    message: format!("SVG glyph <use> count {} exceeds maximum {MAX_SVG_GLYPH_USES}", ctx.total_glyph_uses),
                });
            }
            ctx.check_output_budget(128)?;

            let use_x = text.anchor_pt.x + *dx_anchor + glyph.origin_x_pt;
            let use_y = text.anchor_pt.y + glyph.origin_y_pt;
            ctx.push_indent(1);
            let _ = write!(ctx.body, "<use xlink:href=\"#{glyph_id}\" href=\"#{glyph_id}\" x=\"");
            write_scalar(&mut ctx.body, use_x, ctx.prec)?;
            ctx.body.push_str("\" y=\"");
            write_scalar(&mut ctx.body, use_y, ctx.prec)?;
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

fn register_outlined_glyph_def(ctx: &mut SvgRenderCtx<'_>, glyph: &PositionedGlyphOutline) -> Result<String, SvgError> {
    if glyph.font_cache_id != 0 && glyph.glyph_id != 0 && !glyph.underlined && glyph.font_size_pt.is_finite() {
        let size_norm = if glyph.font_size_pt == 0.0 { 0.0 } else { glyph.font_size_pt };
        let key = OutlinedGlyphKey::Sfnt {
            font_cache_id: glyph.font_cache_id,
            glyph_id: glyph.glyph_id,
            font_size_bits: size_norm.to_bits(),
            synthetic_slant: glyph.synthetic_slant,
        };
        if let Some(id) = ctx.glyph_defs.lookup(&key) {
            return Ok(id.to_owned());
        }
        return insert_glyph_def(ctx, key, glyph);
    }

    let d = format_local_glyph_path_d(&mut ctx.path_writer, &glyph.commands, glyph.origin_x_pt, glyph.origin_y_pt, ctx.prec)?;
    let key = OutlinedGlyphKey::PathData(d.clone());
    if let Some(id) = ctx.glyph_defs.lookup(&key) {
        return Ok(id.to_owned());
    }
    insert_glyph_def_with_d(ctx, key, d, glyph.commands.len())
}

fn insert_glyph_def(ctx: &mut SvgRenderCtx<'_>, key: OutlinedGlyphKey, glyph: &PositionedGlyphOutline) -> Result<String, SvgError> {
    let d = format_local_glyph_path_d(&mut ctx.path_writer, &glyph.commands, glyph.origin_x_pt, glyph.origin_y_pt, ctx.prec)?;
    insert_glyph_def_with_d(ctx, key, d, glyph.commands.len())
}

fn insert_glyph_def_with_d(ctx: &mut SvgRenderCtx<'_>, key: OutlinedGlyphKey, d: String, command_count: usize) -> Result<String, SvgError> {
    ctx.total_path_commands = ctx
        .total_path_commands
        .checked_add(command_count)
        .ok_or_else(|| SvgError::ResourceLimit { message: format!("SVG path command count overflows maximum {MAX_SVG_PATH_COMMANDS}") })?;
    if ctx.total_path_commands > MAX_SVG_PATH_COMMANDS {
        return Err(SvgError::ResourceLimit {
            message: format!("SVG cumulative path command count {} exceeds maximum {MAX_SVG_PATH_COMMANDS}", ctx.total_path_commands),
        });
    }
    let def_bytes = d.len().saturating_add(40);
    ctx.check_output_budget(def_bytes)?;
    ctx.defs_estimated_bytes = ctx.defs_estimated_bytes.saturating_add(def_bytes);
    Ok(ctx.glyph_defs.insert(key, d).to_owned())
}

fn format_local_glyph_path_d(
    writer: &mut CompactPathWriter,
    commands: &[GlyphOutlineCmd],
    origin_x_pt: f64,
    origin_y_pt: f64,
    prec: usize,
) -> Result<String, SvgError> {
    let mut dst = String::with_capacity(commands.len().saturating_mul(16));
    writer.reset();
    for cmd in commands {
        match *cmd {
            GlyphOutlineCmd::MoveTo { x_pt, y_pt } => {
                writer.move_to(&mut dst, PointPt::new(x_pt - origin_x_pt, y_pt - origin_y_pt), prec)?;
            }
            GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                writer.line_to(&mut dst, PointPt::new(x_pt - origin_x_pt, y_pt - origin_y_pt), prec)?;
            }
            GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                writer.quad_to(
                    &mut dst,
                    PointPt::new(cx_pt - origin_x_pt, cy_pt - origin_y_pt),
                    PointPt::new(x_pt - origin_x_pt, y_pt - origin_y_pt),
                    prec,
                )?;
            }
            GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                writer.cubic_to(
                    &mut dst,
                    PointPt::new(c1x_pt - origin_x_pt, c1y_pt - origin_y_pt),
                    PointPt::new(c2x_pt - origin_x_pt, c2y_pt - origin_y_pt),
                    PointPt::new(x_pt - origin_x_pt, y_pt - origin_y_pt),
                    prec,
                )?;
            }
            GlyphOutlineCmd::Close => writer.close(&mut dst),
        }
    }
    writer.finish(&mut dst);
    Ok(dst)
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
