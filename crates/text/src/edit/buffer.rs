//! Single-buffer UTF-8 + interned style-run rich-text model (`StyledTextBuffer`), following
//! Parley's single-buffer + deduplicated style-table architecture.
//!
//! Provides lossless conversion to/from [`RichText`] and markup strings while keeping all text
//! edits and navigation as direct byte-range operations on one contiguous `String`.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::markup::{RichText, parse_markup};

use super::{SpanStyle, StyleToggle, floor_char, line_end, line_start, serialize_markup, word_at};

/// A contiguous byte range within [`StyledTextBuffer::text`] referencing an interned [`SpanStyle`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StyleRun {
    pub range: Range<usize>,
    pub style_id: usize,
}

/// Single-buffer UTF-8 text paired with an interned style table and sorted, coalesced style runs.
///
/// Invariants maintained by all mutating methods:
/// - Every `StyleRun` has `range.start < range.end <= text.len()` on valid UTF-8 boundaries.
/// - `runs` partition `0..text.len()` contiguously without gaps or overlaps (empty when `text.is_empty()`).
/// - Adjacent runs never reference equivalent styles.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StyledTextBuffer {
    text: String,
    styles: Vec<SpanStyle>,
    runs: Vec<StyleRun>,
}

impl StyledTextBuffer {
    /// Create an empty [`StyledTextBuffer`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a plain (unformatted) [`StyledTextBuffer`] from `text`.
    #[must_use]
    pub fn plain(text: impl Into<String>) -> Self {
        let text = text.into();
        if text.is_empty() {
            return Self::new();
        }
        let len = text.len();
        Self { text, styles: vec![SpanStyle::default()], runs: vec![StyleRun { range: 0..len, style_id: 0 }] }
    }

    /// Parse CurveBook rich markup into a [`StyledTextBuffer`].
    #[must_use]
    pub fn from_markup(markup: &str) -> Self {
        let rich = parse_markup(markup);
        Self::from(&rich)
    }

    /// Serialize this buffer back into CurveBook rich markup.
    #[must_use]
    pub fn to_markup(&self) -> String {
        serialize_markup(&self.to_rich_text())
    }

    /// Convert this buffer losslessly into a [`RichText`].
    #[must_use]
    pub fn to_rich_text(&self) -> RichText {
        if self.text.is_empty() || self.runs.is_empty() {
            return RichText::new(Vec::new());
        }
        let mut spans = Vec::with_capacity(self.runs.len());
        for run in &self.runs {
            let Some(slice) = self.text.get(run.range.clone()) else {
                continue;
            };
            if slice.is_empty() {
                continue;
            }
            let style = self.styles.get(run.style_id).cloned().unwrap_or_default();
            spans.push(style.into_span(slice));
        }
        RichText::new(spans)
    }

    /// Underlying contiguous UTF-8 text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Total UTF-8 byte length.
    #[must_use]
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// True when the buffer contains no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Interned style table.
    #[must_use]
    pub fn styles(&self) -> &[SpanStyle] {
        &self.styles
    }

    /// Sorted, contiguous, coalesced style runs partitioning `0..self.len()`.
    #[must_use]
    pub fn runs(&self) -> &[StyleRun] {
        &self.runs
    }

    /// Style active at `byte` (clamped to a valid char boundary).
    #[must_use]
    pub fn style_at(&self, byte: usize) -> SpanStyle {
        if self.text.is_empty() || self.runs.is_empty() {
            return SpanStyle::default();
        }
        let clamped = floor_char(&self.text, byte);
        for run in &self.runs {
            if clamped < run.range.end {
                return self.styles.get(run.style_id).cloned().unwrap_or_default();
            }
        }
        self.runs.last().and_then(|r| self.styles.get(r.style_id)).cloned().unwrap_or_default()
    }

    /// Style that newly typed characters at `caret` should inherit (matching [`super::insertion_style`]).
    #[must_use]
    pub fn insertion_style(&self, caret: usize) -> SpanStyle {
        if self.text.is_empty() || self.runs.is_empty() {
            return SpanStyle::default();
        }
        let clamped = floor_char(&self.text, caret);
        if clamped == 0 {
            return self.runs.first().and_then(|r| self.styles.get(r.style_id)).cloned().unwrap_or_default();
        }
        for run in &self.runs {
            if clamped <= run.range.end {
                return self.styles.get(run.style_id).cloned().unwrap_or_default();
            }
        }
        self.runs.last().and_then(|r| self.styles.get(r.style_id)).cloned().unwrap_or_default()
    }

