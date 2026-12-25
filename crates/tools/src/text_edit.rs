//! Headless rich inline text editing state machine for graph titles, X/Y/Y2 axis titles,
//! and text box annotations.
//!
//! Operates directly on [`curvebook_text::RichText`] using [`curvebook_text::edit`] primitives,
//! emitting declarative [`ToolCommandIntent`] payloads for `curvebook-engine` (`Session::execute`).

use curvebook_doc::{GraphAnnotation, GraphSheet, SheetId};
use curvebook_math::SafeClamp;
use curvebook_text::edit::{
    ClusterCursor, SpanStyle, StyleToggle, StyledTextBuffer, TextAffinity, floor_char, floor_cluster, line_col, next_cluster, next_line_offset,
    next_word, normalize, paragraph_at, prev_cluster, prev_line_offset, prev_word, serialize_markup, word_at,
};
use curvebook_text::{RichText, SpanScript, TextBoxAlign, TextBoxStylePatch, parse_explicit_text_align, parse_markup};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::canvas::{AxisKind, ToolCommandIntent};

/// Editable text element targeted by an [`InlineTextSession`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InlineTextTarget {
    /// Main figure title (`GraphSpec::title`).
    GraphTitle { sheet_id: SheetId },
    /// Axis title (`x_axis.title`, `y_axis.title`, or `y2_axis.title`).
    AxisTitle { sheet_id: SheetId, axis: AxisKind },
    /// On-canvas `GraphAnnotation::TextBox` at `annotation_index`.
    TextBoxAnnotation { sheet_id: SheetId, annotation_index: usize },
}

impl InlineTextTarget {
    /// Sheet identifier owning the targeted text element.
    #[must_use]
    pub fn sheet_id(&self) -> &SheetId {
        match self {
            Self::GraphTitle { sheet_id } | Self::AxisTitle { sheet_id, .. } | Self::TextBoxAnnotation { sheet_id, .. } => sheet_id,
        }
    }

    /// Human-readable AccessKit / UI label describing this target.
    #[must_use]
    pub const fn accessible_label(&self) -> &'static str {
        match self {
            Self::GraphTitle { .. } => "Edit Graph Title",
            Self::AxisTitle { axis: AxisKind::X, .. } => "Edit X Axis Title",
            Self::AxisTitle { axis: AxisKind::Y, .. } => "Edit Y Axis Title",
            Self::AxisTitle { axis: AxisKind::Y2, .. } => "Edit Right Y Axis Title",
            Self::TextBoxAnnotation { .. } => "Edit Text Box",
        }
    }

    /// Whether this target naturally supports multiline editing (Shift+Enter).
    #[must_use]
    pub const fn allows_multiline(&self) -> bool {
        matches!(self, Self::TextBoxAnnotation { .. })
    }
}

/// Platform-agnostic keyboard modifier flags for [`InlineTextSession::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct InlineTextModifiers {
    pub shift: bool,
    /// Primary shortcut modifier (`Ctrl` on Linux/Windows, `Cmd` on macOS).
    pub command: bool,
    pub alt: bool,
}

/// Logical key press handled by [`InlineTextSession::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InlineTextKey {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Backspace,
    Delete,
    Enter,
    Escape,
    Char(char),
}

/// Result returned by [`InlineTextSession::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InlineTextOutcome {
    /// Editing continues; state may have updated.
    Continue,
    /// User confirmed the edit (Enter / Cmd+Enter); caller should emit [`InlineTextSession::commit_intent`].
    Commit,
    /// User cancelled the edit (Escape); caller should discard the session without mutating the document.
    Cancel,
}

/// Platform-agnostic Input Method Editor (IME) composition event.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImeEvent {
    /// OS IME composition engine activated for this editor.
    Enabled,
    /// Active uncommitted composition string (empty clears the current preedit).
    Preedit(String),
    /// Finalized composition string to insert into the rich text at the caret.
    Commit(String),
    /// OS IME composition engine deactivated; discards any uncommitted preedit.
    Disabled,
}

