//! Assembly of [`TableFormatMetadata`] from external `.prism` data sheets, datasets, and
//! secondary `date_se` error columns.

use curvebook_doc::{
    Cell, CellAlignmentRange, CellRowRange, DelimitedScanError, DelimitedScanOptions, DelimitedVisitorError, MAX_DATA_SETS,
    MAX_FORMAT_METADATA_RANGES, MAX_ROWS, MAX_SHEET_CELLS, MAX_SUBCOLUMNS, SequenceProgression, SubcolumnMode, TableColumnTarget,
    TableFormatMetadata, TableKind, XColumnMode, scan_delimited,
};
use curvebook_format_core::csv::CsvOptions;
use curvebook_format_core::error::{FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_pzfx::clamp_title;

use crate::schema::{ExternalDataSetJson, ExternalDataSheetJson, ExternalReplicate, RowIndexSet, parse_elapsed_hms_to_unit};
use crate::schema_meta::{RawSheetAlignTarget, RawSheetAlignment};

use super::MAX_PROJECT_CELLS;
use super::external::{ExternalBuildInput, OffsetSubcolMapping, parse_x_cell};
use super::layout_checks::table_label;

/// Assemble optional [`TableFormatMetadata`] for an imported `.prism` [`curvebook_doc::DataSheet`].
pub(super) fn build_external_format_metadata(
    inp: &ExternalBuildInput<'_>,
    sheet_alignments: &[RawSheetAlignment],
    row_count: usize,
    col_count: usize,
    warnings: &mut Vec<ImportWarning>,
) -> Option<TableFormatMetadata> {
    let mut meta = TableFormatMetadata::default();
    let mut truncated_ranges = false;

    if let Some(x_err) = extract_date_se_error_cells(inp, row_count) {
        meta.x_error_cells = x_err;
        warnings.push(ImportWarning::new(
            ImportWarningKind::MissingMetadata,
            inp.sheet_uid,
            format!("X error values (`date_se`) on `{}` are kept in the project but not shown, plotted or analyzed", inp.sheet_uid),
        ));
    }
    populate_scalar_metadata(inp, &mut meta, warnings);
    collect_axis_and_row_title_metadata(inp, row_count, &mut meta, &mut truncated_ranges);
    collect_y_dataset_metadata(inp, row_count, col_count, &mut meta, &mut truncated_ranges);
    collect_sheet_alignments(sheet_alignments, row_count, col_count, &mut meta, &mut truncated_ranges);

    if truncated_ranges {
        warnings.push(ImportWarning::new(
            ImportWarningKind::IgnoredSection,
            inp.sheet_uid,
            format!("truncated `.prism` cell formatting metadata on `{}` to {MAX_FORMAT_METADATA_RANGES} ranges", inp.sheet_uid),
        ));
    }

    meta.scientific_columns.sort_unstable();
    meta.scientific_columns.dedup();
    meta.scientific_ranges.sort_unstable();
    meta.scientific_ranges.dedup();
    meta.section_title_ranges.sort_unstable();
    meta.section_title_ranges.dedup();

    (!meta.is_empty()).then_some(meta)
}

fn extract_date_se_error_cells(inp: &ExternalBuildInput<'_>, row_count: usize) -> Option<Vec<Cell>> {
    if inp.plan.kind != TableKind::Xy || inp.x_csv_cols < 2 {
        return None;
    }
    let XColumnMode::DateOrElapsedTime { ref unit_label } = inp.x_mode else {
        return None;
    };
    let rt_cols = usize::from(inp.sheet_meta.table.row_titles_data_set.is_some());
    let mut x_err_cells = Vec::with_capacity(row_count);
    let mut any_non_empty = false;
    for (r, rec) in inp.records.iter().enumerate().take(row_count) {
        let raw = rec.get(rt_cols + 1).map(String::as_str).unwrap_or("");
        let cell = parse_x_cell(raw, r, 1, Some(unit_label.as_str()), inp);
        if !cell.is_empty() || cell.excluded {
            any_non_empty = true;
        }
        x_err_cells.push(cell);
    }
    while x_err_cells.len() < row_count {
        x_err_cells.push(Cell::empty());
    }
    any_non_empty.then_some(x_err_cells)
}

fn populate_scalar_metadata(inp: &ExternalBuildInput<'_>, meta: &mut TableFormatMetadata, warnings: &mut Vec<ImportWarning>) {
    if let Some(raw) = inp.sheet_meta.subcolumn_title_type.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        meta.subcolumn_title_type = Some(clamp_title(raw, inp.sheet_uid, warnings));
    }
    if let Some(raw) = inp
        .x_set
        .and_then(|xs| xs.date_time_zero_date.as_deref())
        .or(inp.sheet_meta.date_time_zero_date.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        meta.x_zero_date = Some(clamp_title(raw, inp.sheet_uid, warnings));
    }
    if let Some(raw) = inp.sheet_meta.pairwise_comparisons_data_uid.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        meta.pairwise_comparisons_data_uid = Some(clamp_title(raw, inp.sheet_uid, warnings));
    }
}

