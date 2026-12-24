//! Text-box alignment, font-size directives, and whole-box style patching.

use curvebook_palette::Rgba8;
use serde::{Deserialize, Serialize};

use super::parser::parse_hex_rgba8;
use super::{MAX_MARKUP_DEPTH, clamp_finite};

/// Alignment directive for multi-line graph/layout text annotations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TextBoxAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Patch describing a formatting update for a rich-text annotation box.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextBoxStylePatch {
    pub font_family: Option<String>,
    pub font_size_pt: Option<f64>,
    pub delta_size_pt: Option<f64>,
    pub toggle_bold: bool,
    pub toggle_italic: bool,
    pub toggle_underline: bool,
    pub color: Option<Rgba8>,
    pub align: Option<TextBoxAlign>,
}

/// Bounded scan for `">` within at most 66 bytes after an attribute tag prefix (`CB-536`).
fn find_bounded_attr_tag_end(after_open: &str) -> Option<(&str, &str)> {
    let bytes = after_open.as_bytes();
    let limit = bytes.len().min(66);
    let slice = bytes.get(..limit)?;
    for i in 0..slice.len().saturating_sub(1) {
        if slice.get(i..i + 2) == Some(b"\">") {
            return Some((after_open.get(..i)?, after_open.get(i + 2..)?));
        }
    }
    None
}

/// Returns `true` iff `inner` keeps nesting depth `>= 1` across `inner` and returns to `1` at
/// the end, so the trailing `close_tag` matches the leading opening tag rather than an adjacent
/// sibling span (`CB-536`, `CB-588`).
fn is_enclosing_tag_body(inner: &str, open_prefix: &str, close_tag: &str, has_attr: bool) -> bool {
    let mut depth: usize = 1;
    let mut rem = inner;
    while let Some(pos) = rem.find('<') {
        let Some(tail) = rem.get(pos..) else { break };
        if let Some(after_open) = tail.strip_prefix(open_prefix) {
            if has_attr {
                if let Some((_, after_close_angle)) = find_bounded_attr_tag_end(after_open) {
                    depth = depth.saturating_add(1);
                    rem = after_close_angle;
                    continue;
                }
            } else {
                depth = depth.saturating_add(1);
                rem = after_open;
                continue;
            }
        }
        if let Some(after_close) = tail.strip_prefix(close_tag) {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return false;
            }
            rem = after_close;
        } else {
            rem = tail.get(1..).unwrap_or("");
        }
    }
    depth == 1
}

/// Remove all nested attribute tags matching `open_prefix..."...">` and `close_tag` from `input`
/// so a whole-box override (such as setting a single text color or font family) replaces inner spans.
fn strip_all_attr_tags(input: &str, open_prefix: &str, close_tag: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rem = input;
    while let Some(pos) = rem.find('<') {
        if let Some(prefix) = rem.get(..pos) {
            out.push_str(prefix);
        }
        let Some(tail) = rem.get(pos..) else { break };
        if let Some(after_open) = tail.strip_prefix(open_prefix)
            && let Some((_, after_close_angle)) = find_bounded_attr_tag_end(after_open)
        {
            rem = after_close_angle;
        } else if let Some(after_close) = tail.strip_prefix(close_tag) {
            rem = after_close;
        } else {
            out.push('<');
            rem = tail.get(1..).unwrap_or("");
        }
    }
    out.push_str(rem);
    out
}

/// Maximum byte length of a `<font="...">` attribute value so it always fits within
/// [`find_bounded_attr_tag_end`]'s 66-byte scan window (64 value bytes + `">`).
pub const MAX_FONT_ATTR_BYTES: usize = 64;

/// Canonical validator shared by `<font="...">` markup parsing, serialization, and text-box
/// patching (`CB-1797`).
#[must_use]
pub fn is_valid_font_family_attr(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FONT_ATTR_BYTES
        && name == name.trim()
        && name.chars().all(|c| !c.is_control() && !matches!(c, '"' | '<' | '>'))
}

