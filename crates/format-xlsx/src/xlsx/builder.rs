//! Worksheet-to-[`DataSheet`] assembly, header extraction, table-kind inference, and title/ID helpers.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    Cell, CellValue, DataSheet, DocError, MAX_TITLE_BYTES, SheetId, SubcolumnMode, TableKind, truncate_utf8_to_bytes, validate_rows, validate_title,
};

use curvebook_format_core::csv::{MAX_IMPORT_CELLS, collapse_merged_header_rows, make_deterministic_split_id};
use curvebook_format_core::error::{FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_core::import_common::{
    TabularGridSource, TabularMatchFilterSpec, TabularSplitSpec, assemble_tabular_datasheet, build_preamble_info_if_present,
    filter_tabular_rows_by_match, split_tabular_rows_by_column, strip_known_subcolumn_suffix,
};

use super::styles::XlsxDateFormatKind;
use super::worksheet::{DateTimeWarningWindow, emit_date_time_column_warning, emit_stray_far_cell_warning, reserve_text_bytes};
use super::{MergeRange, ParsedWorksheet, XlsxImportOptions, XlsxSheetInfo};

const MAX_SHEET_ID_SUFFIX_HEADROOM: usize = 16;

pub(super) struct WorksheetBuildOutput {
    pub(super) sheets: Vec<DataSheet>,
    pub(super) info_sheet: Option<curvebook_doc::InfoSheet>,
}

pub(super) struct WorksheetBuildContext<'a> {
    pub(super) sheet_info: &'a XlsxSheetInfo,
    pub(super) sheet_title: &'a str,
    pub(super) date_1904: bool,
    pub(super) opts: &'a XlsxImportOptions,
    pub(super) parsed_range: Option<MergeRange>,
    pub(super) effective_header_rows: usize,
}

