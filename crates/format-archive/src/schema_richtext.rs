//! Sheet title resolution, strict ISO-8601 date parsing, and archive color/position helpers for `.prism`.

use curvebook_format_core::richtext as rt;
use curvebook_palette::Rgba8;

/// Prefer rich-text `sheet.json` title markup over `sheetAttributesMap[uid].title` whenever
/// `attr_title` is absent/blank or equals the plain text of the `sheet.json` title.
#[must_use]
pub(crate) fn resolve_sheet_title(attr_title: Option<&str>, sheet_title_markup: Option<&str>, sheet_title_plain: Option<&str>) -> Option<String> {
    let attr = attr_title.filter(|s| !s.trim().is_empty());
    let markup = sheet_title_markup.filter(|s| !s.trim().is_empty());
    let plain = sheet_title_plain.filter(|s| !s.trim().is_empty());
    match (attr, markup) {
        (Some(a), Some(m)) if plain.is_some_and(|p| a == p) => Some(m.to_owned()),
        (Some(a), _) => Some(a.to_owned()),
        (None, Some(m)) => Some(m.to_owned()),
        (None, None) => None,
    }
}

/// Strict ISO-8601 `YYYY-MM-DD` (or leading `YYYY-MM-DD` from an ISO-8601 timestamp) validator
/// using static per-month day bounds (`Feb <= 29`) with zero `chrono` or calendar arithmetic.
#[must_use]
pub fn parse_strict_iso8601_date(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let date_part = if trimmed.len() == 10 {
        trimmed
    } else if trimmed.len() > 10 && matches!(trimmed.as_bytes().get(10), Some(b'T' | b't' | b' ')) {
        trimmed.get(..10)?
    } else {
        return None;
    };
    rt::parse_iso8601_calendar_date(date_part)
}

pub(crate) const FLOATING_NOTE_COLORS: [(&str, Rgba8); 4] = [
    ("yellow", Rgba8::rgb(255, 244, 179)),
    ("blue", Rgba8::rgb(198, 226, 255)),
    ("red", Rgba8::rgb(255, 205, 205)),
    ("gray", Rgba8::rgb(224, 224, 224)),
];

pub(crate) fn parse_note_position(val: Option<&serde_json::Value>) -> Option<(f64, f64)> {
    let val = val?;
    if let Some(raw) = val.as_str() {
        let (xs, ys) = raw.split_once(';')?;
        let x: f64 = xs.trim().parse().ok()?;
        let y: f64 = ys.trim().parse().ok()?;
        return (x.is_finite() && y.is_finite()).then_some((x, y));
    }
    if let Some(obj) = val.as_object() {
        let x = obj.get("x").and_then(serde_json::Value::as_f64)?;
        let y = obj.get("y").and_then(serde_json::Value::as_f64)?;
        return (x.is_finite() && y.is_finite()).then_some((x, y));
    }
    if let Some(arr) = val.as_array() {
        let x = arr.first().and_then(serde_json::Value::as_f64)?;
        let y = arr.get(1).and_then(serde_json::Value::as_f64)?;
        return (x.is_finite() && y.is_finite()).then_some((x, y));
    }
    None
}

/// Parse neutral hex, `rgb(...)`, `rgba(...)`, or W3C named color tags into [`Rgba8`].
#[must_use]
pub fn parse_archive_color(raw: &str) -> Option<Rgba8> {
    rt::parse_color_with_palette(raw, true, |key| match key {
        "red" => Some(Rgba8::rgb(220, 38, 38)),
        "orange" => Some(Rgba8::rgb(234, 88, 12)),
        "yellow" => Some(Rgba8::rgb(234, 179, 8)),
        "green" => Some(Rgba8::rgb(22, 163, 74)),
        "blue" => Some(Rgba8::rgb(37, 99, 235)),
        "purple" | "violet" => Some(Rgba8::rgb(147, 51, 234)),
        "pink" | "magenta" => Some(Rgba8::rgb(219, 39, 119)),
        "cyan" | "teal" => Some(Rgba8::rgb(8, 145, 178)),
        "gray" | "grey" => Some(Rgba8::rgb(107, 114, 128)),
        "black" => Some(Rgba8::rgb(0, 0, 0)),
        "white" => Some(Rgba8::rgb(255, 255, 255)),
        _ => None,
    })
}

/// Return `true` when `raw` parsed to `0.0` (or `-0.0`) despite containing a nonzero mantissa digit
/// (scientific underflow such as `"1e-999"` or `"-2.5e-400"`). Exact zeros (`"0"`, `"-0"`, `"0e5"`)
/// return `false`.
#[must_use]
pub(crate) fn is_nonzero_underflow_token(raw: &str, num: f64) -> bool {
    if num != 0.0 {
        return false;
    }
    let trimmed = raw.trim();
    let body = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    let mantissa = body.split(['e', 'E']).next().unwrap_or(body);
    mantissa.bytes().any(|b| b.is_ascii_digit() && b != b'0')
}
