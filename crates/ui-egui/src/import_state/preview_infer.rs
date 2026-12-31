//! Spreadsheet preview-table materialization, `.xlsx` header/grid extraction, and delimited type inference (`CB-650`).

use curvebook_doc::{
    Cell, CellCoord, CellValue, DataSheet, ImportFilterSpec, SheetCellRange, SubcolumnMode, TableArchetype, TableKind, VariableColumn, VariableRole,
    XColumnMode, default_column_label,
};
use curvebook_format::{CsvOptions, ImportWarning, XlsxImportOptions, import_xlsx_bytes_with_options, parse_delimited_records};

use super::SpreadsheetPreviewTable;
use super::delimited::{MAX_PREVIEW_PARSE_BYTES, MAX_PREVIEW_PARSE_ROWS, slice_delimited_preview_prefix};
use crate::grid_view::{format_cell_display, total_flat_data_subcolumns};
use crate::i18n::LocalePreset;

/// Canonical parameter string accepted by `table.importXlsx`, `table.importCsv`, and `sheet.createData`.
#[must_use]
pub const fn table_kind_param_name(kind: TableKind) -> &'static str {
    match kind {
        TableKind::Xy => "xy",
        TableKind::Column => "column",
        TableKind::Grouped => "grouped",
        TableKind::Contingency => "contingency",
        TableKind::Survival => "survival",
        TableKind::PartsOfWhole => "parts_of_whole",
        TableKind::MultipleVariables => "multiple_variables",
        TableKind::Nested => "nested",
    }
}

/// Convert any [`DataSheet`] into a bounded [`SpreadsheetPreviewTable`] reflecting exact headers,
/// row titles, X/Time columns, and formatted cells.
#[must_use]
pub fn datasheet_to_preview_table(ds: &DataSheet, max_rows: usize, max_cols: usize) -> SpreadsheetPreviewTable {
    let preset = LocalePreset::for_locale("en");
    let total_rows = ds.archetype.row_count();
    let shown_rows = total_rows.min(max_rows);
    let (mut headers, mut rows) = match &ds.archetype {
        TableArchetype::Xy(t) => preview_xy_table(t, shown_rows, &preset),
        TableArchetype::Column(t) => preview_dataset_table(&t.row_titles, false, SubcolumnMode::Single, &t.data_sets, shown_rows, &preset),
        TableArchetype::Grouped(t) => preview_dataset_table(&t.row_titles, false, t.subcolumn_mode, &t.data_sets, shown_rows, &preset),
        TableArchetype::Contingency(t) => preview_dataset_table(&t.row_titles, false, SubcolumnMode::Single, &t.data_sets, shown_rows, &preset),
        TableArchetype::Survival(t) => preview_survival_table(t, shown_rows, &preset),
        TableArchetype::PartsOfWhole(t) => preview_dataset_table(&t.slice_labels, false, SubcolumnMode::Single, &t.data_sets, shown_rows, &preset),
        TableArchetype::MultipleVariables(t) => preview_mv_table(t, shown_rows, &preset),
        TableArchetype::Nested(t) => preview_nested_table(t, shown_rows, &preset),
    };

    let has_rt = match &ds.archetype {
        TableArchetype::Xy(t) => t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty()),
        TableArchetype::Column(t) => t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty()),
        TableArchetype::Grouped(t) => t.row_titles.iter().any(|s| !s.trim().is_empty()),
        TableArchetype::Contingency(t) => t.row_titles.iter().any(|s| !s.trim().is_empty()),
        TableArchetype::PartsOfWhole(t) => t.slice_labels.iter().any(|s| !s.trim().is_empty()),
        TableArchetype::Survival(t) => t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty()),
        TableArchetype::MultipleVariables(t) => t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty()),
        TableArchetype::Nested(t) => t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty()),
    };
    let column_data_start = usize::from(has_rt);
    let mut meta = compute_column_roles_and_issues(ds, headers.len(), shown_rows, column_data_start);

    let total_cols = headers.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let truncated_cols = total_cols > max_cols;
    if truncated_cols {
        headers.truncate(max_cols);
        meta.roles.truncate(max_cols);
        meta.inferred.truncate(max_cols);
        meta.counts.truncate(max_cols);
        for row in &mut rows {
            row.truncate(max_cols);
        }
        for row in &mut meta.malformed {
            row.truncate(max_cols);
        }
    }

    SpreadsheetPreviewTable {
        sheet_title: ds.title.clone(),
        resolved_kind: Some(ds.archetype.kind()),
        headers,
        rows,
        column_data_start,
        column_roles: meta.roles,
        column_role_inferred: meta.inferred,
        column_non_numeric_counts: meta.counts,
        malformed_cells: meta.malformed,
        total_rows,
        total_cols,
        truncated_rows: total_rows > max_rows,
        truncated_cols,
        emitted_sheet_count: 1,
        emitted_sheet_titles: vec![ds.title.clone()],
        preamble_entry_count: 0,
    }
}

