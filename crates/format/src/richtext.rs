//! Shared CurveBook inline rich-text parsing, escaping, ISO-8601 calendar date validation, and
//! color parsing/matching helpers used across `.pzfx` and `.prism` adapters.

use curvebook_palette::Rgba8;

/// Parsed CurveBook inline markup tag recognized by `curvebook-text` (`CB-587`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CurveBookInlineTag {
    BoldOpen,
    BoldClose,
    ItalicOpen,
    ItalicClose,
    UnderlineOpen,
    UnderlineClose,
    SupOpen,
    SupClose,
    SubOpen,
    SubClose,
    ColorOpen(Rgba8),
    ColorClose,
    FontOpen,
    FontClose,
    ScaleOpen,
    ScaleClose,
    AlignOpen,
    AlignClose,
    SizeOpen,
    SizeClose,
}

/// Parse a CurveBook inline markup tag at the start of `rest`, returning `(tag, consumed_bytes)`.
///
/// Bounds the `>` scan to 65 bytes so runs of unclosed `<` stay `O(1)` (`CB-536`).
pub(crate) fn parse_curvebook_inline_tag(rest: &str) -> Option<(CurveBookInlineTag, usize)> {
    let after = rest.strip_prefix('<')?;
    let close_pos = after.as_bytes().iter().take(65).position(|&b| b == b'>')?;
    let inner = after.get(..close_pos)?;
    if inner.is_empty() {
        return None;
    }
    let consumed = close_pos + 2;
    let tag = if inner.eq_ignore_ascii_case("b") {
        CurveBookInlineTag::BoldOpen
    } else if inner.eq_ignore_ascii_case("/b") {
        CurveBookInlineTag::BoldClose
    } else if inner.eq_ignore_ascii_case("i") {
        CurveBookInlineTag::ItalicOpen
    } else if inner.eq_ignore_ascii_case("/i") {
        CurveBookInlineTag::ItalicClose
    } else if inner.eq_ignore_ascii_case("u") {
        CurveBookInlineTag::UnderlineOpen
    } else if inner.eq_ignore_ascii_case("/u") {
        CurveBookInlineTag::UnderlineClose
    } else if inner.eq_ignore_ascii_case("sup") {
        CurveBookInlineTag::SupOpen
    } else if inner.eq_ignore_ascii_case("/sup") {
        CurveBookInlineTag::SupClose
    } else if inner.eq_ignore_ascii_case("sub") {
        CurveBookInlineTag::SubOpen
    } else if inner.eq_ignore_ascii_case("/sub") {
        CurveBookInlineTag::SubClose
    } else if inner.eq_ignore_ascii_case("/color") {
        CurveBookInlineTag::ColorClose
    } else if inner.eq_ignore_ascii_case("/font") {
        CurveBookInlineTag::FontClose
    } else if inner.eq_ignore_ascii_case("/scale") {
        CurveBookInlineTag::ScaleClose
    } else if inner.eq_ignore_ascii_case("/align") {
        CurveBookInlineTag::AlignClose
    } else if inner.eq_ignore_ascii_case("/size") {
        CurveBookInlineTag::SizeClose
    } else {
        let (attr, raw_val) = inner.split_once('=')?;
        let val = raw_val.trim().strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or_else(|| raw_val.trim());
        if attr.eq_ignore_ascii_case("color") {
            let hex = val.strip_prefix('#').unwrap_or(val);
            CurveBookInlineTag::ColorOpen(parse_hex_color(hex)?)
        } else if attr.eq_ignore_ascii_case("font") {
            if val.is_empty() || val.len() > 48 || !val.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_')) {
                return None;
            }
            CurveBookInlineTag::FontOpen
        } else if attr.eq_ignore_ascii_case("scale") {
            let n = val.parse::<f64>().ok()?;
            if !n.is_finite() || n <= 0.0 {
                return None;
            }
            CurveBookInlineTag::ScaleOpen
        } else if attr.eq_ignore_ascii_case("size") {
            let n = val.parse::<f64>().ok()?;
            if !n.is_finite() || n <= 0.0 {
                return None;
            }
            CurveBookInlineTag::SizeOpen
        } else if attr.eq_ignore_ascii_case("align") {
            if val.eq_ignore_ascii_case("left") || val.eq_ignore_ascii_case("center") || val.eq_ignore_ascii_case("right") {
                CurveBookInlineTag::AlignOpen
            } else {
                return None;
            }
        } else {
            return None;
        }
    };
    Some((tag, consumed))
}

