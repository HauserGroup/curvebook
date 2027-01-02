use curvebook_doc::{
    Cell, CellValue, DataSetColumn, DataSheet, MultipleVariablesTable, NestedTable, PartsOfWholeTable, SubcolumnMode, SurvivalTable, TableArchetype,
    XColumnMode, XyTable,
};
use serde::{Deserialize, Serialize};

use crate::error::FormatError;

use super::{CountingCsvSink, CsvOptions, CsvSink, CsvStreamWriter};

/// Representation of excluded cells when exporting delimited CSV/TSV text (`EW-A04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExcludedExportMode {
    /// Default backwards-compatible mode: trailing `*` for numbers and `[excluded]:...` for text.
    #[default]
    Marked,
    /// Emit excluded cells as empty delimited fields for clean downstream import without markers.
    Blank,
    /// Emit excluded cells as raw full-precision underlying numbers or text without markers.
    #[serde(alias = "plain")]
    PlainValue,
}

impl ExcludedExportMode {
    /// Canonical lowercase snake_case wire label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Marked => "marked",
            Self::Blank => "blank",
            Self::PlainValue => "plain_value",
        }
    }

    /// Parse a CLI/wire string into an [`ExcludedExportMode`].
    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "marked" => Some(Self::Marked),
            "blank" => Some(Self::Blank),
            "plain_value" | "plain-value" | "plain" | "plainvalue" => Some(Self::PlainValue),
            _ => None,
        }
    }

    /// Return `true` when `self` is the default [`Self::Marked`] variant.
    #[must_use]
    pub const fn is_marked(&self) -> bool {
        matches!(self, Self::Marked)
    }

    /// Return `true` when `self` omits exclusion markers (`Blank` or `PlainValue`).
    #[must_use]
    pub const fn omits_exclusion_flags(&self) -> bool {
        !self.is_marked()
    }
}

pub(super) const fn default_true() -> bool {
    true
}

pub(super) const fn is_true(v: &bool) -> bool {
    *v
}

/// Count cells marked `excluded = true` across a [`DataSheet`].
#[must_use]
pub fn count_excluded_cells(sheet: &DataSheet) -> usize {
    fn count_grid(grid: &[Vec<Cell>]) -> usize {
        grid.iter().flat_map(|row| row.iter()).filter(|c| c.excluded).count()
    }
    fn count_dataset_slice(data_sets: &[DataSetColumn]) -> usize {
        data_sets.iter().map(|ds| count_grid(&ds.cells)).sum()
    }
    match &sheet.archetype {
        TableArchetype::Xy(t) => {
            let x_count = if matches!(t.x_mode, XColumnMode::GeneratedSequence { .. }) { 0 } else { count_grid(&t.x_cells) };
            x_count.saturating_add(count_dataset_slice(&t.data_sets))
        }
        TableArchetype::Column(t) => count_dataset_slice(&t.data_sets),
        TableArchetype::Grouped(t) => count_dataset_slice(&t.data_sets),
        TableArchetype::Contingency(t) => count_dataset_slice(&t.data_sets),
        TableArchetype::Survival(t) => t.times.iter().filter(|c| c.excluded).count().saturating_add(count_dataset_slice(&t.cohorts)),
        TableArchetype::PartsOfWhole(t) => count_dataset_slice(&t.data_sets),
        TableArchetype::MultipleVariables(t) => t.variables.iter().flat_map(|v| v.cells.iter()).filter(|c| c.excluded).count(),
        TableArchetype::Nested(t) => t.groups.iter().map(|g| count_grid(&g.cells)).sum(),
    }
}

/// Format a [`Cell`] back to an unquoted delimited field string.
#[must_use]
pub fn format_cell_token(cell: &Cell, opts: &CsvOptions) -> String {
    if cell.excluded && opts.excluded_mode == ExcludedExportMode::Blank {
        return String::new();
    }
    let mut out = match &cell.value {
        CellValue::Empty => String::new(),
        CellValue::Number(v) if v.is_finite() => {
            let clean = if *v == 0.0 { 0.0 } else { *v };
            let mut s = format!("{clean}");
            if opts.decimal_separator == ',' {
                s = s.replace('.', ",");
            }
            s
        }
        CellValue::Number(_) => String::new(),
        CellValue::Text(s) => s.clone(),
    };
    if cell.excluded && opts.excluded_mode == ExcludedExportMode::Marked && opts.parse_asterisk_exclusions {
        out.push('*');
    }
    out
}

