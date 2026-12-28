use std::cell::RefCell;
use std::collections::HashSet;

use curvebook_doc::error::{MAX_SHEET_ID_BYTES, MAX_TITLE_BYTES};
use curvebook_doc::{
    Cell, CellParseMode, DataSheet, DelimitedScanOptions, DelimitedVisitorError, DocError, ImportFilterSpec, InfoSheet, MAX_DATA_SETS, MAX_ROWS,
    MAX_SUBCOLUMNS, SheetId, SubcolumnMode, TableKind, scan_delimited, validate_title,
};

use crate::error::{FormatError, ImportWarning, ImportWarningKind};
use crate::import_common::{
    TabularGridSource, TabularMatchFilterSpec, TabularSplitSpec, assemble_tabular_datasheet, build_preamble_info_if_present,
    filter_tabular_rows_by_match, split_tabular_rows_by_column, strip_known_subcolumn_suffix,
};

use super::{
    CsvOptions, MAX_IMPORT_CELLS, ParsedCsvField, collect_xy_temporal_x_warnings, map_csv_scan_error, parse_csv_field_cell,
    parse_csv_field_cell_with_mode, parse_delimited_records_with_quotes_and_limits, strip_csv_formula_guard_str, strip_sep_directive,
};

/// Detect contiguous multi-subcolumn `X` headers (`X:Mean/X:SD/X:N`, `X:Mean/X:Lower/X:Upper`,
/// `X/X:2/X:3`, `X:1/X:2/X:3`, or `X:X1/X:X2/...`) starting at `col_offset` so multi-subcolumn
/// `XyTable` CSV/XLSX round-trips preserve `X` subcolumns instead of shifting them into `Y` datasets.
pub fn detect_xy_x_subcolumn_header(headers: &[&str], col_offset: usize) -> Option<(String, SubcolumnMode)> {
    let first = headers.get(col_offset)?.trim();
    if first.is_empty() {
        return None;
    }

    // 1. Check 3-column pre-summarized X header triples (`{base}:Mean`, `{base}:SD`, `{base}:N`, ...).
    if let (Some(h0), Some(h1), Some(h2)) = (headers.get(col_offset), headers.get(col_offset + 1), headers.get(col_offset + 2))
        && let (Some((p0, s0)), Some((p1, s1)), Some((p2, s2))) = (h0.trim().rsplit_once(':'), h1.trim().rsplit_once(':'), h2.trim().rsplit_once(':'))
    {
        let base = p0.trim();
        if !base.is_empty() && p1.trim() == base && p2.trim() == base {
            let t0 = s0.trim().to_ascii_lowercase();
            let t1 = s1.trim().to_ascii_lowercase();
            let t2 = s2.trim().to_ascii_lowercase();
            let mode = match (t0.as_str(), t1.as_str(), t2.as_str()) {
                ("mean", "sd", "n") => Some(SubcolumnMode::MeanSdN),
                ("mean", "sem", "n") => Some(SubcolumnMode::MeanSemN),
                ("mean", "%cv" | "cv", "n") => Some(SubcolumnMode::MeanCvN),
                ("mean", "-error", "+error") => Some(SubcolumnMode::MeanLowHigh),
                ("mean", "lower" | "lowerlimit" | "lower limit", "upper" | "upperlimit" | "upper limit") => Some(SubcolumnMode::UpperLowerLimits),
                ("median", "q1", "q3") => Some(SubcolumnMode::MedianIqr),
                _ => None,
            };
            if let Some(m) = mode {
                return Some((base.to_owned(), m));
            }
        }
    }

    // 1b. Check 2-column pre-summarized X header pairs (`{base}:Mean`, `{base}:SD` or `{base}:SEM`).
    if let (Some(h0), Some(h1)) = (headers.get(col_offset), headers.get(col_offset + 1))
        && let (Some((p0, s0)), Some((p1, s1))) = (h0.trim().rsplit_once(':'), h1.trim().rsplit_once(':'))
    {
        let base = p0.trim();
        if !base.is_empty() && p1.trim() == base {
            let t0 = s0.trim().to_ascii_lowercase();
            let t1 = s1.trim().to_ascii_lowercase();
            let mode = match (t0.as_str(), t1.as_str()) {
                ("mean", "sd") => Some(SubcolumnMode::MeanSd),
                ("mean", "sem") => Some(SubcolumnMode::MeanSem),
                _ => None,
            };
            if let Some(m) = mode {
                return Some((base.to_owned(), m));
            }
        }
    }

    // 2. Check `{base}`, `{base}:2`, `{base}:3`, ... contiguous sequence.
    let mut numbered_count = 1_usize;
    while numbered_count < MAX_SUBCOLUMNS
        && let Some(next_h) = headers.get(col_offset + numbered_count)
    {
        let expected = format!("{first}:{}", numbered_count + 1);
        if next_h.trim() == expected {
            numbered_count += 1;
        } else {
            break;
        }
    }
    if numbered_count >= 2 {
        return Some((first.to_owned(), SubcolumnMode::RawReplicates(numbered_count)));
    }

    // 3. Check `{base}:1`, `{base}:2`, ... or `{base}:X1`, `{base}:X2`, ... contiguous sequence.
    if let Some((base_raw, suf0_raw)) = first.rsplit_once(':') {
        let base = base_raw.trim();
        let suf0 = suf0_raw.trim();
        let is_x_prefixed = suf0.eq_ignore_ascii_case("x1");
        if !base.is_empty() && (suf0 == "1" || is_x_prefixed) {
            let mut count = 1_usize;
            while count < MAX_SUBCOLUMNS
                && let Some(next_h) = headers.get(col_offset + count)
                && let Some((nb, ns)) = next_h.trim().rsplit_once(':')
            {
                let ns_t = ns.trim();
                let matches_next =
                    if is_x_prefixed { ns_t.eq_ignore_ascii_case(&format!("x{}", count + 1)) } else { ns_t == format!("{}", count + 1) };
                if nb.trim() == base && matches_next {
                    count += 1;
                } else {
                    break;
                }
            }
            if count >= 2 {
                return Some((base.to_owned(), SubcolumnMode::RawReplicates(count)));
            }
        }
    }

    None
}

/// Import delimited CSV/TSV text into a typed [`DataSheet`].
pub fn import_csv_to_datasheet(
    id: impl Into<SheetId>,
    title: impl Into<String>,
    input: &str,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    opts: &CsvOptions,
) -> Result<DataSheet, FormatError> {
    import_csv_to_datasheet_with_context(
        id,
        title,
        input,
        &CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: None, opts, max_cells: MAX_IMPORT_CELLS, step: 1 },
    )
}