struct PreviewColumnMeta {
    roles: Vec<Option<VariableRole>>,
    inferred: Vec<bool>,
    counts: Vec<usize>,
    malformed: Vec<Vec<bool>>,
}

fn infer_role_from_cells(cells: &[Cell]) -> VariableRole {
    let Ok(mut probe) = VariableColumn::new("", 0) else {
        return VariableRole::Continuous;
    };
    probe.cells = cells.to_vec().into();
    probe.refresh_inferred_role();
    probe.role
}

fn is_non_numeric_active_text(cell: &Cell) -> bool {
    !cell.excluded && matches!(&cell.value, CellValue::Text(s) if !s.trim().is_empty())
}

fn collect_non_mv_columns(ds: &DataSheet, total_rows: usize) -> Vec<Vec<Cell>> {
    let mut cols: Vec<Vec<Cell>> = Vec::new();
    match &ds.archetype {
        TableArchetype::Xy(t) => {
            let is_gen_x = matches!(t.x_mode, XColumnMode::GeneratedSequence { .. });
            let x_subs = if is_gen_x { 1 } else { t.x_mode.subcolumn_count().max(1) };
            for sx in 0..x_subs {
                let mut col = Vec::with_capacity(total_rows);
                for r in 0..total_rows {
                    let c = if is_gen_x && sx == 0 {
                        t.materialized_x_cell_at(r)
                    } else {
                        t.x_cells.get(r).and_then(|subs| subs.get(sx)).cloned().unwrap_or_default()
                    };
                    col.push(c);
                }
                cols.push(col);
            }
            for ds_col in &t.data_sets {
                for s in 0..ds_col.subcolumn_count().max(1) {
                    cols.push((0..total_rows).map(|r| ds_col.cell(r, s).cloned().unwrap_or_default()).collect());
                }
            }
        }
        TableArchetype::Column(t) => {
            for ds_col in &t.data_sets {
                for s in 0..ds_col.subcolumn_count().max(1) {
                    cols.push((0..total_rows).map(|r| ds_col.cell(r, s).cloned().unwrap_or_default()).collect());
                }
            }
        }
        TableArchetype::Grouped(t) => {
            for ds_col in &t.data_sets {
                for s in 0..ds_col.subcolumn_count().max(1) {
                    cols.push((0..total_rows).map(|r| ds_col.cell(r, s).cloned().unwrap_or_default()).collect());
                }
            }
        }
        TableArchetype::Contingency(t) => {
            for ds_col in &t.data_sets {
                for s in 0..ds_col.subcolumn_count().max(1) {
                    cols.push((0..total_rows).map(|r| ds_col.cell(r, s).cloned().unwrap_or_default()).collect());
                }
            }
        }
        TableArchetype::PartsOfWhole(t) => {
            for ds_col in &t.data_sets {
                for s in 0..ds_col.subcolumn_count().max(1) {
                    cols.push((0..total_rows).map(|r| ds_col.cell(r, s).cloned().unwrap_or_default()).collect());
                }
            }
        }
        TableArchetype::Survival(t) => {
            cols.push((0..total_rows).map(|r| t.times.get(r).cloned().unwrap_or_default()).collect());
            for ds_col in &t.cohorts {
                for s in 0..ds_col.subcolumn_count().max(1) {
                    cols.push((0..total_rows).map(|r| ds_col.cell(r, s).cloned().unwrap_or_default()).collect());
                }
            }
        }
        TableArchetype::Nested(t) => {
            for grp in &t.groups {
                for s in 0..grp.biological_unit_count() {
                    cols.push((0..total_rows).map(|r| grp.cells.get(r).and_then(|subs| subs.get(s)).cloned().unwrap_or_default()).collect());
                }
            }
        }
        TableArchetype::MultipleVariables(_) => {}
    }
    cols
}

