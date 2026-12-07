//! Shared CurveBook inline rich-text escaping, ISO-8601 calendar date validation, and hex color
//! parsing helpers used across `.pzfx` and `.prism` adapters.

use curvebook_palette::Rgba8;

/// Append `text` to `out`, backslash-escaping any character that would otherwise trigger CurveBook
/// inline rich-text markup (`\`, `<b>`/`<i>`/`<sup>`/`<sub>` tags, character entities, `^`/`_`
/// scripts, `*` emphasis when `escape_stars`, and `$` math delimiters when `escape_dollars`).
pub(crate) fn push_escaped_markup_text(out: &mut String, text: &str, escape_stars: bool, escape_dollars: bool, has_following: bool) {
    for (idx, ch) in text.char_indices() {
        let rest = text.get(idx..).unwrap_or_default();
        let after = text.get(idx + ch.len_utf8()..).unwrap_or_default();
        let needs_escape = match ch {
            '\\' => true,
            '<' => starts_with_curvebook_markup_tag(rest),
            '&' => starts_with_curvebook_markup_entity(rest),
            '^' | '_' => is_script_trigger_after(after, has_following),
            '*' => escape_stars && is_star_emphasis_trigger_after(after, has_following),
            '$' => escape_dollars,
            _ => false,
        };
        if needs_escape {
            out.push('\\');
        }
        out.push(ch);
    }
}

/// Escape `text` for safe embedding inside CurveBook inline markup.
pub(crate) fn escape_inline_markup_text(text: &str, escape_stars: bool, escape_dollars: bool, has_following: bool) -> String {
    let mut out = String::with_capacity(text.len());
    push_escaped_markup_text(&mut out, text, escape_stars, escape_dollars, has_following);
    out
}

/// Return `true` when `rest` begins with an inline CurveBook formatting tag accepted by
/// `curvebook-text`'s markup parser (`<b>`, `<i>`, `<u>`, `<sup>`, `<sub>`, `<color=...>`,
/// `<font=...>`, `<scale=...>`, `<align=...>`, `<size=...>` and their closing tags, ASCII
/// case-insensitive, `CB-234`).
pub(crate) fn starts_with_curvebook_markup_tag(rest: &str) -> bool {
    let Some(after) = rest.strip_prefix('<') else {
        return false;
    };
    let Some((inner, _)) = after.split_once('>') else {
        return false;
    };
    if inner.is_empty() || inner.len() > 64 {
        return false;
    }
    let tag = inner.strip_prefix('/').unwrap_or(inner);
    if tag.eq_ignore_ascii_case("b")
        || tag.eq_ignore_ascii_case("i")
        || tag.eq_ignore_ascii_case("u")
        || tag.eq_ignore_ascii_case("sup")
        || tag.eq_ignore_ascii_case("sub")
    {
        return true;
    }
    if inner.starts_with('/') {
        return tag.eq_ignore_ascii_case("color")
            || tag.eq_ignore_ascii_case("font")
            || tag.eq_ignore_ascii_case("scale")
            || tag.eq_ignore_ascii_case("align")
            || tag.eq_ignore_ascii_case("size");
    }
    let Some((attr, raw_val)) = inner.split_once('=') else {
        return false;
    };
    let val = raw_val.trim().strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or_else(|| raw_val.trim());
    if attr.eq_ignore_ascii_case("color") {
        let hex = val.strip_prefix('#').unwrap_or(val);
        parse_hex_color(hex).is_some()
    } else if attr.eq_ignore_ascii_case("font") {
        !val.is_empty() && val.len() <= 48 && val.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
    } else if attr.eq_ignore_ascii_case("scale") || attr.eq_ignore_ascii_case("size") {
        val.parse::<f64>().ok().is_some_and(|n| n.is_finite() && n > 0.0)
    } else if attr.eq_ignore_ascii_case("align") {
        val.eq_ignore_ascii_case("left") || val.eq_ignore_ascii_case("center") || val.eq_ignore_ascii_case("right")
    } else {
        false
    }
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

fn is_star_emphasis_trigger_after(after: &str, has_following: bool) -> bool {
    let after_run = after.trim_start_matches('*');
    match after_run.chars().next() {
        Some(next) => !next.is_whitespace(),
        None => has_following,
    }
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

#[cfg(test)]
mod tests {
    use super::escape_inline_markup_text;

    #[test]
    fn markup_escape_protects_underline_and_extended_tags() {
        // CB-234: literal `<u>` and other supported markup tags must be escaped on import.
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
        }
    }
}