/// Import delimited CSV/TSV text into a typed [`DataSheet`] with an explicit optional `X`
/// subcolumn mode for [`TableKind::Xy`] tables (useful for headerless multi-subcolumn `X` inputs).
pub fn import_csv_to_datasheet_with_x_mode(
    id: impl Into<SheetId>,
    title: impl Into<String>,
    input: &str,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    x_subcolumn_mode: Option<SubcolumnMode>,
    opts: &CsvOptions,
) -> Result<DataSheet, FormatError> {
    import_csv_to_datasheet_with_context(
        id,
        title,
        input,
        &CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: x_subcolumn_mode, opts, max_cells: MAX_IMPORT_CELLS, step: 1 },
    )
}

/// Result of importing delimited text with windowing, column-equality filtering, multi-block
/// splitting, and optional preamble metadata extraction (`R17.7`).
#[derive(Debug, Clone, PartialEq)]
pub struct CsvMultiImportResult {
    /// Emitted typed [`DataSheet`]s (one per block when `split_by_column` is set, else one sheet).
    pub sheets: Vec<DataSheet>,
    /// Optional shared [`InfoSheet`] populated from skipped preamble rows when `extract_preamble_info` is true.
    pub info_sheet: Option<InfoSheet>,
    /// Non-fatal import warnings (for example partial rows with an empty split discriminator).
    pub warnings: Vec<ImportWarning>,
}

/// Options and filtering configuration for [`import_csv_sheets_with_filter`].
#[derive(Debug, Clone, Copy)]
pub struct CsvFilteredImportSpec<'a> {
    pub target_kind: TableKind,
    pub subcolumn_mode: SubcolumnMode,
    pub opts: &'a CsvOptions,
    pub filter: &'a ImportFilterSpec,
    pub split_by_column: Option<usize>,
    pub extract_preamble_info: bool,
}

fn csv_column_and_field_limits(
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    explicit_x_subcolumn_mode: Option<SubcolumnMode>,
    has_row_titles: bool,
    header_rows: usize,
    has_filter_col: bool,
    max_cells: usize,
) -> (usize, usize) {
    let col_prefix_limit = usize::from(has_row_titles)
        + match target_kind {
            TableKind::Xy => explicit_x_subcolumn_mode.map_or(MAX_SUBCOLUMNS, SubcolumnMode::subcolumn_count),
            TableKind::Survival => 1,
            TableKind::PartsOfWhole if !has_row_titles => 1,
            _ => 0,
        };
    let field_prefix_cols = usize::from(has_row_titles)
        + usize::from(has_filter_col)
        + match target_kind {
            // XY X-column cells already count inside `max_cells` (`validate_tabular_cell_budget`),
            // so reserve only single-column headroom rather than multiplying by `MAX_SUBCOLUMNS`.
            TableKind::Xy | TableKind::Survival => 1,
            TableKind::PartsOfWhole if !has_row_titles => 1,
            _ => 0,
        };
    let data_col_limit = if matches!(target_kind, TableKind::Nested) {
        MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS)
    } else {
        MAX_DATA_SETS.saturating_mul(subcolumn_mode.subcolumn_count())
    };
    let max_cols = col_prefix_limit.saturating_add(data_col_limit).saturating_add(usize::from(has_filter_col));
    let header_slack = header_rows.saturating_mul(max_cols).min(65_536);
    let max_fields = max_cells.saturating_add(max_cells.min(MAX_ROWS).saturating_mul(field_prefix_cols)).saturating_add(header_slack).max(4_096);
    (max_cols, max_fields)
}

