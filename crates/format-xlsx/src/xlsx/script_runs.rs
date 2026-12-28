//! Superscript and subscript runs of rich-text cells (`<r><rPr><vertAlign val="…"/></rPr><t>…</t></r>`).
//!
//! Joining the runs of `10` + superscript `3` would read as the number 103, so such a cell is kept
//! as marked-up text instead.

use curvebook_doc::parse_numeric_text_cell;
use curvebook_format_core::error::FormatError;
use curvebook_format_core::richtext::push_escaped_markup_text;
use quick_xml::events::BytesStart;

use super::worksheet::{decode_ooxml_escapes, find_attr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Script {
    Superscript,
    Subscript,
}

impl Script {
    const fn tag(self) -> &'static str {
        match self {
            Self::Superscript => "sup",
            Self::Subscript => "sub",
        }
    }
}

/// Script formatting of one cell or shared string while its runs are read.
#[derive(Debug, Default)]
pub(super) struct ScriptRuns {
    active: Option<Script>,
    /// Byte ranges `(start, end)` of the raw joined text shown as superscript or subscript.
    spans: Vec<(usize, usize, Script)>,
}

impl ScriptRuns {
    pub(super) fn clear(&mut self) {
        self.active = None;
        self.spans.clear();
    }

    /// Leave the formatting of the current `<r>` run.
    pub(super) fn end_run(&mut self) {
        self.active = None;
    }

    /// Read a `<vertAlign>` element inside the current run's `<rPr>`.
    pub(super) fn read_vert_align(&mut self, element: &BytesStart<'_>, offset: usize) -> Result<(), FormatError> {
        self.active = match find_attr(element, "val", offset)?.as_deref().map(str::trim) {
            Some("superscript") => Some(Script::Superscript),
            Some("subscript") => Some(Script::Subscript),
            _ => None,
        };
        Ok(())
    }

    /// Record that the current run appended bytes `start..end` to the raw joined text.
    pub(super) fn note_text(&mut self, start: usize, end: usize) {
        let Some(script) = self.active.filter(|_| end > start) else {
            return;
        };
        match self.spans.last_mut() {
            Some((_, last_end, last_script)) if *last_end == start && *last_script == script => *last_end = end,
            _ => self.spans.push((start, end, script)),
        }
    }

    /// Marked-up text for `raw` when it has a non-blank superscript or subscript run and either
    /// its joined characters would read as a number or an unscripted run is itself numeric
    /// (preserving exponents/footnotes like `10<sup>-3</sup>` and `2.4<sup>a</sup>`).
    pub(super) fn scripted_number_markup(&self, raw: &str) -> Option<String> {
        if !self.spans.iter().any(|&(start, end, _)| raw.get(start..end).is_some_and(|run| !run.trim().is_empty())) {
            return None;
        }
        let is_numeric = |text: &str| {
            let decoded = decode_ooxml_escapes(text);
            let trimmed = decoded.trim();
            !trimmed.is_empty()
                && (parse_numeric_text_cell(trimmed, '.', Some(',')).is_some() || parse_numeric_text_cell(trimmed, ',', Some('.')).is_some())
        };
        let mut has_numeric_base = is_numeric(raw);
        if !has_numeric_base {
            let mut cursor = 0_usize;
            for &(start, end, _) in &self.spans {
                if let Some(seg) = raw.get(cursor..start)
                    && is_numeric(seg)
                {
                    has_numeric_base = true;
                    break;
                }
                cursor = end;
            }
            if !has_numeric_base
                && let Some(tail) = raw.get(cursor..)
                && is_numeric(tail)
            {
                has_numeric_base = true;
            }
        }
        if !has_numeric_base {
            return None;
        }
        let joined = decode_ooxml_escapes(raw);
        let escape_stars = joined.matches('*').count() >= 2;
        let mut out = String::with_capacity(joined.len().saturating_add(self.spans.len().saturating_mul(11)));
        let push_part = |out: &mut String, start: usize, end: usize, has_following: bool| {
            let text = decode_ooxml_escapes(raw.get(start..end).unwrap_or_default());
            push_escaped_markup_text(out, &text, escape_stars, false, has_following);
        };
        let mut pos = 0_usize;
        for &(start, end, script) in &self.spans {
            push_part(&mut out, pos, start, true);
            out.push('<');
            out.push_str(script.tag());
            out.push('>');
            push_part(&mut out, start, end, false);
            out.push_str("</");
            out.push_str(script.tag());
            out.push('>');
            pos = end;
        }
        push_part(&mut out, pos, raw.len(), false);
        Some(out)
    }
}
