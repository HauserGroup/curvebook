//! Stage-2 literal-text reparsing and leading-zero identifier inference for `MultipleVariables`
//! imports (`R36.8`, `F35`).

use curvebook_doc::{
    Cell, CellParseMode, CellValue, DataSheet, ImportLinkSpec, ImportPlacementSpec, PlacementMode, TableArchetype, VariableSource,
    default_column_label, is_leading_zero_integer_token, parse_delimited_field_cell_with_mode,
};

use super::ImportPipelineOptions;

pub(super) fn target_needs_literal_reparse(target: &DataSheet, spec: &ImportLinkSpec, opts: &ImportPipelineOptions) -> bool {
    if spec.placement.mode == PlacementMode::AppendColumns
        || spec.filter.unstack_group_column.is_some()
        || opts.baseline.or(spec.filter.baseline).is_some()
        || !spec.placement.reshape.is_none()
    {
        return false;
    }
    let TableArchetype::MultipleVariables(mv) = &target.archetype else {
        return false;
    };
    (spec.placement.anchor.col..mv.variables.len()).any(|col| target.column_parse_mode(col) != CellParseMode::Numeric)
}

/// Whether `target` is a `MultipleVariables` import that may receive untyped/newly-created columns
/// eligible for leading-zero identifier inference (`F35`).
pub(super) fn target_can_infer_mv_leading_zeros(target: &DataSheet, spec: &ImportLinkSpec, opts: &ImportPipelineOptions) -> bool {
    if spec.filter.unstack_group_column.is_some() || opts.baseline.or(spec.filter.baseline).is_some() || !spec.placement.reshape.is_none() {
        return false;
    }
    matches!(target.archetype, TableArchetype::MultipleVariables(_))
}

fn mv_column_accepts_leading_zero_inference(target: &DataSheet, placement: &ImportPlacementSpec, dst_col: usize) -> bool {
    let TableArchetype::MultipleVariables(mv) = &target.archetype else {
        return false;
    };
    if placement.mode == PlacementMode::AppendColumns {
        return true;
    }
    match mv.variables.get(dst_col) {
        Some(var) => var.role_inferred && !matches!(var.source, VariableSource::Calculated { .. }),
        None => true,
    }
}

fn target_col_parse_mode(target: &DataSheet, placement: &ImportPlacementSpec, dst_col: usize) -> CellParseMode {
    if placement.mode == PlacementMode::AppendColumns { CellParseMode::Numeric } else { target.column_parse_mode(dst_col) }
}

fn column_label_for_warning(target: &DataSheet, header_row: &[Cell], src_idx: usize, dst_col: usize) -> String {
    if let Some(hdr) = header_row.get(src_idx).and_then(Cell::active_text) {
        let trimmed = hdr.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    if let TableArchetype::MultipleVariables(mv) = &target.archetype
        && let Some(var) = mv.variables.get(dst_col)
        && !var.title.trim().is_empty()
    {
        return var.title.clone();
    }
    default_column_label(dst_col)
}

fn push_dropped_asterisk_warning(warnings: &mut Vec<String>, col_title: &str, count: usize) {
    warnings.push(format!(
        "column `{col_title}` was inferred as Categorical, so {count} trailing-asterisk cell(s) were imported as active literal text (use quoted `[excluded]:value` syntax to exclude text cells)"
    ));
}

pub(super) struct LiteralReparseInput<'a> {
    pub(super) target: &'a DataSheet,
    pub(super) placement: &'a ImportPlacementSpec,
    pub(super) header_row: &'a [Cell],
    pub(super) raw_fields: &'a [Vec<(String, bool)>],
    pub(super) xlsx_leading_zero: &'a [Vec<Option<String>>],
    pub(super) parse_asterisk: bool,
    pub(super) raw_header_offset: usize,
}

