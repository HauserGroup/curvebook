use std::collections::HashSet;

use curvebook_doc::error::{MAX_SHEET_ID_BYTES, MAX_TITLE_BYTES};
use curvebook_doc::{
    Cell, CellParseMode, DataSheet, DocError, ImportFilterSpec, InfoSheet, MAX_DATA_SETS, MAX_ROWS, MAX_SUBCOLUMNS, SheetId, SubcolumnMode,
    TableKind, validate_title,
};

use crate::error::{FormatError, ImportWarning};
use crate::import_common::{
    TabularGridSource, assemble_tabular_datasheet, build_preamble_info_if_present, filter_tabular_rows_by_match, split_tabular_rows_by_column,
};

use super::{
    CsvOptions, MAX_IMPORT_CELLS, ParsedCsvField, collect_xy_temporal_x_warnings, parse_csv_field_cell, parse_csv_field_cell_with_mode,
    parse_delimited_records_with_quotes_and_limits, strip_csv_formula_guard_str,
};

/// Detect contiguous multi-subcolumn `X` headers (`X:Mean/X:SD/X:N`, `X:Mean/X:Lower/X:Upper`,
/// `X/X:2/X:3`, `X:1/X:2/X:3`, or `X:X1/X:X2/...`) starting at `col_offset` so multi-subcolumn
/// `XyTable` CSV/XLSX round-trips preserve `X` subcolumns instead of shifting them into `Y` datasets.
pub(crate) fn detect_xy_x_subcolumn_header(headers: &[&str], col_offset: usize) -> Option<(String, SubcolumnMode)> {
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
        &CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: None, opts, max_cells: MAX_IMPORT_CELLS },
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
        &CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: x_subcolumn_mode, opts, max_cells: MAX_IMPORT_CELLS },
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

