//! In-table `=` Calculated Variable formula bar with UTF-8 safe autocomplete and syntax validation.

use curvebook_doc::{DataSheet, ProjectDocument, SheetId, TableArchetype, VariableSource, default_column_label};
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::navigation::grid_disabled_err;
use super::variables_dialog::role_short_label;

/// Category of an item suggested by the `=` Calculated Variable formula bar autocomplete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FormulaAutocompleteKind {
    Column,
    ScalarFunction,
    AggregateFunction,
    WindowFunction,
    Constant,
    InfoConstant,
}

/// One autocomplete suggestion produced by [`FormulaBarState`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormulaAutocompleteItem {
    pub label: String,
    pub insert_text: String,
    pub kind: FormulaAutocompleteKind,
    pub detail: String,
}

pub(super) const FORMULA_BUILTINS: &[(&str, &str, FormulaAutocompleteKind, &str)] = &[
    ("abs(x)", "abs(", FormulaAutocompleteKind::ScalarFunction, "Absolute value"),
    ("sqrt(x)", "sqrt(", FormulaAutocompleteKind::ScalarFunction, "Square root"),
    ("sqr(x)", "sqr(", FormulaAutocompleteKind::ScalarFunction, "Square (x^2)"),
    ("ln(x)", "ln(", FormulaAutocompleteKind::ScalarFunction, "Natural logarithm"),
    ("log10(x)", "log10(", FormulaAutocompleteKind::ScalarFunction, "Base-10 logarithm"),
    ("log2(x)", "log2(", FormulaAutocompleteKind::ScalarFunction, "Base-2 logarithm"),
    ("exp(x)", "exp(", FormulaAutocompleteKind::ScalarFunction, "Exponential (e^x)"),
    ("logit(p)", "logit(", FormulaAutocompleteKind::ScalarFunction, "Logit transform ln(p/(1-p))"),
    ("probit(p)", "probit(", FormulaAutocompleteKind::ScalarFunction, "Probit transform 5 + inv_norm(p)"),
    ("round(x)", "round(", FormulaAutocompleteKind::ScalarFunction, "Round to nearest integer"),
    ("floor(x)", "floor(", FormulaAutocompleteKind::ScalarFunction, "Floor integer"),
    ("ceil(x)", "ceil(", FormulaAutocompleteKind::ScalarFunction, "Ceiling integer"),
    ("if(cond, a, b)", "if(", FormulaAutocompleteKind::ScalarFunction, "Conditional branch"),
    ("clamp(x, lo, hi)", "clamp(", FormulaAutocompleteKind::ScalarFunction, "Clamp value to [lo, hi]"),
    ("is_defined(x)", "is_defined(", FormulaAutocompleteKind::ScalarFunction, "True when cell is non-missing"),
    ("count(var)", "count(", FormulaAutocompleteKind::AggregateFunction, "Active non-missing count"),
    ("sum(var)", "sum(", FormulaAutocompleteKind::AggregateFunction, "Column sum"),
    ("mean(var)", "mean(", FormulaAutocompleteKind::AggregateFunction, "Column arithmetic mean"),
    ("sd(var)", "sd(", FormulaAutocompleteKind::AggregateFunction, "Sample standard deviation"),
    ("sem(var)", "sem(", FormulaAutocompleteKind::AggregateFunction, "Standard error of the mean"),
    ("median(var)", "median(", FormulaAutocompleteKind::AggregateFunction, "Column median"),
    ("iqr(var)", "iqr(", FormulaAutocompleteKind::AggregateFunction, "Interquartile range"),
    ("percentile(var, p)", "percentile(", FormulaAutocompleteKind::AggregateFunction, "p-th percentile (0..100)"),
    ("zscore(var)", "zscore(", FormulaAutocompleteKind::AggregateFunction, "Standardized z-score"),
    ("countif(cond)", "countif(", FormulaAutocompleteKind::AggregateFunction, "Conditional row count"),
    ("sumif(var, cond)", "sumif(", FormulaAutocompleteKind::AggregateFunction, "Conditional column sum"),
    ("meanif(var, cond)", "meanif(", FormulaAutocompleteKind::AggregateFunction, "Conditional column mean"),
    ("row_number()", "row_number()", FormulaAutocompleteKind::WindowFunction, "1-based row number"),
    ("rank(var)", "rank(", FormulaAutocompleteKind::WindowFunction, "Competition rank"),
    ("dense_rank(var)", "dense_rank(", FormulaAutocompleteKind::WindowFunction, "Dense rank without gaps"),
    ("lag(var, k)", "lag(", FormulaAutocompleteKind::WindowFunction, "Previous row offset k"),
    ("lead(var, k)", "lead(", FormulaAutocompleteKind::WindowFunction, "Next row offset k"),
    ("cumsum(var)", "cumsum(", FormulaAutocompleteKind::WindowFunction, "Cumulative sum"),
    ("cummean(var)", "cummean(", FormulaAutocompleteKind::WindowFunction, "Cumulative running mean"),
    ("diff(var, k)", "diff(", FormulaAutocompleteKind::WindowFunction, "Difference over lag k"),
    ("moving_avg(var, w)", "moving_avg(", FormulaAutocompleteKind::WindowFunction, "Trailing moving average"),
    ("pi", "pi", FormulaAutocompleteKind::Constant, "Circle constant 3.14159..."),
    ("e", "e", FormulaAutocompleteKind::Constant, "Euler constant 2.71828..."),
    ("$row", "$row", FormulaAutocompleteKind::Constant, "1-based row index"),
];

