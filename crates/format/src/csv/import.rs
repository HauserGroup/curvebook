use std::collections::{HashMap, HashSet};

use curvebook_doc::error::{MAX_SHEET_ID_BYTES, MAX_TITLE_BYTES};
use curvebook_doc::{
    ColumnDesignHint, ColumnTable, ContingencyTable, DataSetColumn, DataSheet, DocError, GroupedTable, ImportFilterSpec, InfoSheet, MAX_DATA_SETS,
    MAX_ROWS, MAX_SUBCOLUMNS, MultipleVariablesTable, NestedGroupColumn, NestedTable, PartsOfWholeTable, SheetId, SubcolumnMode, SurvivalTable,
    TableArchetype, TableKind, XColumnMode, XyTable, default_column_label, validate_data_sets, validate_rows, validate_subcolumns, validate_title,
};

use crate::error::{FormatError, ImportWarning, ImportWarningKind};
use crate::preamble::{build_preamble_info_sheet, extract_preamble_info};

use super::{
    CsvOptions, MAX_IMPORT_CELLS, ParsedCsvField, collect_xy_temporal_x_warnings, parse_csv_field_cell,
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
    let records = parse_delimited_records_with_quotes_and_limits(input, &parse_opts, max_cols, max_fields)?;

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
        let preamble = extract_preamble_info(&skipped_rows, parse_opts.decimal_separator);
        if preamble.is_empty() {
            None
        } else {
            let info_id = make_deterministic_split_id(base_id.as_str(), "info", &mut used_ids);
            let info_title = clamp_csv_title(&format!("{base_title} — Info"));
            build_preamble_info_sheet(info_id, info_title, &preamble, Vec::new())?
        }
    } else {
        None
    };

    let after_start = match r_end_opt {
        Some(e) => {
            let inclusive_end = e.min(records.len().saturating_sub(1));
            if r_start >= records.len() || inclusive_end < r_start { &[][..] } else { records.get(r_start..=inclusive_end).unwrap_or(&[]) }
        }
        None => records.get(r_start..).unwrap_or(&[]),
    };

    let max_raw_cols = after_start.iter().map(Vec::len).max().unwrap_or(0);
    let (c_start, c_end_opt) = match filter.col_window {
        Some((s, e)) if e < s => return Err(FormatError::InvalidPipeline { reason: String::from("col_window end < start") }),
        Some((s, e)) => (s, Some(e.min(max_raw_cols.saturating_sub(1)))),
        None => (0, None),
    };
    let windowed_records: Vec<Vec<ParsedCsvField>> = if c_start == 0 && c_end_opt.is_none() {
        after_start.to_vec()
    } else if max_raw_cols == 0 || c_start >= max_raw_cols {
        Vec::new()
    } else {
        let c_end = c_end_opt.unwrap_or_else(|| max_raw_cols.saturating_sub(1));
        after_start
            .iter()
            .map(|row| (c_start..=c_end).map(|c| row.get(c).cloned().unwrap_or(ParsedCsvField { text: String::new(), quoted: false })).collect())
            .collect()
    };

    let header_count = parse_opts.header_rows.min(windowed_records.len());
    let headers = collapse_delimited_headers(windowed_records.get(..header_count).unwrap_or(&[]));
    let raw_data_rows = windowed_records.get(header_count..).unwrap_or(&[]);

    let step = match filter.decimate_every_k {
        Some(0) => return Err(FormatError::InvalidPipeline { reason: String::from("decimate_every_k must be >= 1") }),
        Some(k) => k,
        None => 1,
    };
    let total_cols = headers.len().max(raw_data_rows.iter().map(Vec::len).max().unwrap_or(0));

    if let Some(raw_disc_col) = split_by_column {
        let disc_col = raw_disc_col
            .checked_sub(c_start)
            .ok_or_else(|| FormatError::InvalidPipeline { reason: format!("`split_by_column` index {raw_disc_col} lies outside `col_window`") })?;
        if disc_col >= total_cols {
            return Err(FormatError::InvalidPipeline {
                reason: format!("`split_by_column` index {raw_disc_col} is out of bounds for {total_cols}-column delimited input"),
            });
        }
        let mut block_order: Vec<String> = Vec::new();
        let mut block_map: HashMap<String, Vec<Vec<ParsedCsvField>>> = HashMap::new();
        let mut unlabeled = 0_usize;
        for orig_row in raw_data_rows {
            if orig_row.iter().all(|f| f.text.trim().is_empty()) {
                continue;
            }
            let key = orig_row.get(disc_col).map(|f| f.text.trim().to_owned()).unwrap_or_default();
            if key.is_empty() {
                unlabeled = unlabeled.saturating_add(1);
                continue;
            }
            let mut row = orig_row.clone();
            if disc_col < row.len() {
                row.remove(disc_col);
            }
            if !block_map.contains_key(&key) {
                block_order.push(key.clone());
            }
            block_map.entry(key).or_default().push(row);
        }
        if unlabeled > 0 {
            warnings.push(ImportWarning::new(
                ImportWarningKind::IgnoredSection,
                base_title.as_str(),
                format!("skipped {unlabeled} non-empty row(s) with an empty value in `split_by_column` {raw_disc_col}"),
            ));
        }
        if block_order.is_empty() {
            return Err(FormatError::InvalidPipeline { reason: format!("`split_by_column` {raw_disc_col} produced no non-empty blocks") });
        }
        let mut split_headers = headers;
        if disc_col < split_headers.len() {
            split_headers.remove(disc_col);
        }
        let mut sheets = Vec::with_capacity(block_order.len());
        let mut linked_ids = Vec::with_capacity(block_order.len());
        for block_key in block_order {
            let block_rows: Vec<Vec<ParsedCsvField>> = block_map.remove(&block_key).unwrap_or_default().into_iter().step_by(step).collect();
            let sheet_id = make_deterministic_split_id(base_id.as_str(), &block_key, &mut used_ids);
            let title = clamp_csv_title(&format!("{base_title} — {block_key}"));
            let import_ctx =
                CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: None, opts: &parse_opts, max_cells: MAX_IMPORT_CELLS };
            let mut ds = build_datasheet_from_parsed_csv(sheet_id.clone(), title, &split_headers, &block_rows, header_count, &import_ctx)?;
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

    let (eff_headers, eff_rows) = if let Some(ref rm) = filter.row_match {
        let rel_col = rm
            .column
            .checked_sub(c_start)
            .ok_or_else(|| FormatError::InvalidPipeline { reason: format!("`row_match.column` index {} lies outside `col_window`", rm.column) })?;
        if rel_col >= total_cols {
            return Err(FormatError::InvalidPipeline {
                reason: format!("`row_match.column` index {} is out of bounds for {total_cols}-column delimited input", rm.column),
            });
        }
        let needle = rm.equals.trim();
        let mut kept = Vec::new();
        for orig_row in raw_data_rows {
            if orig_row.get(rel_col).is_some_and(|f| f.text.trim() == needle) {
                let mut row = orig_row.clone();
                if rm.drop_column && rel_col < row.len() {
                    row.remove(rel_col);
                }
                kept.push(row);
            }
        }
        let decimated: Vec<Vec<ParsedCsvField>> = kept.into_iter().step_by(step).collect();
        let mut h = headers;
        if rm.drop_column && rel_col < h.len() {
            h.remove(rel_col);
        }
        (h, decimated)
    } else {
        let decimated: Vec<Vec<ParsedCsvField>> = raw_data_rows.iter().step_by(step).cloned().collect();
        (headers, decimated)
    };

    let import_ctx =
        CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode: None, opts: &parse_opts, max_cells: MAX_IMPORT_CELLS };
    let mut ds = build_datasheet_from_parsed_csv(base_id.clone(), base_title, &eff_headers, &eff_rows, header_count, &import_ctx)?;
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

