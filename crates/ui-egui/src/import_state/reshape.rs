//! Plate Map (`96` / `384`-well) and Tidy Long Pivot import reshaping state (`QOL-2` / `R17.7`).

use curvebook_doc::TableKind;
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::UiApp;
use crate::grid_view::parse_localized_number_input;
use crate::i18n::LocalePreset;

/// Guided structural import reshaping preset (`QOL-2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ImportReshapeMode {
    #[default]
    Plate96,
    Plate384,
    TidyLongPivot,
}

/// Source mode for microplate well readings inside [`ImportReshapeState`] (`R17.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PlateValuesSourceMode {
    #[default]
    PasteGrid,
    ExistingSheet,
}

/// Value-extraction or kinetic reducer strategy for sheet-backed microplate imports (`R17.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PlateSourceReducerKind {
    #[default]
    ValueColumn,
    RowIndex,
    XWindowMean,
    Min,
    Max,
}

/// Strategy for matching rows/columns of a source sheet to physical plate wells (`R17.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PlateMatchWellsKind {
    #[default]
    ByWellId,
    Positional,
}

/// Source mode for plate well roles inside [`ImportReshapeState`] (`R17.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PlateLayoutSourceMode {
    #[default]
    InteractiveGrid,
    LayoutSheet,
}

fn default_plate_source_value_column() -> String {
    String::from("Net Area")
}

/// Interactive state for Plate Map (`96` / `384`-well) and Tidy Long Pivot import reshaping (`QOL-2` / `R17.7`).
/// Severity/tone classification for [`ImportReshapeState::plate_status_message`] (`CB-926`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PlateStatusKind {
    #[default]
    Info,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportReshapeState {
    pub open: bool,
    pub mode: ImportReshapeMode,
    pub title: String,
    pub target_kind: TableKind,
    pub x_title: String,
    pub subtract_blank_mean: bool,
    pub plate_values: Vec<Option<f64>>,
    pub plate_roles: Vec<Value>,
    pub tidy_csv: String,
    pub tidy_delimiter: char,
    pub decimal_separator: char,
    pub x_col: Option<String>,
    pub group_col: String,
    pub replicate_col: Option<String>,
    pub value_col: String,
    pub excluded_col: Option<String>,
    #[serde(default)]
    pub plate_values_source: PlateValuesSourceMode,
    #[serde(default)]
    pub plate_source_sheet_id: Option<String>,
    #[serde(default)]
    pub plate_source_reducer: PlateSourceReducerKind,
    #[serde(default = "default_plate_source_value_column")]
    pub plate_source_value_column: String,
    #[serde(default)]
    pub plate_source_row_index: usize,
    #[serde(default)]
    pub plate_source_x_min: Option<f64>,
    #[serde(default)]
    pub plate_source_x_max: Option<f64>,
    #[serde(default)]
    pub plate_match_wells: PlateMatchWellsKind,
    #[serde(default)]
    pub plate_layout_source: PlateLayoutSourceMode,
    #[serde(default)]
    pub plate_layout_sheet_id: Option<String>,
    #[serde(default)]
    pub plate_x_grid_sheet_id: Option<String>,
    #[serde(default)]
    pub plate_blank_labels: Vec<String>,
    #[serde(default)]
    pub plate_positive_control_labels: Vec<String>,
    #[serde(default)]
    pub plate_template_path: String,
    #[serde(default)]
    pub plate_status_message: Option<(PlateStatusKind, String)>,
}

fn parse_plate_cell_token(tok: &str, preset: &LocalePreset) -> Result<Option<f64>, String> {
    let t = tok.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("na") || t.eq_ignore_ascii_case("null") || t == "-" {
        return Ok(None);
    }
    parse_localized_number_input(t, preset).filter(|v| v.is_finite()).map(Some).ok_or_else(|| format!("invalid plate numeric token `{t}`"))
}