/// In-table `=` Calculated Variable formula bar with live syntax validation and column/function
/// autocomplete (`docs/implementation/data-tables-and-transforms.md` §4).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FormulaBarState {
    pub active: bool,
    #[serde(default)]
    pub target_sheet_id: Option<SheetId>,
    pub target_column: Option<usize>,
    pub target_title: String,
    #[serde(default)]
    pub synced_titles: Vec<String>,
    #[serde(default)]
    pub target_title_edited: bool,
    pub input: String,
    pub cursor_byte: usize,
    pub completions: Vec<FormulaAutocompleteItem>,
    pub selected_completion: usize,
    pub parse_error: Option<String>,
    pub is_valid: bool,
}

impl FormulaBarState {
    /// Focus the formula bar on column `col_idx` of `sheet`.
    pub fn open_for_column(&mut self, sheet: &DataSheet, col_idx: usize, doc: Option<&ProjectDocument>) {
        self.active = true;
        self.target_sheet_id = Some(sheet.id.clone());
        self.target_column = Some(col_idx);
        self.selected_completion = 0;
        self.target_title_edited = false;

        if let TableArchetype::MultipleVariables(mv) = &sheet.archetype {
            self.synced_titles = mv.variables.iter().map(|v| v.title.clone()).collect();
            if let Some(var) = mv.variables.get(col_idx) {
                self.target_title = var.title.clone();
                self.input = match &var.source {
                    VariableSource::Calculated { formula } => format!("= {formula}"),
                    VariableSource::Entered => String::from("="),
                };
            } else {
                self.target_title = default_column_label(col_idx);
                self.input = String::from("=");
            }
        } else {
            self.synced_titles.clear();
            self.target_title = default_column_label(col_idx);
            self.input = String::from("=");
        }
        self.cursor_byte = self.input.len();
        self.refresh_validation_and_completions(doc, Some(sheet));
    }

    /// Open the formula bar targeting a new calculated variable named `title` on `sheet`.
    pub fn open_for_new_column(&mut self, sheet: &DataSheet, title: impl Into<String>, doc: Option<&ProjectDocument>) {
        self.active = true;
        self.target_sheet_id = Some(sheet.id.clone());
        self.target_column = None;
        self.selected_completion = 0;
        self.target_title = title.into();
        self.target_title_edited = true;
        self.synced_titles = match &sheet.archetype {
            TableArchetype::MultipleVariables(mv) => mv.variables.iter().map(|v| v.title.clone()).collect(),
            _ => Vec::new(),
        };
        self.input = String::from("=");
        self.cursor_byte = self.input.len();
        self.refresh_validation_and_completions(doc, Some(sheet));
    }

