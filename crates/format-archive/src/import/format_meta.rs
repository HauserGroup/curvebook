//! Assembly of [`TableFormatMetadata`] from external `.prism` data sheets, datasets, and
//! secondary `date_se` error columns.

use curvebook_doc::{
    Cell, CellAlignmentRange, CellRowRange, MAX_FORMAT_METADATA_RANGES, TableColumnTarget, TableFormatMetadata, TableKind, XColumnMode,
};
use curvebook_format_core::error::{ImportWarning, ImportWarningKind};
use curvebook_format_pzfx::clamp_title;

use crate::schema::{ExternalReplicate, RowIndexSet};
use crate::schema_meta::{RawSheetAlignTarget, RawSheetAlignment};

use super::external::{ExternalBuildInput, OffsetSubcolMapping, parse_x_cell};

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
            format!("X error values (`date_se`) on `{}` are kept in the project but not shown, plotted, analyzed or exported", inp.sheet_uid),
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