/// Return `true` when `rest` begins with an inline CurveBook formatting tag accepted by
/// `curvebook-text`'s markup parser (`<b>`, `<i>`, `<u>`, `<sup>`, `<sub>`, `<color=...>`,
/// `<font=...>`, `<scale=...>`, `<align=...>`, `<size=...>` and their closing tags, ASCII
/// case-insensitive, `CB-234`, `CB-536`).
pub(crate) fn starts_with_curvebook_markup_tag(rest: &str) -> bool {
    parse_curvebook_inline_tag(rest).is_some()
}

/// Return `true` if `text` contains any unescaped CurveBook inline markup tag (`CB-519`).
pub(crate) fn contains_curvebook_markup_tag(text: &str) -> bool {
    if !text.contains('<') {
        return false;
    }
    let mut pos = 0_usize;
    while pos < text.len() {
        let Some(rest) = text.get(pos..) else {
            break;
        };
        if starts_with_curvebook_markup_tag(rest) {
            return true;
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        pos += ch.len_utf8();
    }
    false
}

/// Escape literal CurveBook inline markup tags (and leading `\` before `\` or a tag) in
/// unformatted plain text so `curvebook-text` never promotes literal tags into formatting (`CB-519`).
pub(crate) fn escape_literal_curvebook_tags(plain: &str) -> String {
    let mut out = String::with_capacity(plain.len());
    let mut pos = 0_usize;
    while pos < plain.len() {
        let Some(rest) = plain.get(pos..) else {
            break;
        };
        if let Some(after_slash) = rest.strip_prefix('\\')
            && (after_slash.starts_with('\\') || starts_with_curvebook_markup_tag(after_slash))
        {
            out.push_str(r"\\");
            pos += 1;
            continue;
        }
        if let Some((_, tag_len)) = parse_curvebook_inline_tag(rest)
            && let Some(tag_text) = rest.get(..tag_len)
        {
            out.push('\\');
            out.push_str(tag_text);
            pos += tag_len;
            continue;
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        out.push(ch);
        pos += ch.len_utf8();
    }
    out
}

/// Append `text` to `out`, backslash-escaping any character that would otherwise trigger CurveBook
/// inline rich-text markup (`\`, `<b>`/`<i>`/`<u>`/`<sup>`/`<sub>`/extended tags, character
/// entities, `^`/`_` scripts, `*` emphasis when `escape_stars`, and `$` math delimiters when
/// `escape_dollars`).
pub(crate) fn push_escaped_markup_text(out: &mut String, text: &str, escape_stars: bool, escape_dollars: bool, has_following: bool) {
    let bytes = text.as_bytes();
    let mut pos = 0_usize;
    while pos < bytes.len() {
        let Some(rest) = text.get(pos..) else {
            break;
        };
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch == '*' {
            let run_len = bytes.get(pos..).map_or(1, |slice| slice.iter().take_while(|&&b| b == b'*').count()).max(1);
            let after_run = text.get(pos + run_len..).unwrap_or_default();
            let escape_run = escape_stars
                && match after_run.chars().next() {
                    Some(next) => !next.is_whitespace(),
                    None => has_following,
                };
            if escape_run {
                out.reserve(run_len.saturating_mul(2));
                for _ in 0..run_len {
                    out.push_str("\\*");
                }
            } else {
                out.push_str(text.get(pos..pos + run_len).unwrap_or_default());
            }
            pos += run_len;
            continue;
        }
        let next_pos = pos + ch.len_utf8();
        let after = text.get(next_pos..).unwrap_or_default();
        let needs_escape = match ch {
            '\\' => true,
            '<' => starts_with_curvebook_markup_tag(rest),
            '&' => starts_with_curvebook_markup_entity(rest),
            '^' | '_' => is_script_trigger_after(after, has_following),
            '$' => escape_dollars,
            _ => false,
        };
        if needs_escape {
            out.push('\\');
        }
        out.push(ch);
        pos = next_pos;
    }
}

/// Escape `text` for safe embedding inside CurveBook inline markup.
pub(crate) fn escape_inline_markup_text(text: &str, escape_stars: bool, escape_dollars: bool, has_following: bool) -> String {
    let mut out = String::with_capacity(text.len());
    push_escaped_markup_text(&mut out, text, escape_stars, escape_dollars, has_following);
    out
}

/// Return `true` when `rest` begins with a named or numeric HTML/XML character reference
/// (`&name;`, `&#123;`, `&#x1F;`, up to 16 inner ASCII bytes).
pub(crate) fn starts_with_curvebook_markup_entity(rest: &str) -> bool {
    let Some(after) = rest.strip_prefix('&') else {
        return false;
    };
    let Some(semi_idx) = after.as_bytes().iter().take(17).position(|&b| b == b';') else {
        return false;
    };
    if semi_idx == 0 || semi_idx > 16 {
        return false;
    }
    let Some(name) = after.get(..semi_idx) else {
        return false;
    };
    if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
        !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
    } else if let Some(dec) = name.strip_prefix('#') {
        !dec.is_empty() && dec.bytes().all(|b| b.is_ascii_digit())
    } else {
        name.bytes().all(|b| b.is_ascii_alphabetic())
    }
}

fn is_script_trigger_after(after: &str, has_following: bool) -> bool {
    let Some(first) = after.chars().next() else {
        return has_following;
    };
    if first == '{' || first == '\\' || first.is_alphanumeric() {
        return true;
    }
    if first == '-' || first == '\u{2212}' {
        return after.get(first.len_utf8()..).and_then(|s| s.chars().next()).is_some_and(char::is_alphanumeric);
    }
    false
}

/// Validate an exact 10-byte ISO-8601 extended calendar date (`YYYY-MM-DD`) using static per-month
/// day bounds (`Feb <= 29`, zero calendar/leap-year math).
pub(crate) fn parse_iso8601_calendar_date(date_part: &str) -> Option<String> {
    let bytes = date_part.as_bytes();
    if bytes.len() != 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    if !bytes.iter().enumerate().all(|(i, b)| matches!(i, 4 | 7) || b.is_ascii_digit()) {
        return None;
    }
    let year: u16 = date_part.get(0..4)?.parse().ok()?;
    let month: u8 = date_part.get(5..7)?.parse().ok()?;
    let day: u8 = date_part.get(8..10)?.parse().ok()?;
    if year == 0 || !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 29,
        _ => return None,
    };
    (day <= max_day).then(|| date_part.to_owned())
}