/// Format a 2D [`Cell`] grid as delimited CSV/TSV text using the same lossless cell escaping
/// as [`export_datasheet_to_csv`] (quoting ambiguous active text, encoding excluded text with
/// `[excluded]:...`, escaping active text with `[text]:...`, and marking excluded empty cells).
#[must_use]
pub fn format_cell_grid_delimited(grid: &[Vec<Cell>], opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let mut writer = CsvStreamWriter::with_estimated_cells(grid.len(), grid.first().map_or(0, Vec::len), opts, neutralize_formulas);
    for row in grid {
        writer.start_row();
        for cell in row {
            writer.write_cell(cell);
        }
    }
    writer.finish()
}

/// Export a [`DataSheet`] into RFC-4180 CSV/TSV text, preserving headers, titles, and `*` exclusions.
pub fn export_datasheet_to_csv(sheet: &DataSheet, opts: &CsvOptions) -> Result<String, FormatError> {
    export_datasheet_to_csv_with_neutralization(sheet, opts, true)
}

/// Measure the exact UTF-8 byte length that [`export_datasheet_to_csv`] would emit for `sheet`
/// without allocating the serialized CSV output string (`CB-1198`).
pub fn measure_datasheet_csv_bytes(sheet: &DataSheet, opts: &CsvOptions) -> Result<u64, FormatError> {
    sheet.archetype.validate()?;
    let mut writer = CsvStreamWriter::with_sink(CountingCsvSink::default(), opts, true);
    write_datasheet_csv_into(&mut writer, sheet);
    Ok(writer.finish().bytes())
}

/// Export a [`DataSheet`] into RFC-4180 CSV/TSV text with configurable spreadsheet formula neutralization.
pub fn export_datasheet_to_csv_with_neutralization(sheet: &DataSheet, opts: &CsvOptions, neutralize_formulas: bool) -> Result<String, FormatError> {
    sheet.archetype.validate()?;
    let (row_count, total_cols) = estimate_csv_grid_dims(&sheet.archetype);
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);
    write_datasheet_csv_into(&mut writer, sheet);
    Ok(writer.finish())
}

fn estimate_csv_grid_dims(archetype: &TableArchetype) -> (usize, usize) {
    match archetype {
        TableArchetype::Xy(t) => {
            let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
            let x_cols = if matches!(t.x_mode, XColumnMode::GeneratedSequence { .. }) { 1 } else { t.x_mode.subcolumn_count() };
            let y_cols: usize = t.data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
            (t.row_count(), usize::from(include_row_titles) + x_cols + y_cols)
        }
        TableArchetype::Column(t) => {
            let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
            let data_cols: usize = t.data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
            (t.row_count(), usize::from(include_row_titles) + data_cols)
        }
        TableArchetype::Grouped(t) => {
            let include_row_titles = t.row_titles.iter().any(|s| !s.is_empty());
            let data_cols: usize = t.data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
            (t.row_count(), usize::from(include_row_titles) + data_cols)
        }
        TableArchetype::Contingency(t) => {
            let include_row_titles = t.row_titles.iter().any(|s| !s.is_empty());
            let data_cols: usize = t.data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
            (t.row_count(), usize::from(include_row_titles) + data_cols)
        }
        TableArchetype::Survival(t) => {
            let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
            let cohort_cols: usize = t.cohorts.iter().map(DataSetColumn::subcolumn_count).sum();
            (t.row_count(), usize::from(include_row_titles) + 1 + cohort_cols)
        }
        TableArchetype::PartsOfWhole(t) => {
            let data_cols: usize = t.data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
            (t.row_count(), 1 + data_cols)
        }
        TableArchetype::MultipleVariables(t) => {
            let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
            (t.row_count(), usize::from(include_row_titles) + t.variables.len())
        }
        TableArchetype::Nested(t) => {
            let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
            let group_cols: usize = t.groups.iter().map(|g| g.biological_unit_count().max(g.subcolumn_titles.len())).sum();
            (t.row_count(), usize::from(include_row_titles) + group_cols)
        }
    }
}