pub(super) fn build_datasheets_from_worksheet(
    ctx: &WorksheetBuildContext<'_>,
    ws: &mut ParsedWorksheet,
    used_ids: &mut HashSet<String>,
    cumulative_text_bytes: &mut usize,
    warnings: &mut Vec<ImportWarning>,
) -> Result<WorksheetBuildOutput, FormatError> {
    let WorksheetBuildContext { sheet_info, sheet_title, date_1904, opts, parsed_range, effective_header_rows } = *ctx;
    let (row_lo, col_lo, total_rows, total_cols) = if let Some(mr) = parsed_range {
        (mr.r1, mr.c1, mr.r2 - mr.r1 + 1, mr.c2 - mr.c1 + 1)
    } else {
        let Some(max_row) = ws.max_row else {
            let sheet_id = make_unique_sheet_id(&sheet_info.name, sheet_info.index, used_ids);
            let kind = opts.table_kind.unwrap_or(TableKind::Column);
            let sub_mode = effective_subcolumn_mode(kind, opts.subcolumn_mode);
            let ds_count = usize::from(!matches!(kind, TableKind::Xy | TableKind::Survival));
            return Ok(WorksheetBuildOutput {
                sheets: vec![create_empty_datasheet(sheet_id, sheet_title.to_owned(), kind, sub_mode, ds_count)?],
                info_sheet: None,
            });
        };
        let Some(max_col) = ws.max_col else {
            let sheet_id = make_unique_sheet_id(&sheet_info.name, sheet_info.index, used_ids);
            let kind = opts.table_kind.unwrap_or(TableKind::Column);
            let sub_mode = effective_subcolumn_mode(kind, opts.subcolumn_mode);
            return Ok(WorksheetBuildOutput {
                sheets: vec![create_empty_datasheet(sheet_id, sheet_title.to_owned(), kind, sub_mode, 1)?],
                info_sheet: None,
            });
        };
        let rows = max_row.checked_add(1).ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("worksheet row dimension overflow") })?;
        let cols =
            max_col.checked_add(1).ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("worksheet column dimension overflow") })?;
        (0_usize, 0_usize, rows, cols)
    };

    let total_grid_cells =
        total_rows.checked_mul(total_cols).ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("worksheet dimensions overflow") })?;
    if total_grid_cells > MAX_IMPORT_CELLS {
        return Err(FormatError::Doc(DocError::TooManyCells { count: total_grid_cells, max: MAX_IMPORT_CELLS }));
    }

    let skipped = opts.skip_rows.min(total_rows);
    let info_sheet = if opts.extract_preamble_info && skipped > 0 {
        let mut raw_skipped = Vec::with_capacity(skipped);
        for r_rel in 0..skipped {
            let r_abs = row_lo + r_rel;
            let mut row_strs = Vec::with_capacity(total_cols);
            for c_rel in 0..total_cols {
                let c_abs = col_lo + c_rel;
                row_strs.push(ws.cells.get(&(r_abs, c_abs)).map(bounded_header_text).unwrap_or_default());
            }
            raw_skipped.push(row_strs);
        }
        build_preamble_info_if_present(
            &raw_skipped,
            '.',
            || make_unique_sheet_id(&format!("{}-info", sheet_info.name), sheet_info.index, used_ids),
            || clamp_title(&format!("{sheet_title} — Info"), "info sheet", warnings),
        )?
    } else {
        None
    };

    let remaining_rows = total_rows.saturating_sub(skipped);
    let header_count = effective_header_rows.min(remaining_rows);
    let headers = extract_xlsx_headers_window(ws, row_lo + skipped, col_lo, header_count, total_cols, cumulative_text_bytes)?;
    emit_date_time_column_warning(
        sheet_info,
        ws,
        DateTimeWarningWindow {
            date_1904,
            header_row_lo: row_lo.saturating_add(skipped),
            data_row_lo: row_lo.saturating_add(skipped).saturating_add(header_count),
            data_row_hi: row_lo.saturating_add(total_rows),
            col_lo,
            total_cols,
        },
        &headers,
        warnings,
    );
    if parsed_range.is_none() {
        emit_stray_far_cell_warning(&sheet_info.name, ws, total_rows, total_cols, warnings);
    }
    let data_start_rel = skipped + header_count;
    let data_row_count = total_rows.saturating_sub(data_start_rel);
    validate_rows(data_row_count)?;

    let data_row_abs_lo = row_lo.saturating_add(data_start_rel);
    let raw_data_rows = ws.cells.take_dense_window(data_row_abs_lo, data_row_count, col_lo, total_cols);
    let has_errors = !ws.error_cell_coords.is_empty();
    let has_leading_zeros = !ws.leading_zero_raw.is_empty();
    let data_rows: Vec<XlsxDataRow> = raw_data_rows
        .into_iter()
        .enumerate()
        .map(|(r_rel, cells)| {
            let r_abs = data_row_abs_lo.saturating_add(r_rel);
            let error_cols = if has_errors {
                (0..cells.len()).map(|c_rel| ws.error_cell_coords.contains(&(r_abs, col_lo.saturating_add(c_rel)))).collect()
            } else {
                Vec::new()
            };
            let leading_zero_raw = if has_leading_zeros {
                (0..cells.len()).map(|c_rel| ws.leading_zero_raw.get(&(r_abs, col_lo.saturating_add(c_rel))).cloned()).collect()
            } else {
                Vec::new()
            };
            XlsxDataRow { cells, error_cols, leading_zero_raw }
        })
        .collect();

    let ws_context = format!("worksheet `{}`", sheet_info.name);
    if let Some(disc_col) = opts.split_by_column {
        let (split_headers, blocks) = split_tabular_rows_by_column(
            headers,
            data_rows,
            &TabularSplitSpec { disc_col, raw_disc_col: disc_col, total_cols, step: 1, source_label: &sheet_info.name, context_desc: &ws_context },
            warnings,
            |row, col| row.cell_label(col),
            |row| row.cells.iter().all(|c| cell_as_label(c).is_empty()),
            |row, col| row.remove_col(col),
        )?;
        let eff_cols = total_cols.saturating_sub(1);
        let base_slug = sheet_base_slug(&sheet_info.name, sheet_info.index);
        let mut sheets = Vec::with_capacity(blocks.len());
        for block in blocks {
            let block_id = make_deterministic_split_id(&base_slug, &block.label, used_ids);
            let block_title = clamp_title(&format!("{sheet_title} — {}", block.label), "worksheet", warnings);
            let ds = finalize_xlsx_datasheet(block_id, block_title, &split_headers, block.rows, eff_cols, opts)?;
            sheets.push(ds);
        }
        return Ok(WorksheetBuildOutput { sheets, info_sheet });
    }

    let (eff_headers, eff_rows, eff_cols) = if let Some(ref rm) = opts.row_match {
        filter_tabular_rows_by_match(
            headers,
            data_rows,
            &TabularMatchFilterSpec { filter: rm, rel_col: rm.column, total_cols, step: 1, context_desc: &ws_context },
            |row, col| row.cell_label(col),
            |row, col| row.remove_col(col),
        )?
    } else {
        (headers, data_rows, total_cols)
    };

    let sheet_id = make_unique_sheet_id(&sheet_info.name, sheet_info.index, used_ids);
    let ds = finalize_xlsx_datasheet(sheet_id, sheet_title.to_owned(), &eff_headers, eff_rows, eff_cols, opts)?;
    Ok(WorksheetBuildOutput { sheets: vec![ds], info_sheet })
}