fn collect_axis_and_row_title_metadata(inp: &ExternalBuildInput<'_>, row_count: usize, meta: &mut TableFormatMetadata, truncated_ranges: &mut bool) {
    if let Some(rt_set) = inp.row_titles_set
        && let Some(rep) = rt_set.replicates.first()
    {
        collect_replicate_metadata(rep, TableColumnTarget::RowTitles, row_count, meta, truncated_ranges);
    }

    if let Some(x_set) = inp.x_set {
        for (subcol, rep) in x_set.replicates.iter().enumerate() {
            if subcol == 0 && rep.common_sci_notation {
                meta.x_scientific = true;
            }
            let target = TableColumnTarget::X { subcol };
            collect_replicate_metadata_skip_common_sci(rep, target, row_count, subcol == 0 && rep.common_sci_notation, meta, truncated_ranges);
        }
    }
}

fn collect_y_dataset_metadata(
    inp: &ExternalBuildInput<'_>,
    row_count: usize,
    col_count: usize,
    meta: &mut TableFormatMetadata,
    truncated_ranges: &mut bool,
) {
    let target_subs = inp.plan.subcolumn_mode.subcolumn_count();
    for (col_idx, ds_meta) in inp.y_sets.iter().enumerate().take(col_count) {
        let ds_reps = ds_meta.replicates.len();
        let use_swap_3 = match inp.plan.offset_mapping {
            OffsetSubcolMapping::SwapHighLowOffsets => true,
            OffsetSubcolMapping::PlusMinusPerDataset => ds_reps >= 3,
            OffsetSubcolMapping::Direct => false,
        };
        let use_dup_2 = matches!(inp.plan.offset_mapping, OffsetSubcolMapping::PlusMinusPerDataset) && !use_swap_3;

        let all_reps_sci = !ds_meta.replicates.is_empty() && ds_meta.replicates.iter().all(|r| r.common_sci_notation);
        if all_reps_sci {
            meta.scientific_columns.push(col_idx);
        }

        for (rep_idx, rep) in ds_meta.replicates.iter().enumerate() {
            let mapped_subcols: [Option<usize>; 2] = if use_swap_3 {
                match rep_idx {
                    0 => [Some(0), None],
                    1 => [Some(2), None],
                    2 => [Some(1), None],
                    _ => [None, None],
                }
            } else if use_dup_2 {
                match rep_idx {
                    0 => [Some(0), None],
                    1 => [Some(1), Some(2)],
                    _ => [None, None],
                }
            } else if rep_idx < target_subs.max(1) {
                [Some(rep_idx), None]
            } else {
                [None, None]
            };

            for subcol in mapped_subcols.into_iter().flatten() {
                let target = TableColumnTarget::Data { col: col_idx, subcol };
                collect_replicate_metadata_skip_common_sci(rep, target, row_count, all_reps_sci, meta, truncated_ranges);
            }
        }
    }
}

fn collect_sheet_alignments(
    sheet_alignments: &[RawSheetAlignment],
    row_count: usize,
    col_count: usize,
    meta: &mut TableFormatMetadata,
    truncated_ranges: &mut bool,
) {
    for entry in sheet_alignments {
        match entry.target {
            RawSheetAlignTarget::RowTitles => {
                push_alignment_intervals(&entry.rows, TableColumnTarget::RowTitles, entry.alignment, row_count, meta, truncated_ranges);
            }
            RawSheetAlignTarget::X { subcol } => {
                push_alignment_intervals(&entry.rows, TableColumnTarget::X { subcol }, entry.alignment, row_count, meta, truncated_ranges);
            }
            RawSheetAlignTarget::Data { col, subcol } if col < col_count => {
                push_alignment_intervals(&entry.rows, TableColumnTarget::Data { col, subcol }, entry.alignment, row_count, meta, truncated_ranges);
            }
            RawSheetAlignTarget::Data { .. } => {}
            RawSheetAlignTarget::AllData => {
                for col in 0..col_count {
                    push_alignment_intervals(
                        &entry.rows,
                        TableColumnTarget::Data { col, subcol: 0 },
                        entry.alignment,
                        row_count,
                        meta,
                        truncated_ranges,
                    );
                }
            }
        }
    }
}