/// Parse delimited or whitespace-separated microplate values using locale decimal rules.
///
/// # Errors
/// Returns a descriptive error string when a non-empty, non-sentinel token is not a finite number.
pub(crate) fn parse_plate_values_text_with_locale(raw: &str, preset: &LocalePreset) -> Result<Vec<Option<f64>>, String> {
    let normalized = if raw.contains('\r') { raw.replace("\r\n", "\n").replace('\r', "\n") } else { raw.to_owned() };
    let mut lines: Vec<&str> = normalized.split('\n').collect();
    // Strip only leading/trailing completely empty lines (without delimiters) caused by outer
    // newlines; preserve leading/trailing tabs (empty corner wells) and interior empty rows (`CB-1835`).
    let leading = lines.iter().take_while(|l| l.is_empty()).count();
    lines.drain(..leading);
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        return Ok(Vec::new());
    }
    let has_delim = lines.iter().any(|l| l.contains('\t') || l.contains(';') || (preset.decimal_separator != ',' && l.contains(',')));
    if !has_delim {
        let mut out = Vec::new();
        for line in lines {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            for cell in trimmed.split_whitespace() {
                out.push(parse_plate_cell_token(cell, preset)?);
            }
        }
        return Ok(out);
    }
    let mut parsed_rows: Vec<Vec<Option<f64>>> = Vec::with_capacity(lines.len());
    let mut max_cols = 0usize;
    for line in lines {
        if line.is_empty() {
            parsed_rows.push(Vec::new());
            continue;
        }
        let split_iter: Box<dyn Iterator<Item = &str>> =
            if preset.decimal_separator == ',' { Box::new(line.split(['\t', ';'])) } else { Box::new(line.split([',', '\t', ';'])) };
        let mut row = Vec::new();
        for cell in split_iter {
            row.push(parse_plate_cell_token(cell, preset)?);
        }
        max_cols = max_cols.max(row.len());
        parsed_rows.push(row);
    }
    let mut out = Vec::with_capacity(parsed_rows.len().saturating_mul(max_cols.max(1)));
    for mut row in parsed_rows {
        if row.is_empty() && max_cols > 0 {
            row.resize(max_cols, None);
        }
        out.extend(row);
    }
    Ok(out)
}

impl Default for ImportReshapeState {
    fn default() -> Self {
        Self {
            open: false,
            mode: ImportReshapeMode::Plate96,
            title: String::from("Reshaped Import"),
            target_kind: TableKind::Grouped,
            x_title: String::from("Concentration"),
            subtract_blank_mean: false,
            plate_values: Vec::new(),
            plate_roles: Vec::new(),
            tidy_csv: String::new(),
            tidy_delimiter: ',',
            decimal_separator: '.',
            x_col: None,
            group_col: String::from("Group"),
            replicate_col: None,
            value_col: String::from("Value"),
            excluded_col: None,
            plate_values_source: PlateValuesSourceMode::PasteGrid,
            plate_source_sheet_id: None,
            plate_source_reducer: PlateSourceReducerKind::ValueColumn,
            plate_source_value_column: default_plate_source_value_column(),
            plate_source_row_index: 0,
            plate_source_x_min: None,
            plate_source_x_max: None,
            plate_match_wells: PlateMatchWellsKind::ByWellId,
            plate_layout_source: PlateLayoutSourceMode::InteractiveGrid,
            plate_layout_sheet_id: None,
            plate_x_grid_sheet_id: None,
            plate_blank_labels: Vec::new(),
            plate_positive_control_labels: Vec::new(),
            plate_template_path: String::new(),
            plate_status_message: None,
        }
    }
}

impl ImportReshapeState {
    fn effective_plate_locale_preset(&self, preset: &LocalePreset) -> LocalePreset {
        let mut effective = preset.clone();
        if self.decimal_separator == ',' || self.decimal_separator == '.' {
            effective.decimal_separator = self.decimal_separator;
            if effective.thousands_separator == Some(effective.decimal_separator) {
                effective.thousands_separator = None;
            }
        }
        effective
    }

    /// Format [`Self::plate_values`] as a locale-safe text buffer that round-trips through
    /// [`Self::parse_plate_values_text`] under both dot- and comma-decimal locales (`CB-1568`).
    #[must_use]
    pub fn format_plate_values_text(&self, preset: &LocalePreset) -> String {
        let effective = self.effective_plate_locale_preset(preset);
        let sep = if effective.decimal_separator == ',' { "; " } else { ", " };
        self.plate_values
            .iter()
            .map(|v| {
                v.map_or_else(
                    || String::from("NA"),
                    |n| {
                        let raw = format!("{n}");
                        if effective.decimal_separator == ',' { raw.replace('.', ",") } else { raw }
                    },
                )
            })
            .collect::<Vec<_>>()
            .join(sep)
    }

    /// Parse pasted delimited or whitespace-separated well values using locale decimal rules.
    ///
    /// # Errors
    /// Returns a descriptive error string when a token is not a finite number or sentinel.
    pub fn parse_plate_values_text(&self, raw: &str, preset: &LocalePreset) -> Result<Vec<Option<f64>>, String> {
        let effective = self.effective_plate_locale_preset(preset);
        parse_plate_values_text_with_locale(raw, &effective)
    }