    /// True when every non-empty byte in `range` has `toggle` active.
    #[must_use]
    pub fn range_has_style(&self, range: Range<usize>, toggle: StyleToggle) -> bool {
        let (start, end) = self.clamp_range(range);
        if start >= end {
            return false;
        }
        let mut covered = false;
        for run in &self.runs {
            if run.range.end <= start {
                continue;
            }
            if run.range.start >= end {
                break;
            }
            covered = true;
            let active = self.styles.get(run.style_id).is_some_and(|s| s.has_toggle(toggle));
            if !active {
                return false;
            }
        }
        covered
    }

    /// Replace byte `range` with `insert`, inheriting the style at the start of the edit.
    /// Returns the new caret byte offset immediately after the inserted text.
    pub fn replace_range(&mut self, range: Range<usize>, insert: &str) -> usize {
        let (start, end) = self.clamp_range(range);
        let inherit = if start < end { self.style_at(start) } else { self.insertion_style(start) };
        self.replace_range_styled(start..end, insert, Some(&inherit))
    }

    /// Replace byte `range` with `insert`, applying `insert_style` (or inheriting when `None`).
    /// Returns the new caret byte offset immediately after the inserted text.
    pub fn replace_range_styled(&mut self, range: Range<usize>, insert: &str, insert_style: Option<&SpanStyle>) -> usize {
        let (start, end) = self.clamp_range(range);
        let style = insert_style.cloned().unwrap_or_else(|| if start < end { self.style_at(start) } else { self.insertion_style(start) });
        let style_id = self.intern_style(style);

        let removed_len = end.saturating_sub(start);
        let insert_len = insert.len();

        let mut next_runs = Vec::with_capacity(self.runs.len() + 2);
        for run in &self.runs {
            if run.range.end <= start {
                next_runs.push(run.clone());
            } else if run.range.start < start {
                next_runs.push(StyleRun { range: run.range.start..start, style_id: run.style_id });
            }
        }
        if insert_len > 0 {
            next_runs.push(StyleRun { range: start..(start + insert_len), style_id });
        }
        for run in &self.runs {
            if run.range.end <= end {
                continue;
            }
            let tail_start = run.range.start.max(end);
            let shifted_start = tail_start.saturating_sub(removed_len).saturating_add(insert_len);
            let shifted_end = run.range.end.saturating_sub(removed_len).saturating_add(insert_len);
            if shifted_start < shifted_end {
                next_runs.push(StyleRun { range: shifted_start..shifted_end, style_id: run.style_id });
            }
        }

        self.text.replace_range(start..end, insert);
        self.runs = next_runs;
        self.coalesce_and_compact();
        start + insert_len
    }

    /// Mutate the style of every byte in `range` using `mutate`.
    pub fn style_range(&mut self, range: Range<usize>, mut mutate: impl FnMut(&mut SpanStyle)) {
        let (start, end) = self.clamp_range(range);
        if start >= end {
            return;
        }
        let existing = std::mem::take(&mut self.runs);
        let mut next_runs = Vec::with_capacity(existing.len() + 2);
        for run in existing {
            if run.range.end <= start || run.range.start >= end {
                next_runs.push(run);
                continue;
            }
            if run.range.start < start {
                next_runs.push(StyleRun { range: run.range.start..start, style_id: run.style_id });
            }
            let mid_start = run.range.start.max(start);
            let mid_end = run.range.end.min(end);
            if mid_start < mid_end {
                let mut updated = self.styles.get(run.style_id).cloned().unwrap_or_default();
                mutate(&mut updated);
                let new_id = self.intern_style(updated);
                next_runs.push(StyleRun { range: mid_start..mid_end, style_id: new_id });
            }
            if run.range.end > end {
                next_runs.push(StyleRun { range: end..run.range.end, style_id: run.style_id });
            }
        }
        self.runs = next_runs;
        self.coalesce_and_compact();
    }

