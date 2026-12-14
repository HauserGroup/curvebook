use std::fmt::Write;

use curvebook_chart::{FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PointPt, RectPt, StrokePaint};

use super::format::{format_style_scalar, is_formatted_zero, write_opacity, write_pt, write_style_scalar};
use super::{ClipRegistry, MAX_SVG_PATH_COMMANDS, SvgError, SvgRenderCtx};

pub(super) fn write_path_element(
    ctx: &mut SvgRenderCtx<'_>,
    path: &Path2D,
    fill: Option<FillPaint>,
    stroke: Option<&StrokePaint>,
    clip: Option<RectPt>,
) -> Result<(), SvgError> {
    ctx.total_path_commands = ctx
        .total_path_commands
        .checked_add(path.commands.len())
        .ok_or_else(|| SvgError::ResourceLimit { message: format!("SVG path command count overflows maximum {MAX_SVG_PATH_COMMANDS}") })?;
    if ctx.total_path_commands > MAX_SVG_PATH_COMMANDS {
        return Err(SvgError::ResourceLimit {
            message: format!("SVG cumulative path command count {} exceeds maximum {MAX_SVG_PATH_COMMANDS}", ctx.total_path_commands),
        });
    }
    ctx.check_output_budget(path.commands.len().saturating_mul(2))?;
    if let Some(st) = stroke
        && (!st.width_pt.is_finite() || st.width_pt < 0.0)
    {
        return Err(SvgError::InvalidScene { message: String::from("stroke width must be finite and non-negative") });
    }
    let active_fill = fill.filter(|f| f.color.a > 0);
    let active_stroke = stroke.filter(|s| s.color.a > 0 && s.width_pt > 0.0);
    if active_fill.is_none() && active_stroke.is_none() {
        validate_path_finite(path)?;
        if let Some(rect) = clip {
            ClipRegistry::validate_rect(rect)?;
        }
        return Ok(());
    }
    let clip_idx = match clip {
        Some(rect) => Some(ctx.clips.register(rect, ctx.prec)?),
        None => None,
    };

    let remaining_budget = ctx.max_output_bytes.saturating_sub(ctx.body.len().saturating_add(ctx.defs_estimated_bytes));
    ctx.push_indent(0);
    ctx.body.push_str("<path d=\"");
    write_path_d_into(&mut ctx.body, path, ctx.prec, remaining_budget)?;
    ctx.body.push('"');
    ctx.check_output_budget(88)?;

    if let Some(f) = active_fill {
        let fill_hex = f.color.to_hex_rgb();
        let _ = write!(ctx.body, " fill=\"{fill_hex}\"");
        if f.color.a < u8::MAX {
            ctx.body.push_str(" fill-opacity=\"");
            write_opacity(&mut ctx.body, f.color.a, ctx.opacity_prec)?;
            ctx.body.push('"');
        }
        if f.fill_rule == FillRule::EvenOdd {
            ctx.body.push_str(" fill-rule=\"evenodd\"");
        }
    } else {
        ctx.body.push_str(" fill=\"none\"");
    }

    if let Some(st) = active_stroke {
        write_stroke_attrs(ctx, st)?;
    } else {
        ctx.body.push_str(" stroke=\"none\"");
    }

    if let Some(idx) = clip_idx {
        let id = ctx.clips.id(idx)?;
        let _ = write!(ctx.body, " clip-path=\"url(#{id})\"");
    }
    ctx.body.push_str("/>");
    ctx.push_newline();
    Ok(())
}

fn validate_path_finite(path: &Path2D) -> Result<(), SvgError> {
    let check_pt = |pt: PointPt| -> Result<(), SvgError> {
        if pt.x.is_finite() && pt.y.is_finite() {
            Ok(())
        } else {
            Err(SvgError::InvalidScene { message: String::from("non-finite floating-point value in scene") })
        }
    };
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => check_pt(pt)?,
            PathCmd::QuadTo { control, to } => {
                check_pt(control)?;
                check_pt(to)?;
            }
            PathCmd::CubicTo { c1, c2, to } => {
                check_pt(c1)?;
                check_pt(c2)?;
                check_pt(to)?;
            }
            PathCmd::Close => {}
        }
    }
    Ok(())
}

fn write_stroke_attrs(ctx: &mut SvgRenderCtx<'_>, st: &StrokePaint) -> Result<(), SvgError> {
    if !st.width_pt.is_finite() || st.width_pt < 0.0 {
        return Err(SvgError::InvalidScene { message: String::from("stroke width must be finite and non-negative") });
    }
    let stroke_hex = st.color.to_hex_rgb();
    let _ = write!(ctx.body, " stroke=\"{stroke_hex}\"");
    if st.color.a < u8::MAX {
        ctx.body.push_str(" stroke-opacity=\"");
        write_opacity(&mut ctx.body, st.color.a, ctx.opacity_prec)?;
        ctx.body.push('"');
    }
    ctx.body.push_str(" stroke-width=\"");
    write_style_scalar(&mut ctx.body, st.width_pt, ctx.prec, ctx.style_prec)?;
    ctx.body.push('"');

    let dash_mults = st.dash.dash_multipliers();
    if !dash_mults.is_empty() {
        let mut tokens = Vec::with_capacity(dash_mults.len());
        for &mult in dash_mults {
            tokens.push(format_style_scalar(mult * st.width_pt, ctx.prec, ctx.style_prec)?);
        }
        if !tokens.iter().all(|tok| is_formatted_zero(tok)) {
            ctx.body.push_str(" stroke-dasharray=\"");
            for (idx, len_str) in tokens.iter().enumerate() {
                if idx > 0 {
                    ctx.body.push(',');
                }
                ctx.body.push_str(len_str);
            }
            ctx.body.push('"');
        }
    }

    let cap = match st.cap {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Square => "square",
    };
    let join = match st.join {
        LineJoin::Miter => "miter",
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
    };
    let _ = write!(ctx.body, " stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\"");
    Ok(())
}

fn write_path_d_into(dst: &mut String, path: &Path2D, prec: usize, max_bytes: usize) -> Result<(), SvgError> {
    let start_len = dst.len();
    for (idx, cmd) in path.commands.iter().enumerate() {
        if idx > 0 {
            dst.push(' ');
        }
        match *cmd {
            PathCmd::MoveTo(pt) => {
                dst.push('M');
                write_pt(dst, pt, prec)?;
            }
            PathCmd::LineTo(pt) => {
                dst.push('L');
                write_pt(dst, pt, prec)?;
            }
            PathCmd::QuadTo { control, to } => {
                dst.push('Q');
                write_pt(dst, control, prec)?;
                dst.push(' ');
                write_pt(dst, to, prec)?;
            }
            PathCmd::CubicTo { c1, c2, to } => {
                dst.push('C');
                write_pt(dst, c1, prec)?;
                dst.push(' ');
                write_pt(dst, c2, prec)?;
                dst.push(' ');
                write_pt(dst, to, prec)?;
            }
            PathCmd::Close => dst.push('Z'),
        }
        if dst.len().saturating_sub(start_len) > max_bytes {
            return Err(SvgError::InvalidScene { message: format!("SVG path data exceeds remaining byte budget {max_bytes}") });
        }
    }
    Ok(())
}