/// Sanitize a raw font family string to the canonical `<font="...">` attribute format, returning
/// `None` if no valid characters remain (`CB-1797`).
#[must_use]
pub fn sanitize_font_family_attr(raw: &str) -> Option<String> {
    let cleaned: String = raw.chars().filter(|&c| !c.is_control() && !matches!(c, '"' | '<' | '>')).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut end = trimmed.len().min(MAX_FONT_ATTR_BYTES);
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let bounded = trimmed.get(..end).unwrap_or("").trim();
    is_valid_font_family_attr(bounded).then(|| bounded.to_owned())
}

fn parse_text_box_directives_raw(input: &str) -> (Option<TextBoxAlign>, Option<f64>, &str) {
    let mut rest = input;
    let mut align = None;
    let mut size_pt = None;
    for _ in 0..MAX_MARKUP_DEPTH {
        let trimmed = rest.trim();
        if let Some(after_open) = trimmed.strip_prefix("<align=\"")
            && let Some((val, tail)) = find_bounded_attr_tag_end(after_open)
            && let Some(stripped_tail) = tail.strip_suffix("</align>")
            && is_enclosing_tag_body(stripped_tail, "<align=\"", "</align>", true)
        {
            align = Some(match val.to_ascii_lowercase().as_str() {
                "center" => TextBoxAlign::Center,
                "right" => TextBoxAlign::Right,
                _ => TextBoxAlign::Left,
            });
            rest = stripped_tail;
            continue;
        }
        if let Some(after_open) = trimmed.strip_prefix("<size=\"")
            && let Some((val, tail)) = find_bounded_attr_tag_end(after_open)
            && let Some(stripped_tail) = tail.strip_suffix("</size>")
            && is_enclosing_tag_body(stripped_tail, "<size=\"", "</size>", true)
        {
            if let Ok(pt) = val.parse::<f64>()
                && pt.is_finite()
                && pt > 0.0
            {
                size_pt = Some(clamp_finite(pt, 4.0, 96.0));
            }
            rest = stripped_tail;
            continue;
        }
        break;
    }
    (align, size_pt, rest)
}

/// Extracted block directives `(align, explicit_font_size_pt, inner_body)` from a text box string.
#[must_use]
pub fn parse_text_box_directives(input: &str) -> (TextBoxAlign, Option<f64>, &str) {
    let (align, size_pt, rest) = parse_text_box_directives_raw(input);
    (align.unwrap_or(TextBoxAlign::Left), size_pt, rest)
}

/// Extract an explicit outer `<align="left|center|right">...</align>` directive, if present.
#[must_use]
pub fn parse_explicit_text_align(input: &str) -> Option<TextBoxAlign> {
    parse_text_box_directives_raw(input).0
}

fn unwrap_tag_pair<'a>(s: &'a str, open_prefix: &str, close_tag: &str) -> (Option<&'a str>, &'a str) {
    if let Some(after) = s.strip_prefix(open_prefix)
        && let Some((attr, body)) = find_bounded_attr_tag_end(after)
        && let Some(inner) = body.strip_suffix(close_tag)
        && is_enclosing_tag_body(inner, open_prefix, close_tag, true)
    {
        return (Some(attr), inner);
    }
    (None, s)
}

fn unwrap_simple_tag_pair<'a>(s: &'a str, open_tag: &str, close_tag: &str) -> Option<&'a str> {
    let inner = s.strip_prefix(open_tag)?.strip_suffix(close_tag)?;
    is_enclosing_tag_body(inner, open_tag, close_tag, false).then_some(inner)
}