/// Active headless rich-text editing session for an on-canvas text element.
#[derive(Debug, Clone, PartialEq)]
pub struct InlineTextSession {
    pub target: InlineTextTarget,
    pub original_markup: String,
    pub buffer: StyledTextBuffer,
    pub rich: RichText,
    /// Cluster-aware caret with visual line-wrap / BiDi affinity.
    pub cursor: ClusterCursor,
    /// Active caret byte offset into `self.rich.plain_text()`.
    pub caret: usize,
    /// Selection anchor byte offset into `self.rich.plain_text()`.
    pub anchor: usize,
    /// Sticky character column preserved across vertical (`Up`/`Down`) navigation.
    pub goal_col: Option<usize>,
    /// Style toggled on a collapsed caret to be applied to the next inserted characters.
    pub pending_style: Option<SpanStyle>,
    /// Active uncommitted IME composition text (rendered inline without mutating `rich`).
    pub preedit_text: Option<String>,
    /// Whether `Shift+Enter` inserts a newline rather than committing.
    pub multiline: bool,
    /// Optional explicit outer alignment directive (`<align="left|center|right">`).
    pub align: Option<TextBoxAlign>,
    /// Hint for host UI layers to request keyboard focus on the first frame after opening.
    pub needs_focus: bool,
}

impl InlineTextSession {
    /// Begin an inline editing session for `target`, parsing `initial_markup` and selecting all
    /// characters so immediate typing replaces the title cleanly.
    #[must_use]
    pub fn start(target: InlineTextTarget, initial_markup: impl Into<String>) -> Self {
        let original_markup = initial_markup.into();
        let align = parse_explicit_text_align(&original_markup);
        let mut rich = parse_markup(&original_markup);
        normalize(&mut rich);
        let buffer = StyledTextBuffer::from(&rich);
        let rich = buffer.to_rich_text();
        let len = buffer.len();
        let multiline = target.allows_multiline();
        Self {
            target,
            original_markup,
            buffer,
            rich,
            cursor: ClusterCursor::downstream(len),
            caret: len,
            anchor: 0,
            goal_col: None,
            pending_style: None,
            preedit_text: None,
            multiline,
            align,
            needs_focus: true,
        }
    }

    fn sync_from_buffer(&mut self) {
        self.rich = self.buffer.to_rich_text();
        let len = self.buffer.len();
        self.caret = self.caret.min(len);
        self.anchor = self.anchor.min(len);
        self.cursor.byte_offset = self.caret;
    }

    /// Begin an inline editing session with a collapsed caret at `caret_byte` (clamped to a cluster
    /// boundary).
    #[must_use]
    pub fn start_at_caret(target: InlineTextTarget, initial_markup: impl Into<String>, caret_byte: usize) -> Self {
        let mut session = Self::start(target, initial_markup);
        let clamped = floor_cluster(session.buffer.text(), caret_byte);
        session.caret = clamped;
        session.anchor = clamped;
        session.cursor = ClusterCursor::downstream(clamped);
        session
    }

    /// Ordered byte range `(start, end)` of the current selection.
    #[must_use]
    pub fn selection(&self) -> (usize, usize) {
        let len = self.buffer.len();
        let a = self.caret.min(len);
        let b = self.anchor.min(len);
        (a.min(b), a.max(b))
    }

    /// True when at least one character is selected.
    #[must_use]
    pub fn has_selection(&self) -> bool {
        let (a, b) = self.selection();
        a < b
    }

    /// Current plain text across all rich spans.
    #[must_use]
    pub fn plain_text(&self) -> String {
        self.buffer.text().to_owned()
    }

