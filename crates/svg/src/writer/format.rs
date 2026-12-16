use std::fmt::Write;

use curvebook_chart::PointPt;

use super::SvgError;
#[cfg(test)]
use super::{DEFAULT_FONT_FAMILY, face_allows_svg_embedding};

pub(super) fn write_pt(dst: &mut String, pt: PointPt, prec: usize) -> Result<(), SvgError> {
    write_scalar(dst, pt.x, prec)?;
    dst.push(' ');
    write_scalar(dst, pt.y, prec)
}

pub(super) fn write_opacity(dst: &mut String, alpha: u8, prec: usize) -> Result<(), SvgError> {
    write_scalar(dst, f64::from(alpha) / 255.0, prec)
}

/// Format a finite `f64` with up to `prec` fractional digits, trimming redundant trailing zeros
/// and normalizing `-0` to `0`.
///
/// # Errors
/// Returns [`SvgError::InvalidScene`] when `value` is non-finite (`NaN` or `±Inf`).
pub fn fmt_compact_f64(value: f64, prec: usize) -> Result<String, SvgError> {
    let mut s = String::with_capacity(16);
    write_compact_f64(&mut s, value, prec)?;
    Ok(s)
}

pub(super) fn write_compact_f64(dst: &mut String, value: f64, prec: usize) -> Result<(), SvgError> {
    if !value.is_finite() {
        return Err(SvgError::InvalidScene { message: String::from("non-finite floating-point value in scene") });
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    let start = dst.len();
    let _ = write!(dst, "{clean:.prec$}");
    if prec > 0 && dst.get(start..).is_some_and(|s| s.contains('.')) {
        while dst.ends_with('0') {
            dst.pop();
        }
        if dst.ends_with('.') {
            dst.pop();
        }
    }
    if dst.get(start..) == Some("-0") {
        dst.remove(start);
    }
    Ok(())
}

pub(super) fn write_scalar(dst: &mut String, value: f64, prec: usize) -> Result<(), SvgError> {
    write_compact_f64(dst, value, prec)
}

pub(super) fn write_style_scalar(dst: &mut String, value: f64, prec: usize, style_prec: usize) -> Result<(), SvgError> {
    write_compact_f64(dst, value, prec.max(style_prec))
}

pub(super) fn format_pt(pt: PointPt, prec: usize) -> Result<(String, String), SvgError> {
    Ok((format_scalar(pt.x, prec)?, format_scalar(pt.y, prec)?))
}

pub(super) fn format_opacity(alpha: u8, prec: usize) -> Result<String, SvgError> {
    let mut s = String::with_capacity(12);
    write_opacity(&mut s, alpha, prec)?;
    Ok(s)
}

pub(super) fn format_scalar(value: f64, prec: usize) -> Result<String, SvgError> {
    let mut s = String::with_capacity(16);
    write_scalar(&mut s, value, prec)?;
    Ok(s)
}

/// Format stroke widths, dash lengths, and font sizes with at least `style_prec` decimals so low
/// coordinate `prec` (e.g. `0`) never rounds hairlines (0.25 pt) or fractional font sizes to zero,
/// while trimming superfluous trailing zeros beyond `prec`.
pub(super) fn format_style_scalar(value: f64, prec: usize, style_prec: usize) -> Result<String, SvgError> {
    let mut s = String::with_capacity(16);
    write_style_scalar(&mut s, value, prec, style_prec)?;
    Ok(s)
}

pub(super) fn is_formatted_zero(s: &str) -> bool {
    let rest = s.strip_prefix('-').unwrap_or(s);
    !rest.is_empty() && rest.bytes().all(|b| b == b'0' || b == b'.')
}

pub(super) const fn is_valid_xml_char(ch: char) -> bool {
    matches!(ch as u32, 0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10_FFFF)
}

pub(super) fn escape_xml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if !is_valid_xml_char(ch) {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
pub(super) fn build_editable_font_family(bundled_fonts: &[(&str, &[u8])], embed_faces: bool) -> String {
    if !embed_faces {
        return String::from(DEFAULT_FONT_FAMILY);
    }
    let mut stack = String::new();
    for &(name, bytes) in bundled_fonts {
        if !face_allows_svg_embedding(name, bytes) {
            continue;
        }
        let quoted = format!("\"{}\"", escape_css_string(name));
        stack.push_str(&escape_xml(&quoted));
        stack.push_str(", ");
    }
    stack.push_str(DEFAULT_FONT_FAMILY);
    stack
}

pub(super) fn escape_css_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if !is_valid_xml_char(ch) {
            continue;
        }
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '>' => out.push_str("\\3e "),
            '\n' => out.push_str("\\a "),
            '\r' => out.push_str("\\d "),
            '\u{000C}' => out.push_str("\\c "),
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn escape_cdata_text(raw: &str) -> String {
    raw.replace("]]>", "]]]]><![CDATA[>")
}