fn strip_outer_style_tags(input: &str) -> (Option<String>, Option<Rgba8>, bool, bool, bool, &str) {
    let mut rest = input;
    let mut font: Option<String> = None;
    let mut color: Option<Rgba8> = None;
    let mut bold = false;
    let mut italic = false;
    let mut underline = false;
    for _ in 0..MAX_MARKUP_DEPTH {
        let (f, next) = unwrap_tag_pair(rest, "<font=\"", "</font>");
        if let Some(val) = f {
            font = Some(val.to_owned());
            rest = next;
            continue;
        }
        let (c, next) = unwrap_tag_pair(rest, "<color=\"", "</color>");
        if let Some(val) = c
            && let Some(rgba) = parse_hex_rgba8(val)
        {
            color = Some(rgba);
            rest = next;
            continue;
        }
        if let Some(inner) = unwrap_simple_tag_pair(rest, "<b>", "</b>") {
            bold = true;
            rest = inner;
            continue;
        }
        if let Some(inner) = unwrap_simple_tag_pair(rest, "<i>", "</i>") {
            italic = true;
            rest = inner;
            continue;
        }
        if let Some(inner) = unwrap_simple_tag_pair(rest, "<u>", "</u>") {
            underline = true;
            rest = inner;
            continue;
        }
        break;
    }
    (font, color, bold, italic, underline, rest)
}

/// Apply [`TextBoxStylePatch`] to an annotation's markup string, returning `(updated_markdown, resolved_size_pt)`.
#[must_use]
pub fn apply_text_box_style_patch(input: &str, default_size_pt: f64, patch: &TextBoxStylePatch) -> (String, Option<f64>) {
    let (mut align, mut size_pt, after_box) = parse_text_box_directives(input);
    let (mut font, mut color, mut bold, mut italic, mut underline, body) = strip_outer_style_tags(after_box);
    let mut out = body.to_owned();
    if let Some(next_align) = patch.align {
        align = next_align;
    }
    if let Some(abs_pt) = patch.font_size_pt
        && abs_pt.is_finite()
    {
        size_pt = Some(clamp_finite(abs_pt, 4.0, 96.0));
    } else if let Some(delta) = patch.delta_size_pt
        && delta.is_finite()
    {
        let base = clamp_finite(size_pt.unwrap_or(default_size_pt), 4.0, 96.0);
        size_pt = Some(clamp_finite(base + delta, 4.0, 96.0));
    }
    if let Some(next_font) = &patch.font_family {
        font = sanitize_font_family_attr(next_font);
        out = strip_all_attr_tags(&out, "<font=\"", "</font>");
    }
    if let Some(next_color) = patch.color {
        color = Some(next_color);
        out = strip_all_attr_tags(&out, "<color=\"", "</color>");
    }
    if patch.toggle_bold {
        bold = !bold;
    }
    if patch.toggle_italic {
        italic = !italic;
    }
    if patch.toggle_underline {
        underline = !underline;
    }

    if underline {
        out = format!("<u>{out}</u>");
    }
    if italic {
        out = format!("<i>{out}</i>");
    }
    if bold {
        out = format!("<b>{out}</b>");
    }
    if let Some(rgba) = color {
        let hex = if rgba.a == u8::MAX { rgba.to_hex_rgb() } else { format!("#{:02X}{:02X}{:02X}{:02X}", rgba.r, rgba.g, rgba.b, rgba.a) };
        out = format!("<color=\"{hex}\">{out}</color>");
    }
    if let Some(fam) = font.as_deref().and_then(sanitize_font_family_attr) {
        out = format!("<font=\"{fam}\">{out}</font>");
    }
    if let Some(pt) = size_pt {
        let pt_clean = if (pt - pt.round()).abs() < 1e-4 { format!("{}", pt.round() as i64) } else { format!("{pt:.1}") };
        out = format!("<size=\"{pt_clean}\">{out}</size>");
    }
    match align {
        TextBoxAlign::Left => {}
        TextBoxAlign::Center => out = format!("<align=\"center\">{out}</align>"),
        TextBoxAlign::Right => out = format!("<align=\"right\">{out}</align>"),
    }
    (out, size_pt)
}