fn flag_non_numeric_cells(cells: &[Cell], col_pos: usize, malformed: &mut [Vec<bool>]) -> usize {
    let mut bad = 0_usize;
    for (r, cell) in cells.iter().enumerate() {
        if is_non_numeric_active_text(cell) {
            bad = bad.saturating_add(1);
            if let Some(flag) = malformed.get_mut(r).and_then(|row| row.get_mut(col_pos)) {
                *flag = true;
            }
        }
    }
    bad
}

fn is_numeric_like_text(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || curvebook_doc::is_leading_zero_integer_token(trimmed, true) {
        return false;
    }
    curvebook_doc::parse_import_number(trimmed, '.', None).is_some() || curvebook_doc::parse_import_number(trimmed, ',', None).is_some()
}

fn flag_mixed_inferred_numeric_typos(cells: &[Cell], col_pos: usize, malformed: &mut [Vec<bool>]) -> usize {
    let mut num_like = 0_usize;
    let mut bad_rows = Vec::new();
    for (r, cell) in cells.iter().enumerate() {
        if cell.excluded {
            continue;
        }
        match &cell.value {
            CellValue::Number(v) if v.is_finite() => num_like = num_like.saturating_add(1),
            CellValue::Text(s) if !s.trim().is_empty() => {
                if is_numeric_like_text(s) {
                    num_like = num_like.saturating_add(1);
                } else {
                    bad_rows.push(r);
                }
            }
            _ => {}
        }
    }
    if bad_rows.is_empty() || num_like <= bad_rows.len() {
        return 0;
    }
    for &r in &bad_rows {
        if let Some(flag) = malformed.get_mut(r).and_then(|row| row.get_mut(col_pos)) {
            *flag = true;
        }
    }
    bad_rows.len()
}

fn compute_column_roles_and_issues(ds: &DataSheet, total_headers: usize, shown_rows: usize, data_start: usize) -> PreviewColumnMeta {
    let mut roles = vec![None; total_headers];
    let mut inferred = vec![true; total_headers];
    let mut counts = vec![0_usize; total_headers];
    let mut malformed = vec![vec![false; total_headers]; shown_rows];
    let total_rows = ds.archetype.row_count();

    if let TableArchetype::MultipleVariables(mv) = &ds.archetype {
        for (v_idx, var) in mv.variables.iter().enumerate() {
            let col_pos = data_start + v_idx;
            if col_pos >= total_headers {
                break;
            }
            roles[col_pos] = Some(var.role);
            inferred[col_pos] = var.role_inferred;
            if var.role == VariableRole::Continuous {
                counts[col_pos] = flag_non_numeric_cells(&var.cells, col_pos, &mut malformed);
            } else if var.role_inferred && var.role == VariableRole::Categorical {
                counts[col_pos] = flag_mixed_inferred_numeric_typos(&var.cells, col_pos, &mut malformed);
            }
        }
    } else {
        for (v_idx, cells) in collect_non_mv_columns(ds, total_rows).into_iter().enumerate() {
            let col_pos = data_start + v_idx;
            if col_pos >= total_headers {
                break;
            }
            roles[col_pos] = Some(infer_role_from_cells(&cells));
            inferred[col_pos] = true;
            // On non-MV numeric tables, any active text cell in a numeric column warrants review.
            counts[col_pos] = flag_non_numeric_cells(&cells, col_pos, &mut malformed);
        }
    }
    PreviewColumnMeta { roles, inferred, counts, malformed }
}

