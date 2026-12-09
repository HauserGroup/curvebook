//! Cached preview grid preparation, reshaping, unstacking, and preview table rendering.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use curvebook_doc::{Cell, CellValue, infer_number_separators};
use curvebook_format::{CsvOptions, collapse_merged_header_rows, write_delimited_records};
use curvebook_math::SafeClamp;
use egui::{RichText, Stroke, Ui, vec2};

use crate::UiApp;
use crate::egui_shell::Tokens;
use crate::grid_view::{ImportOriginKind, ImportPasteWizardState, format_cell_display};
use crate::import_state::commit::{extract_datasheet_grid, extract_resultsheet_grid};

use super::super::{CachedWizardPreview, ImportWizardEguiState, WizardBlockReshape};
use super::commit::{PreparedWizardImport, extract_delimited_preamble, normalize_source_text, parse_raw_delimited_records};

const MAX_PREVIEW_PARSE_ROWS: usize = 512;
const MAX_UNSTACK_PREVIEW_CELLS: usize = 50_000;
const MAX_UNSTACK_COMMIT_CELLS: usize = 500_000;

pub(super) fn resolve_unstack_value_col(group_col: usize, explicit: Option<usize>) -> usize {
    explicit.filter(|&c| c != group_col).unwrap_or(if group_col == 0 { 1 } else { 0 })
}

fn wizard_preview_cache_key(app: &UiApp, wiz: &ImportPasteWizardState, state: &ImportWizardEguiState) -> u64 {
    let mut h = DefaultHasher::new();
    app.mutation_seq().hash(&mut h);
    app.locale_preset.decimal_separator.hash(&mut h);
    app.locale_preset.thousands_separator.hash(&mut h);
    (wiz.origin_kind as u8).hash(&mut h);
    wiz.source_sheet_id.as_ref().map(curvebook_doc::SheetId::as_str).hash(&mut h);
    wiz.source_tab_id.hash(&mut h);
    wiz.delimiter.hash(&mut h);
    wiz.decimal_separator.hash(&mut h);
    wiz.header_rows.hash(&mut h);
    wiz.skip_rows.hash(&mut h);
    wiz.has_row_titles.hash(&mut h);
    wiz.cell_range.hash(&mut h);
    wiz.reshape.fill_merged_cells.hash(&mut h);
    wiz.split_by_column.hash(&mut h);
    wiz.extract_preamble_info.hash(&mut h);
    wiz.filter.row_window.hash(&mut h);
    wiz.filter.col_window.hash(&mut h);
    wiz.filter.decimate_every_k.hash(&mut h);
    wiz.filter.unstack_group_column.hash(&mut h);
    wiz.filter.parse_asterisk_exclusions.hash(&mut h);
    if let Some(rm) = &wiz.filter.row_match {
        rm.column.hash(&mut h);
        rm.equals.hash(&mut h);
        rm.drop_column.hash(&mut h);
    }
    wiz.placement.transpose.hash(&mut h);
    wiz.placement.skip_contiguous_blanks.hash(&mut h);
    wiz.placement.propagate_title_header.hash(&mut h);
    wiz.xlsx_sheets.len().hash(&mut h);
    for s in &wiz.xlsx_sheets {
        s.name.hash(&mut h);
        s.selected.hash(&mut h);
    }
    wiz.raw_bytes_cache.len().hash(&mut h);
    if !state.raw_source_draft.is_empty() {
        state.raw_source_draft.hash(&mut h);
    } else {
        wiz.raw_text.hash(&mut h);
    }
    state.encoding_name.hash(&mut h);
    state.missing_tokens_draft.hash(&mut h);
    state.extract_info_metadata.hash(&mut h);
    state.filter_predicate_draft.hash(&mut h);
    state.unstack_value_column.hash(&mut h);
    (state.block_reshape as u8).hash(&mut h);
    state.plate_values_per_row_draft.hash(&mut h);
    state.plate_rows_per_dataset_draft.hash(&mut h);
    h.finish()
}