/// Import delimited CSV/TSV text into one or more typed [`DataSheet`]s honoring [`ImportFilterSpec`]
/// windowing (`row_window`, `col_window`, `row_match`, `decimate_every_k`), optional
/// `split_by_column`, and optional `extract_preamble_info` (`R17.7`).
pub fn import_csv_sheets_with_filter(
    base_id: impl Into<SheetId>,
    base_title: impl Into<String>,
    input: &str,
    spec: &CsvFilteredImportSpec<'_>,
) -> Result<CsvMultiImportResult, FormatError> {
    let CsvFilteredImportSpec { target_kind, subcolumn_mode, opts, filter, split_by_column, extract_preamble_info: extract_preamble_info_flag } =
        *spec;
    if split_by_column.is_some() && filter.row_match.is_some() {
        return Err(FormatError::InvalidPipeline {
            reason: String::from("cannot combine `split_by_column` and `filter.row_match` in the same CSV import"),
        });
    }
    subcolumn_mode.validate()?;
    if !target_kind.allows_subcolumn_mode(subcolumn_mode) {
        return Err(FormatError::Doc(DocError::IncompatibleSubcolumnMode { archetype: target_kind, mode: subcolumn_mode }));
    }

    if let Some((s, e)) = filter.row_window
        && e < s
    {
        return Err(FormatError::InvalidPipeline { reason: String::from("row_window end < start") });
    }
    if let Some((s, e)) = filter.col_window
        && e < s
    {
        return Err(FormatError::InvalidPipeline { reason: String::from("col_window end < start") });
    }
    let step = match filter.decimate_every_k {
        Some(0) => return Err(FormatError::InvalidPipeline { reason: String::from("decimate_every_k must be >= 1") }),
        Some(k) => k,
        None => 1,
    };

    let base_id = base_id.into();
    let base_title = base_title.into();
    let (sep_override, effective_input) = strip_sep_directive(input);
    let mut parse_opts = opts.clone();
    if let Some(sep) = sep_override {
        parse_opts.delimiter = sep;
    }
    parse_opts.parse_asterisk_exclusions = filter.parse_asterisk_exclusions;
    let (max_cols, max_fields) = csv_column_and_field_limits(
        target_kind,
        subcolumn_mode,
        None,
        parse_opts.has_row_titles,
        parse_opts.header_rows,
        split_by_column.is_some() || filter.row_match.is_some(),
        MAX_IMPORT_CELLS,
    );

    let r_start = filter.row_window.map_or(0, |(s, _)| s);
    let c_start = filter.col_window.map_or(0, |(s, _)| s);
    let capture_preamble = extract_preamble_info_flag && r_start > 0;
    let scanned = parse_delimited_window_with_quotes_and_limits(
        effective_input,
        &parse_opts,
        // The stripped `sep=` line is still row 0 of the file the window counts in.
        filter.row_window.map(|(s, e)| (s, e, usize::from(sep_override.is_some()))),
        filter.col_window,
        capture_preamble,
        max_cols,
        max_fields,
    )?;
    let mut active_rows = scanned.active_rows;
    let max_raw_cols = scanned.max_raw_cols_in_active;

    let mut warnings = Vec::new();
    let mut used_ids: HashSet<String> = HashSet::new();
    let info_sheet = if capture_preamble && !scanned.skipped_rows.is_empty() {
        build_preamble_info_if_present(
            &scanned.skipped_rows,
            parse_opts.decimal_separator,
            || make_deterministic_split_id(base_id.as_str(), "info", &mut used_ids),
            || clamp_csv_title(&format!("{base_title} — Info")),
        )?
    } else {
        None
    };

    if let Some((_, c_end_req)) = filter.col_window {
        if max_raw_cols == 0 || c_start >= max_raw_cols {
            active_rows.clear();
        } else {
            let c_end = c_end_req.min(max_raw_cols.saturating_sub(1));
            let target_width = c_end.saturating_sub(c_start).saturating_add(1);
            if active_rows.len().checked_mul(target_width).is_none_or(|n| n > max_fields) {
                return Err(FormatError::CsvParse { line: 1, reason: format!("delimited field count exceeds limit {max_fields}") });
            }
        }
    }

    let header_count = parse_opts.header_rows.min(active_rows.len());
    let headers = collapse_delimited_headers(active_rows.get(..header_count).unwrap_or(&[]));
    let data_rows_slice = active_rows.get(header_count..).unwrap_or(&[]);
    let total_cols = headers.len().max(data_rows_slice.iter().map(Vec::len).max().unwrap_or(0));

    if parse_opts.delimiter == ',' && parse_opts.decimal_separator == ',' {
        let header_cols = if header_count > 0 { headers.len() } else { 0 };
        if CsvOptions::detect_delimiter_for_decimal(effective_input, ',') != ',' {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                base_title.as_str(),
                "comma is both the column delimiter and the decimal separator, so values such as `1,5` were split into two columns; choose another delimiter if they are decimal numbers",
            ));
        } else if let Some(max_data_cols) = detect_decimal_comma_split_columns(header_cols, data_rows_slice) {
            let msg = if header_cols > 0 {
                format!(
                    "comma is both the column delimiter and the decimal separator: header has {header_cols} column(s) while unquoted numeric fields span {max_data_cols} column(s), so values such as `1,5` may have been split; choose another delimiter or quote decimal values"
                )
            } else {
                format!(
                    "comma is both the column delimiter and the decimal separator: headerless rows contain {max_data_cols} unquoted numeric column(s) forming decimal-comma pairs, so values such as `1,5` may have been split; choose another delimiter or quote decimal values"
                )
            };
            warnings.push(ImportWarning::new(ImportWarningKind::CoercedValue, base_title.as_str(), msg));
        }
    }

    if let Some(raw_disc_col) = split_by_column {
        let disc_col = raw_disc_col
            .checked_sub(c_start)
            .ok_or_else(|| FormatError::InvalidPipeline { reason: format!("`split_by_column` index {raw_disc_col} lies outside `col_window`") })?;
        let owned_data_rows: Vec<Vec<ParsedCsvField>> = active_rows.into_iter().skip(header_count).collect();
        let (split_headers, blocks) = split_tabular_rows_by_column(
            headers,
            owned_data_rows,
            &TabularSplitSpec { disc_col, raw_disc_col, total_cols, step, source_label: base_title.as_str(), context_desc: "delimited input" },
            &mut warnings,
            |row, col| row.get(col).map(|f| f.text.trim().to_owned()).unwrap_or_default(),
            |row| row.iter().all(|f| f.text.trim().is_empty()),
            |row, col| {
                if col < row.len() {
                    row.remove(col);
                }
            },
        )?;
        let mut sheets = Vec::with_capacity(blocks.len());
        let mut linked_ids = Vec::with_capacity(blocks.len());
        for block in blocks {
            let sheet_id = make_deterministic_split_id(base_id.as_str(), &block.label, &mut used_ids);
            let title = clamp_csv_title(&format!("{base_title} — {}", block.label));
            let import_ctx = CsvImportContext {
                target_kind,
                subcolumn_mode,
                explicit_x_subcolumn_mode: None,
                opts: &parse_opts,
                max_cells: MAX_IMPORT_CELLS,
                step: 1,
            };
            let mut ds = build_datasheet_from_parsed_csv_with_warnings(
                sheet_id.clone(),
                title,
                &split_headers,
                &block.rows,
                header_count,
                &import_ctx,
                &mut warnings,
            )?;
            if let Some(ref info) = info_sheet {
                ds.info_sheet_id = Some(info.id.clone());
            }
            if target_kind == TableKind::Xy {
                warnings.extend(collect_xy_temporal_x_warnings(&ds));
            }
            linked_ids.push(sheet_id);
            sheets.push(ds);
        }
        let final_info = info_sheet.map(|mut info| {
            info.linked_data_sheets = linked_ids;
            info
        });
        return Ok(CsvMultiImportResult { sheets, info_sheet: final_info, warnings });
    }

    let import_ctx =
        CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: None, opts: &parse_opts, max_cells: MAX_IMPORT_CELLS, step: 1 };
    let mut ds = if let Some(ref rm) = filter.row_match {
        let rel_col = rm
            .column
            .checked_sub(c_start)
            .ok_or_else(|| FormatError::InvalidPipeline { reason: format!("`row_match.column` index {} lies outside `col_window`", rm.column) })?;
        let owned_data_rows: Vec<Vec<ParsedCsvField>> = active_rows.into_iter().skip(header_count).collect();
        let (eff_headers, eff_rows, _) = filter_tabular_rows_by_match(
            headers,
            owned_data_rows,
            &TabularMatchFilterSpec { filter: rm, rel_col, total_cols, step, context_desc: "delimited input" },
            |row, col| row.get(col).map(|f| f.text.trim().to_owned()).unwrap_or_default(),
            |row, col| {
                if col < row.len() {
                    row.remove(col);
                }
            },
        )?;
        build_datasheet_from_parsed_csv_with_warnings(base_id.clone(), base_title, &eff_headers, &eff_rows, header_count, &import_ctx, &mut warnings)?
    } else {
        let raw_data_rows = active_rows.get(header_count..).unwrap_or(&[]);
        let step_ctx = CsvImportContext { step, ..import_ctx };
        build_datasheet_from_parsed_csv_with_warnings(base_id.clone(), base_title, &headers, raw_data_rows, header_count, &step_ctx, &mut warnings)?
    };
    if target_kind == TableKind::Xy {
        warnings.extend(collect_xy_temporal_x_warnings(&ds));
    }
    let final_info = info_sheet.map(|mut info| {
        ds.info_sheet_id = Some(info.id.clone());
        info.linked_data_sheets = vec![base_id];
        info
    });
    Ok(CsvMultiImportResult { sheets: vec![ds], info_sheet: final_info, warnings })
}