    /// Plain text with any active IME `preedit_text` spliced inline at the current selection/caret
    /// for visual display without mutating `self.rich` or `RichSpan` offsets.
    #[must_use]
    pub fn display_plain_text(&self) -> String {
        let plain = self.plain_text();
        let Some(pre) = self.preedit_text.as_deref().filter(|s| !s.is_empty()) else {
            return plain;
        };
        let (a, b) = self.selection();
        let lo = floor_char(&plain, a);
        let hi = floor_char(&plain, b).max(lo);
        let mut out = String::with_capacity(plain.len().saturating_add(pre.len()));
        out.push_str(plain.get(..lo).unwrap_or(""));
        out.push_str(pre);
        out.push_str(plain.get(hi..).unwrap_or(""));
        out
    }

    /// Handle an OS IME composition event (`Enabled`, `Preedit`, `Commit`, `Disabled`) without
    /// prematurely committing or corrupting [`curvebook_text::RichSpan`] byte offsets.
    pub fn handle_ime(&mut self, event: ImeEvent) {
        match event {
            ImeEvent::Enabled => {}
            ImeEvent::Preedit(text) => {
                if text.is_empty() {
                    self.preedit_text = None;
                } else {
                    self.preedit_text = Some(text);
                }
            }
            ImeEvent::Commit(text) => {
                self.preedit_text = None;
                if !text.is_empty() {
                    self.insert_text(&text);
                }
            }
            ImeEvent::Disabled => {
                self.preedit_text = None;
            }
        }
    }

    /// Copy the currently selected plain text, or `None` when the caret is collapsed.
    #[must_use]
    pub fn copy_selected_text(&self) -> Option<String> {
        let (a, b) = self.selection();
        if a >= b {
            return None;
        }
        let plain = self.plain_text();
        let lo = floor_char(&plain, a);
        let hi = floor_char(&plain, b).max(lo);
        (lo < hi).then(|| plain.get(lo..hi).unwrap_or("").to_owned())
    }

    /// Cut the currently selected plain text, deleting the selection and returning the cut text.
    pub fn cut_selected_text(&mut self) -> Option<String> {
        let copied = self.copy_selected_text()?;
        let (a, b) = self.selection();
        self.preedit_text = None;
        self.pending_style = None;
        let next = self.buffer.replace_range(a..b, "");
        self.caret = next;
        self.anchor = next;
        self.cursor = ClusterCursor::downstream(next);
        self.sync_from_buffer();
        self.goal_col = None;
        Some(copied)
    }

    /// Paste plain text `s` at the current selection/caret, inheriting the active span style and
    /// discarding any uncommitted IME preedit.
    pub fn paste_plain_text(&mut self, s: &str) {
        self.preedit_text = None;
        self.insert_text(s);
    }

    /// Losslessly serialized CurveBook inline markup for the current rich text.
    #[must_use]
    pub fn serialized_markup(&self) -> String {
        let body = serialize_markup(&self.rich);
        match self.align {
            Some(TextBoxAlign::Left) if matches!(self.target, InlineTextTarget::GraphTitle { .. }) => format!("<align=\"left\">{body}</align>"),
            Some(TextBoxAlign::Center) => format!("<align=\"center\">{body}</align>"),
            Some(TextBoxAlign::Right) => format!("<align=\"right\">{body}</align>"),
            Some(TextBoxAlign::Left) | None => body,
        }
    }