fn write_datasheet_csv_into<W: CsvSink>(writer: &mut CsvStreamWriter<'_, W>, sheet: &DataSheet) {
    match &sheet.archetype {
        TableArchetype::Xy(t) => write_xy_csv(writer, t),
        TableArchetype::Column(t) => write_dataset_table_csv(
            writer,
            &DatasetCsvExportSpec {
                row_title_header: "Row Title",
                include_row_titles: t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty()),
                row_titles: &t.row_titles,
                data_sets: &t.data_sets,
                mode: t.subcolumn_mode,
                row_count: t.row_count(),
            },
        ),
        TableArchetype::Grouped(t) => write_dataset_table_csv(
            writer,
            &DatasetCsvExportSpec {
                row_title_header: &t.row_factor_title,
                include_row_titles: t.row_titles.iter().any(|s| !s.is_empty()),
                row_titles: &t.row_titles,
                data_sets: &t.data_sets,
                mode: t.subcolumn_mode,
                row_count: t.row_count(),
            },
        ),
        TableArchetype::Contingency(t) => write_dataset_table_csv(
            writer,
            &DatasetCsvExportSpec {
                row_title_header: &t.row_factor_title,
                include_row_titles: t.row_titles.iter().any(|s| !s.is_empty()),
                row_titles: &t.row_titles,
                data_sets: &t.data_sets,
                mode: SubcolumnMode::Single,
                row_count: t.row_count(),
            },
        ),
        TableArchetype::Survival(t) => write_survival_csv(writer, t),
        TableArchetype::PartsOfWhole(t) => write_parts_of_whole_csv(writer, t),
        TableArchetype::MultipleVariables(t) => write_multivar_csv(writer, t),
        TableArchetype::Nested(t) => write_nested_csv(writer, t),
    }
}

fn write_xy_csv<W: CsvSink>(writer: &mut CsvStreamWriter<'_, W>, t: &XyTable) {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let is_gen_seq = matches!(t.x_mode, XColumnMode::GeneratedSequence { .. });
    let row_count = t.row_count();

    if writer.include_column_titles() {
        writer.start_row();
        if include_row_titles {
            writer.write_header("Row Title");
        }
        if is_gen_seq {
            writer.write_header(&t.x_title);
        } else {
            let x_subs = t.x_mode.subcolumn_count();
            match t.x_mode {
                XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode.is_pre_summarized() => {
                    let sub_labels = subcolumn_mode.subcolumn_labels();
                    for s in 0..x_subs {
                        let suffix = sub_labels.get(s).map(String::as_str).unwrap_or("X");
                        writer.write_header_with_suffix(&t.x_title, suffix);
                    }
                }
                _ => {
                    for s in 0..x_subs {
                        if s == 0 {
                            writer.write_header(&t.x_title);
                        } else {
                            let raw = format!("{}:{}", t.x_title, s + 1);
                            writer.write_header(&raw);
                        }
                    }
                }
            }
        }
        write_dataset_headers(writer, &t.data_sets, t.y_subcolumn_mode);
    }

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        if is_gen_seq {
            let cell = t.materialized_x_cell_at(r);
            writer.write_cell(&cell);
        } else {
            let x_subs = t.x_mode.subcolumn_count();
            for s in 0..x_subs {
                if let Some(cell) = t.x_cells.get(r).and_then(|subs| subs.get(s)) {
                    writer.write_cell(cell);
                } else if let Some(v) = t.x_value_at(r) {
                    writer.write_number_cell(v, false);
                } else {
                    writer.write_empty_cell();
                }
            }
        }
        write_dataset_row(writer, &t.data_sets, r);
    }
}

struct DatasetCsvExportSpec<'a> {
    row_title_header: &'a str,
    include_row_titles: bool,
    row_titles: &'a [String],
    data_sets: &'a [DataSetColumn],
    mode: SubcolumnMode,
    row_count: usize,
}

fn write_dataset_table_csv<W: CsvSink>(writer: &mut CsvStreamWriter<'_, W>, spec: &DatasetCsvExportSpec<'_>) {
    let DatasetCsvExportSpec { row_title_header, include_row_titles, row_titles, data_sets, mode, row_count } = *spec;

    if writer.include_column_titles() {
        writer.start_row();
        if include_row_titles {
            writer.write_header(row_title_header);
        }
        write_dataset_headers(writer, data_sets, mode);
    }

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        write_dataset_row(writer, data_sets, r);
    }
}

fn write_survival_csv<W: CsvSink>(writer: &mut CsvStreamWriter<'_, W>, t: &SurvivalTable) {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let row_count = t.row_count();

    if writer.include_column_titles() {
        writer.start_row();
        if include_row_titles {
            writer.write_header("Row Title");
        }
        writer.write_header(&t.time_title);
        write_dataset_headers(writer, &t.cohorts, SubcolumnMode::Single);
    }

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        match t.times.get(r) {
            Some(cell) => writer.write_cell(cell),
            None => writer.write_empty_cell(),
        }
        write_dataset_row(writer, &t.cohorts, r);
    }
}