    /// Toggle `toggle` over `range`: turns off iff all bytes in `range` already have it active,
    /// otherwise turns on. Returns the resulting active state.
    pub fn toggle_range_style(&mut self, range: Range<usize>, toggle: StyleToggle) -> bool {
        let (start, end) = self.clamp_range(range);
        if start >= end {
            return false;
        }
        let turn_on = !self.range_has_style(start..end, toggle);
        self.style_range(start..end, |s| {
            let _ = s.apply_toggle(toggle, turn_on);
        });
        turn_on
    }

    /// Word byte range surrounding `byte` in `self.text`.
    #[must_use]
    pub fn word_at(&self, byte: usize) -> Range<usize> {
        word_at(&self.text, byte)
    }

    /// Start byte offset of the line containing `byte`.
    #[must_use]
    pub fn line_start(&self, byte: usize) -> usize {
        line_start(&self.text, byte)
    }

    /// End byte offset (before `'\n'`) of the line containing `byte`.
    #[must_use]
    pub fn line_end(&self, byte: usize) -> usize {
        line_end(&self.text, byte)
    }

    fn clamp_range(&self, range: Range<usize>) -> (usize, usize) {
        let lo = floor_char(&self.text, range.start.min(range.end));
        let hi = floor_char(&self.text, range.start.max(range.end));
        (lo, hi)
    }

    fn intern_style(&mut self, style: SpanStyle) -> usize {
        if let Some(pos) = self.styles.iter().position(|existing| styles_equal(existing, &style)) {
            return pos;
        }
        let idx = self.styles.len();
        self.styles.push(style);
        idx
    }

    fn coalesce_and_compact(&mut self) {
        let mut coalesced: Vec<StyleRun> = Vec::with_capacity(self.runs.len());
        for run in self.runs.drain(..) {
            if run.range.start >= run.range.end {
                continue;
            }
            if let Some(prev) = coalesced.last_mut()
                && prev.range.end == run.range.start
                && prev.style_id == run.style_id
            {
                prev.range.end = run.range.end;
            } else {
                coalesced.push(run);
            }
        }
        self.runs = coalesced;
        if self.runs.is_empty() {
            self.styles.clear();
            return;
        }
        // Compact unreferenced styles so repeated style edits never leak style table entries.
        let mut remap: Vec<Option<usize>> = vec![None; self.styles.len()];
        let mut compacted_styles = Vec::new();
        for run in &mut self.runs {
            let mapped = if let Some(Some(new_id)) = remap.get(run.style_id) {
                *new_id
            } else {
                let style = self.styles.get(run.style_id).cloned().unwrap_or_default();
                let new_id = compacted_styles.len();
                compacted_styles.push(style);
                if let Some(slot) = remap.get_mut(run.style_id) {
                    *slot = Some(new_id);
                }
                new_id
            };
            run.style_id = mapped;
        }
        self.styles = compacted_styles;
    }
}

impl From<&RichText> for StyledTextBuffer {
    fn from(rich: &RichText) -> Self {
        let total_len: usize = rich.spans.iter().map(|s| s.text.len()).sum();
        if total_len == 0 {
            return Self::new();
        }
        let mut buf = Self { text: String::with_capacity(total_len), styles: Vec::new(), runs: Vec::with_capacity(rich.spans.len()) };
        for span in &rich.spans {
            if span.text.is_empty() {
                continue;
            }
            let start = buf.text.len();
            buf.text.push_str(&span.text);
            let end = buf.text.len();
            let style_id = buf.intern_style(SpanStyle::from_span(span));
            buf.runs.push(StyleRun { range: start..end, style_id });
        }
        buf.coalesce_and_compact();
        buf
    }
}

impl From<RichText> for StyledTextBuffer {
    fn from(rich: RichText) -> Self {
        Self::from(&rich)
    }
}

fn styles_equal(a: &SpanStyle, b: &SpanStyle) -> bool {
    a.script == b.script
        && a.weight == b.weight
        && a.slope == b.slope
        && a.underline == b.underline
        && a.color == b.color
        && a.font_family == b.font_family
        && (a.scale - b.scale).abs() < 1e-9
}