struct DelimitedWindowScan {
    skipped_rows: Vec<Vec<String>>,
    active_rows: Vec<Vec<ParsedCsvField>>,
    max_raw_cols_in_active: usize,
}

/// `row_window` is `(start, end, first)`: inclusive source rows, and the source row `input` begins at.
fn parse_delimited_window_with_quotes_and_limits(
    input: &str,
    opts: &CsvOptions,
    row_window: Option<(usize, usize, usize)>,
    col_window: Option<(usize, usize)>,
    capture_preamble: bool,
    max_cols: usize,
    max_fields: usize,
) -> Result<DelimitedWindowScan, FormatError> {
    enum WindowStop {
        Done,
        Err(FormatError),
    }

    let r_start = row_window.map_or(0, |(s, _, _)| s);
    let r_end = row_window.map(|(_, e, _)| e);
    let first_row = row_window.map_or(0, |(_, _, first)| first);
    let c_start = col_window.map_or(0, |(s, _)| s);
    let c_end = col_window.map(|(_, e)| e);

    let mut skipped_rows: Vec<Vec<String>> = Vec::new();
    let mut current_preamble_row: Vec<String> = Vec::new();
    let mut preamble_fields = 0_usize;

    let mut active_rows: Vec<Vec<ParsedCsvField>> = Vec::new();
    let mut current_row: Vec<ParsedCsvField> = Vec::new();
    let mut total_fields = 0_usize;
    let mut max_raw_cols_in_active = 0_usize;
    let scan_opts = DelimitedScanOptions { delimiter: opts.delimiter, quote_char: Some(opts.quote_char) };

    match scan_delimited(input, scan_opts, |field| {
        let r = field.record_index.saturating_add(first_row);
        let c = field.field_index;
        if r < r_start {
            if capture_preamble {
                if !field.text.trim().is_empty() {
                    let next_pre = preamble_fields.saturating_add(1);
                    if next_pre > max_fields {
                        return Err(WindowStop::Err(FormatError::CsvParse {
                            line: field.line,
                            reason: format!("delimited field count exceeds limit {max_fields}"),
                        }));
                    }
                    preamble_fields = next_pre;
                    current_preamble_row.push(field.text);
                }
                if field.end_of_record && !current_preamble_row.is_empty() {
                    skipped_rows.push(std::mem::take(&mut current_preamble_row));
                }
            }
            return Ok(());
        }
        if r_end.is_some_and(|e| r > e) {
            return Err(WindowStop::Done);
        }

        max_raw_cols_in_active = max_raw_cols_in_active.max(c.saturating_add(1));
        if c >= c_start && c_end.is_none_or(|e| c <= e) {
            if current_row.len() >= max_cols {
                return Err(WindowStop::Err(FormatError::CsvParse { line: field.line, reason: format!("column count exceeds limit {max_cols}") }));
            }
            let next_total = total_fields.saturating_add(1);
            if next_total > max_fields {
                return Err(WindowStop::Err(FormatError::CsvParse {
                    line: field.line,
                    reason: format!("delimited field count exceeds limit {max_fields}"),
                }));
            }
            total_fields = next_total;
            current_row.push(ParsedCsvField { text: field.text, quoted: field.quoted });
        }

        if field.end_of_record {
            if active_rows.len() >= MAX_ROWS + 16 {
                return Err(WindowStop::Err(FormatError::CsvParse { line: field.line, reason: format!("row count exceeds maximum {MAX_ROWS}") }));
            }
            active_rows.push(std::mem::take(&mut current_row));
            if r_end == Some(r) {
                return Err(WindowStop::Done);
            }
        }
        Ok(())
    }) {
        Ok(()) | Err(DelimitedVisitorError::Callback(WindowStop::Done)) => {}
        Err(DelimitedVisitorError::Callback(WindowStop::Err(err))) => return Err(err),
        Err(DelimitedVisitorError::Syntax(s)) => return Err(map_csv_scan_error(s)),
    }

    Ok(DelimitedWindowScan { skipped_rows, active_rows, max_raw_cols_in_active })
}

fn truncate_csv_utf8_to_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = 0_usize;
    for (idx, ch) in s.char_indices() {
        let next = idx + ch.len_utf8();
        if next > max_bytes {
            break;
        }
        end = next;
    }
    s.get(..end).unwrap_or("")
}

fn clamp_csv_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() <= MAX_TITLE_BYTES && validate_title(trimmed).is_ok() {
        return trimmed.to_owned();
    }
    let clipped = truncate_csv_utf8_to_bytes(trimmed, MAX_TITLE_BYTES.saturating_sub(3));
    format!("{clipped}...")
}

pub fn make_deterministic_split_id(base_id: &str, block_label: &str, used: &mut HashSet<String>) -> SheetId {
    let mut block_slug = String::with_capacity(block_label.len());
    let mut prev_sep = false;
    for ch in block_label.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            block_slug.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && !block_slug.is_empty() {
            block_slug.push('_');
            prev_sep = true;
        }
    }
    let clean_block = block_slug.trim_matches('_');
    let clean_base = base_id.trim();
    let raw_stem = if clean_block.is_empty() { format!("{clean_base}_block") } else { format!("{clean_base}_{clean_block}") };
    let max_stem = MAX_SHEET_ID_BYTES.saturating_sub(16);
    let stem_trimmed = truncate_csv_utf8_to_bytes(&raw_stem, max_stem).trim_end_matches('_');
    let base = if stem_trimmed.is_empty() || SheetId::try_new(stem_trimmed).is_err() { "csv_block" } else { stem_trimmed };
    if used.insert(base.to_owned())
        && let Ok(id) = SheetId::try_new(base)
    {
        return id;
    }
    let mut n = 2_usize;
    loop {
        let candidate = format!("{base}_{n}");
        if used.insert(candidate.clone())
            && let Ok(id) = SheetId::try_new(&candidate)
        {
            return id;
        }
        n = n.saturating_add(1);
    }
}

/// Import delimited CSV/TSV text into a typed [`DataSheet`] bounded by `max_cells`.
pub fn import_csv_to_datasheet_with_budget(
    id: impl Into<SheetId>,
    title: impl Into<String>,
    input: &str,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    opts: &CsvOptions,
    max_cells: usize,
) -> Result<DataSheet, FormatError> {
    import_csv_to_datasheet_with_context(
        id,
        title,
        input,
        &CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: None, opts, max_cells, step: 1 },
    )
}