fn write_parts_of_whole_csv<W: CsvSink>(writer: &mut CsvStreamWriter<'_, W>, t: &PartsOfWholeTable) {
    let row_count = t.row_count();

    if writer.include_column_titles() {
        writer.start_row();
        writer.write_header("Slice");
        write_dataset_headers(writer, &t.data_sets, SubcolumnMode::Single);
    }

    for r in 0..row_count {
        writer.start_row();
        writer.write_label(t.slice_labels.get(r).map(String::as_str).unwrap_or(""));
        write_dataset_row(writer, &t.data_sets, r);
    }
}

fn write_multivar_csv<W: CsvSink>(writer: &mut CsvStreamWriter<'_, W>, t: &MultipleVariablesTable) {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let row_count = t.row_count();

    if writer.include_column_titles() {
        writer.start_row();
        if include_row_titles {
            writer.write_header("Row Title");
        }
        for var in &t.variables {
            writer.write_header(&var.title);
        }
    }

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        for var in &t.variables {
            match var.cells.get(r) {
                Some(cell) => writer.write_cell(cell),
                None => writer.write_empty_cell(),
            }
        }
    }
}

fn write_nested_subcolumn_header<W: CsvSink>(writer: &mut CsvStreamWriter<'_, W>, group_title: &str, sub_title: &str, s_idx: usize) {
    let raw_prefix = format!("{group_title}:");
    if let Some(rest) = sub_title.strip_prefix(&raw_prefix)
        && !rest.trim().is_empty()
    {
        writer.write_header(sub_title);
        return;
    }
    let trimmed_group = group_title.trim();
    if trimmed_group.is_empty() {
        writer.write_header(sub_title);
        return;
    }
    let trimmed_prefix = format!("{trimmed_group}:");
    let trimmed_sub = sub_title.trim();
    if let Some(rest) = trimmed_sub.strip_prefix(&trimmed_prefix) {
        if rest.trim().is_empty() {
            writer.write_header(&format!("{trimmed_prefix}{}", s_idx + 1));
        } else {
            writer.write_header(trimmed_sub);
        }
        return;
    }
    let effective_sub = if trimmed_sub.is_empty() { format!("{}", s_idx + 1) } else { trimmed_sub.to_owned() };
    writer.write_header(&format!("{trimmed_prefix}{effective_sub}"));
}

fn write_nested_csv<W: CsvSink>(writer: &mut CsvStreamWriter<'_, W>, t: &NestedTable) {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let row_count = t.row_count();

    if writer.include_column_titles() {
        writer.start_row();
        if include_row_titles {
            writer.write_header("Row Title");
        }
        for g in &t.groups {
            for (s_idx, sub_title) in g.subcolumn_titles.iter().enumerate() {
                write_nested_subcolumn_header(writer, &g.title, sub_title, s_idx);
            }
        }
    }

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        for g in &t.groups {
            for s in 0..g.biological_unit_count() {
                match g.cells.get(r).and_then(|subs| subs.get(s)) {
                    Some(cell) => writer.write_cell(cell),
                    None => writer.write_empty_cell(),
                }
            }
        }
    }
}

fn write_dataset_headers<W: CsvSink>(writer: &mut CsvStreamWriter<'_, W>, data_sets: &[DataSetColumn], mode: SubcolumnMode) {
    let sub_labels = mode.subcolumn_labels();
    let subs = mode.subcolumn_count();
    for ds in data_sets {
        if subs <= 1 {
            writer.write_header(&ds.title);
        } else {
            for idx in 0..subs {
                let suffix = sub_labels.get(idx).map(String::as_str).unwrap_or("Y");
                writer.write_header_with_suffix(&ds.title, suffix);
            }
        }
    }
}

fn write_dataset_row<W: CsvSink>(writer: &mut CsvStreamWriter<'_, W>, data_sets: &[DataSetColumn], r: usize) {
    for ds in data_sets {
        let subs = ds.subcolumn_count();
        for s in 0..subs {
            match ds.cell(r, s) {
                Some(cell) => writer.write_cell(cell),
                None => writer.write_empty_cell(),
            }
        }
    }
}