fn build_datasheet_from_parsed_csv(
    id: SheetId,
    title: String,
    headers: &[ParsedCsvField],
    data_rows: &[Vec<ParsedCsvField>],
    header_count: usize,
    ctx: &CsvImportContext<'_>,
) -> Result<DataSheet, FormatError> {
    let CsvImportContext { target_kind, subcolumn_mode, explicit_x_subcolumn_mode, opts, max_cells } = *ctx;
    let row_count = data_rows.len();
    validate_rows(row_count)?;

    let raw_col_count = headers.len().max(data_rows.iter().map(Vec::len).max().unwrap_or(0));
    let has_row_titles = opts.has_row_titles && raw_col_count > 0;
    let mut col_offset = usize::from(has_row_titles);
    let err_line = header_count.saturating_add(1);

    let arch = match target_kind {
        TableKind::Xy => {
            let header_strs: Vec<&str> = headers.iter().map(|f| f.text.as_str()).collect();
            let detected_x = detect_xy_x_subcolumn_header(&header_strs, col_offset);
            let x_sub_mode = explicit_x_subcolumn_mode.or_else(|| detected_x.as_ref().map(|(_, m)| *m)).unwrap_or(SubcolumnMode::Single);
            let x_subs = x_sub_mode.subcolumn_count();
            let x_title_field = headers.get(col_offset).filter(|f| !f.text.trim().is_empty());
            let x_col_idx = col_offset;
            let available_x_cols = raw_col_count.saturating_sub(col_offset).min(x_subs);
            col_offset = col_offset.saturating_add(available_x_cols);
            let subs = subcolumn_mode.subcolumn_count();
            let data_cols = raw_col_count.saturating_sub(col_offset);
            let ds_count = data_cols.div_ceil(subs);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, subs, x_subs, err_line, max_cells)?;
            let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: x_sub_mode }, subcolumn_mode, ds_count, row_count)?;
            xy.x_title = match detected_x {
                Some((base, _)) => sanitize_title(strip_csv_formula_guard_str(&base))?,
                None => match x_title_field {
                    Some(f) => header_field_title(f)?,
                    None => String::from("X"),
                },
            };
            assign_row_titles(&mut xy.row_titles, data_rows, has_row_titles);
            xy.row_titles_expanded = opts.has_row_titles;
            for (r, rec) in data_rows.iter().enumerate() {
                for s in 0..available_x_cols {
                    if let Some(tok) = rec.get(x_col_idx + s) {
                        xy.set_x_subcell(r, s, parse_csv_field_cell(tok, opts))?;
                    }
                }
            }
            populate_datasets(&mut xy.data_sets, data_rows, headers, col_offset, subs, opts)?;
            TableArchetype::Xy(xy)
        }
        TableKind::Column => {
            let subs = subcolumn_mode.subcolumn_count();
            let ds_count = raw_col_count.saturating_sub(col_offset).div_ceil(subs);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, subs, 0, err_line, max_cells)?;
            let hint = if subcolumn_mode.is_pre_summarized() { ColumnDesignHint::PrecomputedError } else { ColumnDesignHint::UnpairedReplicates };
            let mut col = ColumnTable::new_with_subcolumns(hint, subcolumn_mode, ds_count, row_count)?;
            assign_row_titles(&mut col.row_titles, data_rows, has_row_titles);
            col.row_titles_expanded = opts.has_row_titles;
            populate_datasets(&mut col.data_sets, data_rows, headers, col_offset, subs, opts)?;
            TableArchetype::Column(col)
        }
        TableKind::Grouped => {
            let subs = subcolumn_mode.subcolumn_count();
            let ds_count = raw_col_count.saturating_sub(col_offset).div_ceil(subs);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, subs, 0, err_line, max_cells)?;
            let mut grp = GroupedTable::new(subcolumn_mode, ds_count, row_count)?;
            assign_row_titles(&mut grp.row_titles, data_rows, has_row_titles);
            populate_datasets(&mut grp.data_sets, data_rows, headers, col_offset, subs, opts)?;
            TableArchetype::Grouped(grp)
        }
        TableKind::Contingency => {
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, 1, 0, err_line, max_cells)?;
            let mut cont = ContingencyTable::new(ds_count, row_count)?;
            assign_row_titles(&mut cont.row_titles, data_rows, has_row_titles);
            populate_datasets(&mut cont.data_sets, data_rows, headers, col_offset, 1, opts)?;
            TableArchetype::Contingency(cont)
        }
        TableKind::Survival => {
            let time_title_field = headers.get(col_offset).filter(|f| !f.text.trim().is_empty());
            let time_col = col_offset;
            if raw_col_count > col_offset {
                col_offset += 1;
            }
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, 1, 1, err_line, max_cells)?;
            let mut surv = SurvivalTable::new(ds_count, row_count)?;
            surv.time_title = match time_title_field {
                Some(f) => header_field_title(f)?,
                None => String::from("Elapsed Time"),
            };
            assign_row_titles(&mut surv.row_titles, data_rows, has_row_titles);
            surv.row_titles_expanded = opts.has_row_titles;
            for (r, rec) in data_rows.iter().enumerate() {
                if let Some(tok) = rec.get(time_col)
                    && let Some(slot) = surv.times.get_mut(r)
                {
                    *slot = parse_csv_field_cell(tok, opts);
                }
            }
            populate_datasets(&mut surv.cohorts, data_rows, headers, col_offset, 1, opts)?;
            TableArchetype::Survival(surv)
        }
        TableKind::PartsOfWhole => {
            let label_col = col_offset;
            if raw_col_count > col_offset && !opts.has_row_titles {
                col_offset += 1;
            }
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, 1, 0, err_line, max_cells)?;
            let mut pow = PartsOfWholeTable::new(ds_count, row_count)?;
            if has_row_titles {
                assign_row_titles(&mut pow.slice_labels, data_rows, true);
            } else if !opts.has_row_titles {
                pow.slice_labels =
                    data_rows.iter().map(|r| r.get(label_col).map(|f| strip_csv_formula_guard_str(&f.text).to_owned()).unwrap_or_default()).collect();
            }
            populate_datasets(&mut pow.data_sets, data_rows, headers, col_offset, 1, opts)?;
            TableArchetype::PartsOfWhole(pow)
        }
        TableKind::MultipleVariables => {
            let var_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(var_count)?;
            validate_csv_cell_budget(row_count, var_count, 1, 0, err_line, max_cells)?;
            let mut mv = MultipleVariablesTable::new(var_count, row_count)?;
            assign_row_titles(&mut mv.row_titles, data_rows, has_row_titles);
            mv.row_titles_expanded = opts.has_row_titles;
            for (idx, var) in mv.variables.iter_mut().enumerate() {
                let c = col_offset + idx;
                if let Some(h) = headers.get(c).filter(|s| !s.text.trim().is_empty()) {
                    var.title = header_field_title(h)?;
                }
                for (r, rec) in data_rows.iter().enumerate() {
                    if let Some(tok) = rec.get(c)
                        && let Some(slot) = var.cells.get_mut(r)
                    {
                        *slot = parse_csv_field_cell(tok, opts);
                    }
                }
                var.refresh_inferred_role();
            }
            TableArchetype::MultipleVariables(mv)
        }
        TableKind::Nested => import_csv_nested_table(&CsvNestedContext {
            headers,
            data_rows,
            col_offset,
            raw_col_count,
            row_count,
            has_row_titles,
            subcolumn_mode,
            opts,
            err_line,
            max_cells,
        })?,
    };

    Ok(DataSheet::new(id, title, arch)?)
}