struct XlsxDataRow {
    cells: Vec<Cell>,
    error_cols: Vec<bool>,
    leading_zero_raw: Vec<Option<String>>,
}

impl XlsxDataRow {
    fn is_error_col(&self, col: usize) -> bool {
        self.error_cols.get(col).copied().unwrap_or(false)
    }

    fn leading_zero_text(&self, col: usize) -> Option<&str> {
        self.leading_zero_raw.get(col).and_then(Option::as_deref)
    }

    fn cell_label(&self, col: usize) -> String {
        self.leading_zero_text(col).map_or_else(|| self.cells.get(col).map(cell_as_label).unwrap_or_default(), |s| s.trim().to_owned())
    }

    fn remove_col(&mut self, col: usize) {
        if col < self.cells.len() {
            self.cells.remove(col);
        }
        if col < self.error_cols.len() {
            self.error_cols.remove(col);
        }
        if col < self.leading_zero_raw.len() {
            self.leading_zero_raw.remove(col);
        }
    }
}

fn finalize_xlsx_datasheet(
    sheet_id: SheetId,
    title: String,
    headers: &[String],
    data_rows: Vec<XlsxDataRow>,
    total_cols: usize,
    opts: &XlsxImportOptions,
) -> Result<DataSheet, FormatError> {
    let target_kind = opts.table_kind.unwrap_or_else(|| infer_xlsx_table_kind(&data_rows, total_cols, opts));
    let subcolumn_mode = effective_subcolumn_mode(target_kind, opts.subcolumn_mode);
    subcolumn_mode.validate()?;
    if !target_kind.allows_subcolumn_mode(subcolumn_mode) {
        return Err(FormatError::Doc(DocError::IncompatibleSubcolumnMode { archetype: target_kind, mode: subcolumn_mode }));
    }
    let any_leading_zero = data_rows.iter().any(|r| r.leading_zero_raw.iter().any(Option::is_some));
    let mut plain_rows: Vec<Vec<Cell>> = Vec::with_capacity(data_rows.len());
    let mut leading_zero_rows: Vec<Vec<Option<String>>> = if any_leading_zero { Vec::with_capacity(data_rows.len()) } else { Vec::new() };
    for row in data_rows {
        plain_rows.push(row.cells);
        if any_leading_zero {
            leading_zero_rows.push(row.leading_zero_raw);
        }
    }
    assemble_datasheet_with_leading_zeros(
        sheet_id,
        title,
        AssembleDatasheetSpec { target_kind, subcolumn_mode, has_row_titles: opts.has_row_titles, raw_col_count: total_cols },
        headers,
        plain_rows,
        leading_zero_rows,
    )
}

fn create_empty_datasheet(
    sheet_id: SheetId,
    title: String,
    kind: TableKind,
    sub_mode: SubcolumnMode,
    ds_count: usize,
) -> Result<DataSheet, FormatError> {
    assemble_datasheet(
        sheet_id,
        title,
        AssembleDatasheetSpec { target_kind: kind, subcolumn_mode: sub_mode, has_row_titles: false, raw_col_count: ds_count },
        &[],
        Vec::new(),
    )
}