    /// Build the engine [`ToolCommandIntent`] (`table.importPlateMap` or `table.importTidyLong`).
    ///
    /// # Errors
    /// Returns a descriptive message when plate geometry dimensions or tidy column mappings are incomplete.
    pub fn build_import_intent(&self) -> Result<ToolCommandIntent, String> {
        let title = if self.title.trim().is_empty() { "Reshaped Import" } else { self.title.trim() };
        let target_kind = match self.target_kind {
            TableKind::Column | TableKind::Grouped | TableKind::Xy | TableKind::MultipleVariables => self.target_kind.as_wire_name(),
            _ => TableKind::Grouped.as_wire_name(),
        };
        match self.mode {
            ImportReshapeMode::Plate96 | ImportReshapeMode::Plate384 => {
                let (geom_label, expected_wells) = match self.mode {
                    ImportReshapeMode::Plate96 => ("Wells96", 96usize),
                    ImportReshapeMode::Plate384 => ("Wells384", 384usize),
                    ImportReshapeMode::TidyLongPivot => ("Wells96", 96usize),
                };
                let mut params = serde_json::Map::new();
                params.insert(String::from("title"), json!(title));
                params.insert(String::from("geometry"), json!(geom_label));
                params.insert(String::from("x_title"), json!(self.x_title));
                params.insert(String::from("target_kind"), json!(target_kind));
                params.insert(String::from("subtract_blank_mean"), json!(self.subtract_blank_mean));

                match self.plate_values_source {
                    PlateValuesSourceMode::PasteGrid => {
                        if self.plate_values.len() != expected_wells {
                            return Err(format!("expected {expected_wells} well values for {geom_label}, got {}", self.plate_values.len()));
                        }
                        if let Some((idx, _)) = self.plate_values.iter().enumerate().find(|(_, v)| v.is_some_and(|x| !x.is_finite())) {
                            return Err(format!("plate value at well index {} must be finite", idx + 1));
                        }
                        params.insert(String::from("values"), json!(self.plate_values));
                    }
                    PlateValuesSourceMode::ExistingSheet => {
                        let sheet_id = self
                            .plate_source_sheet_id
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| String::from("select an existing Data or AUC Result sheet first"))?;
                        let mut src = serde_json::Map::new();
                        src.insert(String::from("sheet_id"), json!(sheet_id));
                        let match_wire = match self.plate_match_wells {
                            PlateMatchWellsKind::ByWellId => "by_well_id",
                            PlateMatchWellsKind::Positional => "positional",
                        };
                        src.insert(String::from("match_wells"), json!(match_wire));
                        match self.plate_source_reducer {
                            PlateSourceReducerKind::ValueColumn => {
                                let vc = self.plate_source_value_column.trim();
                                if vc.is_empty() {
                                    return Err(String::from("enter a value column name (for example `Net Area`)"));
                                }
                                src.insert(String::from("value_column"), json!(vc));
                            }
                            PlateSourceReducerKind::RowIndex => {
                                src.insert(String::from("reducer"), json!({ "row_index": self.plate_source_row_index }));
                            }
                            PlateSourceReducerKind::XWindowMean => {
                                let lo = self
                                    .plate_source_x_min
                                    .filter(|v| v.is_finite())
                                    .ok_or_else(|| String::from("X window mean requires a finite X min"))?;
                                let hi = self
                                    .plate_source_x_max
                                    .filter(|v| v.is_finite())
                                    .ok_or_else(|| String::from("X window mean requires a finite X max"))?;
                                if lo > hi {
                                    return Err(format!("X window mean requires X min ({lo}) <= X max ({hi})"));
                                }
                                src.insert(String::from("reducer"), json!({ "x_window_mean": { "x_min": lo, "x_max": hi } }));
                            }
                            PlateSourceReducerKind::Min => {
                                src.insert(String::from("reducer"), json!("min"));
                            }
                            PlateSourceReducerKind::Max => {
                                src.insert(String::from("reducer"), json!("max"));
                            }
                        }
                        params.insert(String::from("source"), Value::Object(src));
                    }
                }

                match self.plate_layout_source {
                    PlateLayoutSourceMode::InteractiveGrid => {
                        if self.plate_roles.len() != expected_wells {
                            return Err(format!("expected {expected_wells} well roles for {geom_label}, got {}", self.plate_roles.len()));
                        }
                        params.insert(String::from("roles"), json!(self.plate_roles));
                    }
                    PlateLayoutSourceMode::LayoutSheet => {
                        let layout_id = self
                            .plate_layout_sheet_id
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| String::from("select a layout sheet first"))?;
                        params.insert(String::from("layout_sheet_id"), json!(layout_id));
                        if let Some(x_id) = self.plate_x_grid_sheet_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                            params.insert(String::from("x_grid_sheet_id"), json!(x_id));
                        }
                        if !self.plate_blank_labels.is_empty() {
                            params.insert(String::from("blank_labels"), json!(self.plate_blank_labels));
                        }
                        if !self.plate_positive_control_labels.is_empty() {
                            params.insert(String::from("positive_control_labels"), json!(self.plate_positive_control_labels));
                        }
                    }
                }
                Ok(ToolCommandIntent::new("table.importPlateMap", Value::Object(params)))
            }
            ImportReshapeMode::TidyLongPivot => {
                if self.tidy_csv.trim().is_empty() {
                    return Err(String::from("tidy CSV payload cannot be empty"));
                }
                if self.group_col.trim().is_empty() || self.value_col.trim().is_empty() {
                    return Err(String::from("tidy long mapping requires both `group_col` and `value_col`"));
                }
                let mut mapping = serde_json::Map::new();
                mapping.insert(String::from("group_col"), Value::String(self.group_col.clone()));
                mapping.insert(String::from("value_col"), Value::String(self.value_col.clone()));
                if let Some(x) = &self.x_col
                    && !x.trim().is_empty()
                {
                    mapping.insert(String::from("x_col"), Value::String(x.clone()));
                }
                if let Some(rep) = &self.replicate_col
                    && !rep.trim().is_empty()
                {
                    mapping.insert(String::from("replicate_col"), Value::String(rep.clone()));
                }
                if let Some(excl) = &self.excluded_col
                    && !excl.trim().is_empty()
                {
                    mapping.insert(String::from("excluded_col"), Value::String(excl.clone()));
                }
                Ok(ToolCommandIntent::new(
                    "table.importTidyLong",
                    json!({
                        "title": title,
                        "csv": self.tidy_csv,
                        "delimiter": self.tidy_delimiter.to_string(),
                        "decimal_sep": if self.decimal_separator == ',' { "," } else { "." },
                        "mapping": Value::Object(mapping),
                        "target_kind": target_kind,
                    }),
                ))
            }
        }
    }
}