struct CsvNestedContext<'a> {
    headers: &'a [ParsedCsvField],
    data_rows: &'a [Vec<ParsedCsvField>],
    col_offset: usize,
    raw_col_count: usize,
    row_count: usize,
    has_row_titles: bool,
    subcolumn_mode: SubcolumnMode,
    opts: &'a CsvOptions,
    err_line: usize,
    max_cells: usize,
}

fn import_csv_nested_table(ctx: &CsvNestedContext<'_>) -> Result<TableArchetype, FormatError> {
    let expected_value_cols = ctx.raw_col_count.saturating_sub(ctx.col_offset);
    let mut value_headers: Vec<String> = ctx.headers.get(ctx.col_offset..).unwrap_or(&[]).iter().map(|f| f.text.clone()).collect();
    if value_headers.len() < expected_value_cols {
        value_headers.resize(expected_value_cols, String::new());
    }
    let groups_spec = parse_nested_column_groups(&value_headers, ctx.col_offset, ctx.subcolumn_mode);
    let group_count = groups_spec.len();
    validate_data_sets(group_count)?;
    let mut total_units: usize = 0;
    for spec in &groups_spec {
        let units = spec.col_indices.len().max(1);
        validate_subcolumns(units)?;
        total_units = total_units
            .checked_add(units)
            .ok_or_else(|| FormatError::CsvParse { line: ctx.err_line, reason: String::from("table cell count overflow") })?;
    }
    let total_cells = ctx
        .row_count
        .checked_mul(total_units)
        .ok_or_else(|| FormatError::CsvParse { line: ctx.err_line, reason: String::from("table cell count overflow") })?;
    check_csv_cell_limit(total_cells, ctx.err_line, ctx.max_cells)?;

    let mut nested = NestedTable::new(group_count, 1, ctx.row_count)?;
    assign_row_titles(&mut nested.row_titles, ctx.data_rows, ctx.has_row_titles);
    nested.row_titles_expanded = ctx.opts.has_row_titles;
    for (g_idx, spec) in groups_spec.iter().enumerate() {
        let stripped_group = strip_csv_formula_guard_str(&spec.group_title);
        let title_str = if stripped_group.trim().is_empty() { default_column_label(g_idx) } else { sanitize_title(stripped_group)? };
        let units = spec.col_indices.len().max(1);
        let mut grp = NestedGroupColumn::new(title_str, units, ctx.row_count)?;
        for (u_idx, raw_sub) in spec.sub_titles.iter().enumerate() {
            if let Some(sub_title) = raw_sub.as_ref().map(|s| strip_csv_formula_guard_str(s).trim()).filter(|s| !s.is_empty())
                && let Some(slot) = grp.subcolumn_titles.get_mut(u_idx)
            {
                *slot = sanitize_title(sub_title)?;
            }
        }
        for (r, rec) in ctx.data_rows.iter().enumerate() {
            for (u_idx, &col_idx) in spec.col_indices.iter().enumerate() {
                if let Some(tok) = rec.get(col_idx)
                    && let Some(row_cells) = grp.cells.get_mut(r)
                    && let Some(cell) = row_cells.get_mut(u_idx)
                {
                    *cell = parse_csv_field_cell(tok, ctx.opts);
                }
            }
        }
        if let Some(slot) = nested.groups.get_mut(g_idx) {
            *slot = grp;
        }
    }
    Ok(TableArchetype::Nested(nested))
}