/// Append concise per-column non-numeric cell summaries to `warnings` so preview surfaces
/// malformed values without silently dropping them (`EW-A02`, `R39.1`).
pub(super) fn append_column_issue_warnings(table: &SpreadsheetPreviewTable, warnings: &mut Vec<String>) {
    for (c_idx, &count) in table.column_non_numeric_counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let col_name = table
            .headers
            .get(c_idx)
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .map_or_else(|| format!("column {}", c_idx + 1), str::to_owned);
        warnings.push(format!("{count} non-numeric cell(s) in column `{col_name}`"));
    }
}

fn push_dataset_headers(headers: &mut Vec<String>, mode: SubcolumnMode, data_sets: &[curvebook_doc::DataSetColumn]) {
    for col in data_sets {
        let subs = col.subcolumn_count();
        if subs <= 1 {
            headers.push(col.title.clone());
        } else {
            for s in 0..subs {
                let suf = subcolumn_suffix(mode, &col.subcolumn_titles, s);
                headers.push(format!("{}:{suf}", col.title));
            }
        }
    }
}

fn push_dataset_row_cells(row: &mut Vec<String>, r: usize, data_sets: &[curvebook_doc::DataSetColumn], preset: &LocalePreset) {
    for col in data_sets {
        let subs = col.subcolumn_count().max(1);
        for s in 0..subs {
            row.push(col.cell(r, s).map_or_else(String::new, |c| format_cell_display(c, preset)));
        }
    }
}

fn preview_xy_table(t: &curvebook_doc::XyTable, shown_rows: usize, preset: &LocalePreset) -> (Vec<String>, Vec<Vec<String>>) {
    let has_rt = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty());
    let is_gen_x = matches!(t.x_mode, XColumnMode::GeneratedSequence { .. });
    let x_subs = if is_gen_x { 1 } else { t.x_mode.subcolumn_count().max(1) };
    let mut headers = Vec::new();
    if has_rt {
        headers.push(String::from("Row Title"));
    }
    for sx in 0..x_subs {
        let lbl = if x_subs <= 1 {
            t.x_title.clone()
        } else {
            t.x_subcolumn_titles.get(sx).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("{}:{}", t.x_title, sx + 1))
        };
        headers.push(lbl);
    }
    push_dataset_headers(&mut headers, t.y_subcolumn_mode, &t.data_sets);

    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        let mut row = Vec::with_capacity(headers.len());
        if has_rt {
            row.push(t.row_titles.get(r).cloned().unwrap_or_default());
        }
        for sx in 0..x_subs {
            let text = if is_gen_x && sx == 0 {
                format_cell_display(&t.materialized_x_cell_at(r), preset)
            } else {
                t.x_cells.get(r).and_then(|subs| subs.get(sx)).map_or_else(String::new, |c| format_cell_display(c, preset))
            };
            row.push(text);
        }
        push_dataset_row_cells(&mut row, r, &t.data_sets, preset);
        rows.push(row);
    }
    (headers, rows)
}