/// Parse a 3-, 6-, or 8-digit hexadecimal sRGB(A) color payload (without leading `#` or `0x`).
pub(crate) fn parse_hex_color(hex: &str) -> Option<Rgba8> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(hex.get(0..1)?, 16).ok()? * 17;
            let g = u8::from_str_radix(hex.get(1..2)?, 16).ok()? * 17;
            let b = u8::from_str_radix(hex.get(2..3)?, 16).ok()? * 17;
            Some(Rgba8::rgb(r, g, b))
        }
        6 | 8 => Rgba8::from_hex(hex),
        _ => None,
    }
}

/// Shared `#hex`, `0xhex`, `rgb(r,g,b)`, `rgba(r,g,b,a)` (supporting both fractional `0.0..=1.0`
/// and `0..=255` alpha), and palette-backed named color parser (`CB-590`).
pub(crate) fn parse_color_with_palette(raw: &str, allow_fractional_alpha: bool, named_lookup: impl Fn(&str) -> Option<Rgba8>) -> Option<Rgba8> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("transparent")
        || trimmed.eq_ignore_ascii_case("auto")
        || trimmed.eq_ignore_ascii_case("clear")
    {
        return None;
    }
    if let Some(hex) = trimmed.strip_prefix('#').or_else(|| trimmed.strip_prefix("0x")).or_else(|| trimmed.strip_prefix("0X")) {
        return parse_hex_color(hex);
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(inner) = lower.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let mut parts = inner.split(',').map(|p| p.trim().parse::<u8>().ok());
        let (r, g, b) = (parts.next()??, parts.next()??, parts.next()??);
        if parts.next().is_some() {
            return None;
        }
        return Some(Rgba8::rgb(r, g, b));
    }
    if let Some(inner) = lower.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')) {
        let mut parts = inner.split(',').map(str::trim);
        let r = parts.next()?.parse::<u8>().ok()?;
        let g = parts.next()?.parse::<u8>().ok()?;
        let b = parts.next()?.parse::<u8>().ok()?;
        let a_str = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        let a = if allow_fractional_alpha
            && let Ok(a_f) = a_str.parse::<f64>()
            && a_f.is_finite()
            && (0.0..=1.0).contains(&a_f)
        {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let scaled = (a_f * 255.0).round() as u8;
            scaled
        } else if let Ok(a_u8) = a_str.parse::<u8>() {
            a_u8
        } else {
            return None;
        };
        return Some(Rgba8::rgba(r, g, b, a));
    }
    let key: String = trimmed.chars().filter(char::is_ascii_alphanumeric).map(|ch| ch.to_ascii_lowercase()).collect();
    named_lookup(&key)
}