struct NestedColumnGroupSpec {
    group_title: String,
    col_indices: Vec<usize>,
    sub_titles: Vec<Option<String>>,
}

fn parse_nested_column_groups(value_headers: &[String], col_offset: usize, subcolumn_mode: SubcolumnMode) -> Vec<NestedColumnGroupSpec> {
    if value_headers.is_empty() {
        return Vec::new();
    }

    let split_pairs: Vec<Option<(&str, &str)>> =
        value_headers.iter().map(|h| h.rsplit_once(':').filter(|(p, s)| !p.trim().is_empty() && !s.trim().is_empty())).collect();

    let all_colon = split_pairs.iter().all(Option::is_some);
    let any_adjacent_colon_match = split_pairs.windows(2).any(|w| matches!(*w, [Some((p1, _)), Some((p2, _))] if p1.trim() == p2.trim()));

    if all_colon || any_adjacent_colon_match {
        return group_nested_by_colon(value_headers, &split_pairs, col_offset);
    }

    let chunk = match subcolumn_mode {
        SubcolumnMode::RawReplicates(k) if k > 1 => k,
        _ => 1,
    };
    if chunk > 1 && value_headers.len() >= chunk && value_headers.len().is_multiple_of(chunk) {
        return value_headers
            .chunks(chunk)
            .enumerate()
            .map(|(chunk_idx, cols)| {
                let start = col_offset + chunk_idx * chunk;
                let group_title = cols.first().map(|s| s.trim().to_owned()).unwrap_or_default();
                let col_indices = (start..start + cols.len()).collect();
                let sub_titles = cols.iter().map(|s| (!s.trim().is_empty()).then(|| s.trim().to_owned())).collect();
                NestedColumnGroupSpec { group_title, col_indices, sub_titles }
            })
            .collect();
    }

    value_headers
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let trimmed = h.trim().to_owned();
            NestedColumnGroupSpec { group_title: trimmed, col_indices: vec![col_offset + i], sub_titles: vec![None] }
        })
        .collect()
}