#[derive(Clone, Copy)]
struct CsvImportContext<'a> {
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    explicit_x_subcolumn_mode: Option<SubcolumnMode>,
    opts: &'a CsvOptions,
    max_cells: usize,
    step: usize,
}

fn import_csv_to_datasheet_with_context(
    id: impl Into<SheetId>,
    title: impl Into<String>,
    input: &str,
    ctx: &CsvImportContext<'_>,
) -> Result<DataSheet, FormatError> {
    let CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode, opts, max_cells, .. } = *ctx;
    subcolumn_mode.validate()?;
    if !target_kind.allows_subcolumn_mode(subcolumn_mode) {
        return Err(FormatError::Doc(curvebook_doc::DocError::IncompatibleSubcolumnMode { archetype: target_kind, mode: subcolumn_mode }));
    }
    if let Some(x_sub) = explicit_x_subcolumn_mode {
        x_sub.validate()?;
        if target_kind != TableKind::Xy {
            return Err(FormatError::Doc(curvebook_doc::DocError::IncompatibleSubcolumnMode { archetype: target_kind, mode: x_sub }));
        }
    }
    let (sep_override, effective_input) = strip_sep_directive(input);
    let eff_opts_owned;
    let eff_opts = if let Some(sep) = sep_override {
        let mut cloned = opts.clone();
        cloned.delimiter = sep;
        eff_opts_owned = cloned;
        &eff_opts_owned
    } else {
        opts
    };
    let (max_cols, max_fields) = csv_column_and_field_limits(
        target_kind,
        subcolumn_mode,
        explicit_x_subcolumn_mode,
        eff_opts.has_row_titles,
        eff_opts.header_rows,
        false,
        max_cells,
    );
    let records = parse_delimited_records_with_quotes_and_limits(effective_input, eff_opts, max_cols, max_fields)?;

    let header_count = eff_opts.header_rows.min(records.len());
    let headers = collapse_delimited_headers(records.get(..header_count).unwrap_or(&[]));
    let data_rows = records.get(header_count..).unwrap_or(&[]);
    let eff_ctx = CsvImportContext { opts: eff_opts, ..*ctx };
    build_datasheet_from_parsed_csv(id.into(), title.into(), &headers, data_rows, header_count, &eff_ctx)
}

struct CsvGridSource<'a> {
    headers: &'a [ParsedCsvField],
    data_rows: &'a [Vec<ParsedCsvField>],
    step: usize,
    raw_col_count: usize,
    opts: &'a CsvOptions,
    err_line: usize,
    max_cells: usize,
    warnings: RefCell<Vec<ImportWarning>>,
}

impl TabularGridSource for CsvGridSource<'_> {
    fn row_count(&self) -> usize {
        self.data_rows.len().div_ceil(self.step.max(1))
    }

    fn raw_col_count(&self) -> usize {
        self.raw_col_count
    }

    fn header_raw(&self, col: usize) -> Option<&str> {
        self.headers.get(col).map(|f| f.text.as_str())
    }

    fn format_header_title(&self, col: usize, strip_subcol_suffix: bool) -> Result<Option<String>, FormatError> {
        let Some(raw_header) = self.headers.get(col).filter(|s| !s.text.trim().is_empty()) else {
            return Ok(None);
        };
        let unguarded = strip_csv_formula_guard_str(&raw_header.text);
        let base = if strip_subcol_suffix { strip_known_subcolumn_suffix(unguarded) } else { unguarded };
        let formatted = if raw_header.quoted {
            validate_title(base)?;
            base.to_owned()
        } else {
            sanitize_title(base)?
        };
        Ok(Some(formatted))
    }

    fn format_title_text(&self, raw: &str) -> Result<String, FormatError> {
        let unguarded = strip_csv_formula_guard_str(raw);
        if unguarded.trim().is_empty() { Ok(String::new()) } else { sanitize_title(unguarded) }
    }

    fn cell_at(&self, row: usize, col: usize) -> Option<Cell> {
        self.data_rows.get(row.saturating_mul(self.step)).and_then(|rec| rec.get(col)).map(|tok| parse_csv_field_cell(tok, self.opts))
    }

    fn supports_literal_text_reparse(&self) -> bool {
        true
    }

    fn cell_at_literal_text(&self, row: usize, col: usize) -> Option<Cell> {
        self.data_rows
            .get(row.saturating_mul(self.step))
            .and_then(|rec| rec.get(col))
            .map(|tok| parse_csv_field_cell_with_mode(tok, self.opts, CellParseMode::LiteralText))
    }

    fn label_at(&self, row: usize, col: usize) -> Option<String> {
        self.data_rows.get(row.saturating_mul(self.step)).and_then(|rec| rec.get(col)).map(|f| strip_csv_formula_guard_str(&f.text).to_owned())
    }

    fn check_cell_budget(&self, total_cells: usize) -> Result<(), FormatError> {
        check_csv_cell_limit(total_cells, self.err_line, self.max_cells)
    }

    fn overflow_error(&self) -> FormatError {
        FormatError::CsvParse { line: self.err_line, reason: String::from("table cell count overflow") }
    }

    fn record_warning(&self, warning: ImportWarning) {
        self.warnings.borrow_mut().push(warning);
    }
}

fn build_datasheet_from_parsed_csv(
    id: SheetId,
    title: String,
    headers: &[ParsedCsvField],
    data_rows: &[Vec<ParsedCsvField>],
    header_count: usize,
    ctx: &CsvImportContext<'_>,
) -> Result<DataSheet, FormatError> {
    let mut ignored = Vec::new();
    build_datasheet_from_parsed_csv_with_warnings(id, title, headers, data_rows, header_count, ctx, &mut ignored)
}

fn build_datasheet_from_parsed_csv_with_warnings(
    id: SheetId,
    title: String,
    headers: &[ParsedCsvField],
    data_rows: &[Vec<ParsedCsvField>],
    header_count: usize,
    ctx: &CsvImportContext<'_>,
    warnings: &mut Vec<ImportWarning>,
) -> Result<DataSheet, FormatError> {
    let CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode, opts, max_cells, step } = *ctx;
    let eff_step = step.max(1);
    let raw_col_count = headers.len().max(data_rows.iter().step_by(eff_step).map(Vec::len).max().unwrap_or(0));
    let src = CsvGridSource {
        headers,
        data_rows,
        step: eff_step,
        raw_col_count,
        opts,
        err_line: header_count.saturating_add(1),
        max_cells,
        warnings: RefCell::new(Vec::new()),
    };
    let ds = assemble_tabular_datasheet(id, title, target_kind, subcolumn_mode, explicit_x_subcolumn_mode, opts.has_row_titles, &src)?;
    warnings.extend(src.warnings.into_inner());
    Ok(ds)
}

