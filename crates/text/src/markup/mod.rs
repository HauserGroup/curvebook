//! Scientific rich-text markup parsing and template-hook expansion for figure labels.

mod bidi;
mod entities;
mod equation;
mod parser;
#[cfg(test)]
mod tests;
mod textbox;

pub use bidi::{BidiRun, TextDirection, contains_rtl_script, is_rtl_locale, logical_rtl_slice, reorder_visual_bidi, shape_bidi_runs};
pub use entities::{lookup_greek_escape, lookup_latex_escape, lookup_math_escape, lookup_roman_operator};
pub use equation::{EquationSegment, parse_equation_segments, unwrap_outer_math_delimiters};
pub use parser::{
    TexDelimiter, extract_braced, extract_braced_opt_ws, match_balanced_math_delimiters, parse_hex_rgba8, parse_markup, parse_tex_delimiter_token,
};
pub use textbox::{
    MAX_FONT_ATTR_BYTES, TextBoxAlign, TextBoxStylePatch, apply_text_box_style_patch, is_valid_font_family_attr, parse_explicit_text_align,
    parse_text_box_directives, sanitize_font_family_attr,
};

use curvebook_palette::Rgba8;
use serde::{Deserialize, Serialize};

pub(super) const MAX_MARKUP_DEPTH: usize = 64;

/// Baseline placement of a rich-text span.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpanScript {
    #[default]
    Baseline,
    Superscript,
    Subscript,
}

/// Font weight for a rich-text span.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpanWeight {
    #[default]
    Regular,
    Bold,
}

/// Font slope for a rich-text span.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpanSlope {
    #[default]
    Upright,
    Italic,
}

const fn is_false(v: &bool) -> bool {
    !*v
}

pub(super) const fn clamp_finite(value: f64, lo: f64, hi: f64) -> f64 {
    if !value.is_finite() || value < lo {
        lo
    } else if value > hi {
        hi
    } else {
        value
    }
}

/// Strip text-box directives, rich-text markup tags (like `CO<sub>2</sub>`), and C0/C1 control
/// characters into clean plain text suitable for SVG `<title>` and PDF `/Title` metadata.
#[must_use]
pub fn sanitize_metadata_text(raw: &str) -> String {
    let (_, _, inner) = parse_text_box_directives(raw);
    let plain = parse_markup(inner).plain_text();
    let mut out = String::with_capacity(plain.len());
    for ch in plain.chars() {
        if matches!(ch, '\n' | '\r' | '\t') {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
        } else if !ch.is_control() && !crate::metrics::is_invisible_ignorable_char(ch) {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

/// A styled segment inside a [`RichText`] paragraph or label.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RichSpan {
    pub text: String,
    pub script: SpanScript,
    pub weight: SpanWeight,
    pub slope: SpanSlope,
    #[serde(default, skip_serializing_if = "is_false")]
    pub underline: bool,
    pub color: Option<Rgba8>,
    pub font_family: Option<String>,
    pub scale: f64,
}

impl RichSpan {
    /// Create an unstyled baseline span with default scale `1.0`.
    #[must_use]
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            script: SpanScript::Baseline,
            weight: SpanWeight::Regular,
            slope: SpanSlope::Upright,
            underline: false,
            color: None,
            font_family: None,
            scale: 1.0,
        }
    }
}

impl Default for RichSpan {
    fn default() -> Self {
        Self::plain(String::new())
    }
}

/// Ordered sequence of styled spans composing a single scientific label or caption.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RichText {
    pub spans: Vec<RichSpan>,
}

impl RichText {
    /// Construct a [`RichText`] from pre-built spans.
    #[must_use]
    pub fn new(spans: Vec<RichSpan>) -> Self {
        Self { spans }
    }

    /// Construct a single plain baseline span when `text` is non-empty.
    #[must_use]
    pub fn plain(text: impl Into<String>) -> Self {
        let s = text.into();
        if s.is_empty() { Self { spans: Vec::new() } } else { Self { spans: vec![RichSpan::plain(s)] } }
    }

    /// Concatenate unstyled plain characters across all spans.
    #[must_use]
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for span in &self.spans {
            out.push_str(&span.text);
        }
        out
    }

    /// True if all spans have empty text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.spans.iter().all(|s| s.text.is_empty())
    }
}

/// Expand `{{token}}` template hooks using `resolver`; unresolved or empty tokens are preserved
/// so they receive an explicit non-destructive visual cue. Resolution is single-pass so cyclic or
/// nested `{{...}}` values returned by `resolver` never trigger recursive re-expansion.
#[must_use]
pub fn expand_template_hooks<F>(template: &str, mut resolver: F) -> String
where
    F: FnMut(&str) -> Option<String>,
{
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, after_open)) = rest.split_once("{{") {
        out.push_str(before);
        if let Some((raw_token, tail)) = after_open.split_once("}}") {
            let token = raw_token.trim();
            if !token.is_empty()
                && let Some(value) = resolver(token)
            {
                out.push_str(&value);
            } else {
                out.push_str("{{");
                out.push_str(raw_token);
                out.push_str("}}");
            }
            rest = tail;
        } else {
            out.push_str("{{");
            out.push_str(after_open);
            return out;
        }
    }
    out.push_str(rest);
    out
}