fn preview_dataset_table(
    row_titles: &[String],
    row_titles_expanded: bool,
    mode: SubcolumnMode,
    data_sets: &[curvebook_doc::DataSetColumn],
    shown_rows: usize,
    preset: &LocalePreset,
) -> (Vec<String>, Vec<Vec<String>>) {
    let has_rt = row_titles_expanded || row_titles.iter().any(|s| !s.trim().is_empty());
    let mut headers = Vec::new();
    if has_rt {
        headers.push(String::from("Row Title"));
    }
    push_dataset_headers(&mut headers, mode, data_sets);
    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        let mut row = Vec::with_capacity(headers.len());
        if has_rt {
            row.push(row_titles.get(r).cloned().unwrap_or_default());
        }
        push_dataset_row_cells(&mut row, r, data_sets, preset);
        rows.push(row);
    }
    (headers, rows)
}

fn preview_survival_table(t: &curvebook_doc::SurvivalTable, shown_rows: usize, preset: &LocalePreset) -> (Vec<String>, Vec<Vec<String>>) {
    let has_rt = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty());
    let mut headers = Vec::new();
    if has_rt {
        headers.push(String::from("Row Title"));
    }
    headers.push(t.time_title.clone());
    push_dataset_headers(&mut headers, SubcolumnMode::Single, &t.cohorts);
    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        let mut row = Vec::with_capacity(headers.len());
        if has_rt {
            row.push(t.row_titles.get(r).cloned().unwrap_or_default());
        }
        row.push(t.times.get(r).map_or_else(String::new, |c| format_cell_display(c, preset)));
        push_dataset_row_cells(&mut row, r, &t.cohorts, preset);
        rows.push(row);
    }
    (headers, rows)
}

fn preview_mv_table(t: &curvebook_doc::MultipleVariablesTable, shown_rows: usize, preset: &LocalePreset) -> (Vec<String>, Vec<Vec<String>>) {
    let has_rt = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty());
    let mut headers = Vec::with_capacity(t.variables.len() + usize::from(has_rt));
    if has_rt {
        headers.push(String::from("Row Title"));
    }
    headers.extend(t.variables.iter().map(|v| v.title.clone()));
    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        let mut row = Vec::with_capacity(headers.len());
        if has_rt {
            row.push(t.row_titles.get(r).cloned().unwrap_or_default());
        }
        for var in &t.variables {
            row.push(var.cells.get(r).map_or_else(String::new, |c| format_cell_display(c, preset)));
        }
        rows.push(row);
    }
    (headers, rows)
}

fn preview_nested_table(t: &curvebook_doc::NestedTable, shown_rows: usize, preset: &LocalePreset) -> (Vec<String>, Vec<Vec<String>>) {
    let has_rt = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty());
    let mut headers = Vec::new();
    if has_rt {
        headers.push(String::from("Row Title"));
    }
    for grp in &t.groups {
        for (s_idx, sub_title) in grp.subcolumn_titles.iter().enumerate() {
            let sub_lbl = if sub_title.trim().is_empty() { format!("Sub {}", s_idx + 1) } else { sub_title.clone() };
            headers.push(format!("{}: {sub_lbl}", grp.title));
        }
    }
    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        let mut row = Vec::with_capacity(headers.len());
        if has_rt {
            row.push(t.row_titles.get(r).cloned().unwrap_or_default());
        }
        for grp in &t.groups {
            for s in 0..grp.biological_unit_count() {
                let cell = grp.cells.get(r).and_then(|subs| subs.get(s));
                row.push(cell.map_or_else(String::new, |c| format_cell_display(c, preset)));
            }
        }
        rows.push(row);
    }
    (headers, rows)
}