fn group_nested_by_colon(value_headers: &[String], split_pairs: &[Option<(&str, &str)>], col_offset: usize) -> Vec<NestedColumnGroupSpec> {
    let mut groups: Vec<NestedColumnGroupSpec> = Vec::new();
    for (i, h) in value_headers.iter().enumerate() {
        let col_idx = col_offset + i;
        if let Some((prefix, _)) = split_pairs.get(i).copied().flatten() {
            let prefix_trimmed = prefix.trim();
            if let Some(last) = groups.last_mut()
                && last.group_title == prefix_trimmed
                && !last.sub_titles.first().is_some_and(Option::is_none)
            {
                last.col_indices.push(col_idx);
                last.sub_titles.push(Some(h.trim().to_owned()));
                continue;
            }
            groups.push(NestedColumnGroupSpec {
                group_title: prefix_trimmed.to_owned(),
                col_indices: vec![col_idx],
                sub_titles: vec![Some(h.trim().to_owned())],
            });
        } else {
            groups.push(NestedColumnGroupSpec { group_title: h.trim().to_owned(), col_indices: vec![col_idx], sub_titles: vec![None] });
        }
    }
    groups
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

fn validate_csv_cell_budget(
    rows: usize,
    cols: usize,
    subs: usize,
    extra_cols_per_row: usize,
    line: usize,
    max_cells: usize,
) -> Result<(), FormatError> {
    let per_row = cols
        .checked_mul(subs)
        .and_then(|v| v.checked_add(extra_cols_per_row))
        .ok_or_else(|| FormatError::CsvParse { line, reason: String::from("table cell count overflow") })?;
    let total_cells = rows.checked_mul(per_row).ok_or_else(|| FormatError::CsvParse { line, reason: String::from("table cell count overflow") })?;
    check_csv_cell_limit(total_cells, line, max_cells)
}

fn assign_row_titles(dst: &mut [String], data_rows: &[Vec<ParsedCsvField>], has_row_titles: bool) {
    if !has_row_titles {
        return;
    }
    for (slot, rec) in dst.iter_mut().zip(data_rows.iter()) {
        if let Some(first) = rec.first() {
            *slot = strip_csv_formula_guard_str(&first.text).to_owned();
        }
    }
}

fn sanitize_title(raw: &str) -> Result<String, FormatError> {
    let trimmed = raw.trim().to_owned();
    validate_title(&trimmed)?;
    Ok(trimmed)
}

fn header_field_title(field: &ParsedCsvField) -> Result<String, FormatError> {
    let clean = strip_csv_formula_guard_str(&field.text);
    if field.quoted {
        validate_title(clean)?;
        Ok(clean.to_owned())
    } else {
        sanitize_title(clean)
    }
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

fn populate_datasets(
    data_sets: &mut [DataSetColumn],
    data_rows: &[Vec<ParsedCsvField>],
    headers: &[ParsedCsvField],
    col_offset: usize,
    subs: usize,
    opts: &CsvOptions,
) -> Result<(), FormatError> {
    for (ds_idx, ds) in data_sets.iter_mut().enumerate() {
        let base_col = col_offset + ds_idx * subs;
        if let Some(raw_header) = headers.get(base_col).filter(|s| !s.text.trim().is_empty()) {
            let unguarded = strip_csv_formula_guard_str(&raw_header.text);
            let base = if subs > 1 { unguarded.rsplit_once(':').map_or(unguarded, |(lhs, _)| lhs) } else { unguarded };
            ds.title = if raw_header.quoted {
                validate_title(base)?;
                base.to_owned()
            } else {
                sanitize_title(base)?
            };
        }
        for (r, rec) in data_rows.iter().enumerate() {
            for s in 0..subs {
                if let Some(tok) = rec.get(base_col + s)
                    && let Some(slot) = ds.cell_mut(r, s)
                {
                    *slot = parse_csv_field_cell(tok, opts);
                }
            }
        }
    }
    Ok(())
}
