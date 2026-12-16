use std::collections::BTreeMap;

use curvebook_doc::{ConstantValue, SheetId};
use curvebook_tools::{GridCellCoord, ToolCommandIntent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::UiApp;
use crate::grid_view::parse_localized_number_input;
use crate::workspace_nav::{build_set_info_constant_command, build_set_info_notes_command};

/// Specific inline-editable target in the workspace (`G6`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InlineEditorTarget {
    GridCell { sheet_id: SheetId, coord: GridCellCoord },
    GridXCell { sheet_id: SheetId, row: usize, subcol: usize },
    SheetTitle { sheet_id: SheetId },
    InfoConstant { sheet_id: SheetId, name: String },
    InfoNotes { sheet_id: SheetId },
    GraphTitle { sheet_id: SheetId },
    AxisTitle { sheet_id: SheetId, axis: String },
}

/// Active inline editing buffer & target state (`G6`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InlineEditorState {
    pub active: bool,
    pub target: Option<InlineEditorTarget>,
    pub buffer: String,
    pub original_text: String,
    pub caret_byte: usize,
}

impl InlineEditorState {
    /// Start an inline edit session for `target` pre-populated with `initial_text`.
    pub fn begin(&mut self, target: InlineEditorTarget, initial_text: String) {
        self.caret_byte = initial_text.len();
        self.original_text = initial_text.clone();
        self.buffer = initial_text;
        self.target = Some(target);
        self.active = true;
    }

    /// Append UTF-8 `text` at the caret position when active.
    pub fn insert_text(&mut self, text: &str) {
        if !self.active || text.is_empty() {
            return;
        }
        let idx = self.caret_byte.min(self.buffer.len());
        let pos = if self.buffer.is_char_boundary(idx) { idx } else { self.buffer.len() };
        self.buffer.insert_str(pos, text);
        self.caret_byte = pos + text.len();
    }

    /// Delete one scalar character before the caret when active.
    pub fn backspace(&mut self) {
        if !self.active || self.caret_byte == 0 || self.buffer.is_empty() {
            return;
        }
        let end = self.caret_byte.min(self.buffer.len());
        let end = if self.buffer.is_char_boundary(end) { end } else { self.buffer.len() };
        if let Some((prev_idx, _)) = self.buffer.get(..end).and_then(|s| s.char_indices().last()) {
            self.buffer.drain(prev_idx..end);
            self.caret_byte = prev_idx;
        }
    }

    /// Discard edits and clear active state.
    pub fn cancel(&mut self) {
        self.active = false;
        self.target = None;
        self.buffer.clear();
        self.original_text.clear();
        self.caret_byte = 0;
    }

    /// Build the engine [`ToolCommandIntent`] to commit the current buffer, clearing inline state.
    pub fn take_commit_intent(&mut self, app: &UiApp) -> Option<ToolCommandIntent> {
        if !self.active {
            return None;
        }
        let target = self.target.take()?;
        let text = std::mem::take(&mut self.buffer);
        self.active = false;
        self.original_text.clear();
        self.caret_byte = 0;

        match target {
            InlineEditorTarget::GridCell { sheet_id, coord } => {
                let mode = app.document().data_sheet(&sheet_id).map_or(curvebook_doc::CellParseMode::Numeric, |ds| ds.column_parse_mode(coord.col));
                let value = parse_inline_cell_input_with_mode(app, text, mode);
                Some(ToolCommandIntent::new(
                    "table.setCell",
                    json!({
                        "sheet_id": sheet_id.as_str(),
                        "row": coord.row,
                        "col": coord.col,
                        "subcol": coord.subcol,
                        "value": value,
                        "decimal_separator": app.locale_preset.decimal_separator.to_string(),
                    }),
                ))
            }
            InlineEditorTarget::GridXCell { sheet_id, row, subcol } => {
                let value = parse_inline_cell_input_with_mode(app, text, curvebook_doc::CellParseMode::Numeric);
                Some(ToolCommandIntent::new(
                    "table.setXCells",
                    json!({
                        "sheet_id": sheet_id.as_str(),
                        "row": row,
                        "subcol": subcol,
                        "value": value,
                        "decimal_separator": app.locale_preset.decimal_separator.to_string(),
                    }),
                ))
            }
            InlineEditorTarget::SheetTitle { sheet_id } => {
                let next_title = text.trim();
                if next_title.is_empty() {
                    return None;
                }
                Some(ToolCommandIntent::new(
                    "sheet.rename",
                    json!({
                        "sheet_id": sheet_id.as_str(),
                        "title": next_title,
                    }),
                ))
            }
            InlineEditorTarget::InfoConstant { sheet_id, name } => {
                let existing_units = app.document().info_sheet(&sheet_id).and_then(|info| info.get_constant(&name)).and_then(|c| c.units.as_deref());
                let trimmed = text.trim();
                let value = if trimmed.is_empty() {
                    ConstantValue::Empty
                } else if let Some(num) = parse_localized_number_input(trimmed, &app.locale_preset) {
                    ConstantValue::Number(num)
                } else {
                    ConstantValue::Text(text)
                };
                Some(build_set_info_constant_command(&sheet_id, &name, &value, existing_units))
            }
            InlineEditorTarget::InfoNotes { sheet_id } => Some(build_set_info_notes_command(&sheet_id, &text, false)),
            InlineEditorTarget::GraphTitle { sheet_id } => {
                if app.document().layout_sheet(&sheet_id).is_some() {
                    Some(ToolCommandIntent::new("layout.setSpec", json!({ "sheet_id": sheet_id.as_str(), "title": text })))
                } else {
                    Some(ToolCommandIntent::new("graph.setSpec", json!({ "sheet_id": sheet_id.as_str(), "title": text, "spec": { "title": text } })))
                }
            }
            InlineEditorTarget::AxisTitle { sheet_id, axis } => {
                let axis_key = if axis == "y" {
                    "y_axis"
                } else if axis == "y2" {
                    "y2_axis"
                } else {
                    "x_axis"
                };
                Some(ToolCommandIntent::new("graph.setAxes", json!({ "sheet_id": sheet_id.as_str(), axis_key: { "title": text } })))
            }
        }
    }
}