pub(super) fn extract_xlsx_headers_window(
    ws: &ParsedWorksheet,
    row_lo: usize,
    col_lo: usize,
    header_count: usize,
    total_cols: usize,
    cumulative_text_bytes: &mut usize,
) -> Result<Vec<String>, FormatError> {
    if header_count == 0 {
        return Ok(Vec::new());
    }
    let row_hi = row_lo.saturating_add(header_count);
    let col_hi = col_lo.saturating_add(total_cols);
    let header_date_kinds: HashMap<(usize, usize), XlsxDateFormatKind> = ws
        .date_time_cells
        .iter()
        .filter(|&&(r, c, _)| r >= row_lo && r < row_hi && c >= col_lo && c < col_hi)
        .map(|&(r, c, dk)| ((r, c), dk))
        .collect();
    let mut raw_rows = vec![vec![String::new(); total_cols]; header_count];
    for r_rel in 0..header_count {
        let r_abs = row_lo + r_rel;
        for c_rel in 0..total_cols {
            let c_abs = col_lo + c_rel;
            if let Some(cell) = ws.cells.get(&(r_abs, c_abs))
                && let Some(row_vec) = raw_rows.get_mut(r_rel)
                && let Some(slot) = row_vec.get_mut(c_rel)
            {
                let text = ws
                    .leading_zero_raw
                    .get(&(r_abs, c_abs))
                    .map(|s| bounded_header_str(s))
                    .unwrap_or_else(|| format_xlsx_header_cell_text(cell, header_date_kinds.get(&(r_abs, c_abs)).copied()));
                reserve_text_bytes(cumulative_text_bytes, text.len(), "workbook headers")?;
                *slot = text;
            }
        }
    }
    let max_header_merge_cells = header_count.saturating_mul(total_cols).min(MAX_IMPORT_CELLS);
    let mut merge_cells_visited = 0_usize;
    for merge in &ws.merges {
        if merge.r2 < row_lo || merge.r1 >= row_hi || merge.c2 < col_lo || merge.c1 >= col_hi {
            continue;
        }
        let r_start = merge.r1.max(row_lo);
        let r_end = merge.r2.min(row_hi.saturating_sub(1));
        let c_start = merge.c1.max(col_lo);
        let c_end = merge.c2.min(col_hi.saturating_sub(1));
        let span = (r_end - r_start + 1).saturating_mul(c_end - c_start + 1);
        merge_cells_visited = merge_cells_visited.saturating_add(span);
        if merge_cells_visited > max_header_merge_cells {
            return Err(FormatError::ZipBomb { reason: String::from("overlapping worksheet header mergeCell ranges exceed grid area") });
        }
        let anchor_val = ws
            .leading_zero_raw
            .get(&(merge.r1, merge.c1))
            .map(|s| bounded_header_str(s))
            .or_else(|| {
                ws.cells.get(&(merge.r1, merge.c1)).map(|c| format_xlsx_header_cell_text(c, header_date_kinds.get(&(merge.r1, merge.c1)).copied()))
            })
            .unwrap_or_default();
        if anchor_val.trim().is_empty() {
            continue;
        }
        for r_abs in r_start..=r_end {
            for c_abs in c_start..=c_end {
                let r_rel = r_abs - row_lo;
                let c_rel = c_abs - col_lo;
                if let Some(row_vec) = raw_rows.get_mut(r_rel)
                    && let Some(slot) = row_vec.get_mut(c_rel)
                    && slot.trim().is_empty()
                {
                    reserve_text_bytes(cumulative_text_bytes, anchor_val.len(), "workbook headers")?;
                    *slot = anchor_val.clone();
                }
            }
        }
    }
    Ok(collapse_merged_header_rows(&raw_rows))
}

/// Format an Excel `TimeOnly` header cell (`0.0 <= v < 1.0` or elapsed clock hours) as `HH:MM`
/// or `HH:MM:SS` using pure 86,400-seconds/day clock arithmetic (zero calendar/leap-year math; `CB-1773`).
fn format_xlsx_header_cell_text(cell: &Cell, date_kind: Option<XlsxDateFormatKind>) -> String {
    if matches!(date_kind, Some(XlsxDateFormatKind::TimeOnly))
        && let CellValue::Number(v) = cell.value
        && v.is_finite()
        && v.abs() < 1e9
    {
        let neg = v < 0.0;
        let total_secs_f = (v.abs() * 86_400.0).round();
        if total_secs_f.is_finite() && total_secs_f < u64::MAX as f64 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let total_secs = total_secs_f as u64;
            let sign = if neg && total_secs != 0 { "-" } else { "" };
            let h = total_secs / 3_600;
            let m = (total_secs % 3_600) / 60;
            let s = total_secs % 60;
            return if s == 0 { format!("{sign}{h:02}:{m:02}") } else { format!("{sign}{h:02}:{m:02}:{s:02}") };
        }
    }
    bounded_header_text(cell)
}

