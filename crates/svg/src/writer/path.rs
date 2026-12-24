use std::fmt::Write;

use curvebook_chart::{FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PointPt, RectPt, StrokePaint};

use super::format::{format_style_scalar, is_formatted_zero, write_opacity, write_scalar, write_style_scalar};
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
    write_path_d_into(&mut ctx.body, &mut ctx.path_writer, path, ctx.prec, remaining_budget)?;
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

#[derive(Default)]
pub(super) struct CompactPathWriter {
    has_cur: bool,
    wrote_any: bool,
    subpath_has_emitted_seg: bool,
    pending_zero_seg: bool,
    cur_x_str: String,
    cur_y_str: String,
    cur_x_raw: f64,
    cur_y_raw: f64,
    cur_x_q: Option<f64>,
    cur_y_q: Option<f64>,
    has_subpath_start: bool,
    start_x_str: String,
    start_y_str: String,
    start_x_raw: f64,
    start_y_raw: f64,
    tx_buf: String,
    ty_buf: String,
    rel_buf: String,
}

impl CompactPathWriter {
    pub(super) fn new() -> Self {
        Self {
            has_cur: false,
            wrote_any: false,
            subpath_has_emitted_seg: false,
            pending_zero_seg: false,
            cur_x_str: String::with_capacity(16),
            cur_y_str: String::with_capacity(16),
            cur_x_raw: 0.0,
            cur_y_raw: 0.0,
            cur_x_q: None,
            cur_y_q: None,
            has_subpath_start: false,
            start_x_str: String::with_capacity(16),
            start_y_str: String::with_capacity(16),
            start_x_raw: 0.0,
            start_y_raw: 0.0,
            tx_buf: String::with_capacity(16),
            ty_buf: String::with_capacity(16),
            rel_buf: String::with_capacity(16),
        }
    }

    pub(super) fn reset(&mut self) {
        self.has_cur = false;
        self.wrote_any = false;
        self.subpath_has_emitted_seg = false;
        self.pending_zero_seg = false;
        self.cur_x_str.clear();
        self.cur_y_str.clear();
        self.cur_x_raw = 0.0;
        self.cur_y_raw = 0.0;
        self.cur_x_q = None;
        self.cur_y_q = None;
        self.has_subpath_start = false;
        self.start_x_str.clear();
        self.start_y_str.clear();
        self.start_x_raw = 0.0;
        self.start_y_raw = 0.0;
        self.tx_buf.clear();
        self.ty_buf.clear();
        self.rel_buf.clear();
    }

    fn flush_pending_zero_dot(&mut self, dst: &mut String) {
        if self.pending_zero_seg && !self.subpath_has_emitted_seg {
            self.push_sep(dst);
            dst.push_str("h0");
            self.subpath_has_emitted_seg = true;
        }
        self.pending_zero_seg = false;
    }

    pub(super) fn finish(&mut self, dst: &mut String) {
        self.flush_pending_zero_dot(dst);
    }

    fn push_sep(&mut self, dst: &mut String) {
        if self.wrote_any {
            dst.push(' ');
        }
        self.wrote_any = true;
    }

    fn format_xy(&mut self, x: f64, y: f64, prec: usize) -> Result<(), SvgError> {
        self.tx_buf.clear();
        write_scalar(&mut self.tx_buf, x, prec)?;
        self.ty_buf.clear();
        write_scalar(&mut self.ty_buf, y, prec)?;
        Ok(())
    }

    fn set_cur_from_bufs(&mut self, x_raw: f64, y_raw: f64) {
        self.cur_x_str.clear();
        self.cur_x_str.push_str(&self.tx_buf);
        self.cur_y_str.clear();
        self.cur_y_str.push_str(&self.ty_buf);
        self.cur_x_raw = x_raw;
        self.cur_y_raw = y_raw;
        self.cur_x_q = None;
        self.cur_y_q = None;
        self.has_cur = true;
    }

    pub(super) fn move_to(&mut self, dst: &mut String, pt: PointPt, prec: usize) -> Result<(), SvgError> {
        self.flush_pending_zero_dot(dst);
        self.format_xy(pt.x, pt.y, prec)?;
        self.push_sep(dst);
        dst.push('M');
        dst.push_str(&self.tx_buf);
        dst.push(' ');
        dst.push_str(&self.ty_buf);
        self.set_cur_from_bufs(pt.x, pt.y);
        self.start_x_str.clear();
        self.start_x_str.push_str(&self.cur_x_str);
        self.start_y_str.clear();
        self.start_y_str.push_str(&self.cur_y_str);
        self.start_x_raw = pt.x;
        self.start_y_raw = pt.y;
        self.has_subpath_start = true;
        self.subpath_has_emitted_seg = false;
        self.pending_zero_seg = false;
        Ok(())
    }