pub(super) fn prepare_wizard_import_preview_cached<'a>(
    app: &UiApp,
    wiz: &ImportPasteWizardState,
    state: &'a mut ImportWizardEguiState,
) -> &'a CachedWizardPreview {
    let key = wizard_preview_cache_key(app, wiz, state);
    if state.preview_cache.0.as_ref().is_none_or(|c| c.key != key) {
        let prepared = prepare_wizard_import_data(app, wiz, state, true);
        state.preview_cache.0 = Some(CachedWizardPreview {
            key,
            grid: prepared.grid,
            split_blocks: prepared.split_blocks,
            unstack_warning: prepared.unstack_warning,
            unstack_error: prepared.unstack_error,
        });
    }
    state.preview_cache.0.as_ref().unwrap_or_else(|| unreachable_preview_fallback())
}

fn unreachable_preview_fallback() -> &'static CachedWizardPreview {
    static EMPTY: std::sync::LazyLock<CachedWizardPreview> = std::sync::LazyLock::new(|| CachedWizardPreview {
        key: 0,
        grid: Vec::new(),
        split_blocks: Vec::new(),
        unstack_warning: None,
        unstack_error: None,
    });
    &EMPTY
}

pub(super) fn prepare_wizard_import_data(
    app: &UiApp,
    wiz: &ImportPasteWizardState,
    state: &ImportWizardEguiState,
    preview_cap: bool,
) -> PreparedWizardImport {
    let missing_tokens: Vec<&str> = state.missing_tokens_draft.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let mut extracted_kv = Vec::new();
    let mut extracted_notes = String::new();
    let mut split_blocks = Vec::new();
    if wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        let mut grid = wiz.preview_grid(Some(app.document()));
        if !missing_tokens.is_empty() {
            for row in &mut grid {
                for cell in row.iter_mut() {
                    if let CellValue::Text(ref s) = cell.value
                        && missing_tokens.iter().any(|m| m.eq_ignore_ascii_case(s.trim()))
                    {
                        *cell = Cell::empty();
                    }
                }
            }
        }
        if wiz.split_by_column.is_some() {
            split_blocks = wiz.preview_xlsx_sheet_titles().unwrap_or_default();
        }
        return PreparedWizardImport { grid, extracted_kv, extracted_notes, split_blocks, unstack_warning: None, unstack_error: None };
    }
    let mut extract_error: Option<String> = None;
    let mut grid = match wiz.origin_kind {
        ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile | ImportOriginKind::Reshape => {
            let src_raw = if !state.raw_source_draft.is_empty() { state.raw_source_draft.as_str() } else { wiz.raw_text.as_str() };
            let normalized = normalize_source_text(src_raw, &state.encoding_name);
            let delim = if wiz.delimiter == '\0' { '\t' } else { wiz.delimiter };
            let mut records = parse_raw_delimited_records(&normalized, delim, wiz.decimal_separator);
            let row_start = wiz.filter.row_window.map_or(0, |(s, _)| s);
            let (kvs, notes) = extract_delimited_preamble(&mut records, row_start, state.extract_info_metadata, wiz.decimal_separator);
            extracted_kv = kvs;
            extracted_notes = notes;
            build_wizard_grid_from_records(records, delim, wiz, &missing_tokens, preview_cap)
        }
        ImportOriginKind::InternalDataSheet => match read_internal_data_sheet_grid(app, wiz, &missing_tokens, preview_cap) {
            Ok(g) => g,
            Err(err) => {
                extract_error = Some(err);
                Vec::new()
            }
        },
        ImportOriginKind::InternalResultSheet => match read_internal_result_sheet_grid(app, wiz, &missing_tokens, preview_cap) {
            Ok(g) => g,
            Err(err) => {
                extract_error = Some(err);
                Vec::new()
            }
        },
        ImportOriginKind::XlsxWorkbook => Vec::new(),
    };

    if extract_error.is_some() {
        return PreparedWizardImport { grid, extracted_kv, extracted_notes, split_blocks, unstack_warning: None, unstack_error: extract_error };
    }
    let (unstack_warning, unstack_error) = apply_wizard_grid_transforms(&mut grid, &mut split_blocks, app, wiz, state, preview_cap);
    PreparedWizardImport { grid, extracted_kv, extracted_notes, split_blocks, unstack_warning, unstack_error }
}