fn check_csv_cell_limit(total_cells: usize, line: usize, max_cells: usize) -> Result<(), FormatError> {
    if total_cells > max_cells {
        return Err(FormatError::CsvParse {
            line,
            reason: format!("dense cell allocation {total_cells} exceeds remaining import budget {max_cells} (cap {MAX_IMPORT_CELLS})"),
        });
    }
    Ok(())
}

fn sanitize_title(raw: &str) -> Result<String, FormatError> {
    let trimmed = raw.trim().to_owned();
    validate_title(&trimmed)?;
    Ok(trimmed)
}

fn collapse_delimited_headers(header_rows: &[Vec<ParsedCsvField>]) -> Vec<ParsedCsvField> {
    match header_rows {
        [] => Vec::new(),
        [single] => single.clone(),
        many => {
            let raw_rows: Vec<Vec<String>> = many.iter().map(|row| row.iter().map(|f| f.text.clone()).collect()).collect();
            let col_count = many.iter().map(Vec::len).max().unwrap_or(0);
            let collapsed = collapse_merged_header_rows(&raw_rows);
            collapsed
                .into_iter()
                .enumerate()
                .take(col_count.max(many.first().map_or(0, Vec::len)))
                .map(|(col_idx, text)| {
                    let quoted = many.iter().any(|row| row.get(col_idx).is_some_and(|f| f.quoted));
                    ParsedCsvField { text, quoted }
                })
                .collect()
        }
    }
}

/// Collapse multi-row (possibly horizontally merged/blank-spanned) header rows into single column titles.
///
/// For `rows.len() > 1`, non-empty labels in upper header tiers are carried forward across adjacent
/// empty cells up to the last non-empty header column, then non-empty distinct tiers per column are
/// joined with `" - "`.
#[must_use]
pub fn collapse_merged_header_rows(rows: &[Vec<String>]) -> Vec<String> {
    match rows {
        [] => Vec::new(),
        [single] => single.clone(),
        many => {
            let active_cols = many.iter().map(|r| r.iter().rposition(|s| !s.trim().is_empty()).map_or(0, |idx| idx + 1)).max().unwrap_or(0);
            if active_cols == 0 {
                return Vec::new();
            }

            let mut expanded: Vec<Vec<String>> = Vec::with_capacity(many.len());
            for (tier_idx, row) in many.iter().enumerate() {
                let mut tier = Vec::with_capacity(active_cols);
                let mut carry: Option<String> = None;
                let fill_blanks = tier_idx + 1 < many.len();
                for col in 0..active_cols {
                    let cell = row.get(col).map(|s| s.trim()).unwrap_or("");
                    if !cell.is_empty() {
                        carry = Some(cell.to_owned());
                        tier.push(cell.to_owned());
                    } else if fill_blanks
                        && let Some(ref carried) = carry
                        && many.iter().skip(tier_idx + 1).any(|lower| lower.get(col).is_some_and(|s| !s.trim().is_empty()))
                    {
                        tier.push(carried.clone());
                    } else {
                        tier.push(String::new());
                    }
                }
                expanded.push(tier);
            }

            let mut out = Vec::with_capacity(active_cols);
            for col in 0..active_cols {
                let mut parts: Vec<&str> = Vec::with_capacity(expanded.len());
                for tier in &expanded {
                    if let Some(val) = tier.get(col).map(String::as_str)
                        && !val.is_empty()
                        && parts.last().copied() != Some(val)
                    {
                        parts.push(val);
                    }
                }
                out.push(parts.join(" - "));
            }
            out
        }
    }
}

/// Returns `Some(max_data_cols)` when `delimiter == ','` and `decimal_separator == ','` appear to
/// have split unquoted decimal-comma numbers (header overflow, mixed quoted, Unicode minus, or headerless pairs).
fn detect_decimal_comma_split_columns(header_cols: usize, data_rows: &[Vec<ParsedCsvField>]) -> Option<usize> {
    if header_cols == 0 {
        let mut max_cols = 0_usize;
        for row in data_rows.iter().filter(|r| r.iter().any(|f| !f.text.trim().is_empty())) {
            if row.len() < 2 || !row.len().is_multiple_of(2) {
                return None;
            }
            if row.iter().enumerate().any(|(i, f)| {
                let t = f.text.trim();
                f.quoted || !is_decimal_comma_fragment(t) || (i % 2 == 1 && t.starts_with(['-', '+', '\u{2212}']))
            }) {
                return None;
            }
            max_cols = max_cols.max(row.len());
        }
        return (max_cols > 0).then_some(max_cols);
    }
    data_rows
        .iter()
        .filter(|row| row.len() > header_cols)
        .filter(|row| {
            let unquoted = row.iter().filter(|f| !f.quoted && is_decimal_comma_fragment(f.text.trim())).count();
            let quoted = row.iter().filter(|f| f.quoted && curvebook_doc::parse_import_number(f.text.trim(), ',', Some('.')).is_some()).count();
            let leading_labels =
                row.iter().take_while(|f| !f.quoted && !f.text.trim().is_empty() && !is_decimal_comma_fragment(f.text.trim())).count();
            unquoted >= 2 && leading_labels + unquoted + quoted > header_cols
        })
        .map(Vec::len)
        .max()
}