/// Hand off from the unified spreadsheet preview into the interactive Plate Map Editor (`R10.38`).
pub fn open_plate_map_editor_from_import_preview(app: &mut UiApp) {
    if let Some((vals, is_384)) = app.grid.import.extract_plate_values_for_editor() {
        app.grid.import_reshape.mode = if is_384 { ImportReshapeMode::Plate384 } else { ImportReshapeMode::Plate96 };
        app.grid.import_reshape.plate_values = vals;
        let expected = if is_384 { 384 } else { 96 };
        if app.grid.import_reshape.plate_roles.len() != expected {
            // Never silently assign Row A as Blank (`CB-1834`).
            app.grid.import_reshape.plate_roles = crate::egui_shell::import_wizard::default_plate_roles(is_384, false);
        }
        let stem = app.grid.import.default_title_stem();
        if !stem.is_empty() {
            app.grid.import_reshape.title = stem;
        }
        app.grid.import_reshape.plate_status_message = None;
    } else if app.grid.import.has_loaded_source() {
        app.grid.import_reshape.plate_values.clear();
        app.grid.import_reshape.plate_status_message =
            Some((PlateStatusKind::Error, String::from("Loaded table does not fit a 96-well (<=8x12) or 384-well (<=16x24) plate shape.")));
    }
    app.canvas_dialogs.open_import_reshape();
    app.sync_views();
}

#[cfg(test)]
mod tests {
    use super::ImportReshapeState;
    use crate::i18n::LocalePreset;

    #[test]
    fn cb_1568_plate_values_format_roundtrips_under_decimal_comma_and_dot_locales() {
        let values = vec![Some(1.5), None, Some(3.25), Some(1234.5)];

        let en = LocalePreset::for_locale("en");
        let mut st_en = ImportReshapeState { plate_values: values.clone(), decimal_separator: en.decimal_separator, ..Default::default() };
        let text_en = st_en.format_plate_values_text(&en);
        assert_eq!(text_en, "1.5, NA, 3.25, 1234.5");
        assert_eq!(st_en.parse_plate_values_text(&text_en, &en).unwrap(), values);

        let de = LocalePreset::for_locale("de");
        st_en.decimal_separator = de.decimal_separator;
        let text_de = st_en.format_plate_values_text(&de);
        assert_eq!(text_de, "1,5; NA; 3,25; 1234,5");
        assert_eq!(st_en.parse_plate_values_text(&text_de, &de).unwrap(), values);
    }
}