/// Import delimited CSV/TSV text into one or more typed [`DataSheet`]s honoring [`ImportFilterSpec`]
/// windowing (`row_window`, `col_window`, `row_match`, `decimate_every_k`), optional
/// `split_by_column`, and optional `extract_preamble_info` (`R17.7`).
#[allow(clippy::too_many_arguments)]
pub fn import_csv_sheets_with_filter(
    base_id: impl Into<SheetId>,
    base_title: impl Into<String>,
    input: &str,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    opts: &CsvOptions,
    filter: &ImportFilterSpec,
    split_by_column: Option<usize>,
    extract_preamble_info_flag: bool,
) -> Result<CsvMultiImportResult, FormatError> {
    if split_by_column.is_some() && filter.row_match.is_some() {
        return Err(FormatError::InvalidPipeline {
            reason: String::from("cannot combine `split_by_column` and `filter.row_match` in the same CSV import"),
        });
    }
    subcolumn_mode.validate()?;
    if !target_kind.allows_subcolumn_mode(subcolumn_mode) {
        return Err(FormatError::Doc(DocError::IncompatibleSubcolumnMode { archetype: target_kind, mode: subcolumn_mode }));
    }

    let base_id = base_id.into();
    let base_title = base_title.into();
    let mut parse_opts = opts.clone();
    parse_opts.parse_asterisk_exclusions = filter.parse_asterisk_exclusions;
    let prefix_cols = usize::from(parse_opts.has_row_titles)
        + usize::from(
            matches!(target_kind, TableKind::Xy | TableKind::Survival)
                || (matches!(target_kind, TableKind::PartsOfWhole) && !parse_opts.has_row_titles),
        );
    let data_col_limit = if matches!(target_kind, TableKind::Nested) {
        MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS)
    } else {
        MAX_DATA_SETS.saturating_mul(subcolumn_mode.subcolumn_count())
    };
    let max_cols = prefix_cols.saturating_add(data_col_limit).saturating_add(usize::from(split_by_column.is_some() || filter.row_match.is_some()));
    let header_slack = parse_opts.header_rows.saturating_mul(max_cols).min(65_536);
    let max_fields =
        MAX_IMPORT_CELLS.saturating_add(MAX_IMPORT_CELLS.min(MAX_ROWS).saturating_mul(prefix_cols)).saturating_add(header_slack).max(4_096);
    let mut records = parse_delimited_records_with_quotes_and_limits(input, &parse_opts, max_cols, max_fields)?;

    let (r_start, r_end_opt) = match filter.row_window {
        Some((s, e)) if e < s => return Err(FormatError::InvalidPipeline { reason: String::from("row_window end < start") }),
        Some((s, e)) => (s.min(records.len()), Some(e)),
        None => (0, None),
    };

    let mut warnings = Vec::new();
    let mut used_ids: HashSet<String> = HashSet::new();
    let info_sheet = if extract_preamble_info_flag && r_start > 0 {
        let skipped_rows: Vec<Vec<String>> =
            records.get(..r_start).unwrap_or(&[]).iter().map(|row| row.iter().map(|f| f.text.clone()).collect()).collect();
        build_preamble_info_if_present(
            &skipped_rows,
            parse_opts.decimal_separator,
            || make_deterministic_split_id(base_id.as_str(), "info", &mut used_ids),
            || clamp_csv_title(&format!("{base_title} — Info")),
        )?
    } else {
        None
    };

    let r_exclusive_end = match r_end_opt {
        Some(e) => {
            let inclusive_end = e.min(records.len().saturating_sub(1));
            if r_start >= records.len() || inclusive_end < r_start { r_start } else { inclusive_end.saturating_add(1) }
        }
        None => records.len(),
    };
    let after_start = records.get(r_start..r_exclusive_end).unwrap_or(&[]);

    let max_raw_cols = after_start.iter().map(Vec::len).max().unwrap_or(0);
    let (c_start, c_end_opt) = match filter.col_window {
        Some((s, e)) if e < s => return Err(FormatError::InvalidPipeline { reason: String::from("col_window end < start") }),
        Some((s, e)) => (s, Some(e.min(max_raw_cols.saturating_sub(1)))),
        None => (0, None),
    };

    let step = match filter.decimate_every_k {
        Some(0) => return Err(FormatError::InvalidPipeline { reason: String::from("decimate_every_k must be >= 1") }),
        Some(k) => k,
        None => 1,
    };

    // Only materialize a windowed copy when `col_window` is set; otherwise borrow directly from
    // `records` (or move rows out via `into_iter` for `split`/`row_match`), eliminating the two
    // full-grid deep clones on default CSV/TSV imports (`CB-1192`).
    let mut windowed_owned: Option<Vec<Vec<ParsedCsvField>>> = if c_start == 0 && c_end_opt.is_none() {
        None
    } else if max_raw_cols == 0 || c_start >= max_raw_cols {
        Some(Vec::new())
    } else {
        let c_end = c_end_opt.unwrap_or_else(|| max_raw_cols.saturating_sub(1));
        Some(
            after_start
                .iter()
                .map(|row| (c_start..=c_end).map(|c| row.get(c).cloned().unwrap_or(ParsedCsvField { text: String::new(), quoted: false })).collect())
                .collect(),
        )
    };

    let active_slice: &[Vec<ParsedCsvField>] = match windowed_owned.as_deref() {
        Some(w) => w,
        None => records.get(r_start..r_exclusive_end).unwrap_or(&[]),
    };
    let header_count = parse_opts.header_rows.min(active_slice.len());
    let headers = collapse_delimited_headers(active_slice.get(..header_count).unwrap_or(&[]));
    let raw_data_rows = active_slice.get(header_count..).unwrap_or(&[]);
    let total_cols = headers.len().max(raw_data_rows.iter().map(Vec::len).max().unwrap_or(0));

    if let Some(raw_disc_col) = split_by_column {
        let disc_col = raw_disc_col
            .checked_sub(c_start)
            .ok_or_else(|| FormatError::InvalidPipeline { reason: format!("`split_by_column` index {raw_disc_col} lies outside `col_window`") })?;
        let owned_data_rows: Vec<Vec<ParsedCsvField>> = if let Some(mut w) = windowed_owned.take() {
            w.drain(header_count..).collect()
        } else {
            records.truncate(r_exclusive_end);
            records.into_iter().skip(r_start.saturating_add(header_count)).collect()
        };
        let (split_headers, blocks) = split_tabular_rows_by_column(
            headers,
            owned_data_rows,
            disc_col,
            raw_disc_col,
            total_cols,
            step,
            base_title.as_str(),
            "delimited input",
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
            let import_ctx =
                CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: None, opts: &parse_opts, max_cells: MAX_IMPORT_CELLS };
            let mut ds = build_datasheet_from_parsed_csv(sheet_id.clone(), title, &split_headers, &block.rows, header_count, &import_ctx)?;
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
        CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: None, opts: &parse_opts, max_cells: MAX_IMPORT_CELLS };
    let mut ds = if let Some(ref rm) = filter.row_match {
        let rel_col = rm
            .column
            .checked_sub(c_start)
            .ok_or_else(|| FormatError::InvalidPipeline { reason: format!("`row_match.column` index {} lies outside `col_window`", rm.column) })?;
        let owned_data_rows: Vec<Vec<ParsedCsvField>> = if let Some(mut w) = windowed_owned.take() {
            w.drain(header_count..).collect()
        } else {
            records.truncate(r_exclusive_end);
            records.into_iter().skip(r_start.saturating_add(header_count)).collect()
        };
        let (eff_headers, eff_rows, _) = filter_tabular_rows_by_match(
            headers,
            owned_data_rows,
            rm,
            rel_col,
            total_cols,
            step,
            "delimited input",
            |row, col| row.get(col).map(|f| f.text.trim().to_owned()).unwrap_or_default(),
            |row, col| {
                if col < row.len() {
                    row.remove(col);
                }
            },
        )?;
        build_datasheet_from_parsed_csv(base_id.clone(), base_title, &eff_headers, &eff_rows, header_count, &import_ctx)?
    } else {
        build_datasheet_from_parsed_csv_with_step(base_id.clone(), base_title, &headers, raw_data_rows, step, header_count, &import_ctx)?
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

pub(crate) fn make_deterministic_split_id(base_id: &str, block_label: &str, used: &mut HashSet<String>) -> SheetId {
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
pub(crate) fn import_csv_to_datasheet_with_budget(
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
        &CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: None, opts, max_cells },
    )
}