    /// True when the edited rich text differs from the initial markup.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        if self.align != parse_explicit_text_align(&self.original_markup) {
            return true;
        }
        let mut original = parse_markup(&self.original_markup);
        normalize(&mut original);
        let mut current = self.rich.clone();
        normalize(&mut current);
        current != original
    }

    /// Whether horizontal alignment (`<align="left|center|right">`) applies to this target.
    #[must_use]
    pub const fn supports_align(&self) -> bool {
        matches!(self.target, InlineTextTarget::GraphTitle { .. } | InlineTextTarget::TextBoxAnnotation { .. })
    }

    /// Return `(anchor_char, caret_char)` as 0-based Unicode scalar (`char`) indices.
    #[must_use]
    pub fn selection_chars(&self) -> (usize, usize) {
        let plain = self.plain_text();
        let a = floor_char(&plain, self.anchor);
        let c = floor_char(&plain, self.caret);
        let a_chars = plain.get(..a).map_or(0, |s| s.chars().count());
        let c_chars = plain.get(..c).map_or(0, |s| s.chars().count());
        (a_chars, c_chars)
    }

    /// Apply a toolbar [`TextBoxStylePatch`] to the current selection (or the entire text when the
    /// caret is collapsed and non-empty, or `pending_style` when the text is empty).
    pub fn apply_style_patch(&mut self, base_size_pt: f64, patch: &TextBoxStylePatch) {
        const fn script_scale(script: SpanScript) -> f64 {
            match script {
                SpanScript::Baseline => 1.0,
                SpanScript::Superscript | SpanScript::Subscript => 0.7,
            }
        }
        let total_len = self.buffer.len();
        let (sel_a, sel_b) = self.selection();
        let target_range = if sel_a < sel_b {
            Some((sel_a, sel_b))
        } else if total_len > 0 {
            Some((0, total_len))
        } else {
            None
        };
        if let Some(next_align) = patch.align
            && self.supports_align()
        {
            self.align = Some(next_align);
        }
        let toggles =
            [(patch.toggle_bold, StyleToggle::Bold), (patch.toggle_italic, StyleToggle::Italic), (patch.toggle_underline, StyleToggle::Underline)];
        for (apply, toggle) in toggles {
            if !apply {
                continue;
            }
            if let Some((a, b)) = target_range {
                self.pending_style = None;
                let _ = self.buffer.toggle_range_style(a..b, toggle);
            } else {
                let _ = self.toggle_style(toggle);
            }
        }
        if let Some(rgba) = patch.color {
            if let Some((a, b)) = target_range {
                self.pending_style = None;
                self.buffer.style_range(a..b, |style| {
                    style.color = Some(rgba);
                });
            } else {
                let mut style = self.pending_style.clone().unwrap_or_else(|| self.buffer.insertion_style(sel_a));
                style.color = Some(rgba);
                self.pending_style = Some(style);
            }
        }
        if let Some(next_font) = &patch.font_family {
            let trimmed = next_font.trim();
            let fam = if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) };
            if let Some((a, b)) = target_range {
                self.pending_style = None;
                self.buffer.style_range(a..b, |style| {
                    style.font_family = fam.clone();
                });
            } else {
                let mut style = self.pending_style.clone().unwrap_or_else(|| self.buffer.insertion_style(sel_a));
                style.font_family = fam;
                self.pending_style = Some(style);
            }
        }
        let base_pt = if base_size_pt.is_finite() && base_size_pt > 0.0 { base_size_pt } else { 10.0 };
        if let Some(abs_pt) = patch.font_size_pt.filter(|v| v.is_finite() && *v > 0.0) {
            let next_base = (abs_pt.clamp_or_lo(4.0, 96.0) / base_pt).clamp_or_lo(0.25, 4.0);
            if let Some((a, b)) = target_range {
                self.pending_style = None;
                self.buffer.style_range(a..b, |style| {
                    style.scale = next_base * script_scale(style.script);
                });
            } else {
                let mut style = self.pending_style.clone().unwrap_or_else(|| self.buffer.insertion_style(sel_a));
                style.scale = next_base * script_scale(style.script);
                self.pending_style = Some(style);
            }
        } else if let Some(delta_pt) = patch.delta_size_pt.filter(|v| v.is_finite()) {
            if let Some((a, b)) = target_range {
                self.pending_style = None;
                self.buffer.style_range(a..b, |style| {
                    let factor = script_scale(style.script);
                    let cur_base = if style.scale.is_finite() && style.scale > 0.0 { style.scale / factor } else { 1.0 };
                    let cur_pt = (base_pt * cur_base).clamp_or_lo(4.0, 96.0);
                    let next_pt = (cur_pt + delta_pt).clamp_or_lo(4.0, 96.0);
                    style.scale = (next_pt / base_pt).clamp_or_lo(0.25, 4.0) * factor;
                });
            } else {
                let mut style = self.pending_style.clone().unwrap_or_else(|| self.buffer.insertion_style(sel_a));
                let factor = script_scale(style.script);
                let cur_base = if style.scale.is_finite() && style.scale > 0.0 { style.scale / factor } else { 1.0 };
                let cur_pt = (base_pt * cur_base).clamp_or_lo(4.0, 96.0);
                let next_pt = (cur_pt + delta_pt).clamp_or_lo(4.0, 96.0);
                style.scale = (next_pt / base_pt).clamp_or_lo(0.25, 4.0) * factor;
                self.pending_style = Some(style);
            }
        }
        self.sync_from_buffer();
    }

    /// Return whether `toggle` is active across the current selection (or at the caret).
    #[must_use]
    pub fn has_style(&self, toggle: StyleToggle) -> bool {
        let (a, b) = self.selection();
        if a == b {
            if let Some(pending) = &self.pending_style {
                return pending.has_toggle(toggle);
            }
            return self.buffer.insertion_style(a).has_toggle(toggle);
        }
        self.buffer.range_has_style(a..b, toggle)
    }

    /// Toggle `toggle` on the current selection, or update `pending_style` when the caret is
    /// collapsed. Returns the new active state.
    pub fn toggle_style(&mut self, toggle: StyleToggle) -> bool {
        let (a, b) = self.selection();
        if a < b {
            self.pending_style = None;
            let active = self.buffer.toggle_range_style(a..b, toggle);
            self.sync_from_buffer();
            active
        } else {
            let mut style = self.pending_style.clone().unwrap_or_else(|| self.buffer.insertion_style(a));
            let turn_on = !style.has_toggle(toggle);
            style.apply_toggle(toggle, turn_on);
            self.pending_style = Some(style);
            turn_on
        }
    }

    /// Handle a single (`1`), double (`2`), or triple (`3+`) click at UTF-8 byte offset
    /// `byte_offset`.
    pub fn click(&mut self, byte_offset: usize, click_count: u8, shift: bool) {
        let plain = self.plain_text();
        let pos = floor_cluster(&plain, byte_offset);
        self.goal_col = None;
        self.pending_style = None;
        match click_count {
            0 | 1 => {
                self.caret = pos;
                if !shift {
                    self.anchor = pos;
                }
            }
            2 => {
                let range = word_at(&plain, pos);
                self.anchor = range.start;
                self.caret = range.end;
            }
            _ => {
                let range = paragraph_at(&plain, pos);
                self.anchor = range.start;
                self.caret = range.end;
            }
        }
        self.cursor = ClusterCursor::downstream(self.caret);
    }

    /// Extend the active selection anchor..caret while pointer-dragging to `byte_offset`.
    pub fn drag_to(&mut self, byte_offset: usize) {
        let plain = self.plain_text();
        self.caret = floor_cluster(&plain, byte_offset);
        self.cursor = ClusterCursor::downstream(self.caret);
        self.goal_col = None;
        self.pending_style = None;
    }

    /// Select the entire text.
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.buffer.len();
        self.cursor = ClusterCursor::downstream(self.caret);
        self.goal_col = None;
        self.pending_style = None;
    }

    /// Synchronize caret and anchor from 0-based Unicode scalar (`char`) indices (e.g., from an
    /// `egui::TextEdit` cursor range).
    pub fn set_selection_chars(&mut self, anchor_char: usize, caret_char: usize) {
        let plain = self.plain_text();
        let next_anchor = char_index_to_byte(&plain, anchor_char);
        let next_caret = char_index_to_byte(&plain, caret_char);
        if next_anchor != self.anchor || next_caret != self.caret {
            self.anchor = next_anchor;
            self.caret = next_caret;
            self.cursor = ClusterCursor::downstream(next_caret);
            self.pending_style = None;
        }
    }

    /// Insert `text` at the current selection/caret, filtering non-printable control characters.
    pub fn insert_text(&mut self, text: &str) {
        let allow_newline = self.multiline;
        let mut filtered = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\r' {
                if allow_newline {
                    if chars.peek() == Some(&'\n') {
                        let _ = chars.next();
                    }
                    filtered.push('\n');
                }
            } else if c == '\n' {
                if allow_newline {
                    filtered.push('\n');
                }
            } else if !c.is_control() || c == '\t' {
                filtered.push(c);
            }
        }
        if filtered.is_empty() {
            return;
        }
        let (a, b) = self.selection();
        let next = if a == b
            && let Some(style) = self.pending_style.take()
        {
            self.buffer.replace_range_styled(a..b, &filtered, Some(&style))
        } else {
            self.pending_style = None;
            self.buffer.replace_range(a..b, &filtered)
        };
        self.caret = next;
        self.anchor = next;
        self.cursor = ClusterCursor::downstream(next);
        self.sync_from_buffer();
        self.goal_col = None;
    }

    /// Synchronize an external plain-text buffer edit (such as `egui::TextEdit` typing/pasting)
    /// back into `self.rich` via minimal prefix/suffix diffing so formatting on untouched text is
    /// preserved.
    pub fn sync_plain_text(&mut self, next_plain: &str) {
        let old_plain = self.plain_text();
        if old_plain == next_plain {
            return;
        }
        let (prefix_bytes, suffix_bytes) = common_affixes_bytes(&old_plain, next_plain);
        let old_end = old_plain.len().saturating_sub(suffix_bytes).max(prefix_bytes);
        let new_end = next_plain.len().saturating_sub(suffix_bytes).max(prefix_bytes);
        let inserted = next_plain.get(prefix_bytes..new_end).unwrap_or("");
        let next_caret = if prefix_bytes == old_end
            && !inserted.is_empty()
            && let Some(style) = self.pending_style.take()
        {
            self.buffer.replace_range_styled(prefix_bytes..old_end, inserted, Some(&style))
        } else {
            self.pending_style = None;
            self.buffer.replace_range(prefix_bytes..old_end, inserted)
        };
        self.caret = next_caret;
        self.anchor = next_caret;
        self.cursor = ClusterCursor::downstream(next_caret);
        self.sync_from_buffer();
        self.goal_col = None;
    }

    /// Process a logical key press and modifier state.
    pub fn handle_key(&mut self, key: InlineTextKey, mods: InlineTextModifiers) -> InlineTextOutcome {
        match key {
            InlineTextKey::Escape => return InlineTextOutcome::Cancel,
            InlineTextKey::Enter => {
                if mods.shift && self.multiline && !mods.command {
                    self.insert_text("\n");
                    return InlineTextOutcome::Continue;
                }
                return InlineTextOutcome::Commit;
            }
            InlineTextKey::Char(ch) => {
                if mods.command && !mods.alt {
                    match ch {
                        'a' | 'A' if !mods.shift => {
                            self.select_all();
                            return InlineTextOutcome::Continue;
                        }
                        'b' | 'B' if !mods.shift => {
                            let _ = self.toggle_style(StyleToggle::Bold);
                            return InlineTextOutcome::Continue;
                        }
                        'i' | 'I' if !mods.shift => {
                            let _ = self.toggle_style(StyleToggle::Italic);
                            return InlineTextOutcome::Continue;
                        }
                        'u' | 'U' if !mods.shift => {
                            let _ = self.toggle_style(StyleToggle::Underline);
                            return InlineTextOutcome::Continue;
                        }
                        '.' | '^' | '+' | '=' if mods.shift => {
                            let _ = self.toggle_style(StyleToggle::Superscript);
                            return InlineTextOutcome::Continue;
                        }
                        ',' | '_' if mods.shift => {
                            let _ = self.toggle_style(StyleToggle::Subscript);
                            return InlineTextOutcome::Continue;
                        }
                        '=' if !mods.shift => {
                            let _ = self.toggle_style(StyleToggle::Subscript);
                            return InlineTextOutcome::Continue;
                        }
                        _ => return InlineTextOutcome::Continue,
                    }
                }
                if !mods.command && !mods.alt {
                    let mut buf = [0u8; 4];
                    self.insert_text(ch.encode_utf8(&mut buf));
                }
                return InlineTextOutcome::Continue;
            }
            InlineTextKey::Left => {
                let plain = self.plain_text();
                let (a, _b) = self.selection();
                let next_cursor = if !mods.shift && self.has_selection() && !mods.command && !mods.alt {
                    ClusterCursor::downstream(a)
                } else if mods.command || mods.alt {
                    ClusterCursor::downstream(self.caret).move_word_left(&plain)
                } else {
                    ClusterCursor::downstream(self.caret).move_left(&plain)
                };
                self.cursor = next_cursor;
                self.move_caret(next_cursor.byte_offset, mods.shift);
                self.goal_col = None;
            }
            InlineTextKey::Right => {
                let plain = self.plain_text();
                let (_a, b) = self.selection();
                let next_cursor = if !mods.shift && self.has_selection() && !mods.command && !mods.alt {
                    ClusterCursor::downstream(b)
                } else if mods.command || mods.alt {
                    ClusterCursor::downstream(self.caret).move_word_right(&plain)
                } else {
                    ClusterCursor::downstream(self.caret).move_right(&plain)
                };
                self.cursor = next_cursor;
                self.move_caret(next_cursor.byte_offset, mods.shift);
                self.goal_col = None;
            }
            InlineTextKey::Up => {
                let plain = self.plain_text();
                let col = self.goal_col.unwrap_or_else(|| line_col(&plain, self.caret));
                let next = floor_cluster(&plain, prev_line_offset(&plain, self.caret, col));
                self.cursor = ClusterCursor::downstream(next);
                self.move_caret(next, mods.shift);
                self.goal_col = Some(col);
            }
            InlineTextKey::Down => {
                let plain = self.plain_text();
                let col = self.goal_col.unwrap_or_else(|| line_col(&plain, self.caret));
                let next = floor_cluster(&plain, next_line_offset(&plain, self.caret, col));
                self.cursor = ClusterCursor::downstream(next);
                self.move_caret(next, mods.shift);
                self.goal_col = Some(col);
            }
            InlineTextKey::Home => {
                let plain = self.plain_text();
                let next_cursor =
                    if mods.command { ClusterCursor::downstream(0) } else { ClusterCursor::downstream(self.caret).move_line_start(&plain) };
                self.cursor = next_cursor;
                self.move_caret(next_cursor.byte_offset, mods.shift);
                self.goal_col = None;
            }
            InlineTextKey::End => {
                let plain = self.plain_text();
                let next_cursor = if mods.command {
                    ClusterCursor { byte_offset: plain.len(), affinity: TextAffinity::Upstream }
                } else {
                    ClusterCursor::downstream(self.caret).move_line_end(&plain)
                };
                self.cursor = next_cursor;
                self.move_caret(next_cursor.byte_offset, mods.shift);
                self.goal_col = None;
            }
            InlineTextKey::Backspace => {
                let (a, b) = self.selection();
                let plain = self.plain_text();
                let (del_start, del_end) = if a < b {
                    (a, b)
                } else if a > 0 {
                    let prev = if mods.command || mods.alt { prev_word(&plain, a) } else { prev_cluster(&plain, a) };
                    (prev, a)
                } else {
                    return InlineTextOutcome::Continue;
                };
                let next = self.buffer.replace_range(del_start..del_end, "");
                self.caret = next;
                self.anchor = next;
                self.cursor = ClusterCursor::downstream(next);
                self.sync_from_buffer();
                self.goal_col = None;
                self.pending_style = None;
            }
            InlineTextKey::Delete => {
                let (a, b) = self.selection();
                let plain = self.plain_text();
                let (del_start, del_end) = if a < b {
                    (a, b)
                } else if a < plain.len() {
                    let next_pos = if mods.command || mods.alt { next_word(&plain, a) } else { next_cluster(&plain, a) };
                    (a, next_pos)
                } else {
                    return InlineTextOutcome::Continue;
                };
                let next = self.buffer.replace_range(del_start..del_end, "");
                self.caret = next;
                self.anchor = next;
                self.cursor = ClusterCursor::downstream(next);
                self.sync_from_buffer();
                self.goal_col = None;
                self.pending_style = None;
            }
        }
        InlineTextOutcome::Continue
    }

    fn move_caret(&mut self, byte: usize, extend: bool) {
        self.caret = byte;
        if !extend {
            self.anchor = byte;
        }
        self.pending_style = None;
    }

    /// Build the declarative engine [`ToolCommandIntent`] committing this session's edited markup.
    ///
    /// Returns `None` if nothing changed (`!self.is_dirty()`), or when targeting a
    /// [`InlineTextTarget::TextBoxAnnotation`] whose `graph` or annotation index is unavailable.
    #[must_use]
    pub fn commit_intent(&self, graph: Option<&GraphSheet>) -> Option<ToolCommandIntent> {
        if !self.is_dirty() {
            return None;
        }
        let next_markup = self.serialized_markup();
        match &self.target {
            InlineTextTarget::GraphTitle { sheet_id } => {
                Some(ToolCommandIntent::new("graph.setSpec", json!({ "sheet_id": sheet_id.as_str(), "spec": { "title": next_markup } })))
            }
            InlineTextTarget::AxisTitle { sheet_id, axis } => {
                let axis_key = match axis {
                    AxisKind::X => "x",
                    AxisKind::Y => "y",
                    AxisKind::Y2 => "y2",
                };
                Some(ToolCommandIntent::new("graph.setAxes", json!({ "sheet_id": sheet_id.as_str(), "axis": axis_key, "title": next_markup })))
            }
            InlineTextTarget::TextBoxAnnotation { sheet_id, annotation_index } => {
                let gs = graph?;
                let mut updated = gs.spec.annotations.clone();
                if let Some(GraphAnnotation::TextBox { markdown, .. }) = updated.get_mut(*annotation_index) {
                    *markdown = next_markup;
                    Some(ToolCommandIntent::new("graph.setSpec", json!({ "sheet_id": sheet_id.as_str(), "spec": { "annotations": updated } })))
                } else {
                    None
                }
            }
        }
    }
}

fn char_index_to_byte(s: &str, char_idx: usize) -> usize {
    for (idx, (byte_off, _)) in s.char_indices().enumerate() {
        if idx == char_idx {
            return byte_off;
        }
    }
    s.len()
}

/// Byte lengths `(common_prefix, common_suffix)` between two UTF-8 strings, both guaranteed to
/// fall on valid UTF-8 char boundaries and not overlap.
fn common_affixes_bytes(a: &str, b: &str) -> (usize, usize) {
    let mut prefix = 0usize;
    for (ca, cb) in a.chars().zip(b.chars()) {
        if ca != cb {
            break;
        }
        prefix = prefix.saturating_add(ca.len_utf8());
    }
    let rem_a = a.get(prefix..).unwrap_or("");
    let rem_b = b.get(prefix..).unwrap_or("");
    let mut suffix = 0usize;
    for (ca, cb) in rem_a.chars().rev().zip(rem_b.chars().rev()) {
        if ca != cb {
            break;
        }
        suffix = suffix.saturating_add(ca.len_utf8());
    }
    (prefix, suffix)
}