fn collect_replicate_metadata(
    rep: &ExternalReplicate,
    target: TableColumnTarget,
    row_count: usize,
    meta: &mut TableFormatMetadata,
    truncated: &mut bool,
) {
    collect_replicate_metadata_skip_common_sci(rep, target, row_count, false, meta, truncated);
}

fn collect_replicate_metadata_skip_common_sci(
    rep: &ExternalReplicate,
    target: TableColumnTarget,
    row_count: usize,
    skip_common_sci: bool,
    meta: &mut TableFormatMetadata,
    truncated: &mut bool,
) {
    if row_count == 0 {
        return;
    }
    let last_row = row_count - 1;
    if rep.common_sci_notation && !skip_common_sci {
        push_row_range(&mut meta.scientific_ranges, CellRowRange::new(target, 0, last_row), truncated);
    } else if !skip_common_sci {
        push_row_set_ranges(&rep.sci_notation_rows, target, row_count, &mut meta.scientific_ranges, truncated);
    }
    if rep.common_section_title {
        push_row_range(&mut meta.section_title_ranges, CellRowRange::new(target, 0, last_row), truncated);
    } else {
        push_row_set_ranges(&rep.section_title_rows, target, row_count, &mut meta.section_title_ranges, truncated);
    }
    for (alignment, row_set) in &rep.cell_alignments {
        push_alignment_intervals(row_set, target, *alignment, row_count, meta, truncated);
    }
}

fn push_row_range(dest: &mut Vec<CellRowRange>, range: CellRowRange, truncated: &mut bool) {
    if dest.len() >= MAX_FORMAT_METADATA_RANGES {
        *truncated = true;
        return;
    }
    dest.push(range);
}

fn push_row_set_ranges(set: &RowIndexSet, target: TableColumnTarget, row_count: usize, dest: &mut Vec<CellRowRange>, truncated: &mut bool) {
    if row_count == 0 {
        return;
    }
    let max_row = row_count - 1;
    for &(start, end) in set.ranges() {
        if start > max_row {
            break;
        }
        push_row_range(dest, CellRowRange::new(target, start, end.min(max_row)), truncated);
    }
}

fn push_alignment_intervals(
    set: &RowIndexSet,
    target: TableColumnTarget,
    alignment: curvebook_doc::CellHorizontalAlignment,
    row_count: usize,
    meta: &mut TableFormatMetadata,
    truncated: &mut bool,
) {
    if row_count == 0 {
        return;
    }
    let max_row = row_count - 1;
    for &(start, end) in set.ranges() {
        if start > max_row {
            break;
        }
        if meta.cell_alignments.len() >= MAX_FORMAT_METADATA_RANGES {
            *truncated = true;
            return;
        }
        meta.cell_alignments.push(CellAlignmentRange::new(target, start, end.min(max_row), alignment));
    }
}