#[derive(Clone, Copy)]
struct CsvImportContext<'a> {
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    explicit_x_subcolumn_mode: Option<SubcolumnMode>,
    opts: &'a CsvOptions,
    max_cells: usize,
}

fn import_csv_to_datasheet_with_context(
    id: impl Into<SheetId>,
    title: impl Into<String>,
    input: &str,
    ctx: &CsvImportContext<'_>,
) -> Result<DataSheet, FormatError> {
    let CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode, opts, max_cells } = *ctx;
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
    let prefix_cols = usize::from(opts.has_row_titles)
        + match target_kind {
            TableKind::Xy => explicit_x_subcolumn_mode.map_or(MAX_SUBCOLUMNS, SubcolumnMode::subcolumn_count),
            TableKind::Survival => 1,
            TableKind::PartsOfWhole if !opts.has_row_titles => 1,
            _ => 0,
        };
    let data_col_limit = if matches!(target_kind, TableKind::Nested) {
        MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS)
    } else {
        MAX_DATA_SETS.saturating_mul(subcolumn_mode.subcolumn_count())
    };
    let max_cols = prefix_cols.saturating_add(data_col_limit);
    let header_slack = opts.header_rows.saturating_mul(max_cols).min(65_536);
    let max_fields = max_cells.saturating_add(max_cells.min(MAX_ROWS).saturating_mul(prefix_cols)).saturating_add(header_slack).max(4_096);
    let records = parse_delimited_records_with_quotes_and_limits(input, opts, max_cols, max_fields)?;

    let header_count = opts.header_rows.min(records.len());
    let headers = collapse_delimited_headers(records.get(..header_count).unwrap_or(&[]));
    let data_rows = records.get(header_count..).unwrap_or(&[]);
    build_datasheet_from_parsed_csv(id.into(), title.into(), &headers, data_rows, header_count, ctx)
}

struct CsvGridSource<'a> {
    headers: &'a [ParsedCsvField],
    data_rows: &'a [Vec<ParsedCsvField>],
    step: usize,
    raw_col_count: usize,
    opts: &'a CsvOptions,
    err_line: usize,
    max_cells: usize,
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
        let base = if strip_subcol_suffix { unguarded.rsplit_once(':').map_or(unguarded, |(lhs, _)| lhs) } else { unguarded };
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
}

fn build_datasheet_from_parsed_csv(
    id: SheetId,
    title: String,
    headers: &[ParsedCsvField],
    data_rows: &[Vec<ParsedCsvField>],
    header_count: usize,
    ctx: &CsvImportContext<'_>,
) -> Result<DataSheet, FormatError> {
    build_datasheet_from_parsed_csv_with_step(id, title, headers, data_rows, 1, header_count, ctx)
}

fn build_datasheet_from_parsed_csv_with_step(
    id: SheetId,
    title: String,
    headers: &[ParsedCsvField],
    data_rows: &[Vec<ParsedCsvField>],
    step: usize,
    header_count: usize,
    ctx: &CsvImportContext<'_>,
) -> Result<DataSheet, FormatError> {
    let CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode, opts, max_cells } = *ctx;
    let eff_step = step.max(1);
    let raw_col_count = headers.len().max(data_rows.iter().step_by(eff_step).map(Vec::len).max().unwrap_or(0));
    let src = CsvGridSource { headers, data_rows, step: eff_step, raw_col_count, opts, err_line: header_count.saturating_add(1), max_cells };
    assemble_tabular_datasheet(id, title, target_kind, subcolumn_mode, explicit_x_subcolumn_mode, opts.has_row_titles, &src)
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