    pub(super) fn line_to(&mut self, dst: &mut String, pt: PointPt, prec: usize) -> Result<(), SvgError> {
        self.format_xy(pt.x, pt.y, prec)?;
        if self.has_cur {
            let same_x = self.tx_buf == self.cur_x_str;
            let same_y = self.ty_buf == self.cur_y_str;
            if same_x && same_y {
                if !self.subpath_has_emitted_seg {
                    self.pending_zero_seg = true;
                }
                return Ok(());
            }
            if same_y {
                let cur_x_q = self.cur_x_q.unwrap_or_else(|| self.cur_x_str.parse::<f64>().unwrap_or(self.cur_x_raw));
                let x_q = self.tx_buf.parse::<f64>().unwrap_or(pt.x);
                self.push_sep(dst);
                if self.try_relative_axis(cur_x_q, x_q, self.tx_buf.len(), prec)? {
                    dst.push('h');
                    dst.push_str(&self.rel_buf);
                } else {
                    dst.push('H');
                    dst.push_str(&self.tx_buf);
                }
                self.cur_x_str.clear();
                self.cur_x_str.push_str(&self.tx_buf);
                self.cur_x_raw = pt.x;
                self.cur_x_q = Some(x_q);
                self.subpath_has_emitted_seg = true;
                self.pending_zero_seg = false;
                return Ok(());
            }
            if same_x {
                let cur_y_q = self.cur_y_q.unwrap_or_else(|| self.cur_y_str.parse::<f64>().unwrap_or(self.cur_y_raw));
                let y_q = self.ty_buf.parse::<f64>().unwrap_or(pt.y);
                self.push_sep(dst);
                if self.try_relative_axis(cur_y_q, y_q, self.ty_buf.len(), prec)? {
                    dst.push('v');
                    dst.push_str(&self.rel_buf);
                } else {
                    dst.push('V');
                    dst.push_str(&self.ty_buf);
                }
                self.cur_y_str.clear();
                self.cur_y_str.push_str(&self.ty_buf);
                self.cur_y_raw = pt.y;
                self.cur_y_q = Some(y_q);
                self.subpath_has_emitted_seg = true;
                self.pending_zero_seg = false;
                return Ok(());
            }
        }
        self.push_sep(dst);
        dst.push('L');
        dst.push_str(&self.tx_buf);
        dst.push(' ');
        dst.push_str(&self.ty_buf);
        self.set_cur_from_bufs(pt.x, pt.y);
        self.subpath_has_emitted_seg = true;
        self.pending_zero_seg = false;
        Ok(())
    }

    fn try_relative_axis(&mut self, cur_q: f64, target_q: f64, abs_len: usize, prec: usize) -> Result<bool, SvgError> {
        if cur_q.abs() >= 1e9 || target_q.abs() >= 1e9 {
            return Ok(false);
        }
        let delta = target_q - cur_q;
        if !delta.is_finite() {
            return Ok(false);
        }
        self.rel_buf.clear();
        write_scalar(&mut self.rel_buf, delta, prec)?;
        Ok(self.rel_buf.len() < abs_len)
    }

    pub(super) fn quad_to(&mut self, dst: &mut String, control: PointPt, to: PointPt, prec: usize) -> Result<(), SvgError> {
        self.format_xy(control.x, control.y, prec)?;
        self.push_sep(dst);
        dst.push('Q');
        dst.push_str(&self.tx_buf);
        dst.push(' ');
        dst.push_str(&self.ty_buf);
        self.format_xy(to.x, to.y, prec)?;
        dst.push(' ');
        dst.push_str(&self.tx_buf);
        dst.push(' ');
        dst.push_str(&self.ty_buf);
        self.set_cur_from_bufs(to.x, to.y);
        self.subpath_has_emitted_seg = true;
        self.pending_zero_seg = false;
        Ok(())
    }

    pub(super) fn cubic_to(&mut self, dst: &mut String, c1: PointPt, c2: PointPt, to: PointPt, prec: usize) -> Result<(), SvgError> {
        self.format_xy(c1.x, c1.y, prec)?;
        self.push_sep(dst);
        dst.push('C');
        dst.push_str(&self.tx_buf);
        dst.push(' ');
        dst.push_str(&self.ty_buf);
        self.format_xy(c2.x, c2.y, prec)?;
        dst.push(' ');
        dst.push_str(&self.tx_buf);
        dst.push(' ');
        dst.push_str(&self.ty_buf);
        self.format_xy(to.x, to.y, prec)?;
        dst.push(' ');
        dst.push_str(&self.tx_buf);
        dst.push(' ');
        dst.push_str(&self.ty_buf);
        self.set_cur_from_bufs(to.x, to.y);
        self.subpath_has_emitted_seg = true;
        self.pending_zero_seg = false;
        Ok(())
    }

    pub(super) fn close(&mut self, dst: &mut String) {
        self.push_sep(dst);
        dst.push('Z');
        self.subpath_has_emitted_seg = true;
        self.pending_zero_seg = false;
        if self.has_subpath_start {
            self.cur_x_str.clear();
            self.cur_x_str.push_str(&self.start_x_str);
            self.cur_y_str.clear();
            self.cur_y_str.push_str(&self.start_y_str);
            self.cur_x_raw = self.start_x_raw;
            self.cur_y_raw = self.start_y_raw;
            self.cur_x_q = None;
            self.cur_y_q = None;
            self.has_cur = true;
        }
    }
}

fn write_path_d_into(dst: &mut String, writer: &mut CompactPathWriter, path: &Path2D, prec: usize, max_bytes: usize) -> Result<(), SvgError> {
    let start_len = dst.len();
    writer.reset();
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(pt) => writer.move_to(dst, pt, prec)?,
            PathCmd::LineTo(pt) => writer.line_to(dst, pt, prec)?,
            PathCmd::QuadTo { control, to } => writer.quad_to(dst, control, to, prec)?,
            PathCmd::CubicTo { c1, c2, to } => writer.cubic_to(dst, c1, c2, to, prec)?,
            PathCmd::Close => writer.close(dst),
        }
        if dst.len().saturating_sub(start_len) > max_bytes {
            return Err(SvgError::ResourceLimit { message: format!("SVG path data exceeds remaining byte budget {max_bytes}") });
        }
    }
    writer.finish(dst);
    Ok(())
}