    /// Reconcile `target_column` and `target_title` after table edits (`insertColumn`,
    /// `deleteColumns`, `setTitles`, sheet removal/conversion) so committing never lands on the
    /// wrong column or overwrites a renamed column title.
    pub fn sync_with_document(&mut self, doc: &ProjectDocument) {
        if !self.active {
            return;
        }
        let Some(sheet_id) = self.target_sheet_id.as_ref() else {
            return;
        };
        let Some(sheet) = doc.data_sheet(sheet_id) else {
            self.cancel();
            return;
        };
        let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
            self.cancel();
            return;
        };
        let curr_titles: Vec<String> = mv.variables.iter().map(|v| v.title.clone()).collect();
        if self.synced_titles == curr_titles {
            if self.target_column.is_some_and(|c| c >= curr_titles.len()) {
                self.cancel();
            }
            return;
        }
        let before = std::mem::replace(&mut self.synced_titles, curr_titles);
        let Some(col) = self.target_column else {
            self.refresh_validation_and_completions(Some(doc), Some(sheet));
            return;
        };
        if before.is_empty() {
            if col >= self.synced_titles.len() {
                self.cancel();
            } else {
                self.refresh_validation_and_completions(Some(doc), Some(sheet));
            }
            return;
        }
        let Some(old_title) = before.get(col) else {
            self.cancel();
            return;
        };
        let unique_in_before = !old_title.trim().is_empty() && before.iter().filter(|t| *t == old_title).count() == 1;
        let unique_new_pos = || {
            if !unique_in_before {
                return None;
            }
            let mut matches = self.synced_titles.iter().enumerate().filter_map(|(i, t)| (t == old_title).then_some(i));
            let first = matches.next()?;
            matches.next().is_none().then_some(first)
        };
        if before.len() != self.synced_titles.len() {
            if let Some(new_col) = unique_new_pos() {
                self.target_column = Some(new_col);
                self.refresh_validation_and_completions(Some(doc), Some(sheet));
            } else {
                self.cancel();
            }
            return;
        }
        let Some(curr_title_at_col) = self.synced_titles.get(col) else {
            self.cancel();
            return;
        };
        if curr_title_at_col != old_title {
            if let Some(moved_col) = unique_new_pos() {
                self.target_column = Some(moved_col);
            } else if !self.target_title_edited || self.target_title == *old_title {
                self.target_title = curr_title_at_col.clone();
            }
        }
        self.refresh_validation_and_completions(Some(doc), Some(sheet));
    }

    /// Update the edited formula buffer and cursor offset (safe for arbitrary UTF-8 positions).
    pub fn set_input(&mut self, text: impl Into<String>, cursor_byte: Option<usize>, doc: &ProjectDocument) {
        self.input = text.into();
        let raw_pos = cursor_byte.unwrap_or(self.input.len()).min(self.input.len());
        self.cursor_byte = clamp_char_boundary(&self.input, raw_pos);
        self.selected_completion = 0;
        let target_sheet = self
            .target_sheet_id
            .as_ref()
            .and_then(|id| doc.data_sheet(id))
            .or_else(|| doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)));
        self.refresh_validation_and_completions(Some(doc), target_sheet);
    }

    /// Accept the currently highlighted autocomplete item into `self.input`.
    pub fn accept_completion(&mut self, doc: &ProjectDocument) -> bool {
        let Some(item) = self.completions.get(self.selected_completion).cloned() else {
            return false;
        };
        let (prefix_start, prefix_end) = active_token_span(&self.input, self.cursor_byte);
        let (Some(prefix), Some(suffix)) = (self.input.get(..prefix_start), self.input.get(prefix_end..)) else {
            return false;
        };
        let mut updated = String::with_capacity(self.input.len() + item.insert_text.len());
        updated.push_str(prefix);
        updated.push_str(&item.insert_text);
        let new_cursor = updated.len();
        updated.push_str(suffix);
        self.set_input(updated, Some(new_cursor), doc);
        true
    }

    /// Emit a canonical `"table.setCalculatedVariable"` command intent if the formula parses cleanly.
    pub fn commit_intent(&self, sheet_id: &SheetId) -> Result<ToolCommandIntent, String> {
        if self.target_column.is_none() && self.target_title.trim().is_empty() {
            return Err(String::from("no target variable column selected"));
        }
        if let Some(err) = &self.parse_error {
            return Err(err.clone());
        }
        let normalized = self.input.trim().trim_prefix('=').trim().to_owned();
        if normalized.is_empty() {
            return Err(String::from("calculated variable formula cannot be empty"));
        }
        let mut params = serde_json::Map::new();
        params.insert(String::from("sheet_id"), Value::String(sheet_id.as_str().to_owned()));
        if let Some(col) = self.target_column {
            params.insert(String::from("col"), json!(col));
        }
        if !self.target_title.trim().is_empty() {
            params.insert(String::from("title"), json!(self.target_title));
        }
        params.insert(String::from("formula"), json!(normalized));
        Ok(ToolCommandIntent { command_id: String::from("table.setCalculatedVariable"), params: Value::Object(params) })
    }

    fn refresh_validation_and_completions(&mut self, doc: Option<&ProjectDocument>, sheet: Option<&DataSheet>) {
        let trimmed = self.input.trim();
        let body = trimmed.trim_prefix('=').trim();
        if body.is_empty() {
            self.parse_error = None;
            self.is_valid = false;
        } else {
            match validate_formula_syntax(body) {
                Ok(()) => {
                    if let (Some(TableArchetype::MultipleVariables(mv)), Some(col)) = (sheet.map(|s| &s.archetype), self.target_column)
                        && let Err(err) = curvebook_transform::validate_no_formula_cycle(mv, col, body)
                    {
                        self.parse_error = Some(err.to_string());
                        self.is_valid = false;
                    } else {
                        self.parse_error = None;
                        self.is_valid = true;
                    }
                }
                Err(err) => {
                    self.parse_error = Some(err);
                    self.is_valid = false;
                }
            }
        }

        self.completions = build_autocomplete_items(&self.input, self.cursor_byte, self.target_column, doc, sheet);
        if self.selected_completion >= self.completions.len() {
            self.selected_completion = 0;
        }
    }

    /// Close and reset the formula bar without committing changes.
    pub fn cancel(&mut self) {
        self.active = false;
        self.target_sheet_id = None;
        self.target_column = None;
        self.target_title.clear();
        self.synced_titles.clear();
        self.target_title_edited = false;
        self.input.clear();
        self.cursor_byte = 0;
        self.completions.clear();
        self.selected_completion = 0;
        self.parse_error = None;
        self.is_valid = false;
    }
}