/// Stream headerless `.prism` `data.csv` while stripping trailing blank padding fields per row
/// so blank-padded tables do not trip artificial field or column caps.
pub(super) fn parse_external_table_csv(input: &str, opts: &CsvOptions) -> Result<Vec<Vec<String>>, FormatError> {
    let max_retained_cols = MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS).saturating_add(4);
    let max_retained_fields = MAX_PROJECT_CELLS.saturating_add(65_536);
    let max_scanned_fields = MAX_SHEET_CELLS;
    let scan_opts = DelimitedScanOptions { delimiter: opts.delimiter, quote_char: Some(opts.quote_char) };
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut retained_fields = 0_usize;
    let mut scanned_fields = 0_usize;
    let mut last_non_empty_in_row = 0_usize;

    scan_delimited(input, scan_opts, |field| {
        scanned_fields = scanned_fields.saturating_add(1);
        if scanned_fields > max_scanned_fields {
            return Err(FormatError::ZipBomb { reason: format!("`.prism` table CSV field count exceeds scan limit {max_scanned_fields}") });
        }
        let col_idx = current_row.len();
        if !field.text.is_empty() {
            if col_idx >= max_retained_cols {
                return Err(FormatError::ZipBomb { reason: format!("`.prism` table CSV non-empty column count exceeds limit {max_retained_cols}") });
            }
            last_non_empty_in_row = col_idx + 1;
        }
        if col_idx < max_retained_cols {
            current_row.push(field.text);
        }
        if field.end_of_record {
            current_row.truncate(last_non_empty_in_row);
            retained_fields = retained_fields.saturating_add(current_row.len());
            if retained_fields > max_retained_fields {
                return Err(FormatError::ZipBomb { reason: format!("`.prism` table CSV retained field count exceeds limit {max_retained_fields}") });
            }
            if records.len() >= MAX_ROWS + 16 {
                return Err(FormatError::Doc(curvebook_doc::DocError::TooManyRows { count: records.len() + 1, max: MAX_ROWS }));
            }
            records.push(std::mem::take(&mut current_row));
            last_non_empty_in_row = 0;
        }
        Ok(())
    })
    .map_err(|err| match err {
        DelimitedVisitorError::Syntax(s) => match s {
            DelimitedScanError::UnexpectedQuoteInUnquotedField { line } => {
                FormatError::CsvParse { line, reason: String::from("unexpected quote inside unquoted field") }
            }
            DelimitedScanError::UnexpectedCharAfterClosingQuote { line, ch } => {
                FormatError::CsvParse { line, reason: format!("unexpected character `{ch}` after closing quote") }
            }
            DelimitedScanError::UnclosedQuotedField { line } => FormatError::CsvParse { line, reason: String::from("unclosed quoted field at EOF") },
        },
        DelimitedVisitorError::Callback(e) => e,
    })?;

    Ok(records)
}

/// Estimate the per-dataset CSV column stride from `sheet_meta` before loading all dataset JSONs,
/// used to trim trailing blank-padding datasets when `table.dataSets.len() > MAX_DATA_SETS`.
pub(super) fn estimate_csv_dataset_stride(sheet_meta: &ExternalDataSheetJson) -> usize {
    let raw = sheet_meta.table.data_format.as_deref().map(str::trim).unwrap_or("y_single");
    match raw.to_ascii_lowercase().as_str() {
        "y_replicates" | "text_replicates" => sheet_meta.table.replicates_count.unwrap_or(1).max(1),
        "y_sd_n" | "y_se_n" | "y_cv_n" | "y_high_low" => 3,
        "y_sd" | "y_cv" | "y_se" | "y_plus_minus" => 2,
        _ => 1,
    }
}

/// `hh:mm:ss` values are complete without a unit, so when the file names none they are read in hours
/// and the column says so. A unit that is named but unknown is left alone.
pub(super) fn label_unitless_clock_times(
    x_mode: &mut XColumnMode,
    sheet_meta: &ExternalDataSheetJson,
    x_set: Option<&ExternalDataSetJson>,
    records: &[Vec<String>],
    x_cols: std::ops::Range<usize>,
) {
    const HOURS: &str = "Hours";
    let is_clock = |raw: &String| parse_elapsed_hms_to_unit(raw, HOURS).is_some();
    if let XColumnMode::DateOrElapsedTime { unit_label } = x_mode
        && x_set.and_then(|s| s.date_time_units.as_ref()).or(sheet_meta.date_time_units.as_ref()).is_none()
        && records.iter().any(|rec| rec.get(x_cols.clone()).unwrap_or_default().iter().any(is_clock))
    {
        *unit_label = String::from(HOURS);
    }
}