pub(super) fn reparse_target_literal_text_columns(input: &LiteralReparseInput<'_>, shaped: &mut [Vec<Cell>], warnings: &mut Vec<String>) {
    if !matches!(input.target.archetype, TableArchetype::MultipleVariables(_)) {
        return;
    }
    let start_col =
        if input.placement.mode == PlacementMode::AppendColumns { input.target.archetype.column_count() } else { input.placement.anchor.col };

    if !input.raw_fields.is_empty() {
        reparse_delimited_mv_columns(input, start_col, shaped, warnings);
    }
    if !input.xlsx_leading_zero.is_empty() {
        apply_xlsx_leading_zero_overrides(input, start_col, shaped);
    }
}

fn reparse_delimited_mv_columns(input: &LiteralReparseInput<'_>, start_col: usize, shaped: &mut [Vec<Cell>], warnings: &mut Vec<String>) {
    let LiteralReparseInput { target, placement, header_row, raw_fields, parse_asterisk, raw_header_offset, .. } = *input;
    if placement.transpose {
        let mut dst_offset = 0_usize;
        let mut prev_blank = false;
        for (dr, row) in shaped.iter_mut().enumerate() {
            let Some(raw_row) = raw_fields.get(dr) else {
                continue;
            };
            let dst_col = start_col.saturating_add(dst_offset);
            let mode = target_col_parse_mode(target, placement, dst_col);
            let has_lz = mv_column_accepts_leading_zero_inference(target, placement, dst_col)
                && raw_row.iter().skip(raw_header_offset).any(|(s, _)| is_leading_zero_integer_token(s, parse_asterisk));
            let is_literal = mode != CellParseMode::Numeric || has_lz;
            let mut is_blank = false;
            if placement.skip_contiguous_blanks {
                is_blank = row.iter().all(Cell::is_empty);
                if is_blank && is_literal && raw_row.iter().skip(raw_header_offset).any(|(s, _)| !s.trim().is_empty()) {
                    is_blank = false;
                }
                if is_blank && prev_blank {
                    continue;
                }
                prev_blank = is_blank;
            }
            if is_literal && !is_blank {
                let mut dropped_asterisk = 0_usize;
                for (dc, cell) in row.iter_mut().enumerate() {
                    let Some((raw_text, quoted)) = raw_row.get(dc) else {
                        continue;
                    };
                    if !has_lz && keep_inferred_number(mode, cell, raw_text) {
                        continue;
                    }
                    let new_cell =
                        parse_delimited_field_cell_with_mode(raw_text, *quoted, '.', None, parse_asterisk, &[], CellParseMode::LiteralText);
                    if has_lz && dc >= raw_header_offset && cell.excluded && !new_cell.excluded {
                        dropped_asterisk = dropped_asterisk.saturating_add(1);
                    }
                    *cell = new_cell;
                }
                if dropped_asterisk > 0 {
                    let title = raw_row
                        .first()
                        .filter(|_| raw_header_offset > 0)
                        .map(|(s, _)| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| column_label_for_warning(target, header_row, dr, dst_col));
                    push_dropped_asterisk_warning(warnings, &title, dropped_asterisk);
                }
            }
            dst_offset = dst_offset.saturating_add(1);
        }
        return;
    }

    let max_cols = shaped.iter().map(Vec::len).max().unwrap_or(0).max(raw_fields.iter().map(Vec::len).max().unwrap_or(0));
    let col_has_lz: Vec<bool> = (0..max_cols)
        .map(|dc| {
            let dst_col = start_col.saturating_add(dc);
            mv_column_accepts_leading_zero_inference(target, placement, dst_col)
                && raw_fields.iter().any(|r| r.get(dc).is_some_and(|(s, _)| is_leading_zero_integer_token(s, parse_asterisk)))
        })
        .collect();
    let mut dropped_asterisks = vec![0_usize; max_cols];

    for (dr, row) in shaped.iter_mut().enumerate() {
        let Some(raw_row) = raw_fields.get(dr) else {
            continue;
        };
        for (dc, cell) in row.iter_mut().enumerate() {
            let dst_col = start_col.saturating_add(dc);
            let mode = target_col_parse_mode(target, placement, dst_col);
            let has_lz = col_has_lz.get(dc).copied().unwrap_or(false);
            let Some((raw_text, quoted)) = raw_row.get(dc) else {
                continue;
            };
            if !has_lz && (mode == CellParseMode::Numeric || keep_inferred_number(mode, cell, raw_text)) {
                continue;
            }
            let new_cell = parse_delimited_field_cell_with_mode(raw_text, *quoted, '.', None, parse_asterisk, &[], CellParseMode::LiteralText);
            if has_lz
                && cell.excluded
                && !new_cell.excluded
                && let Some(cnt) = dropped_asterisks.get_mut(dc)
            {
                *cnt = cnt.saturating_add(1);
            }
            *cell = new_cell;
        }
    }
    for (dc, count) in dropped_asterisks.into_iter().enumerate() {
        if count > 0 {
            let dst_col = start_col.saturating_add(dc);
            let title = column_label_for_warning(target, header_row, dc, dst_col);
            push_dropped_asterisk_warning(warnings, &title, count);
        }
    }
}