fn bounded_header_str(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        String::new()
    } else if s.len() <= MAX_TITLE_BYTES {
        s.to_owned()
    } else {
        truncate_utf8_to_bytes(trimmed, MAX_TITLE_BYTES).to_owned()
    }
}

fn bounded_header_text(cell: &Cell) -> String {
    match &cell.value {
        CellValue::Empty => String::new(),
        CellValue::Text(s) => bounded_header_str(s),
        CellValue::Number(v) => v.to_string(),
    }
}

pub(super) fn cell_as_label(cell: &Cell) -> String {
    match &cell.value {
        CellValue::Empty => String::new(),
        CellValue::Text(s) => s.trim().to_owned(),
        CellValue::Number(v) => v.to_string(),
    }
}

fn infer_xlsx_table_kind(data_rows: &[XlsxDataRow], total_cols: usize, opts: &XlsxImportOptions) -> TableKind {
    let col_offset = usize::from(opts.has_row_titles && total_cols > 0);
    let active_cols = total_cols.saturating_sub(col_offset);
    if active_cols <= 1 || opts.subcolumn_mode != SubcolumnMode::Single {
        return TableKind::Column;
    }

    let is_non_error_text = |row: &XlsxDataRow, col: usize| -> bool {
        !row.is_error_col(col) && (row.leading_zero_text(col).is_some() || row.cells.get(col).is_some_and(|cell| cell.active_text().is_some()))
    };
    let has_text_col0 = data_rows.iter().any(|row| is_non_error_text(row, col_offset));
    let has_text_later = data_rows.iter().any(|row| (col_offset + 1..total_cols).any(|c| is_non_error_text(row, c)));

    if has_text_col0 || has_text_later {
        return TableKind::MultipleVariables;
    }
    TableKind::Xy
}

pub(super) fn effective_subcolumn_mode(kind: TableKind, requested: SubcolumnMode) -> SubcolumnMode {
    if matches!(kind, TableKind::Grouped | TableKind::Nested) && requested == SubcolumnMode::Single {
        SubcolumnMode::RawReplicates(1)
    } else {
        requested
    }
}

#[derive(Clone, Copy)]
pub(super) struct AssembleDatasheetSpec {
    pub(super) target_kind: TableKind,
    pub(super) subcolumn_mode: SubcolumnMode,
    pub(super) has_row_titles: bool,
    pub(super) raw_col_count: usize,
}

struct XlsxGridSource<'a> {
    headers: &'a [String],
    data_rows: RefCell<Vec<Vec<Cell>>>,
    leading_zero_rows: Vec<Vec<Option<String>>>,
    row_count: usize,
    raw_col_count: usize,
}

impl XlsxGridSource<'_> {
    fn leading_zero_text(&self, row: usize, col: usize) -> Option<&str> {
        self.leading_zero_rows.get(row).and_then(|r| r.get(col)).and_then(Option::as_deref)
    }
}

impl TabularGridSource for XlsxGridSource<'_> {
    fn row_count(&self) -> usize {
        self.row_count
    }

    fn raw_col_count(&self) -> usize {
        self.raw_col_count
    }

    fn header_raw(&self, col: usize) -> Option<&str> {
        self.headers.get(col).map(String::as_str)
    }

    fn format_header_title(&self, col: usize, strip_subcol_suffix: bool) -> Result<Option<String>, FormatError> {
        let Some(raw) = self.headers.get(col).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let base = if strip_subcol_suffix { strip_known_subcolumn_suffix(raw) } else { raw };
        clamp_header_title(base).map(Some)
    }

    fn format_title_text(&self, raw: &str) -> Result<String, FormatError> {
        if raw.trim().is_empty() { Ok(String::new()) } else { clamp_header_title(raw) }
    }

    fn cell_at(&self, row: usize, col: usize) -> Option<Cell> {
        self.data_rows.borrow_mut().get_mut(row).and_then(|rec| rec.get_mut(col)).map(|slot| std::mem::replace(slot, Cell::empty()))
    }

    fn has_leading_zero_integer_token(&self, row: usize, col: usize) -> bool {
        self.leading_zero_text(row, col).is_some()
    }

    fn supports_literal_text_reparse(&self) -> bool {
        !self.leading_zero_rows.is_empty()
    }

    fn cell_at_literal_text(&self, row: usize, col: usize) -> Option<Cell> {
        self.leading_zero_text(row, col).map(|s| Cell::text(s.to_owned()))
    }

    fn label_at(&self, row: usize, col: usize) -> Option<String> {
        if let Some(lz) = self.leading_zero_text(row, col) {
            return Some(lz.trim().to_owned());
        }
        self.data_rows.borrow().get(row).and_then(|rec| rec.get(col)).map(cell_as_label)
    }

    fn check_cell_budget(&self, total_cells: usize) -> Result<(), FormatError> {
        if total_cells > MAX_IMPORT_CELLS {
            return Err(FormatError::Doc(DocError::TooManyCells { count: total_cells, max: MAX_IMPORT_CELLS }));
        }
        Ok(())
    }

    fn overflow_error(&self) -> FormatError {
        FormatError::InvalidPipeline { reason: String::from("worksheet dimensions overflow") }
    }
}