/// Resolve how many leading CSV columns hold *X* and how to read them.
///
/// `x_set` is `None` when the referenced X dataset file is missing. Returns `None` when the table must
/// be skipped because the position of the *Y* columns cannot be known.
pub(super) fn resolve_x_layout(
    sheet_meta: &ExternalDataSheetJson,
    x_set: Option<&ExternalDataSetJson>,
    sheet_uid: &str,
    warnings: &mut Vec<ImportWarning>,
) -> Option<(usize, XColumnMode)> {
    let Some(x_uid) = sheet_meta.table.x_data_set.as_deref() else {
        return Some((0, XColumnMode::default()));
    };
    if x_set.is_none() {
        let fmt = sheet_meta.table.x_data_set_format.as_deref().map(str::trim).filter(|f| !f.is_empty());
        let is_series = fmt.is_some_and(|f| f.eq_ignore_ascii_case("series"));
        let outcome = match fmt {
            None => "its format is not recorded, so the Y columns cannot be located; skipping table",
            Some(_) if is_series => "it holds the start and interval of the X series; the X values are left blank",
            Some(_) => "importing X without its title, units and exclusions",
        };
        warnings.push(ImportWarning::new(
            ImportWarningKind::MissingMetadata,
            x_uid,
            format!("X dataset `{x_uid}` referenced by sheet `{sheet_uid}` was not found: {outcome}"),
        ));
        fmt?;
        if is_series {
            return Some((0, XColumnMode::default()));
        }
    }
    let fmt = sheet_meta.table.x_data_set_format.as_deref().or_else(|| x_set.and_then(|s| s.format.as_deref())).unwrap_or("y_single").trim();
    // CSV columns the X dataset declares; 0 when it says nothing.
    let declared = x_set.map_or(0, |s| s.replicates.len());
    let numbers = |cols: usize, subcolumn_mode| (cols, XColumnMode::Numbers { subcolumn_mode });
    let (x_cols, x_mode) = match fmt.to_ascii_lowercase().as_str() {
        "series" => {
            let rep = x_set.and_then(|s| s.replicates.first());
            let start = rep.and_then(|r| r.start_value).unwrap_or_else(|| {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    sheet_uid,
                    format!("series X on `{sheet_uid}` missing startValue; defaulted to 0.0"),
                ));
                0.0
            });
            let step = rep.and_then(|r| r.interval).unwrap_or_else(|| {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    sheet_uid,
                    format!("series X on `{sheet_uid}` missing interval; defaulted to 1.0"),
                ));
                1.0
            });
            (0, XColumnMode::GeneratedSequence { start, step, progression: SequenceProgression::Arithmetic })
        }
        "timespan" => {
            let unit_label =
                x_set.and_then(|s| s.date_time_units.clone()).or_else(|| sheet_meta.date_time_units.clone()).unwrap_or_else(|| String::from("Time"));
            (1, XColumnMode::DateOrElapsedTime { unit_label })
        }
        "y_single" => numbers(1, SubcolumnMode::Single),
        // CV formats store the SD, as they do for Y.
        "y_errorbar" | "y_sd" | "y_cv" => numbers(2, SubcolumnMode::MeanSd),
        "y_se" => numbers(2, SubcolumnMode::MeanSem),
        "y_sd_n" | "y_cv_n" => numbers(3, SubcolumnMode::MeanSdN),
        "y_se_n" => numbers(3, SubcolumnMode::MeanSemN),
        "y_replicates" if declared > 1 => numbers(declared, SubcolumnMode::RawReplicates(declared)),
        "date" => {
            let unit_label =
                x_set.and_then(|s| s.date_time_units.clone()).or_else(|| sheet_meta.date_time_units.clone()).unwrap_or_else(|| String::from("Date"));
            (1, XColumnMode::DateOrElapsedTime { unit_label })
        }
        "date_se" => {
            let unit_label =
                x_set.and_then(|s| s.date_time_units.clone()).or_else(|| sheet_meta.date_time_units.clone()).unwrap_or_else(|| String::from("Date"));
            (2, XColumnMode::DateOrElapsedTime { unit_label })
        }
        _ if declared == 1 => numbers(1, SubcolumnMode::Single),
        _ => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::UnsupportedTableType,
                sheet_uid,
                format!(
                    "X data format `{fmt}` on {} does not say how many columns hold X, so the Y columns cannot be located; skipping table",
                    table_label(sheet_meta, sheet_uid)
                ),
            ));
            return None;
        }
    };
    // A series keeps its values in the dataset file, not in the CSV.
    if x_cols > 0 && declared > 0 && declared != x_cols {
        warnings.push(ImportWarning::new(
            ImportWarningKind::UnsupportedTableType,
            sheet_uid,
            format!(
                "X dataset on {} declares {declared} column(s) but format `{fmt}` uses {x_cols}, so the Y columns cannot be located; skipping table",
                table_label(sheet_meta, sheet_uid)
            ),
        ));
        return None;
    }
    Some((x_cols, x_mode))
}