fn apply_xlsx_leading_zero_overrides(input: &LiteralReparseInput<'_>, start_col: usize, shaped: &mut [Vec<Cell>]) {
    let LiteralReparseInput { target, placement, xlsx_leading_zero, raw_header_offset, .. } = *input;
    let accepts_col = |dst_col: usize| {
        mv_column_accepts_leading_zero_inference(target, placement, dst_col)
            || target_col_parse_mode(target, placement, dst_col) == CellParseMode::LiteralText
    };
    if placement.transpose {
        let mut dst_offset = 0_usize;
        let mut prev_blank = false;
        for (dr, row) in shaped.iter_mut().enumerate() {
            let mut is_blank = false;
            if placement.skip_contiguous_blanks {
                is_blank = row.iter().all(Cell::is_empty);
                if is_blank && prev_blank {
                    continue;
                }
                prev_blank = is_blank;
            }
            let dst_col = start_col.saturating_add(dst_offset);
            if !is_blank
                && accepts_col(dst_col)
                && let Some(lz_row) = xlsx_leading_zero.get(dr)
            {
                for (dc, cell) in row.iter_mut().enumerate() {
                    if dc >= raw_header_offset
                        && let Some(Some(lz)) = lz_row.get(dc)
                    {
                        *cell = Cell::text(lz.clone());
                    }
                }
            }
            dst_offset = dst_offset.saturating_add(1);
        }
        return;
    }

    for (dr, row) in shaped.iter_mut().enumerate() {
        let Some(lz_row) = xlsx_leading_zero.get(dr) else {
            continue;
        };
        for (dc, cell) in row.iter_mut().enumerate() {
            let dst_col = start_col.saturating_add(dc);
            if accepts_col(dst_col)
                && let Some(Some(lz)) = lz_row.get(dc)
            {
                *cell = Cell::text(lz.clone());
            }
        }
    }
}

/// Keep a plain number already parsed with the source's separators in an inferred text column,
/// unless it is a multi-digit leading-zero integer token (`"00123"`, `"0007"`).
fn keep_inferred_number(mode: CellParseMode, cell: &Cell, raw_text: &str) -> bool {
    mode == CellParseMode::InferredText
        && matches!(cell.value, CellValue::Number(_))
        && !cell.excluded
        && !is_leading_zero_integer_token(raw_text, false)
}

pub(super) fn slice_window_in_place<T>(items: &mut Vec<T>, start: usize, end: usize) {
    if items.is_empty() {
        return;
    }
    if start >= items.len() {
        items.clear();
    } else {
        let clamped_end = end.min(items.len() - 1);
        if start > clamped_end {
            items.clear();
        } else {
            items.truncate(clamped_end + 1);
            if start > 0 {
                items.drain(..start);
            }
        }
    }
}

pub(super) struct Stage2Buffers<'a> {
    pub(super) grid: &'a mut Vec<Vec<Cell>>,
    pub(super) raw_fields: &'a mut Vec<Vec<(String, bool)>>,
    pub(super) xlsx_leading_zero: &'a mut Vec<Vec<Option<String>>>,
    pub(super) header_row: &'a mut Vec<Cell>,
    pub(super) row_headers: &'a mut Vec<Cell>,
}