fn build_wizard_grid_from_records(
    mut records: Vec<Vec<String>>,
    delim: char,
    wiz: &ImportPasteWizardState,
    missing_tokens: &[&str],
    preview_cap: bool,
) -> Vec<Vec<Cell>> {
    records.retain(|row| row.iter().any(|cell| !cell.trim().is_empty()));
    let hdr_n = if wiz.header_rows > 1 && records.len() >= wiz.header_rows { wiz.header_rows } else { 0 };
    let collapsed_hdr = records.get(..hdr_n).filter(|_| hdr_n > 1).map(collapse_merged_header_rows);
    let raw_body_rows = records.get(hdr_n..).unwrap_or(&[]);
    let body_rows = if preview_cap && raw_body_rows.len() > MAX_PREVIEW_PARSE_ROWS {
        raw_body_rows.get(..MAX_PREVIEW_PARSE_ROWS).unwrap_or(raw_body_rows)
    } else {
        raw_body_rows
    };

    let (_, detected_thousands) = infer_number_separators(body_rows.iter().flatten().map(String::as_str), delim);
    let thousands_sep = crate::i18n::effective_thousands_separator(wiz.decimal_separator, detected_thousands);

    let mut out = Vec::with_capacity(body_rows.len() + usize::from(collapsed_hdr.is_some()));
    if let Some(hdr) = collapsed_hdr {
        out.push(hdr.into_iter().map(Cell::text).collect());
    }
    for row in body_rows {
        out.push(
            row.iter()
                .map(|tok| {
                    let trimmed = tok.trim();
                    if missing_tokens.iter().any(|m| m.eq_ignore_ascii_case(trimmed)) {
                        Cell::empty()
                    } else {
                        Cell::parse_import_token_with_thousands(trimmed, wiz.decimal_separator, thousands_sep, wiz.filter.parse_asterisk_exclusions)
                    }
                })
                .collect(),
        );
    }
    out
}

fn read_internal_data_sheet_grid(
    app: &UiApp,
    wiz: &ImportPasteWizardState,
    missing_tokens: &[&str],
    preview_cap: bool,
) -> Result<Vec<Vec<Cell>>, String> {
    let Some(sid) = wiz.source_sheet_id.as_ref() else {
        return Ok(Vec::new());
    };
    let Some(ds) = app.document().data_sheet(sid) else {
        return Ok(Vec::new());
    };
    let row_cap = preview_cap.then_some(128);
    let col_cap = preview_cap.then_some(24);
    let (_, _, grid) = extract_datasheet_grid(ds, row_cap, col_cap, missing_tokens)?;
    Ok(grid)
}

fn read_internal_result_sheet_grid(
    app: &UiApp,
    wiz: &ImportPasteWizardState,
    missing_tokens: &[&str],
    preview_cap: bool,
) -> Result<Vec<Vec<Cell>>, String> {
    let Some(sid) = wiz.source_sheet_id.as_ref() else {
        return Ok(Vec::new());
    };
    let Some(rs) = app.document().result_sheet(sid) else {
        return Ok(Vec::new());
    };
    let row_cap = preview_cap.then_some(128);
    let col_cap = preview_cap.then_some(24);
    let (headers, _, mut rows) = extract_resultsheet_grid(rs, wiz.source_tab_id.as_deref(), None, row_cap, col_cap, missing_tokens)?;
    if rs.analyzable_data.is_none() && !headers.is_empty() {
        let mut out = Vec::with_capacity(rows.len() + 1);
        out.push(headers.into_iter().map(Cell::text).collect());
        out.append(&mut rows);
        return Ok(out);
    }
    Ok(rows)
}