// ============================================================================
// Formula Bar UTF-8 Safe Autocomplete Helpers
// ============================================================================

fn clamp_char_boundary(s: &str, mut pos: usize) -> usize {
    pos = pos.min(s.len());
    while pos > 0 && !s.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

fn active_token_span(input: &str, cursor_byte: usize) -> (usize, usize) {
    let cursor = clamp_char_boundary(input, cursor_byte);
    let prefix = input.get(..cursor).unwrap_or(input);

    if let Some(open_bracket) = prefix.rfind('[')
        && let Some(after) = prefix.get(open_bracket + 1..)
        && !after.contains(']')
    {
        return (open_bracket, cursor);
    }

    let mut start = cursor;
    for (idx, ch) in prefix.char_indices().rev() {
        if ch.is_alphanumeric() || ch == '_' || ch == '$' {
            start = idx;
        } else {
            break;
        }
    }
    (start, cursor)
}

fn build_autocomplete_items(
    input: &str,
    cursor_byte: usize,
    target_col: Option<usize>,
    doc: Option<&ProjectDocument>,
    sheet: Option<&DataSheet>,
) -> Vec<FormulaAutocompleteItem> {
    let (start, end) = active_token_span(input, cursor_byte);
    let raw_token = input.get(start..end).unwrap_or("");
    let bracket_mode = raw_token.starts_with('[');
    let query = raw_token.trim_start_matches('[').trim().to_lowercase();

    let mut items = Vec::new();
    collect_column_completions(sheet, target_col, bracket_mode, &query, &mut items);

    if !bracket_mode {
        collect_info_completions(doc, &query, &mut items);
        for &(label, insert_text, kind, detail) in FORMULA_BUILTINS {
            if query.is_empty() || label.to_lowercase().starts_with(&query) {
                items.push(FormulaAutocompleteItem {
                    label: String::from(label),
                    insert_text: String::from(insert_text),
                    kind,
                    detail: String::from(detail),
                });
            }
        }
    }

    items.sort_by(|a, b| score_completion(a, &query).cmp(&score_completion(b, &query)).then_with(|| a.label.cmp(&b.label)));
    items
}

fn collect_column_completions(
    sheet: Option<&DataSheet>,
    target_col: Option<usize>,
    bracket_mode: bool,
    query: &str,
    out: &mut Vec<FormulaAutocompleteItem>,
) {
    let Some(s) = sheet else {
        return;
    };
    let TableArchetype::MultipleVariables(mv) = &s.archetype else {
        return;
    };
    for (idx, var) in mv.variables.iter().enumerate() {
        if Some(idx) == target_col {
            continue;
        }
        let lower = var.title.to_lowercase();
        let matches = if query.is_empty() {
            true
        } else if bracket_mode {
            lower.contains(query)
        } else {
            lower.starts_with(query) || lower.contains(query)
        };
        if !matches {
            continue;
        }
        let ref_text = format_column_reference(&var.title);
        out.push(FormulaAutocompleteItem {
            label: ref_text.clone(),
            insert_text: ref_text,
            kind: FormulaAutocompleteKind::Column,
            detail: format!("{} variable", role_short_label(var.role, var.role_inferred)),
        });
    }
}

fn collect_info_completions(doc: Option<&ProjectDocument>, query: &str, out: &mut Vec<FormulaAutocompleteItem>) {
    let Some(d) = doc else {
        return;
    };
    for info in &d.info_sheets {
        for c in &info.constants {
            let lower = c.name.to_lowercase();
            if query.is_empty() || lower.contains(query) {
                out.push(FormulaAutocompleteItem {
                    label: format!("Info(\"{}\")", c.name),
                    insert_text: format!("Info(\"{}\")", c.name),
                    kind: FormulaAutocompleteKind::InfoConstant,
                    detail: format!("Constant from {}", info.title),
                });
            }
        }
    }
}

fn format_column_reference(title: &str) -> String {
    let trimmed = title.trim();
    let is_simple_ident = !trimmed.is_empty()
        && trimmed
            .chars()
            .enumerate()
            .all(|(i, c)| (i == 0 && (c.is_ascii_alphabetic() || c == '_')) || (i > 0 && (c.is_ascii_alphanumeric() || c == '_')));
    if is_simple_ident { String::from(trimmed) } else { format!("[{trimmed}]") }
}

fn score_completion(item: &FormulaAutocompleteItem, query: &str) -> (u8, usize) {
    let rank_kind = match item.kind {
        FormulaAutocompleteKind::Column => 0,
        FormulaAutocompleteKind::InfoConstant => 1,
        FormulaAutocompleteKind::ScalarFunction => 2,
        FormulaAutocompleteKind::AggregateFunction => 3,
        FormulaAutocompleteKind::WindowFunction => 4,
        FormulaAutocompleteKind::Constant => 5,
    };
    let exact_prefix = usize::from(!query.is_empty() && !item.label.trim_start_matches('[').to_lowercase().starts_with(query));
    (rank_kind, exact_prefix)
}

fn validate_formula_syntax(body: &str) -> Result<(), String> {
    let mut paren_depth: usize = 0;
    let mut in_bracket = false;
    let mut bracket_len: usize = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut last_non_ws: Option<char> = None;

    for ch in body.chars() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            last_non_ws = Some(ch);
            continue;
        }
        if in_bracket {
            match ch {
                '[' => return Err(String::from("nested '[' inside column reference")),
                ']' if bracket_len == 0 => return Err(String::from("empty column reference '[]'")),
                ']' => in_bracket = false,
                _ => bracket_len += 1,
            }
            last_non_ws = Some(ch);
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '[' => {
                in_bracket = true;
                bracket_len = 0;
            }
            ']' => return Err(String::from("unmatched ']' in formula")),
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.checked_sub(1).ok_or_else(|| String::from("unmatched ')' in formula"))?,
            _ => {}
        }
        if !ch.is_whitespace() {
            last_non_ws = Some(ch);
        }
    }

    if quote.is_some() {
        return Err(String::from("unclosed string literal in formula"));
    }
    if in_bracket {
        return Err(String::from("unclosed '[' column reference"));
    }
    if paren_depth > 0 {
        return Err(String::from("unclosed '(' in formula"));
    }
    if matches!(last_non_ws, Some('+' | '-' | '*' | '/' | '^' | ',' | '<' | '>' | '=' | '&' | '|')) {
        return Err(String::from("unexpected trailing operator in formula"));
    }
    Ok(())
}