fn is_decimal_comma_fragment(raw: &str) -> bool {
    let core = raw.strip_suffix('*').unwrap_or(raw);
    let core = core.strip_prefix(['-', '+', '\u{2212}']).unwrap_or(core).trim_start();
    if core.is_empty() {
        return false;
    }
    let mant = match core.find(['e', 'E']) {
        Some(idx) => {
            let exp = core.get(idx + 1..).unwrap_or("");
            let exp = exp.strip_prefix(['-', '+', '\u{2212}']).unwrap_or(exp);
            if exp.is_empty() || !exp.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            core.get(..idx).unwrap_or("")
        }
        None => core,
    };
    !mant.is_empty() && mant.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{CellValue, ImportFilterSpec, MAX_DATA_SETS, SubcolumnMode, TableArchetype, TableKind};

    use super::{CsvFilteredImportSpec, CsvOptions, import_csv_sheets_with_filter};

    #[test]
    fn csv_filter_applies_col_window_before_max_cols_and_reserves_multi_subcolumn_x() {
        // 1. Wide 320-column CSV exceeds `MAX_DATA_SETS` (256), but a 3-column `col_window` must succeed.
        let mut wide = String::new();
        for c in 0..320 {
            if c > 0 {
                wide.push(',');
            }
            wide.push_str(&format!("C{c}"));
        }
        wide.push('\n');
        for r in 1..=3 {
            for c in 0..320 {
                if c > 0 {
                    wide.push(',');
                }
                wide.push_str(&format!("{}", r * 1000 + c));
            }
            wide.push('\n');
        }
        let filter = ImportFilterSpec { col_window: Some((300, 302)), ..ImportFilterSpec::default() };
        let res = import_csv_sheets_with_filter(
            "wide",
            "Wide",
            &wide,
            &CsvFilteredImportSpec {
                target_kind: TableKind::Column,
                subcolumn_mode: SubcolumnMode::Single,
                opts: &CsvOptions::csv(),
                filter: &filter,
                split_by_column: None,
                extract_preamble_info: false,
            },
        )
        .expect("col_window on 320-col CSV must succeed");
        let ds = res.sheets.first().expect("one sheet");
        let TableArchetype::Column(col) = &ds.archetype else { panic!("expected Column") };
        assert_eq!(col.data_sets.len(), 3);
        assert_eq!(col.data_sets.first().map(|c| c.title.as_str()), Some("C300"));
        assert_eq!(col.data_sets.get(2).and_then(|c| c.cell(0, 0)).map(|c| c.value.clone()), Some(CellValue::Number(1302.0)));

        // 2. `TableKind::Xy` with 3-subcolumn X (`X:Mean, X:SD, X:N`) and `MAX_DATA_SETS` Y columns must not fail `max_cols`.
        let mut xy_csv = String::from("X:Mean,X:SD,X:N");
        for i in 0..MAX_DATA_SETS {
            xy_csv.push_str(&format!(",Y{i}"));
        }
        xy_csv.push_str("\n1,0.1,3");
        for i in 0..MAX_DATA_SETS {
            xy_csv.push_str(&format!(",{i}"));
        }
        xy_csv.push('\n');
        let xy_res = import_csv_sheets_with_filter(
            "xy-wide",
            "XY Wide",
            &xy_csv,
            &CsvFilteredImportSpec {
                target_kind: TableKind::Xy,
                subcolumn_mode: SubcolumnMode::Single,
                opts: &CsvOptions::csv(),
                filter: &ImportFilterSpec::default(),
                split_by_column: None,
                extract_preamble_info: false,
            },
        )
        .expect("XY with 3 X subcols + MAX_DATA_SETS Y cols must succeed");
        let TableArchetype::Xy(xy) = &xy_res.sheets.first().expect("sheet").archetype else { panic!("expected Xy") };
        assert_eq!(xy.data_sets.len(), MAX_DATA_SETS);
    }

    #[test]
    fn csv_detect_handles_multiline_quoted_cells_and_cr_only_bounded_prefix() {
        let multiline = "Name;Notes;Value\n\"A\";\"line1, with, commas\nline2, more, commas\";1,5\n\"B\";\"ok\";2,5\n";
        let detected = CsvOptions::detect(multiline);
        assert_eq!(detected.delimiter, ';', "multi-line quoted commas must not confuse delimiter detection");
        assert_eq!(detected.decimal_separator, ',');

        let cr_only = "X\tY\r1\t2\r3\t4\r";
        let cr_detected = CsvOptions::detect(cr_only);
        assert_eq!(cr_detected.delimiter, '\t');
    }

    #[test]
    fn csv_col_window_charges_padded_width_to_field_budget_and_xy_field_budget_is_bounded() {
        use super::{MAX_IMPORT_CELLS, csv_column_and_field_limits};
        use crate::FormatError;

        // CB-1558: XY field budget stays near 11M (not 522M) while column limit still reserves MAX_SUBCOLUMNS.
        let (xy_cols, xy_fields) = csv_column_and_field_limits(TableKind::Xy, SubcolumnMode::Single, None, false, 1, false, MAX_IMPORT_CELLS);
        assert!(xy_cols >= curvebook_doc::MAX_SUBCOLUMNS + MAX_DATA_SETS);
        assert!(xy_fields <= 12_000_000, "XY field budget should stay bounded near 11M, got {xy_fields}");

        // CB-1557: 1 wide row (1024 cols) + 12,000 short rows with col_window (0, 1023) exceeds 11M padded fields.
        let mut wide_first = String::with_capacity(200_000);
        for c in 0..1_024 {
            if c > 0 {
                wide_first.push(',');
            }
            wide_first.push_str(&format!("C{c}"));
        }
        wide_first.push('\n');
        for _ in 0..12_000 {
            wide_first.push_str("1\n");
        }
        let err = import_csv_sheets_with_filter(
            "ragged-bomb",
            "Ragged Bomb",
            &wide_first,
            &CsvFilteredImportSpec {
                target_kind: TableKind::Column,
                subcolumn_mode: SubcolumnMode::Single,
                opts: &CsvOptions::csv(),
                filter: &ImportFilterSpec { col_window: Some((0, 1_023)), ..ImportFilterSpec::default() },
                split_by_column: None,
                extract_preamble_info: false,
            },
        )
        .expect_err("col_window padded field explosion must be rejected against max_fields");
        assert!(matches!(err, FormatError::CsvParse { .. }));

        // Short rows under a legal col_window still read missing trailing fields as blank.
        let small_ragged = "A,B,C,D\n1,2,3,4\n5\n";
        let ok = import_csv_sheets_with_filter(
            "ragged-ok",
            "Ragged Ok",
            small_ragged,
            &CsvFilteredImportSpec {
                target_kind: TableKind::Column,
                subcolumn_mode: SubcolumnMode::Single,
                opts: &CsvOptions::csv(),
                filter: &ImportFilterSpec { col_window: Some((1, 3)), ..ImportFilterSpec::default() },
                split_by_column: None,
                extract_preamble_info: false,
            },
        )
        .expect("small ragged col_window must succeed");
        let TableArchetype::Column(col) = &ok.sheets[0].archetype else { panic!("expected Column") };
        assert_eq!(col.data_sets.len(), 3);
        assert_eq!(col.data_sets[0].cell(0, 0).map(|c| c.value.clone()), Some(CellValue::Number(2.0)));
        assert_eq!(col.data_sets[0].cell(1, 0).map(|c| c.value.clone()), Some(CellValue::Empty));
    }

    #[test]
    fn csv_known_subcol_suffix_sep_directive_and_mv_asterisk_warning() {
        use super::import_csv_to_datasheet;

        // CB-1772: Ratio titles containing colons are preserved while known `:Y1` suffixes strip cleanly.
        let grouped_csv = "Dilution 1:10,Dilution 1:10,Dilution 1:100,Dilution 1:100,Control:Y1,Control:Y2\n1,2,3,4,5,6\n";
        let grp_ds =
            import_csv_to_datasheet("g1", "Grouped", grouped_csv, TableKind::Grouped, SubcolumnMode::RawReplicates(2), &CsvOptions::csv()).unwrap();
        let TableArchetype::Grouped(grp) = &grp_ds.archetype else { panic!("expected Grouped") };
        let titles: Vec<&str> = grp.data_sets.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, vec!["Dilution 1:10", "Dilution 1:100", "Control"]);

        // CB-1777: Leading `sep=;` directive sets delimiter and is skipped before headers.
        let sep_csv = "sep=;\nDose;Resp\n1;10\n2;20\n";
        let detected = CsvOptions::detect(sep_csv);
        assert_eq!(detected.delimiter, ';');
        let xy_ds = import_csv_to_datasheet("s1", "Sep", sep_csv, TableKind::Xy, SubcolumnMode::Single, &CsvOptions::csv()).unwrap();
        let TableArchetype::Xy(xy) = &xy_ds.archetype else { panic!("expected Xy") };
        assert_eq!(xy.x_title, "Dose");
        assert_eq!(xy.data_sets[0].title, "Resp");
        assert_eq!(xy.x_cells[0][0].active_number(), Some(1.0));
        assert_eq!(xy.data_sets[0].cell(1, 0).and_then(|c| c.active_number()), Some(20.0));

        let sep_filtered = import_csv_sheets_with_filter(
            "s2",
            "SepFiltered",
            "\u{FEFF}\"sep=;\"\r\nDose;Resp\r\n1;10\r\n",
            &CsvFilteredImportSpec {
                target_kind: TableKind::Xy,
                subcolumn_mode: SubcolumnMode::Single,
                opts: &CsvOptions::csv(),
                filter: &ImportFilterSpec::default(),
                split_by_column: None,
                extract_preamble_info: false,
            },
        )
        .unwrap();
        let TableArchetype::Xy(xy2) = &sep_filtered.sheets[0].archetype else { panic!("expected Xy") };
        assert_eq!(xy2.x_title, "Dose");
        assert_eq!(xy2.data_sets[0].title, "Resp");

        // CB-1770: Unquoted trailing-asterisk tokens in an MV categorical column emit an explicit warning.
        let mv_res = import_csv_sheets_with_filter(
            "mv1",
            "MV Asterisk",
            "Reading\n5.1\n5.3*\nn/d*\n",
            &CsvFilteredImportSpec {
                target_kind: TableKind::MultipleVariables,
                subcolumn_mode: SubcolumnMode::Single,
                opts: &CsvOptions::csv(),
                filter: &ImportFilterSpec::default(),
                split_by_column: None,
                extract_preamble_info: false,
            },
        )
        .unwrap();
        assert!(
            mv_res.warnings.iter().any(|w| w.message.contains("Reading") && w.message.contains("2 trailing-asterisk")),
            "expected warning for dropped asterisk exclusions in MV categorical column, got {:?}",
            mv_res.warnings
        );
    }

    #[test]
    fn row_window_counts_the_separator_line_as_a_source_row() {
        let import = |row_window, extract_preamble_info| {
            let filter = ImportFilterSpec { row_window: Some(row_window), ..ImportFilterSpec::default() };
            let spec = CsvFilteredImportSpec {
                target_kind: TableKind::Column,
                subcolumn_mode: SubcolumnMode::Single,
                opts: &CsvOptions::csv(),
                filter: &filter,
                split_by_column: None,
                extract_preamble_info,
            };
            let res = import_csv_sheets_with_filter("w", "Window", "sep=;\nDose;Resp\n1;10\n2;20\n3;30\n", &spec).unwrap();
            let TableArchetype::Column(col) = &res.sheets[0].archetype else { panic!("expected Column") };
            let resp = &col.data_sets[1];
            (resp.title.clone(), (0..col.row_count()).filter_map(|r| resp.cell(r, 0).and_then(|c| c.active_number())).collect::<Vec<_>>())
        };
        // Rows as shown in the file: 0 = `sep=;`, 1 = titles, 2.. = data.
        for preamble in [false, true] {
            assert_eq!(import((1, 100), preamble), (String::from("Resp"), vec![10.0, 20.0, 30.0]));
            assert_eq!(import((1, 3), preamble), (String::from("Resp"), vec![10.0, 20.0]));
        }
        assert_eq!(import((0, 3), false), (String::from("Resp"), vec![10.0, 20.0]));
    }

    #[test]
    fn decimal_comma_split_warning_fires_only_on_unquoted_overflow_numeric_rows() {
        let import_warnings = |csv: &str, header_rows: usize| {
            let opts = CsvOptions { delimiter: ',', decimal_separator: ',', header_rows, ..CsvOptions::csv() };
            let spec = CsvFilteredImportSpec {
                target_kind: TableKind::Column,
                subcolumn_mode: SubcolumnMode::Single,
                opts: &opts,
                filter: &ImportFilterSpec::default(),
                split_by_column: None,
                extract_preamble_info: false,
            };
            import_csv_sheets_with_filter("dc", "CommaConflict", csv, &spec).unwrap().warnings
        };
        let warns = |ws: &[crate::error::ImportWarning]| {
            ws.iter().any(|w| w.message.contains("delimiter") && w.message.contains("decimal separator"))
        };
        for (csv, h) in [
            ("A,B\n1,1,2,2\n1,1,2,2\n", 1),
            ("A,B\n-1,5,2,75\n", 1),
            ("A\n1,5\n2,5\n", 1),
            ("A,B\n1,5e-2,2,3E+4\n", 1),
            ("A,B\n\u{2212}1,5,\u{2212}2,5\n", 1),
            ("A,B\n\"1,5\",2,5\n", 1),
            ("1,5,2,5\n3,5,4,5\n", 0),
        ] {
            let ws = import_warnings(csv, h);
            assert!(warns(&ws), "expected warning for {csv:?} (h={h}), got {ws:?}");
        }
        for (csv, h) in [
            ("A,B\n\"1,5\",\"2,5\"\n\"3,5\",\"4,5\"\n", 1),
            ("A,B,C\n1,2,3\n4,5,6\n", 1),
            ("A,B\n1,2,note\n3,4,\n", 1),
            ("1,2,3\n4,5,6\n", 0),
            ("\"1,5\",\"2,5\"\n\"3,5\",\"4,5\"\n", 0),
        ] {
            assert!(import_warnings(csv, h).is_empty(), "unexpected warning for {csv:?} (h={h})");
        }
    }
}
