//! CurveBook inline rich-text -> `.prism` JSON rich-text encoder and floating-note styling
//! (`CB-516`, `CB-517`, `CB-536`, `CB-587`, `CB-588`).

use curvebook_palette::Rgba8;
use serde_json::{Value, json};

use crate::schema::FLOATING_NOTE_COLORS;
use curvebook_format_core::richtext::{CurveBookInlineTag, nearest_named_color, parse_curvebook_inline_tag};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct InlineRichStyle {
    bold: bool,
    italic: bool,
    underline: bool,
    superscript: bool,
    subscript: bool,
    color: Option<Rgba8>,
}

#[derive(Debug, Default)]
struct InlineRichState {
    bold_depth: usize,
    italic_depth: usize,
    underline_depth: usize,
    sup_depth: usize,
    sub_depth: usize,
    color_stack: Vec<Rgba8>,
}

impl InlineRichState {
    fn snapshot(&self) -> InlineRichStyle {
        InlineRichStyle {
            bold: self.bold_depth > 0,
            italic: self.italic_depth > 0,
            underline: self.underline_depth > 0,
            superscript: self.sup_depth > 0,
            subscript: self.sub_depth > 0 && self.sup_depth == 0,
            color: self.color_stack.last().copied(),
        }
    }

    fn apply(&mut self, tag: CurveBookInlineTag) {
        match tag {
            CurveBookInlineTag::BoldOpen => self.bold_depth = self.bold_depth.saturating_add(1),
            CurveBookInlineTag::BoldClose => self.bold_depth = self.bold_depth.saturating_sub(1),
            CurveBookInlineTag::ItalicOpen => self.italic_depth = self.italic_depth.saturating_add(1),
            CurveBookInlineTag::ItalicClose => self.italic_depth = self.italic_depth.saturating_sub(1),
            CurveBookInlineTag::UnderlineOpen => self.underline_depth = self.underline_depth.saturating_add(1),
            CurveBookInlineTag::UnderlineClose => self.underline_depth = self.underline_depth.saturating_sub(1),
            CurveBookInlineTag::SupOpen => self.sup_depth = self.sup_depth.saturating_add(1),
            CurveBookInlineTag::SupClose => self.sup_depth = self.sup_depth.saturating_sub(1),
            CurveBookInlineTag::SubOpen => self.sub_depth = self.sub_depth.saturating_add(1),
            CurveBookInlineTag::SubClose => self.sub_depth = self.sub_depth.saturating_sub(1),
            CurveBookInlineTag::ColorOpen(rgba) => self.color_stack.push(rgba),
            CurveBookInlineTag::ColorClose => {
                let _ = self.color_stack.pop();
            }
            CurveBookInlineTag::FontOpen
            | CurveBookInlineTag::FontClose
            | CurveBookInlineTag::ScaleOpen
            | CurveBookInlineTag::ScaleClose
            | CurveBookInlineTag::AlignOpen
            | CurveBookInlineTag::AlignClose
            | CurveBookInlineTag::SizeOpen
            | CurveBookInlineTag::SizeClose => {}
        }
    }
}

pub(super) fn format_rgba_hex(c: Rgba8) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

pub(super) fn nearest_floating_note_color(c: Rgba8) -> &'static str {
    nearest_named_color(c, &FLOATING_NOTE_COLORS, "yellow")
}