fn apply_wizard_grid_transforms(
    grid: &mut Vec<Vec<Cell>>,
    split_blocks: &mut Vec<String>,
    app: &UiApp,
    wiz: &ImportPasteWizardState,
    state: &ImportWizardEguiState,
    preview_cap: bool,
) -> (Option<String>, Option<String>) {
    let mut unstack_warning = None;
    let mut unstack_error = None;
    if !state.filter_predicate_draft.trim().is_empty() {
        let needle = state.filter_predicate_draft.trim().to_ascii_lowercase();
        grid.retain(|row| row.iter().any(|c| format_cell_display(c, &app.locale_preset).to_ascii_lowercase().contains(&needle)));
    }
    if let Some((r0, r1)) = wiz.filter.row_window {
        if r0 <= r1 && r0 < grid.len() {
            *grid = grid[r0..=r1.min(grid.len() - 1)].to_vec();
        } else {
            grid.clear();
        }
    }
    let has_hdr = wiz.header_rows > 0 || wiz.placement.propagate_title_header;
    if let Some(scol) = wiz.split_by_column {
        let body_start = usize::from(has_hdr && !grid.is_empty());
        let mut first_label: Option<String> = None;
        for row in grid.iter().skip(body_start) {
            let lbl = row.get(scol).map(|c| format_cell_display(c, &app.locale_preset)).unwrap_or_default();
            let trimmed = lbl.trim();
            if !trimmed.is_empty() && !split_blocks.iter().any(|b| b == trimmed) {
                if first_label.is_none() {
                    first_label = Some(trimmed.to_owned());
                }
                split_blocks.push(trimmed.to_owned());
            }
        }
        if let Some(target_lbl) = first_label {
            let mut next = Vec::new();
            for (idx, mut row) in std::mem::take(grid).into_iter().enumerate() {
                if idx < body_start {
                    if scol < row.len() {
                        row.remove(scol);
                    }
                    next.push(row);
                } else {
                    let lbl = row.get(scol).map(|c| format_cell_display(c, &app.locale_preset)).unwrap_or_default();
                    if lbl.trim() == target_lbl {
                        if scol < row.len() {
                            row.remove(scol);
                        }
                        next.push(row);
                    }
                }
            }
            *grid = next;
        }
    } else if let Some(rm) = &wiz.filter.row_match {
        let body_start = usize::from(has_hdr && !grid.is_empty());
        let target = rm.equals.trim();
        let mut next = Vec::new();
        for (idx, mut row) in std::mem::take(grid).into_iter().enumerate() {
            if idx < body_start {
                if rm.drop_column && rm.column < row.len() {
                    row.remove(rm.column);
                }
                next.push(row);
            } else {
                let val = row.get(rm.column).map(|c| format_cell_display(c, &app.locale_preset)).unwrap_or_default();
                if val.trim() == target {
                    if rm.drop_column && rm.column < row.len() {
                        row.remove(rm.column);
                    }
                    next.push(row);
                }
            }
        }
        *grid = next;
    }
    if let Some(gcol) = wiz.filter.unstack_group_column {
        let skip_header = wiz.header_rows >= 1 || wiz.placement.propagate_title_header;
        let max_cells = if preview_cap { MAX_UNSTACK_PREVIEW_CELLS } else { MAX_UNSTACK_COMMIT_CELLS };
        match unstack_preview(grid, gcol, state.unstack_value_column, skip_header, max_cells, &app.locale_preset) {
            Ok((pivoted, warn)) => {
                *grid = pivoted;
                unstack_warning = warn;
            }
            Err(err) => {
                grid.clear();
                unstack_error = Some(err);
                return (unstack_warning, unstack_error);
            }
        }
    } else if let Some((c0, c1)) = wiz.filter.col_window {
        for row in grid.iter_mut() {
            if c0 <= c1 && c0 < row.len() {
                *row = row[c0..=c1.min(row.len() - 1)].to_vec();
            } else {
                row.clear();
            }
        }
    }
    if let Some(k) = wiz.filter.decimate_every_k
        && k >= 1
    {
        *grid = std::mem::take(grid).into_iter().step_by(k).collect();
    }
    if wiz.placement.skip_contiguous_blanks {
        grid.retain(|row| row.iter().any(|c| !c.is_empty()));
    }
    if wiz.placement.transpose {
        *grid = curvebook_doc::transpose_cell_grid(grid);
    }
    if state.block_reshape != WizardBlockReshape::None {
        match reshape_block_grid(std::mem::take(grid), state) {
            Ok(reshaped) => *grid = reshaped,
            Err(err) => {
                grid.clear();
                unstack_error = Some(err);
                return (unstack_warning, unstack_error);
            }
        }
    }
    (unstack_warning, unstack_error)
}

