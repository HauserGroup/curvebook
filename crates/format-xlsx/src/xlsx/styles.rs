//! OOXML `styles.xml` date/time number-format classification.

use std::collections::HashMap;

use curvebook_format_core::error::FormatError;
use curvebook_format_core::xml::{XmlLimits, parse_xml_with_limits};
use curvebook_format_core::zip::ZipIndex;

use super::{MAX_STYLE_XFS, decode_xml_entry, read_zip_entry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum XlsxDateFormatKind {
    DateOrDateTime,
    TimeOnly,
    /// Locale-dependent built-in CJK format IDs (`34..=35`, `52..=53`, `55..=56`) that mean
    /// date in ja-JP/ko-KR and time-of-day in zh-CN/zh-TW; resolved from the numeric value magnitude.
    LocaleDateOrTime,
    /// OOXML `t="d"` ISO-8601 date/time cell preserved verbatim as text without numeric serial conversion.
    IsoText,
}

/// Maximum width recognized for custom Excel zero-padded integer formats (`00`..`000...`).
const MAX_ZERO_PAD_WIDTH: usize = 64;

/// Per-sign zero-pad widths parsed from an Excel custom number `formatCode` (`POSITIVE;NEGATIVE;ZERO[;TEXT]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ZeroPadSpec {
    /// Zero-pad width for strictly positive integers (`v > 0.0`).
    pub(super) pos: Option<usize>,
    /// Zero-pad width for strictly negative integers (`v < 0.0`), always formatted with a leading `-`.
    pub(super) neg: Option<usize>,
    /// Zero-pad width for exact zero (`v == 0.0` / `-0.0`).
    pub(super) zero: Option<usize>,
}

#[derive(Debug, Default)]
pub(super) struct XlsxStyles {
    pub(super) xf_date_kinds: Vec<Option<XlsxDateFormatKind>>,
    pub(super) xf_zero_pad_specs: Vec<Option<ZeroPadSpec>>,
}

/// Split an Excel `formatCode` on unquoted, unescaped `;` section separators.
fn split_format_sections(code: &str) -> Vec<&str> {
    let mut sections = Vec::new();
    let mut start = 0_usize;
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in code.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quotes {
            if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        match ch {
            '\\' | '_' | '*' => escaped = true,
            '"' => in_quotes = true,
            ';' => {
                sections.push(code.get(start..idx).unwrap_or(""));
                start = idx + 1;
            }
            _ => {}
        }
    }
    sections.push(code.get(start..).unwrap_or(""));
    sections
}

