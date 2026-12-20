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

#[derive(Debug, Default)]
pub(super) struct XlsxStyles {
    pub(super) xf_date_kinds: Vec<Option<XlsxDateFormatKind>>,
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
    if let Some(num_fmts) = root.first_child("numFmts") {
        for nf in num_fmts.children_named("numFmt") {
            if let (Some(id_str), Some(code)) = (nf.attr("numFmtId"), nf.attr("formatCode"))
                && let Ok(id) = id_str.trim().parse::<u32>()
            {
                custom_formats.insert(id, classify_custom_date_format(code));
            }
        }
    }
    let mut xf_date_kinds = Vec::new();
    if let Some(cell_xfs) = root.first_child("cellXfs") {
        for xf in cell_xfs.children_named("xf").take(MAX_STYLE_XFS) {
            let apply_nf = xf.attr("applyNumberFormat").is_none_or(|v| !matches!(v.trim(), "0" | "false" | "FALSE"));
            let kind = if let Some(id_str) = xf.attr("numFmtId")
                && let Ok(id) = id_str.trim().parse::<u32>()
                && (apply_nf || id != 0)
            {
                custom_formats.get(&id).copied().unwrap_or_else(|| classify_builtin_num_fmt(id))
            } else {
                None
            };
            xf_date_kinds.push(kind);
        }
    }
    Ok(XlsxStyles { xf_date_kinds })
}