fn reshape_block_grid(grid: Vec<Vec<Cell>>, state: &ImportWizardEguiState) -> Result<Vec<Vec<Cell>>, String> {
    let (width, rows_per_ds) = match state.block_reshape {
        WizardBlockReshape::Plate96 => (12usize, 8usize),
        WizardBlockReshape::Plate384 => (24usize, 16usize),
        WizardBlockReshape::RowWrapBlock => (
            state.plate_values_per_row_draft.trim().parse::<usize>().unwrap_or(12).clamp_or_lo(1, 64),
            state.plate_rows_per_dataset_draft.trim().parse::<usize>().unwrap_or(8).clamp_or_lo(1, 512),
        ),
        WizardBlockReshape::None => return Ok(grid),
    };
    let flat_len: usize = grid.iter().map(Vec::len).sum();
    if flat_len == 0 {
        return Ok(Vec::new());
    }
    if flat_len > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!("Block reshape input ({flat_len} cells) exceeds the maximum of {} cells.", curvebook_doc::MAX_SHEET_CELLS));
    }
    let flat: Vec<Cell> = grid.into_iter().flatten().collect();
    let block_cap = width.saturating_mul(rows_per_ds).max(width);
    let blocks: Vec<&[Cell]> = flat.chunks(block_cap).collect();
    if blocks.len() <= 1 {
        return Ok(flat.chunks(width).map(<[Cell]>::to_vec).collect());
    }
    let out_cols = blocks.len().checked_mul(width).ok_or_else(|| String::from("Block reshape column count overflowed safe bounds."))?;
    if out_cols > curvebook_doc::MAX_DATA_SETS {
        return Err(format!(
            "Block reshape would create {out_cols} columns ({} blocks × {width}), exceeding the maximum of {} columns; increase Values/Row or Rows/DataSet.",
            blocks.len(),
            curvebook_doc::MAX_DATA_SETS
        ));
    }
    let out_rows = blocks.iter().map(|b| b.len().div_ceil(width)).max().unwrap_or(0);
    let total_cells = out_rows.checked_mul(out_cols).ok_or_else(|| String::from("Block reshape cell count overflowed safe bounds."))?;
    if total_cells > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!(
            "Block reshape output ({out_rows} × {out_cols} = {total_cells} cells) exceeds the maximum of {} cells.",
            curvebook_doc::MAX_SHEET_CELLS
        ));
    }
    let mut out = vec![vec![Cell::empty(); out_cols]; out_rows];
    for (b_idx, block) in blocks.iter().enumerate() {
        for (r_idx, row_slice) in block.chunks(width).enumerate() {
            for (c_idx, cell) in row_slice.iter().enumerate() {
                if let Some(slot) = out.get_mut(r_idx).and_then(|r| r.get_mut(b_idx * width + c_idx)) {
                    *slot = cell.clone();
                }
            }
        }
    }
    Ok(out)
}

fn format_cell_for_import_text(cell: &Cell, decimal_sep: char, preserve_asterisk: bool) -> String {
    let mut s = match &cell.value {
        CellValue::Empty => return String::new(),
        CellValue::Number(v) if v.is_finite() => {
            let n = if *v == 0.0 { 0.0 } else { *v };
            let raw = format!("{n}");
            if decimal_sep != '.' { raw.replace('.', &decimal_sep.to_string()) } else { raw }
        }
        CellValue::Number(_) => return String::new(),
        CellValue::Text(t) => t.clone(),
    };
    if preserve_asterisk && cell.excluded && !s.ends_with('*') {
        s.push('*');
    }
    s
}

pub(super) fn serialize_grid_for_import(grid: &[Vec<Cell>], delimiter: char, decimal_sep: char, preserve_asterisk: bool) -> String {
    let delim = if delimiter == '\0' { '\t' } else { delimiter };
    let opts = CsvOptions {
        delimiter: delim,
        quote_char: '"',
        decimal_separator: decimal_sep,
        thousands_separator: None,
        header_rows: 0,
        has_row_titles: false,
        parse_asterisk_exclusions: preserve_asterisk,
        missing_sentinels: Vec::new(),
    };
    let rows: Vec<Vec<String>> =
        grid.iter().map(|row| row.iter().map(|c| format_cell_for_import_text(c, decimal_sep, preserve_asterisk)).collect()).collect();
    write_delimited_records(&rows, &opts)
}