fn subcolumn_suffix(mode: SubcolumnMode, explicit_titles: &[String], sub_idx: usize) -> String {
    if let Some(title) = explicit_titles.get(sub_idx).filter(|s| !s.trim().is_empty()) {
        return title.clone();
    }
    match mode {
        SubcolumnMode::Single => String::from("Y"),
        SubcolumnMode::RawReplicates(_) => format!("Y{}", sub_idx + 1),
        SubcolumnMode::MeanSd => ["Mean", "SD"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MeanSem => ["Mean", "SEM"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MeanSdN => ["Mean", "SD", "N"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MeanSemN => ["Mean", "SEM", "N"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MeanCvN => ["Mean", "%CV", "N"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MeanLowHigh => ["Mean", "-Err", "+Err"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::UpperLowerLimits => ["Mean", "Lower", "Upper"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
        SubcolumnMode::MedianIqr => ["Median", "Q1", "Q3"].get(sub_idx).copied().unwrap_or("Y").to_owned(),
    }
}

pub(super) fn format_import_warning_line(w: &ImportWarning) -> String {
    if w.source.trim().is_empty() { w.message.clone() } else { format!("{}: {}", w.source, w.message) }
}

pub(super) fn detect_xlsx_header_rows(bytes: &[u8], sheet_index: usize) -> usize {
    let opts = XlsxImportOptions {
        sheet_indices: Some(vec![sheet_index]),
        has_header: false,
        header_rows: 0,
        has_row_titles: false,
        table_kind: Some(TableKind::MultipleVariables),
        subcolumn_mode: SubcolumnMode::Single,
        include_hidden: true,
        ..XlsxImportOptions::default()
    };
    let Ok(report) = import_xlsx_bytes_with_options(bytes, &opts) else {
        return 1;
    };
    let Some(ds) = report.document.data_sheets.first() else {
        return 1;
    };
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return 1;
    };
    if mv.row_count() == 0 {
        return 1;
    }
    let first_row_has_text = mv.variables.iter().any(|v| v.cells.first().is_some_and(|c| matches!(c.value, CellValue::Text(_))));
    usize::from(first_row_has_text)
}

pub(super) fn extract_xlsx_preview_grid_from_sheet(ds: &DataSheet) -> Vec<Vec<Cell>> {
    let row_count = ds.archetype.row_count().min(128);
    let flat_cols = total_flat_data_subcolumns(&ds.archetype).min(32);
    let mut grid = Vec::with_capacity(row_count + 1);
    let headers: Vec<Cell> = (0..flat_cols)
        .map(|flat| {
            let title = match &ds.archetype {
                TableArchetype::Xy(xy) => {
                    if flat == 0 {
                        xy.x_title.clone()
                    } else {
                        let subs = xy.y_subcolumn_mode.subcolumn_count().max(1);
                        let y_idx = (flat - 1) / subs;
                        xy.data_sets.get(y_idx).map(|c| c.title.clone()).unwrap_or_default()
                    }
                }
                TableArchetype::Column(col) => col.data_sets.get(flat).map(|c| c.title.clone()).unwrap_or_default(),
                TableArchetype::Grouped(grp) => {
                    let subs = grp.subcolumn_mode.subcolumn_count().max(1);
                    grp.data_sets.get(flat / subs).map(|c| c.title.clone()).unwrap_or_default()
                }
                TableArchetype::MultipleVariables(mv) => mv.variables.get(flat).map(|v| v.title.clone()).unwrap_or_default(),
                TableArchetype::Contingency(ct) => ct.data_sets.get(flat).map(|c| c.title.clone()).unwrap_or_default(),
                _ => String::new(),
            };
            if title.trim().is_empty() { Cell::text(default_column_label(flat)) } else { Cell::text(title) }
        })
        .collect();
    if !headers.is_empty() {
        grid.push(headers);
    }
    if row_count > 0 && ds.archetype.column_count() > 0 {
        let body = ds.extract_cell_grid(SheetCellRange::new(
            CellCoord::default(),
            CellCoord::new(row_count.saturating_sub(1), ds.archetype.column_count().saturating_sub(1), 8),
        ));
        grid.extend(body);
    }
    grid
}

pub(crate) fn detect_delimited_header_rows(text: &str, opts: &CsvOptions) -> usize {
    let Ok(prefix) = slice_delimited_preview_prefix(text, opts.delimiter, opts.quote_char, 16, MAX_PREVIEW_PARSE_BYTES) else {
        return 1;
    };
    let Ok(records) = parse_delimited_records(prefix, opts) else {
        return 1;
    };
    let Some(first) = records.iter().find(|r| r.iter().any(|c| !c.trim().is_empty())) else {
        return 1;
    };
    let has_text = first.iter().any(|tok| {
        let cell = curvebook_format::parse_cell_token(tok, opts);
        matches!(cell.value, CellValue::Text(_))
    });
    usize::from(has_text)
}

pub(super) fn infer_delimited_table_kind(text: &str, opts: &CsvOptions, filter: &ImportFilterSpec, split_by_column: Option<usize>) -> TableKind {
    let sample_rows = match filter.row_window {
        Some((s, _)) if s <= MAX_PREVIEW_PARSE_ROWS => Some(s.saturating_add(opts.header_rows).saturating_add(64)),
        None => Some(opts.header_rows.saturating_add(64)),
        Some(_) => None,
    };
    let slice = match sample_rows {
        Some(limit) => match slice_delimited_preview_prefix(text, opts.delimiter, opts.quote_char, limit, MAX_PREVIEW_PARSE_BYTES) {
            Ok(p) => p,
            Err(_) => return TableKind::Column,
        },
        None => text,
    };
    let Ok(records) = parse_delimited_records(slice, opts) else {
        return TableKind::Column;
    };
    let (r_start, r_end) = match filter.row_window {
        Some((s, e)) if e >= s => (s.min(records.len()), Some(e)),
        _ => (0, None),
    };
    let sliced = match r_end {
        Some(e) => {
            let end = e.min(records.len().saturating_sub(1));
            if r_start >= records.len() || end < r_start { &[][..] } else { records.get(r_start..=end).unwrap_or(&[]) }
        }
        None => records.get(r_start..).unwrap_or(&[]),
    };
    let header_n = opts.header_rows.min(sliced.len());
    let data_rows = sliced.get(header_n..).unwrap_or(&[]);
    let total_cols = sliced.iter().map(Vec::len).max().unwrap_or(0);
    let dropped_disc = usize::from(split_by_column.is_some() || filter.row_match.as_ref().is_some_and(|rm| rm.drop_column));
    let row_title_cols = usize::from(opts.has_row_titles && total_cols > dropped_disc);
    let active_cols = total_cols.saturating_sub(dropped_disc).saturating_sub(row_title_cols);
    if active_cols <= 1 {
        return TableKind::Column;
    }
    let has_text_data = data_rows.iter().take(32).any(|row| {
        row.iter().enumerate().any(|(c_idx, tok)| {
            if split_by_column == Some(c_idx) {
                return false;
            }
            if filter.row_match.as_ref().is_some_and(|rm| rm.drop_column && rm.column == c_idx) {
                return false;
            }
            if opts.has_row_titles && c_idx == 0 {
                return false;
            }
            let cell = curvebook_format::parse_cell_token(tok, opts);
            matches!(cell, Cell { value: CellValue::Text(_), .. })
                || curvebook_doc::is_leading_zero_integer_token(tok, opts.parse_asterisk_exclusions)
        })
    });
    if has_text_data { TableKind::MultipleVariables } else { TableKind::Xy }
}

pub(super) fn transpose_string_matrix(rows: &[Vec<String>]) -> Vec<Vec<String>> {
    let max_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if max_cols == 0 || rows.is_empty() {
        return Vec::new();
    }
    let mut out = vec![vec![String::new(); rows.len()]; max_cols];
    for (r_idx, row) in rows.iter().enumerate() {
        for (c_idx, val) in row.iter().enumerate() {
            if let Some(target_row) = out.get_mut(c_idx)
                && let Some(slot) = target_row.get_mut(r_idx)
            {
                *slot = val.clone();
            }
        }
    }
    out
}