/// Squared Euclidean RGB distance used for nearest-swatch matching (`CB-588`).
#[must_use]
pub(crate) fn rgb_distance_sq(a: Rgba8, b: Rgba8) -> u32 {
    let dr = i32::from(a.r) - i32::from(b.r);
    let dg = i32::from(a.g) - i32::from(b.g);
    let db = i32::from(a.b) - i32::from(b.b);
    (dr * dr + dg * dg + db * db).cast_unsigned()
}

/// Find the nearest named swatch in `palette` to `color` by Euclidean RGB distance (`CB-588`).
#[must_use]
pub(crate) fn nearest_named_color<'a>(color: Rgba8, palette: &[(&'a str, Rgba8)], default: &'a str) -> &'a str {
    let mut best = default;
    let mut best_dist = u32::MAX;
    for &(name, swatch) in palette {
        let dist = rgb_distance_sq(color, swatch);
        if dist < best_dist {
            best_dist = dist;
            best = name;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::{escape_inline_markup_text, escape_literal_curvebook_tags, starts_with_curvebook_markup_tag};

    #[test]
    fn markup_escape_protects_underline_and_extended_tags() {
        // CB-234 & CB-519: literal `<u>` and other supported markup tags must be escaped on import.
        let samples = [
            ("Literal <u>flag</u> in notes", r"Literal \<u>flag\</u> in notes"),
            ("Literal <b>bold</b>", r"Literal \<b>bold\</b>"),
            ("<color=#FF0000>red</color>", r"\<color=#FF0000>red\</color>"),
            ("<font=Arial>txt</font>", r"\<font=Arial>txt\</font>"),
            ("<scale=1.5>big</scale>", r"\<scale=1.5>big\</scale>"),
            ("<align=center>mid</align>", r"\<align=center>mid\</align>"),
            ("<size=12>pt</size>", r"\<size=12>pt\</size>"),
            ("keep <unknown> tag", "keep <unknown> tag"),
        ];
        for (input, expected) in samples {
            assert_eq!(escape_inline_markup_text(input, false, false, false), expected, "input={input}");
            assert_eq!(escape_literal_curvebook_tags(input), expected, "literal input={input}");
        }
    }

    #[test]
    fn unclosed_angle_brackets_are_linear_time() {
        let hostile = "<".repeat(50_000);
        let t0 = std::time::Instant::now();
        assert!(!starts_with_curvebook_markup_tag(&hostile));
        let escaped = escape_inline_markup_text(&hostile, false, false, false);
        assert!(t0.elapsed().as_millis() < 250, "unclosed `<` scan took {:?}", t0.elapsed());
        assert_eq!(escaped, hostile);
    }

    #[test]
    fn long_star_runs_are_linear_time_and_preserve_escape_semantics() {
        assert_eq!(escape_inline_markup_text("***bold", true, false, false), r"\*\*\*bold");
        assert_eq!(escape_inline_markup_text("*** space", true, false, false), "*** space");
        assert_eq!(escape_inline_markup_text("***", true, false, true), r"\*\*\*");
        assert_eq!(escape_inline_markup_text("***", true, false, false), "***");
        assert_eq!(escape_inline_markup_text("***bold", false, false, false), "***bold");

        let hostile = format!("{}x", "*".repeat(256 * 1024));
        let t0 = std::time::Instant::now();
        let escaped = escape_inline_markup_text(&hostile, true, false, false);
        assert!(t0.elapsed().as_millis() < 500, "256 KiB `*` run took {:?}", t0.elapsed());
        assert_eq!(escaped.len(), 256 * 1024 * 2 + 1);
    }
}
