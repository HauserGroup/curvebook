use std::fmt::Write as FmtWrite;

use curvebook_chart::{Path2D, PathCmd, PointPt, RectPt};
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;

use super::{PdfColorSpace, PdfError, check_finite_rect, checked_pdf_scalar, norm_zero, rect_to_pdf_box};

pub(super) fn write_pdf_color(dst: &mut String, color: Rgba8, space: PdfColorSpace, is_stroke: bool) {
    match space {
        PdfColorSpace::Srgb => {
            let r = norm_zero(f64::from(color.r) / 255.0);
            let g = norm_zero(f64::from(color.g) / 255.0);
            let b = norm_zero(f64::from(color.b) / 255.0);
            let op = if is_stroke { "RG" } else { "rg" };
            let _ = write!(dst, "{} {} {} {op}", f3(r), f3(g), f3(b));
        }
        PdfColorSpace::Grayscale => {
            let r = f64::from(color.r) / 255.0;
            let g = f64::from(color.g) / 255.0;
            let b = f64::from(color.b) / 255.0;
            let luma = norm_zero((0.2126 * r + 0.7152 * g + 0.0722 * b).clamp_or_lo(0.0, 1.0));
            let op = if is_stroke { "G" } else { "g" };
            let _ = write!(dst, "{} {op}", f3(luma));
        }
        PdfColorSpace::Cmyk => {
            let cmyk = color.to_cmyk();
            let op = if is_stroke { "K" } else { "k" };
            let _ = write!(dst, "{} {} {} {} {op}", f3(norm_zero(cmyk.c)), f3(norm_zero(cmyk.m)), f3(norm_zero(cmyk.y)), f3(norm_zero(cmyk.k)));
        }
    }
}

struct StackFmtBuf {
    buf: [u8; 64],
    len: usize,
}

impl StackFmtBuf {
    const fn new() -> Self {
        Self { buf: [0; 64], len: 0 }
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(self.buf.get(..self.len).unwrap_or(&[])).unwrap_or("")
    }
}

impl FmtWrite for StackFmtBuf {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let bytes = s.as_bytes();
        let Some(end) = self.len.checked_add(bytes.len()) else {
            return Err(std::fmt::Error);
        };
        let Some(dst) = self.buf.get_mut(self.len..end) else {
            return Err(std::fmt::Error);
        };
        dst.copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}

pub(super) struct PdfNum {
    value: f64,
    prec: usize,
}

#[inline]
pub(super) const fn f2(value: f64) -> PdfNum {
    PdfNum { value, prec: 2 }
}

#[inline]
pub(super) const fn f3(value: f64) -> PdfNum {
    PdfNum { value, prec: 3 }
}

#[inline]
pub(super) const fn f6(value: f64) -> PdfNum {
    PdfNum { value, prec: 6 }
}

impl std::fmt::Display for PdfNum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let clean = if self.value == 0.0 { 0.0 } else { self.value };
        let mut stack = StackFmtBuf::new();
        if write!(stack, "{clean:.*}", self.prec).is_ok() {
            return f.write_str(trim_pdf_num(stack.as_str(), self.prec));
        }
        let mut heap = String::with_capacity(32);
        let _ = write!(heap, "{clean:.*}", self.prec);
        f.write_str(trim_pdf_num(&heap, self.prec))
    }
}

fn trim_pdf_num(raw: &str, prec: usize) -> &str {
    let mut s = raw;
    if prec > 0 && s.contains('.') {
        s = s.trim_end_matches('0');
        s = s.strip_suffix('.').unwrap_or(s);
    }
    if s == "-0" { "0" } else { s }
}

pub(super) fn write_fill_color(dst: &mut String, color: Rgba8, space: PdfColorSpace) {
    write_pdf_color(dst, color, space, false);
}

pub(super) fn write_stroke_color(dst: &mut String, color: Rgba8, space: PdfColorSpace) {
    write_pdf_color(dst, color, space, true);
}

pub(super) fn validate_clip_rect(rect: RectPt, page_h: f64, label: &str) -> Result<[f64; 4], PdfError> {
    check_finite_rect(rect, label)?;
    if rect.width < 0.0 || rect.height < 0.0 {
        return Err(PdfError::InvalidScene { message: format!("PDF {label} dimensions must be non-negative") });
    }
    rect_to_pdf_box(rect, page_h, label)
}

pub(super) fn validate_path_commands(path: &Path2D, page_h: f64) -> Result<(), PdfError> {
    let mut cur = PointPt::new(0.0, 0.0);
    let mut start = cur;
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(pt) => {
                check_finite_pt(pt, "MoveTo")?;
                let _ = checked_pdf_scalar(page_h - pt.y, "MoveTo.y")?;
                cur = pt;
                start = pt;
            }
            PathCmd::LineTo(pt) => {
                check_finite_pt(pt, "LineTo")?;
                let _ = checked_pdf_scalar(page_h - pt.y, "LineTo.y")?;
                cur = pt;
            }
            PathCmd::QuadTo { control, to } => {
                check_finite_pt(control, "QuadTo.control")?;
                check_finite_pt(to, "QuadTo.to")?;
                let _ = checked_pdf_scalar((1.0 / 3.0) * cur.x + (2.0 / 3.0) * control.x, "QuadTo.c1.x")?;
                let _ = checked_pdf_scalar(page_h - ((1.0 / 3.0) * cur.y + (2.0 / 3.0) * control.y), "QuadTo.c1.y")?;
                let _ = checked_pdf_scalar((1.0 / 3.0) * to.x + (2.0 / 3.0) * control.x, "QuadTo.c2.x")?;
                let _ = checked_pdf_scalar(page_h - ((1.0 / 3.0) * to.y + (2.0 / 3.0) * control.y), "QuadTo.c2.y")?;
                let _ = checked_pdf_scalar(page_h - to.y, "QuadTo.to.y")?;
                cur = to;
            }
            PathCmd::CubicTo { c1, c2, to } => {
                check_finite_pt(c1, "CubicTo.c1")?;
                check_finite_pt(c2, "CubicTo.c2")?;
                check_finite_pt(to, "CubicTo.to")?;
                let _ = checked_pdf_scalar(page_h - c1.y, "CubicTo.c1.y")?;
                let _ = checked_pdf_scalar(page_h - c2.y, "CubicTo.c2.y")?;
                let _ = checked_pdf_scalar(page_h - to.y, "CubicTo.to.y")?;
                cur = to;
            }
            PathCmd::Close => {
                cur = start;
            }
        }
    }
    Ok(())
}

pub(super) fn check_finite_pt(pt: PointPt, label: &str) -> Result<(), PdfError> {
    if !pt.x.is_finite() || !pt.y.is_finite() {
        return Err(PdfError::InvalidScene { message: format!("non-finite coordinate in {label}") });
    }
    Ok(())
}