/// Tokenize CurveBook inline markup into `(plain_text, per_char_styles, saw_any_tag)` with
/// `\`-escape handling, nesting depth counters, and extended inline tag support (`CB-516`).
fn parse_inline_markup_runs(markup: &str) -> (String, Vec<InlineRichStyle>, bool) {
    let mut plain = String::with_capacity(markup.len());
    let mut styled_chars: Vec<InlineRichStyle> = Vec::new();
    let mut state = InlineRichState::default();
    let mut any_tag = false;
    let bytes = markup.as_bytes();
    let mut idx = 0_usize;

    while idx < bytes.len() {
        let Some(rest) = markup.get(idx..) else {
            break;
        };
        if let Some(after_slash) = rest.strip_prefix('\\')
            && let Some(next_ch) = after_slash.chars().next()
            && matches!(next_ch, '\\' | '<' | '&' | '^' | '_' | '*' | '$')
        {
            plain.push(next_ch);
            styled_chars.push(state.snapshot());
            idx += 1 + next_ch.len_utf8();
            continue;
        }
        if let Some((tag, consumed)) = parse_curvebook_inline_tag(rest) {
            state.apply(tag);
            any_tag = true;
            idx += consumed;
            continue;
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        plain.push(ch);
        styled_chars.push(state.snapshot());
        idx += ch.len_utf8();
    }

    (plain, styled_chars, any_tag)
}

fn build_formatting_runs(styled_chars: &[InlineRichStyle], default_font_size: Option<f64>) -> Vec<Value> {
    let mut formatting = Vec::new();
    let mut start = 0_usize;
    while start < styled_chars.len() {
        let Some(run_style) = styled_chars.get(start) else {
            break;
        };
        let mut end = start;
        while end + 1 < styled_chars.len() && styled_chars.get(end + 1) == Some(run_style) {
            end += 1;
        }
        let range = if start == end { format!("{start}") } else { format!("{start}~{end}") };
        let mut attrs = serde_json::Map::new();
        if let Some(pt) = default_font_size {
            attrs.insert(String::from("fontSize"), json!(pt));
        }
        if run_style.bold {
            attrs.insert(String::from("fontWeight"), Value::String(String::from("bold")));
        }
        if run_style.italic {
            attrs.insert(String::from("italic"), Value::Bool(true));
        }
        if run_style.underline {
            attrs.insert(String::from("underline"), Value::Bool(true));
        }
        if run_style.superscript {
            attrs.insert(String::from("baseline"), Value::String(String::from("superscript")));
        } else if run_style.subscript {
            attrs.insert(String::from("baseline"), Value::String(String::from("subscript")));
        }
        if let Some(c) = run_style.color {
            attrs.insert(String::from("color"), Value::String(format_rgba_hex(c)));
        }
        formatting.push(json!({ "range": range, "attributes": Value::Object(attrs) }));
        start = end + 1;
    }
    formatting
}

pub(super) fn encode_rich_text_value(markup: &str) -> Value {
    if !markup.contains('<') && !markup.contains('\\') {
        return Value::String(markup.to_owned());
    }
    let (plain, styled_chars, any_tag) = parse_inline_markup_runs(markup);
    if !any_tag {
        return Value::String(plain);
    }
    if plain.is_empty() {
        return Value::String(String::new());
    }
    let formatting = build_formatting_runs(&styled_chars, None);
    json!({
        "string": plain,
        "version": 1,
        "formatting": formatting
    })
}

pub(super) fn encode_floating_note_text(body: &str) -> Value {
    let (plain, styled_chars, _any_tag) = parse_inline_markup_runs(body);
    let formatting = if styled_chars.is_empty() { Vec::new() } else { build_formatting_runs(&styled_chars, Some(11.0)) };
    json!({
        "string": plain,
        "version": 1,
        "formatting": formatting
    })
}

#[cfg(test)]
mod tests {
    use super::{encode_floating_note_text, encode_rich_text_value};

    #[test]
    fn encode_rich_text_handles_escapes_nesting_empty_and_extended_tags() {
        // Escaped literal markup must stay plain text with literal tags and no stray backslashes.
        assert_eq!(encode_rich_text_value(r"\<b>lit\</b>"), serde_json::Value::String(String::from("<b>lit</b>")));
        // Empty-body tags return empty string rather than raw markup.
        assert_eq!(encode_rich_text_value("<b></b>"), serde_json::Value::String(String::new()));
        // Nested identical tags keep outer bold after inner closes.
        let nested = encode_rich_text_value("<b>a<b>b</b>c</b>");
        assert_eq!(nested["string"], "abc");
        assert_eq!(nested["formatting"].as_array().unwrap().len(), 1);
        assert_eq!(nested["formatting"][0]["range"], "0~2");
        assert_eq!(nested["formatting"][0]["attributes"]["fontWeight"], "bold");
        // Extended tags (`<u>`, `<color=...>`, `<font=...>`) do not leak literally into `"string"`.
        let ext = encode_rich_text_value(r##"<font="Arial"><u><color="#FF0000">X</color></u></font>"##);
        assert_eq!(ext["string"], "X");
        assert_eq!(ext["formatting"][0]["attributes"]["underline"], true);
        assert_eq!(ext["formatting"][0]["attributes"]["color"], "#FF0000");
        // Floating note preserves rich formatting alongside fontSize.
        let note = encode_floating_note_text("<b>Hi</b>");
        assert_eq!(note["string"], "Hi");
        assert_eq!(note["formatting"][0]["attributes"]["fontWeight"], "bold");
        assert_eq!(note["formatting"][0]["attributes"]["fontSize"], 11.0);
    }
}