fn parse_inline_cell_input_with_mode(app: &UiApp, text: String, mode: curvebook_doc::CellParseMode) -> Value {
    crate::grid_view::parse_grid_scalar_value_with_mode(&text, &app.locale_preset, mode)
}

/// Interactive single/multi-line text editing buffer (caret, selection, clipboard, IME preedit).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TextFieldEditState {
    pub text: String,
    pub cursor_char: usize,
    pub selection_anchor: Option<usize>,
    pub preedit: Option<String>,
    pub multiline: bool,
}

pub type TextFieldBufferMap = BTreeMap<String, TextFieldEditState>;

impl TextFieldEditState {
    #[must_use]
    pub fn new(initial: impl Into<String>, multiline: bool) -> Self {
        let text = initial.into();
        let len = text.chars().count();
        Self { text, cursor_char: len, selection_anchor: None, preedit: None, multiline }
    }

    pub fn select_all(&mut self) {
        let len = self.text.chars().count();
        self.selection_anchor = Some(0);
        self.cursor_char = len;
    }

    pub fn move_left(&mut self, extend_selection: bool) {
        if !extend_selection {
            self.selection_anchor = None;
        } else if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.cursor_char);
        }
        self.cursor_char = self.cursor_char.saturating_sub(1);
    }

    pub fn move_right(&mut self, extend_selection: bool) {
        let len = self.text.chars().count();
        if !extend_selection {
            self.selection_anchor = None;
        } else if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.cursor_char);
        }
        self.cursor_char = (self.cursor_char + 1).min(len);
    }

    pub fn insert_text(&mut self, input: &str) {
        self.delete_selection_internal();
        let sanitized = if self.multiline { input.to_owned() } else { input.replace(['\r', '\n'], " ") };
        let byte_pos = char_to_byte_idx(&self.text, self.cursor_char);
        self.text.insert_str(byte_pos, &sanitized);
        self.cursor_char += sanitized.chars().count();
        self.selection_anchor = None;
        self.preedit = None;
    }

    pub fn backspace(&mut self) {
        if self.delete_selection_internal() || self.cursor_char == 0 {
            return;
        }
        let end_b = char_to_byte_idx(&self.text, self.cursor_char);
        let start_b = char_to_byte_idx(&self.text, self.cursor_char - 1);
        self.text.replace_range(start_b..end_b, "");
        self.cursor_char -= 1;
    }

    pub fn delete_forward(&mut self) {
        if self.delete_selection_internal() {
            return;
        }
        let len = self.text.chars().count();
        if self.cursor_char >= len {
            return;
        }
        let start_b = char_to_byte_idx(&self.text, self.cursor_char);
        let end_b = char_to_byte_idx(&self.text, self.cursor_char + 1);
        self.text.replace_range(start_b..end_b, "");
    }

    #[must_use]
    pub fn copy_selection(&self) -> Option<String> {
        let anchor = self.selection_anchor?;
        let lo = anchor.min(self.cursor_char);
        let hi = anchor.max(self.cursor_char);
        if lo == hi {
            return None;
        }
        let sb = char_to_byte_idx(&self.text, lo);
        let eb = char_to_byte_idx(&self.text, hi);
        self.text.get(sb..eb).map(str::to_owned)
    }

    /// Cut the active selection (when non-empty), returning the removed text.
    pub fn cut_selection(&mut self) -> Option<String> {
        let copied = self.copy_selection()?;
        self.delete_selection_internal();
        Some(copied)
    }

    pub fn set_preedit(&mut self, preedit: Option<String>) {
        self.preedit = preedit.filter(|s| !s.is_empty());
    }

    pub fn commit_preedit(&mut self) {
        if let Some(p) = self.preedit.take() {
            self.insert_text(&p);
        }
    }

    fn delete_selection_internal(&mut self) -> bool {
        let Some(anchor) = self.selection_anchor.take() else {
            return false;
        };
        let lo = anchor.min(self.cursor_char);
        let hi = anchor.max(self.cursor_char);
        if lo == hi {
            return false;
        }
        let sb = char_to_byte_idx(&self.text, lo);
        let eb = char_to_byte_idx(&self.text, hi);
        self.text.replace_range(sb..eb, "");
        self.cursor_char = lo;
        true
    }
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(idx, _)| idx)
}