pub(super) fn apply_stage2_windows(
    bufs: &mut Stage2Buffers<'_>,
    row_window: Option<(usize, usize)>,
    col_window: Option<(usize, usize)>,
) -> Result<(), crate::error::TransformError> {
    if let Some((r0, r1)) = row_window {
        if r0 > r1 {
            return Err(crate::error::TransformError::InvalidSpec { message: format!("row_window start {r0} > end {r1}") });
        }
        slice_window_in_place(bufs.grid, r0, r1);
        slice_window_in_place(bufs.raw_fields, r0, r1);
        slice_window_in_place(bufs.xlsx_leading_zero, r0, r1);
        slice_window_in_place(bufs.row_headers, r0, r1);
    }
    if let Some((c0, c1)) = col_window {
        if c0 > c1 {
            return Err(crate::error::TransformError::InvalidSpec { message: format!("col_window start {c0} > end {c1}") });
        }
        for row in bufs.grid.iter_mut() {
            slice_window_in_place(row, c0, c1);
        }
        for row in bufs.raw_fields.iter_mut() {
            slice_window_in_place(row, c0, c1);
        }
        for row in bufs.xlsx_leading_zero.iter_mut() {
            slice_window_in_place(row, c0, c1);
        }
        slice_window_in_place(bufs.header_row, c0, c1);
    }
    Ok(())
}

pub(super) fn apply_stage2_decimation(bufs: &mut Stage2Buffers<'_>, decimate_every_k: Option<usize>) -> Result<(), crate::error::TransformError> {
    let Some(k) = decimate_every_k else {
        return Ok(());
    };
    if k == 0 {
        return Err(crate::error::TransformError::InvalidSpec { message: String::from("decimate_every_k must be >= 1") });
    }
    *bufs.grid = std::mem::take(bufs.grid).into_iter().step_by(k).collect();
    if !bufs.raw_fields.is_empty() {
        *bufs.raw_fields = std::mem::take(bufs.raw_fields).into_iter().step_by(k).collect();
    }
    if !bufs.xlsx_leading_zero.is_empty() {
        *bufs.xlsx_leading_zero = std::mem::take(bufs.xlsx_leading_zero).into_iter().step_by(k).collect();
    }
    if !bufs.row_headers.is_empty() {
        *bufs.row_headers = std::mem::take(bufs.row_headers).into_iter().step_by(k).collect();
    }
    Ok(())
}

/// Remove column 0 from each row after a `row_match` with prepended row titles, preferring any
/// preserved `.xlsx` leading-zero string over the numeric cell value.
pub(super) fn pop_promoted_row_headers(grid: &mut [Vec<Cell>], xlsx_leading_zero: &mut [Vec<Option<String>>]) -> Vec<Cell> {
    grid.iter_mut()
        .enumerate()
        .map(|(r_idx, row)| {
            let lz_cell = xlsx_leading_zero.get_mut(r_idx).and_then(|lz_row| (!lz_row.is_empty()).then(|| lz_row.remove(0)).flatten());
            let popped = if row.is_empty() { Cell::empty() } else { row.remove(0) };
            lz_cell.map_or(popped, Cell::text)
        })
        .collect()
}

/// Capture column 0 series titles for a transposed `.xlsx` `WorkbookGrid`, preferring preserved
/// leading-zero strings over numeric cells so `"00123"` headers are never truncated to `"123"`.
pub(super) fn collect_xlsx_post_transpose_headers(grid: &[Vec<Cell>], xlsx_leading_zero: &[Vec<Option<String>>]) -> Vec<Cell> {
    grid.iter()
        .enumerate()
        .map(|(r_idx, row)| {
            xlsx_leading_zero
                .get(r_idx)
                .and_then(|lz_row| lz_row.first())
                .and_then(Option::as_deref)
                .map(|s| Cell::text(s.to_owned()))
                .or_else(|| row.first().cloned())
                .unwrap_or_else(Cell::empty)
        })
        .collect()
}