/// Return `true` if `code` contains an unquoted conditional bracket such as `[<100]` or `[>=0]`,
/// which overrides Excel's default `POSITIVE;NEGATIVE;ZERO` section assignment.
fn has_conditional_bracket(code: &str) -> bool {
    let mut in_quotes = false;
    let mut escaped = false;
    let mut chars = code.chars().peekable();
    while let Some(ch) = chars.next() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quotes {
            if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        match ch {
            '\\' | '_' | '*' => escaped = true,
            '"' => in_quotes = true,
            '[' => {
                let mut inner = String::new();
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                    inner.push(c);
                }
                let trimmed = inner.trim_start();
                if trimmed.starts_with(['<', '>', '=']) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn parse_pure_zero_pad_width(section: &str) -> Option<usize> {
    let trimmed = section.trim();
    if trimmed.len() >= 2 && trimmed.len() <= MAX_ZERO_PAD_WIDTH && trimmed.bytes().all(|b| b == b'0') { Some(trimmed.len()) } else { None }
}

fn parse_neg_zero_pad_width(section: &str) -> Option<usize> {
    let trimmed = section.trim();
    let rest = trimmed.strip_prefix('-')?;
    parse_pure_zero_pad_width(rest)
}

/// Classify an Excel custom `formatCode` into per-sign zero-padded integer widths following
/// ECMA-376 §18.8.31 section rules (`POSITIVE`, `POSITIVE;NEGATIVE`, `POSITIVE;NEGATIVE;ZERO[;TEXT]`).
///
/// Non-zero-padded sections (decimals like `0.00`, single `0`, omitted `-`, parenthesized `(0000)`,
/// literal `"N/A"`, empty `;;`, color/condition brackets like `[Red]0000`) return `None` for that
/// sign rather than fabricating leading zeros or signs.
pub(super) fn classify_zero_pad_format(code: &str) -> Option<ZeroPadSpec> {
    if has_conditional_bracket(code) {
        return None;
    }
    let sections = split_format_sections(code);
    let spec = match sections.as_slice() {
        [s0] => {
            let w = parse_pure_zero_pad_width(s0);
            ZeroPadSpec { pos: w, neg: w, zero: w }
        }
        [s0, s1] => {
            let pos = parse_pure_zero_pad_width(s0);
            let neg = parse_neg_zero_pad_width(s1);
            // ECMA-376: 2-section format uses section 1 for both positive and zero.
            ZeroPadSpec { pos, neg, zero: pos }
        }
        [s0, s1, s2] | [s0, s1, s2, _] => {
            let pos = parse_pure_zero_pad_width(s0);
            let neg = parse_neg_zero_pad_width(s1);
            let zero = parse_pure_zero_pad_width(s2);
            ZeroPadSpec { pos, neg, zero }
        }
        _ => return None,
    };
    (spec.pos.is_some() || spec.neg.is_some() || spec.zero.is_some()).then_some(spec)
}

/// Format an exact finite integer under a [`ZeroPadSpec`] (e.g. `00000` + `123` -> `"00123"`)
/// only when the matching sign section is zero-padded and padding introduces at least one leading zero.
pub(super) fn format_zero_padded_integer(v: f64, spec: ZeroPadSpec) -> Option<String> {
    if !v.is_finite() || v.fract() != 0.0 || v.abs() > 9_007_199_254_740_991.0 {
        return None;
    }
    let (neg, pad_width) = if v == 0.0 {
        (false, spec.zero?)
    } else if v < 0.0 {
        (true, spec.neg?)
    } else {
        (false, spec.pos?)
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mag = v.abs() as u64;
    let digits = mag.to_string();
    if digits.len() >= pad_width {
        return None;
    }
    let zeros = pad_width - digits.len();
    let mut out = String::with_capacity(usize::from(neg) + pad_width);
    if neg {
        out.push('-');
    }
    for _ in 0..zeros {
        out.push('0');
    }
    out.push_str(&digits);
    Some(out)
}

pub(super) fn classify_builtin_num_fmt(id: u32) -> Option<XlsxDateFormatKind> {
    match id {
        // Common + locale-specific (CJK & Thai) built-in date/datetime IDs per ECMA-376 / OpenXML NumberingFormat.
        14..=17 | 22 | 27..=31 | 36 | 50..=51 | 54 | 57..=58 | 71..=75 | 79..=81 => Some(XlsxDateFormatKind::DateOrDateTime),
        // Common + locale-specific (CJK & Thai) built-in time-only IDs.
        18..=21 | 32..=33 | 45..=47 | 76..=78 => Some(XlsxDateFormatKind::TimeOnly),
        // Locale-ambiguous CJK built-in IDs: date in ja-JP/ko-KR, time-of-day in zh-CN/zh-TW.
        34..=35 | 52..=53 | 55..=56 => Some(XlsxDateFormatKind::LocaleDateOrTime),
        _ => None,
    }
}

pub(super) fn classify_custom_date_format(code: &str) -> Option<XlsxDateFormatKind> {
    let mut has_date = false;
    let mut has_time = false;
    let mut has_m_date_or_time = false;
    let mut word = String::new();
    let mut chars = code.chars().peekable();
    let mut in_quotes = false;

    let flush_word = |w: &mut String, has_date: &mut bool, has_time: &mut bool, has_m: &mut bool, prev_sep: bool| {
        if w.is_empty() {
            return;
        }
        let lower = w.to_ascii_lowercase();
        let all_dt = lower.chars().all(|c| matches!(c, 'y' | 'm' | 'd' | 'h' | 's' | 'a' | 'p'));
        if all_dt && !matches!(lower.as_str(), "a" | "p" | "am" | "pm") {
            if lower.contains('y') || lower.contains('d') {
                *has_date = true;
            }
            if lower.contains('h') || lower.contains('s') {
                *has_time = true;
            }
            if lower.contains('m') && (lower.len() >= 2 || prev_sep) {
                *has_m = true;
            }
        }
        w.clear();
    };

    let mut prev_sep = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        match ch {
            '"' => {
                flush_word(&mut word, &mut has_date, &mut has_time, &mut has_m_date_or_time, prev_sep);
                in_quotes = true;
            }
            '\\' | '_' | '*' => {
                flush_word(&mut word, &mut has_date, &mut has_time, &mut has_m_date_or_time, prev_sep);
                let _ = chars.next();
            }
            '[' => {
                flush_word(&mut word, &mut has_date, &mut has_time, &mut has_m_date_or_time, prev_sep);
                let mut inner = String::new();
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                    inner.push(c);
                }
                let lower = inner.trim().to_ascii_lowercase();
                if matches!(lower.as_str(), "h" | "hh" | "m" | "mm" | "s" | "ss") {
                    has_time = true;
                }
            }
            c if c.is_ascii_alphabetic() => word.push(c),
            c => {
                let is_sep = matches!(c, ':' | '/' | '-');
                flush_word(&mut word, &mut has_date, &mut has_time, &mut has_m_date_or_time, prev_sep || is_sep);
                prev_sep = is_sep;
            }
        }
    }
    flush_word(&mut word, &mut has_date, &mut has_time, &mut has_m_date_or_time, prev_sep);

    if has_date {
        Some(XlsxDateFormatKind::DateOrDateTime)
    } else if has_time {
        Some(XlsxDateFormatKind::TimeOnly)
    } else if has_m_date_or_time {
        Some(XlsxDateFormatKind::DateOrDateTime)
    } else {
        None
    }
}

pub(super) fn load_xlsx_styles(index: &mut ZipIndex<'_>, styles_path: Option<&str>) -> Result<XlsxStyles, FormatError> {
    let Some(path) = styles_path else {
        return Ok(XlsxStyles::default());
    };
    let Some(bytes) = read_zip_entry(index, path)? else {
        return Ok(XlsxStyles::default());
    };
    let xml = decode_xml_entry(&bytes, path)?;
    let root = parse_xml_with_limits(&xml, XmlLimits::default())?;
    let mut custom_formats: HashMap<u32, Option<XlsxDateFormatKind>> = HashMap::new();
    let mut custom_zero_pad: HashMap<u32, Option<ZeroPadSpec>> = HashMap::new();
    if let Some(num_fmts) = root.first_child("numFmts") {
        for nf in num_fmts.children_named("numFmt") {
            if let (Some(id_str), Some(code)) = (nf.attr("numFmtId"), nf.attr("formatCode"))
                && let Ok(id) = id_str.trim().parse::<u32>()
            {
                let date_kind = classify_custom_date_format(code);
                custom_formats.insert(id, date_kind);
                custom_zero_pad.insert(id, if date_kind.is_none() { classify_zero_pad_format(code) } else { None });
            }
        }
    }
    let mut xf_date_kinds = Vec::new();
    let mut xf_zero_pad_specs = Vec::new();
    if let Some(cell_xfs) = root.first_child("cellXfs") {
        for xf in cell_xfs.children_named("xf").take(MAX_STYLE_XFS) {
            let apply_nf = xf.attr("applyNumberFormat").is_none_or(|v| !matches!(v.trim(), "0" | "false" | "FALSE"));
            let (kind, zero_pad) = if let Some(id_str) = xf.attr("numFmtId")
                && let Ok(id) = id_str.trim().parse::<u32>()
                && (apply_nf || id != 0)
            {
                let dk = custom_formats.get(&id).copied().unwrap_or_else(|| classify_builtin_num_fmt(id));
                let zp = if dk.is_none() { custom_zero_pad.get(&id).copied().flatten() } else { None };
                (dk, zp)
            } else {
                (None, None)
            };
            xf_date_kinds.push(kind);
            xf_zero_pad_specs.push(zero_pad);
        }
    }
    Ok(XlsxStyles { xf_date_kinds, xf_zero_pad_specs })
}
