//! Rich-text editing operations on [`RichText`] and [`RichSpan`]: safe UTF-8 boundary clamping,
//! character/word/line/paragraph navigation, range replacement inheriting style, range style
//! toggling with span splitting and coalescing, and lossless markup serialization round-tripping
//! with [`crate::parse_markup`].

pub mod buffer;
pub mod cursor;

pub use buffer::{StyleRun, StyledTextBuffer};
pub use cursor::{ClusterCursor, TextAffinity, floor_cluster, next_cluster, prev_cluster};

use std::ops::Range;

use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;

use crate::markup::{RichSpan, RichText, SpanScript, SpanSlope, SpanWeight};

/// Style attributes of a [`RichSpan`], detached from its text payload.
#[derive(Debug, Clone, PartialEq)]
pub struct SpanStyle {
    pub script: SpanScript,
    pub weight: SpanWeight,
    pub slope: SpanSlope,
    pub underline: bool,
    pub color: Option<Rgba8>,
    pub font_family: Option<String>,
    pub scale: f64,
}

impl Default for SpanStyle {
    fn default() -> Self {
        Self {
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

const SCRIPT_SCALE_FACTOR: f64 = 0.7;

const fn script_scale_for(script: SpanScript) -> f64 {
    match script {
        SpanScript::Baseline => 1.0,
        SpanScript::Superscript | SpanScript::Subscript => SCRIPT_SCALE_FACTOR,
    }
}

fn effective_script_scale(script: SpanScript, scale: f64) -> f64 {
    let raw = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    match script {
        SpanScript::Baseline => raw,
        SpanScript::Superscript | SpanScript::Subscript => {
            if (raw - 1.0).abs() <= 1e-9 {
                SCRIPT_SCALE_FACTOR
            } else {
                raw
            }
        }
    }
}

fn update_script_preserving_base_scale(cur_script: &mut SpanScript, cur_scale: &mut f64, next_script: SpanScript) {
    if *cur_script == next_script {
        return;
    }
    let old_factor = script_scale_for(*cur_script);
    let new_factor = script_scale_for(next_script);
    let eff_scale = effective_script_scale(*cur_script, *cur_scale);
    let base_scale = eff_scale / old_factor;
    *cur_script = next_script;
    *cur_scale = base_scale * new_factor;
}

impl SpanStyle {
    /// Extract the style attributes from a [`RichSpan`].
    #[must_use]
    pub fn from_span(span: &RichSpan) -> Self {
        Self {
            script: span.script,
            weight: span.weight,
            slope: span.slope,
            underline: span.underline,
            color: span.color,
            font_family: span.font_family.clone(),
            scale: span.scale,
        }
    }

    /// Construct a [`RichSpan`] carrying `text` with this style.
    #[must_use]
    pub fn into_span(self, text: impl Into<String>) -> RichSpan {
        RichSpan {
            text: text.into(),
            script: self.script,
            weight: self.weight,
            slope: self.slope,
            underline: self.underline,
            color: self.color,
            font_family: self.font_family,
            scale: self.scale,
        }
    }

    /// Return `true` when two spans share identical visual styling.
    #[must_use]
    pub fn matches_span(&self, span: &RichSpan) -> bool {
        self.script == span.script
            && self.weight == span.weight
            && self.slope == span.slope
            && self.underline == span.underline
            && self.color == span.color
            && self.font_family == span.font_family
            && (self.scale - span.scale).abs() < 1e-9
    }

    /// Apply a [`StyleToggle`] directly to this style, returning the new active state.
    pub fn apply_toggle(&mut self, toggle: StyleToggle, turn_on: bool) -> bool {
        match toggle {
            StyleToggle::Bold => {
                self.weight = if turn_on { SpanWeight::Bold } else { SpanWeight::Regular };
            }
            StyleToggle::Italic => {
                self.slope = if turn_on { SpanSlope::Italic } else { SpanSlope::Upright };
            }
            StyleToggle::Underline => {
                self.underline = turn_on;
            }
            StyleToggle::Superscript => {
                let next = if turn_on { SpanScript::Superscript } else { SpanScript::Baseline };
                update_script_preserving_base_scale(&mut self.script, &mut self.scale, next);
            }
            StyleToggle::Subscript => {
                let next = if turn_on { SpanScript::Subscript } else { SpanScript::Baseline };
                update_script_preserving_base_scale(&mut self.script, &mut self.scale, next);
            }
        }
        turn_on
    }

    /// Check whether `toggle` is currently active on this style.
    #[must_use]
    pub const fn has_toggle(&self, toggle: StyleToggle) -> bool {
        match toggle {
            StyleToggle::Bold => matches!(self.weight, SpanWeight::Bold),
            StyleToggle::Italic => matches!(self.slope, SpanSlope::Italic),
            StyleToggle::Underline => self.underline,
            StyleToggle::Superscript => matches!(self.script, SpanScript::Superscript),
            StyleToggle::Subscript => matches!(self.script, SpanScript::Subscript),
        }
    }
}

/// Inline formatting attribute that can be toggled on a selection or caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StyleToggle {
    Bold,
    Italic,
    Underline,
    Superscript,
    Subscript,
}

fn spans_have_same_style(a: &RichSpan, b: &RichSpan) -> bool {
    a.script == b.script
        && a.weight == b.weight
        && a.slope == b.slope
        && a.underline == b.underline
        && a.color == b.color
        && a.font_family == b.font_family
        && (a.scale - b.scale).abs() < 1e-9
}

fn span_has_toggle(span: &RichSpan, toggle: StyleToggle) -> bool {
    match toggle {
        StyleToggle::Bold => matches!(span.weight, SpanWeight::Bold),
        StyleToggle::Italic => matches!(span.slope, SpanSlope::Italic),
        StyleToggle::Underline => span.underline,
        StyleToggle::Superscript => matches!(span.script, SpanScript::Superscript),
        StyleToggle::Subscript => matches!(span.script, SpanScript::Subscript),
    }
}

fn set_span_toggle(span: &mut RichSpan, toggle: StyleToggle, turn_on: bool) {
    match toggle {
        StyleToggle::Bold => {
            span.weight = if turn_on { SpanWeight::Bold } else { SpanWeight::Regular };
        }
        StyleToggle::Italic => {
            span.slope = if turn_on { SpanSlope::Italic } else { SpanSlope::Upright };
        }
        StyleToggle::Underline => {
            span.underline = turn_on;
        }
        StyleToggle::Superscript => {
            let next = if turn_on { SpanScript::Superscript } else { SpanScript::Baseline };
            update_script_preserving_base_scale(&mut span.script, &mut span.scale, next);
        }
        StyleToggle::Subscript => {
            let next = if turn_on { SpanScript::Subscript } else { SpanScript::Baseline };
            update_script_preserving_base_scale(&mut span.script, &mut span.scale, next);
        }
    }
}

/// Total UTF-8 byte length across all spans in `rich`.
#[must_use]
pub fn rich_len(rich: &RichText) -> usize {
    rich.spans.iter().map(|s| s.text.len()).sum()
}

/// Clamp `byte` to `s.len()` and step backward to the nearest UTF-8 character boundary.
#[must_use]
pub fn floor_char(s: &str, byte: usize) -> usize {
    let mut b = byte.min(s.len());
    while b > 0 && !s.is_char_boundary(b) {
        b -= 1;
    }
    b
}

/// Clamp `byte` to `s.len()` and step forward to the nearest UTF-8 character boundary.
#[must_use]
pub fn ceil_char(s: &str, byte: usize) -> usize {
    let mut b = byte.min(s.len());
    while b < s.len() && !s.is_char_boundary(b) {
        b += 1;
    }
    b
}

/// Style of the character at `byte` (or the character immediately before it when `byte` is at a
/// span end or the end of the text), used as the default style for newly inserted text.
#[must_use]
pub fn style_at(rich: &RichText, byte: usize) -> SpanStyle {
    let mut off = 0usize;
    let mut last: Option<&RichSpan> = None;
    for span in &rich.spans {
        let end = off.saturating_add(span.text.len());
        if byte < end || (byte == end && byte == off) {
            return SpanStyle::from_span(span);
        }
        if !span.text.is_empty() {
            last = Some(span);
            if byte == end {
                return SpanStyle::from_span(span);
            }
        }
        off = end;
    }
    last.or_else(|| rich.spans.first()).map(SpanStyle::from_span).unwrap_or_default()
}

/// Style inherited by text typed over `start..end`: the first replaced character's style when a
/// non-empty range is selected, or [`style_at`] when the selection is collapsed.
#[must_use]
pub fn insertion_style(rich: &RichText, start: usize, end: usize) -> SpanStyle {
    let (a, b) = if start <= end { (start, end) } else { (end, start) };
    if b > a {
        let mut off = 0usize;
        for span in &rich.spans {
            let span_end = off.saturating_add(span.text.len());
            if a < span_end {
                return SpanStyle::from_span(span);
            }
            off = span_end;
        }
    }
    style_at(rich, a)
}

/// Drop empty spans and coalesce adjacent spans with identical style attributes.
pub fn normalize(rich: &mut RichText) {
    let mut out: Vec<RichSpan> = Vec::with_capacity(rich.spans.len());
    for span in rich.spans.drain(..) {
        if span.text.is_empty() {
            continue;
        }
        if let Some(prev) = out.last_mut()
            && spans_have_same_style(prev, &span)
        {
            prev.text.push_str(&span.text);
        } else {
            out.push(span);
        }
    }
    rich.spans = out;
}

/// Split spans so `byte` falls on a span boundary; returns the index of the span starting at
/// `byte` (equal to `rich.spans.len()` at the end of the text).
fn split_at(rich: &mut RichText, byte: usize) -> usize {
    let mut off = 0usize;
    let len_spans = rich.spans.len();
    for i in 0..len_spans {
        let Some(span_len) = rich.spans.get(i).map(|s| s.text.len()) else {
            break;
        };
        if byte == off {
            return i;
        }
        if byte < off.saturating_add(span_len) {
            if let Some(span) = rich.spans.get_mut(i) {
                let at = floor_char(&span.text, byte.saturating_sub(off));
                let head = span.text.get(..at).unwrap_or("").to_owned();
                let tail = span.text.get(at..).unwrap_or("").to_owned();
                let style = SpanStyle::from_span(span);
                span.text = head;
                rich.spans.insert(i + 1, style.into_span(tail));
                return i + 1;
            }
            return i;
        }
        off = off.saturating_add(span_len);
    }
    rich.spans.len()
}

/// Replace `start..end` of `rich`'s plain text with `insert`, inheriting the style of the replaced
/// text ([`insertion_style`]). Byte offsets are clamped to valid UTF-8 character boundaries.
/// Returns the caret byte offset immediately after the inserted text.
pub fn replace_range(rich: &mut RichText, start: usize, end: usize, insert: &str) -> usize {
    let style = insertion_style(rich, start, end);
    if insert.is_empty() { replace_range_styled(rich, start, end, &[]) } else { replace_range_styled(rich, start, end, &[style.into_span(insert)]) }
}

/// Replace `start..end` of `rich` with pre-styled `insert` spans. Byte offsets are clamped to
/// valid UTF-8 character boundaries. Returns the caret byte offset immediately after `insert`.
pub fn replace_range_styled(rich: &mut RichText, start: usize, end: usize, insert: &[RichSpan]) -> usize {
    let plain = rich.plain_text();
    let (mut a, mut b) = (floor_char(&plain, start), floor_char(&plain, end));
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    let i = split_at(rich, a);
    let j = split_at(rich, b);
    let clamped_i = i.min(rich.spans.len());
    let clamped_j = j.min(rich.spans.len()).max(clamped_i);
    rich.spans.splice(clamped_i..clamped_j, insert.iter().cloned());
    normalize(rich);
    let inserted_bytes: usize = insert.iter().map(|s| s.text.len()).sum();
    a.saturating_add(inserted_bytes)
}

/// Extract a styled copy of `start..end` from `rich`.
#[must_use]
pub fn slice_spans(rich: &RichText, start: usize, end: usize) -> RichText {
    let plain = rich.plain_text();
    let (mut a, mut b) = (floor_char(&plain, start), floor_char(&plain, end));
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    let mut out = Vec::new();
    let mut off = 0usize;
    for span in &rich.spans {
        let rs = off;
        let re = off.saturating_add(span.text.len());
        let lo = a.max(rs);
        let hi = b.min(re);
        if lo < hi {
            let local_lo = floor_char(&span.text, lo.saturating_sub(rs));
            let local_hi = floor_char(&span.text, hi.saturating_sub(rs));
            if let Some(sub) = span.text.get(local_lo..local_hi)
                && !sub.is_empty()
            {
                out.push(SpanStyle::from_span(span).into_span(sub));
            }
        }
        off = re;
    }
    let mut result = RichText::new(out);
    normalize(&mut result);
    result
}

/// Apply `f` to every span inside `start..end`, splitting spans at both range boundaries and
/// coalescing adjacent equal-styled spans afterwards.
pub fn style_range(rich: &mut RichText, start: usize, end: usize, mut f: impl FnMut(&mut RichSpan)) {
    let plain = rich.plain_text();
    let (mut a, mut b) = (floor_char(&plain, start), floor_char(&plain, end));
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    if a == b {
        return;
    }
    let i = split_at(rich, a);
    let j = split_at(rich, b);
    let clamped_i = i.min(rich.spans.len());
    let clamped_j = j.min(rich.spans.len()).max(clamped_i);
    if let Some(slice) = rich.spans.get_mut(clamped_i..clamped_j) {
        for span in slice {
            f(span);
        }
    }
    normalize(rich);
}

/// Return `true` when `toggle` is active across the entire selection `start..end` (or at the
/// caret when `start == end`).
#[must_use]
pub fn range_has_style(rich: &RichText, start: usize, end: usize, toggle: StyleToggle) -> bool {
    let plain = rich.plain_text();
    let (mut a, mut b) = (floor_char(&plain, start), floor_char(&plain, end));
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    if a == b {
        return style_at(rich, a).has_toggle(toggle);
    }
    let mut off = 0usize;
    let mut saw_any = false;
    for span in &rich.spans {
        let rs = off;
        let re = off.saturating_add(span.text.len());
        if re > a && rs < b && !span.text.is_empty() {
            saw_any = true;
            if !span_has_toggle(span, toggle) {
                return false;
            }
        }
        off = re;
    }
    saw_any
}

/// Toggle `toggle` across `start..end` (turning it off if the whole range already has it, or on
/// otherwise). Returns the new active state.
pub fn toggle_range_style(rich: &mut RichText, start: usize, end: usize, toggle: StyleToggle) -> bool {
    let turn_on = !range_has_style(rich, start, end, toggle);
    style_range(rich, start, end, |span| set_span_toggle(span, toggle, turn_on));
    turn_on
}

// ---------- navigation on plain text ----------

/// Byte offset of the character immediately before `byte`.
#[must_use]
pub fn prev_char(s: &str, byte: usize) -> usize {
    let i = floor_char(s, byte);
    s.get(..i).and_then(|head| head.char_indices().next_back()).map_or(0, |(k, _)| k)
}

/// Byte offset immediately after the character starting at `byte`.
#[must_use]
pub fn next_char(s: &str, byte: usize) -> usize {
    let i = floor_char(s, byte);
    s.get(i..).and_then(|tail| tail.chars().next()).map_or(s.len(), |c| i.saturating_add(c.len_utf8()))
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '\'' | '\u{2019}') || crate::metrics::is_combining_mark(c)
}

/// Byte offset of the start of the previous word from `byte`.
#[must_use]
pub fn prev_word(s: &str, byte: usize) -> usize {
    let i = floor_char(s, byte);
    let Some(head) = s.get(..i) else {
        return 0;
    };
    let mut it = head.char_indices().rev().peekable();
    let mut pos = i;
    while let Some(&(p, c)) = it.peek() {
        if is_word_char(c) {
            break;
        }
        pos = p;
        let _ = it.next();
    }
    while let Some(&(p, c)) = it.peek() {
        if !is_word_char(c) {
            break;
        }
        pos = p;
        let _ = it.next();
    }
    pos
}

/// Byte offset of the end of the next word from `byte`.
#[must_use]
pub fn next_word(s: &str, byte: usize) -> usize {
    let i = floor_char(s, byte);
    let Some(tail) = s.get(i..) else {
        return s.len();
    };
    let mut it = tail.char_indices().peekable();
    while it.peek().is_some_and(|(_, c)| !is_word_char(*c)) {
        let _ = it.next();
    }
    while it.peek().is_some_and(|(_, c)| is_word_char(*c)) {
        let _ = it.next();
    }
    it.peek().map_or(s.len(), |(k, _)| i.saturating_add(*k))
}

/// Byte range of the word (or run of spaces / single punctuation character) at `byte` (double-click).
#[must_use]
pub fn word_at(s: &str, byte: usize) -> Range<usize> {
    let i = floor_char(s, byte);
    let next = s.get(i..).and_then(|t| t.chars().next());
    let prev = s.get(..i).and_then(|h| h.chars().next_back());
    let (ch, at) = match (next, prev) {
        (Some(n), Some(p)) if !is_word_char(n) && is_word_char(p) => (p, i.saturating_sub(p.len_utf8())),
        (Some(n), _) => (n, i),
        (None, Some(p)) => (p, i.saturating_sub(p.len_utf8())),
        (None, None) => return i..i,
    };
    let classify = |c: char| -> u8 {
        if is_word_char(c) {
            0
        } else if c.is_whitespace() && c != '\n' {
            1
        } else {
            2
        }
    };
    let kind = classify(ch);
    if kind == 2 {
        return at..at.saturating_add(ch.len_utf8());
    }
    let mut a = at;
    if let Some(before) = s.get(..at) {
        for (p, d) in before.char_indices().rev() {
            if classify(d) != kind {
                break;
            }
            a = p;
        }
    }
    let mut b = at;
    if let Some(after) = s.get(at..) {
        for (p, d) in after.char_indices() {
            if classify(d) != kind {
                break;
            }
            b = at.saturating_add(p).saturating_add(d.len_utf8());
        }
    }
    a..b
}

/// Start byte offset of the line containing `byte` (immediately after the preceding `\n`, or `0`).
#[must_use]
pub fn line_start(s: &str, byte: usize) -> usize {
    let i = floor_char(s, byte);
    s.get(..i).and_then(|head| head.rfind('\n')).map_or(0, |p| p.saturating_add(1))
}

/// End byte offset of the line containing `byte` (before the next `\n`, or `s.len()`).
#[must_use]
pub fn line_end(s: &str, byte: usize) -> usize {
    let i = floor_char(s, byte);
    s.get(i..).and_then(|tail| tail.find('\n')).map_or(s.len(), |p| i.saturating_add(p))
}

/// Byte range of the line containing `byte`, excluding its terminating `\n`.
#[must_use]
pub fn line_at(s: &str, byte: usize) -> Range<usize> {
    line_start(s, byte)..line_end(s, byte)
}

/// Byte range of the paragraph containing `byte`, excluding its terminating `\n` (triple-click).
#[must_use]
pub fn paragraph_at(s: &str, byte: usize) -> Range<usize> {
    line_at(s, byte)
}

/// Zero-based character column of `byte` within its line.
#[must_use]
pub fn line_col(s: &str, byte: usize) -> usize {
    let i = floor_char(s, byte);
    let start = line_start(s, i);
    s.get(start..i).map_or(0, |seg| seg.chars().count())
}

/// Byte offset on the line above `byte` at character column `goal_col` (clamped to that line).
#[must_use]
pub fn prev_line_offset(s: &str, byte: usize, goal_col: usize) -> usize {
    let cur_start = line_start(s, byte);
    if cur_start == 0 {
        return 0;
    }
    let prev_end = cur_start.saturating_sub(1);
    let prev_start = line_start(s, prev_end);
    byte_at_line_col(s, prev_start, prev_end, goal_col)
}

/// Byte offset on the line below `byte` at character column `goal_col` (clamped to that line).
#[must_use]
pub fn next_line_offset(s: &str, byte: usize, goal_col: usize) -> usize {
    let cur_end = line_end(s, byte);
    if cur_end >= s.len() {
        return s.len();
    }
    let next_start = cur_end.saturating_add(1);
    let next_end = line_end(s, next_start);
    byte_at_line_col(s, next_start, next_end, goal_col)
}

fn byte_at_line_col(s: &str, start: usize, end: usize, goal_col: usize) -> usize {
    let Some(line) = s.get(start..end) else {
        return start.min(s.len());
    };
    for (col, (rel_byte, _)) in line.char_indices().enumerate() {
        if col == goal_col {
            return start.saturating_add(rel_byte);
        }
    }
    end
}

// ---------- lossless markup serialization ----------

fn is_valid_font_tag_name(fam: &str) -> bool {
    crate::markup::is_valid_font_family_attr(fam)
}

fn escape_markup_literal(text: &str, out: &mut String) {
    for ch in text.chars() {
        if matches!(ch, '\\' | '<' | '&' | '$' | '*' | '^' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
}

fn format_rgba8_hex(color: Rgba8) -> String {
    if color.a == u8::MAX {
        format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", color.r, color.g, color.b, color.a)
    }
}

/// Serialize a [`RichText`] into CurveBook inline markup so that
/// `parse_markup(&serialize_markup(rich))` round-trips losslessly with the normalized spans.
#[must_use]
pub fn serialize_markup(rich: &RichText) -> String {
    let mut normalized = rich.clone();
    normalize(&mut normalized);
    let mut out = String::new();
    for span in &normalized.spans {
        let has_color = span.color.is_some();
        let has_font = span.font_family.as_deref().is_some_and(is_valid_font_tag_name);
        let script_factor = script_scale_for(span.script);
        let raw_base_scale = crate::effective_span_scale(span) / script_factor;
        let clamped_scale = raw_base_scale.clamp_or_lo(0.25, 4.0);
        let has_scale = (clamped_scale - 1.0).abs() > 1e-6;
        let has_bold = matches!(span.weight, SpanWeight::Bold);
        let has_italic = matches!(span.slope, SpanSlope::Italic);
        let has_underline = span.underline;
        let script = span.script;

        if let Some(color) = span.color {
            out.push_str("<color=\"");
            out.push_str(&format_rgba8_hex(color));
            out.push_str("\">");
        }
        if has_font && let Some(fam) = span.font_family.as_deref() {
            out.push_str("<font=\"");
            out.push_str(fam);
            out.push_str("\">");
        }
        if has_scale {
            out.push_str("<scale=\"");
            out.push_str(&format!("{clamped_scale:.4}"));
            out.push_str("\">");
        }
        if has_bold {
            out.push_str("<b>");
        }
        if has_italic {
            out.push_str("<i>");
        }
        if has_underline {
            out.push_str("<u>");
        }
        match script {
            SpanScript::Superscript => out.push_str("<sup>"),
            SpanScript::Subscript => out.push_str("<sub>"),
            SpanScript::Baseline => {}
        }

        escape_markup_literal(&span.text, &mut out);

        match script {
            SpanScript::Superscript => out.push_str("</sup>"),
            SpanScript::Subscript => out.push_str("</sub>"),
            SpanScript::Baseline => {}
        }
        if has_underline {
            out.push_str("</u>");
        }
        if has_italic {
            out.push_str("</i>");
        }
        if has_bold {
            out.push_str("</b>");
        }
        if has_scale {
            out.push_str("</scale>");
        }
        if has_font {
            out.push_str("</font>");
        }
        if has_color {
            out.push_str("</color>");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_markup;

    #[test]
    fn floor_and_ceil_char_clamp_multibyte_boundaries() {
        let s = "αβγ 日本語";
        assert_eq!(floor_char(s, 0), 0);
        assert_eq!(floor_char(s, 1), 0);
        assert_eq!(ceil_char(s, 1), 2);
        assert_eq!(floor_char(s, 999), s.len());
        assert_eq!(ceil_char(s, 999), s.len());
    }

    #[test]
    fn replace_range_inherits_style_and_coalesces() {
        let mut rich = parse_markup("<b>IC<sub>50</sub></b> (nM)");
        // Replace "50" (bytes 2..4) with "90"
        let caret = replace_range(&mut rich, 2, 4, "90");
        assert_eq!(caret, 4);
        assert_eq!(rich.plain_text(), "IC90 (nM)");
        assert_eq!(rich.spans.len(), 3);
        assert_eq!(rich.spans.get(1).map(|s| s.script), Some(SpanScript::Subscript));
        assert_eq!(rich.spans.get(1).map(|s| s.weight), Some(SpanWeight::Bold));
    }

    #[test]
    fn toggle_range_style_splits_and_recoalesces() {
        let mut rich = RichText::plain("Hello world");
        assert!(toggle_range_style(&mut rich, 0, 5, StyleToggle::Bold));
        assert_eq!(rich.spans.len(), 2);
        assert!(range_has_style(&rich, 0, 5, StyleToggle::Bold));
        assert!(!range_has_style(&rich, 0, 11, StyleToggle::Bold));
        // Toggle off -> coalesces back to 1 span.
        assert!(!toggle_range_style(&mut rich, 0, 5, StyleToggle::Bold));
        assert_eq!(rich.spans.len(), 1);
    }

    #[test]
    fn serialize_markup_roundtrips_complex_rich_text() {
        let samples = [
            "<b>IC<sub>50</sub></b> (nM)",
            "<i>p</i> < 0.001 & <b>R<sup>2</sup></b> = 0.99",
            "Dose (μM) * 10<sup>-3</sup> \\alpha_1 $5",
            "日本語 <b>テスト</b> α + β",
        ];
        for src in samples {
            let mut parsed = parse_markup(src);
            normalize(&mut parsed);
            let serialized = serialize_markup(&parsed);
            let mut reparsed = parse_markup(&serialized);
            normalize(&mut reparsed);
            assert_eq!(parsed, reparsed, "failed round-trip for `{src}` -> `{serialized}`");
        }
    }

    #[test]
    fn script_scale_one_roundtrips_and_toggles_without_inflation() {
        let sup = RichSpan {
            text: String::from("2"),
            script: SpanScript::Superscript,
            weight: SpanWeight::Regular,
            slope: SpanSlope::Upright,
            underline: false,
            color: None,
            font_family: None,
            scale: 1.0,
        };
        let mut rich = RichText::new(vec![RichSpan::plain("R"), sup]);
        let serialized = serialize_markup(&rich);
        assert_eq!(serialized, "R<sup>2</sup>", "scale=1.0 superscript must not emit inflated <scale=\"1.4286\">");
        let reparsed = parse_markup(&serialized);
        assert!((crate::effective_span_scale(&reparsed.spans[1]) - 0.7).abs() < 1e-9);

        // Toggling superscript off restores Baseline scale 1.0 (not 1 / 0.7 = 1.4286).
        assert!(!toggle_range_style(&mut rich, 1, 2, StyleToggle::Superscript));
        assert_eq!(rich.spans.len(), 1);
        assert_eq!(rich.spans[0].script, SpanScript::Baseline);
        assert!((rich.spans[0].scale - 1.0).abs() < 1e-9, "got inflated scale {}", rich.spans[0].scale);

        // SpanStyle::apply_toggle on Subscript with scale 1.0 preserves base scale 1.0.
        let mut style = SpanStyle { script: SpanScript::Subscript, scale: 1.0, ..SpanStyle::default() };
        let _ = style.apply_toggle(StyleToggle::Subscript, false);
        assert_eq!(style.script, SpanScript::Baseline);
        assert!((style.scale - 1.0).abs() < 1e-9);
    }

    #[test]
    fn prev_word_handles_boundaries_whitespace_and_multibyte() {
        assert_eq!(prev_word("", 0), 0);
        assert_eq!(prev_word("   ", 3), 0);
        assert_eq!(prev_word("hello   ", 8), 0);
        assert_eq!(prev_word("foo bar   ", 10), 4);
        assert_eq!(prev_word("foo bar", 7), 4);
        assert_eq!(prev_word("foo,bar", 7), 4);
        assert_eq!(prev_word("foo,", 4), 0);
        let multi = "αβ γδ  ";
        let gamma_off = multi.find('γ').expect("gamma");
        assert_eq!(prev_word(multi, multi.len()), gamma_off);
        assert_eq!(prev_word(multi, gamma_off), 0);
    }

    #[test]
    fn word_navigation_and_selection_include_combining_marks() {
        let s = "x\u{0304} value";
        let xbar_end = "x\u{0304}".len();
        assert_eq!(next_word(s, 0), xbar_end);
        assert_eq!(word_at(s, 0), 0..xbar_end);
        assert_eq!(word_at(s, 1), 0..xbar_end);
        let c1 = ClusterCursor::downstream(0).move_word_right(s);
        assert_eq!(c1.byte_offset, xbar_end, "move_word_right must advance past combining mark cluster");
        let c2 = c1.move_word_right(s);
        assert_eq!(c2.byte_offset, s.len());
        let back = c1.move_word_left(s);
        assert_eq!(back.byte_offset, 0);
    }

    #[test]
    fn cluster_navigation_keeps_skin_tones_and_regional_indicator_flags_intact() {
        let tone = "\u{1F44D}\u{1F3FD}a";
        let tone_len = "\u{1F44D}\u{1F3FD}".len();
        assert_eq!(next_cluster(tone, 0), tone_len);
        assert_eq!(prev_cluster(tone, tone_len), 0);
        assert_eq!(floor_cluster(tone, 4), 0);

        let flags = "\u{1F1FA}\u{1F1F8}\u{1F1EC}\u{1F1E7}x";
        let us_len = "\u{1F1FA}\u{1F1F8}".len();
        let both_len = "\u{1F1FA}\u{1F1F8}\u{1F1EC}\u{1F1E7}".len();
        assert_eq!(next_cluster(flags, 0), us_len);
        assert_eq!(next_cluster(flags, us_len), both_len);
        assert_eq!(prev_cluster(flags, both_len), us_len);
        assert_eq!(prev_cluster(flags, us_len), 0);
        assert_eq!(floor_cluster(flags, 4), 0);
        assert_eq!(floor_cluster(flags, us_len + 4), us_len);
    }
}