fn unstack_preview(
    grid: &[Vec<Cell>],
    group_col: usize,
    value_col_opt: Option<usize>,
    skip_header_row: bool,
    max_cells: usize,
    preset: &crate::i18n::LocalePreset,
) -> Result<(Vec<Vec<Cell>>, Option<String>), String> {
    if grid.is_empty() {
        return Ok((Vec::new(), None));
    }
    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0);
    let val_col = resolve_unstack_value_col(group_col, value_col_opt);
    let data_rows = if skip_header_row { grid.get(1..).unwrap_or(&[]) } else { grid };
    let mut grouped: BTreeMap<String, Vec<Cell>> = BTreeMap::new();
    for row in data_rows {
        let key = row.get(group_col).map(|c| format_cell_display(c, preset)).unwrap_or_default();
        if let Some(val) = row.get(val_col) {
            grouped.entry(key).or_default().push(val.clone());
        }
    }
    let warning = if max_cols > 2 {
        Some(format!(
            "Unstack pivots Group C{} and Value C{}; {} other column(s) are omitted from the output.",
            group_col + 1,
            val_col + 1,
            max_cols - 2
        ))
    } else {
        None
    };
    if grouped.is_empty() {
        return Ok((Vec::new(), warning));
    }
    let max_rows = grouped.values().map(Vec::len).max().unwrap_or(0);
    let total_cells = max_rows.saturating_add(1).checked_mul(grouped.len());
    if total_cells.is_none_or(|c| c > max_cells) {
        return Err(format!(
            "Unstack output ({} groups x {} rows) exceeds the safe limit of {max_cells} cells; narrow Row Window or pick a categorical group column.",
            grouped.len(),
            max_rows.saturating_add(1)
        ));
    }
    let headers: Vec<Cell> = grouped.keys().map(|k| Cell { value: CellValue::Text(k.clone()), excluded: false }).collect();
    let mut out = Vec::with_capacity(max_rows + 1);
    out.push(headers);
    for r in 0..max_rows {
        let mut row_cells = Vec::with_capacity(grouped.len());
        for col_vec in grouped.values() {
            row_cells.push(col_vec.get(r).cloned().unwrap_or_else(Cell::empty));
        }
        out.push(row_cells);
    }
    Ok((out, warning))
}

pub(super) fn render_preview_grid_table(ui: &mut Ui, app: &UiApp, grid: &[Vec<Cell>], tokens: &Tokens) {
    let max_rows = grid.len().min(30);
    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0).min(12);
    egui::Frame::new().fill(tokens.panel_bg).stroke(Stroke::new(1.0, tokens.border)).corner_radius(4.0).inner_margin(vec2(6.0, 4.0)).show(
        ui,
        |box_ui| {
            if max_rows == 0 || max_cols == 0 {
                box_ui.label(RichText::new("No preview rows parsed.").color(tokens.text_muted));
                return;
            }
            egui::ScrollArea::horizontal().id_salt("import_preview_hscroll").auto_shrink([false, true]).show(box_ui, |hscroll| {
                egui::Grid::new("import_preview_table").striped(true).spacing(vec2(10.0, 3.0)).show(hscroll, |tbl| {
                    tbl.label(RichText::new("#").strong().color(tokens.text_muted));
                    for c in 0..max_cols {
                        tbl.label(RichText::new(format!("Col {}", c + 1)).strong().color(tokens.text_muted));
                    }
                    tbl.end_row();
                    for (r, row) in grid.iter().take(max_rows).enumerate() {
                        tbl.label(RichText::new(format!("{}", r + 1)).color(tokens.text_muted));
                        for c in 0..max_cols {
                            let cell_opt = row.get(c);
                            let txt = cell_opt.map(|cell| format_cell_display(cell, &app.locale_preset)).unwrap_or_default();
                            let ex = cell_opt.is_some_and(|cell| cell.excluded);
                            let mut rt = RichText::new(if ex { format!("{txt}*") } else { txt }).color(if ex {
                                tokens.excluded_cell_text
                            } else {
                                tokens.text_primary
                            });
                            if ex {
                                rt = rt.italics().strikethrough();
                            }
                            tbl.label(rt);
                        }
                        tbl.end_row();
                    }
                });
            });
        },
    );
}