pub(crate) fn commit_formula_bar(app: &mut crate::UiApp) -> Result<Value, curvebook_engine::EngineError> {
    let doc_snapshot = app.session.document();
    app.shell.grid.formula_bar.sync_with_document(doc_snapshot);
    if !app.grid.formula_bar.active {
        if app.focus_widget_id.as_deref() == Some("formula_bar.input") {
            app.focus_widget_id = None;
        }
        return Err(grid_disabled_err("formula bar is not active"));
    }
    if let Some(err) = app.grid.formula_bar.parse_error.clone() {
        return Err(grid_disabled_err(err));
    }
    if !app.grid.formula_bar.is_valid {
        return Err(grid_disabled_err("calculated variable formula is empty or invalid"));
    }
    let doc = app.session.document();
    let sheet_id =
        app.grid.formula_bar.target_sheet_id.clone().or_else(|| doc.active_sheet_id.clone()).filter(|id| doc.data_sheet(id).is_some()).ok_or_else(
            || curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::BadInput, "no active MultipleVariables sheet for formula bar"),
        )?;
    let intent = app.grid.formula_bar.commit_intent(&sheet_id).map_err(grid_disabled_err)?;
    let formula_str = intent.params.get("formula").and_then(Value::as_str).unwrap_or("");
    let target_col = intent.params.get("col").and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok());
    let target_title = intent.params.get("title").and_then(Value::as_str);
    if let Some(confirm) = crate::egui_shell::trailing_studio::check_formula_overwrite_target(
        app.session.document(),
        &sheet_id,
        target_col,
        target_title,
        formula_str,
        true,
    ) {
        let entered_cell_count = confirm.entered_cell_count;
        let title = confirm.target_title.clone();
        app.egui_views.trailing_studio.mv.overwrite_confirm = Some(confirm);
        return Ok(json!({
            "committed": false,
            "confirmation_required": true,
            "entered_cell_count": entered_cell_count,
            "title": title,
        }));
    }
    let out = app.execute_command(&intent.command_id, intent.params)?;
    cancel_formula_bar(app);
    Ok(json!({
        "committed": true,
        "command_id": out.command_id,
        "mutated": out.mutated,
        "payload": out.payload,
    }))
}

pub(crate) fn cancel_formula_bar(app: &mut crate::UiApp) {
    app.grid.formula_bar.cancel();
    if app.focus_widget_id.as_deref() == Some("formula_bar.input") {
        app.focus_widget_id = None;
    }
}