pub(super) fn assemble_datasheet(
    sheet_id: SheetId,
    title: String,
    spec: AssembleDatasheetSpec,
    headers: &[String],
    data_rows: Vec<Vec<Cell>>,
) -> Result<DataSheet, FormatError> {
    assemble_datasheet_with_leading_zeros(sheet_id, title, spec, headers, data_rows, Vec::new())
}

fn assemble_datasheet_with_leading_zeros(
    sheet_id: SheetId,
    title: String,
    spec: AssembleDatasheetSpec,
    headers: &[String],
    data_rows: Vec<Vec<Cell>>,
    leading_zero_rows: Vec<Vec<Option<String>>>,
) -> Result<DataSheet, FormatError> {
    let AssembleDatasheetSpec { target_kind, subcolumn_mode, has_row_titles: has_row_titles_flag, raw_col_count } = spec;
    let row_count = data_rows.len();
    let src = XlsxGridSource { headers, data_rows: RefCell::new(data_rows), leading_zero_rows, row_count, raw_col_count };
    assemble_tabular_datasheet(sheet_id, title, target_kind, subcolumn_mode, None, has_row_titles_flag, &src)
}

fn clamp_header_title(raw: &str) -> Result<String, FormatError> {
    let trimmed = raw.trim();
    if trimmed.len() <= MAX_TITLE_BYTES {
        validate_title(trimmed)?;
        return Ok(trimmed.to_owned());
    }
    let clipped = truncate_utf8_to_bytes(trimmed, MAX_TITLE_BYTES).trim().to_owned();
    validate_title(&clipped)?;
    Ok(clipped)
}

fn sanitize_title_control_chars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        if ch.is_control() {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

pub(super) fn clamp_title(raw: &str, kind: &str, warnings: &mut Vec<ImportWarning>) -> String {
    let sanitized = sanitize_title_control_chars(raw);
    if sanitized.len() <= MAX_TITLE_BYTES {
        return sanitized;
    }
    let clipped = truncate_utf8_to_bytes(&sanitized, MAX_TITLE_BYTES.saturating_sub(3));
    warnings.push(ImportWarning::new(
        ImportWarningKind::TruncatedTitle,
        sanitized.chars().take(64).collect::<String>(),
        format!("truncated oversized {kind} title to {MAX_TITLE_BYTES} bytes"),
    ));
    format!("{clipped}...")
}

fn sheet_base_slug(raw_name: &str, index: usize) -> String {
    let fallback = format!("xlsx-{}", index + 1);
    let mut slug = String::with_capacity(raw_name.len());
    let mut prev_dash = false;
    for ch in raw_name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if matches!(ch, '_' | '-') {
            slug.push(ch);
            prev_dash = ch == '-';
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-');
    let max_len = MAX_SHEET_ID_BYTES.saturating_sub(MAX_SHEET_ID_SUFFIX_HEADROOM);
    let base_raw = truncate_utf8_to_bytes(trimmed, max_len).trim_end_matches('-');
    if base_raw.is_empty() || SheetId::try_new(base_raw).is_err() { fallback } else { base_raw.to_owned() }
}

fn make_unique_sheet_id(raw_name: &str, index: usize, used: &mut HashSet<String>) -> SheetId {
    let base = sheet_base_slug(raw_name, index);
    if used.insert(base.clone())
        && let Ok(id) = SheetId::try_new(&base)
    {
        return id;
    }
    let mut n = 2_usize;
    loop {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.clone())
            && let Ok(id) = SheetId::try_new(&candidate)
        {
            return id;
        }
        n = n.saturating_add(1);
    }
}
