//! Reshape preview computation, tidy-long pivoting, filtering, unstacking, and row predicates.

use curvebook_doc::{Cell, CellValue, ImportFilterSpec, TableKind, default_column_label, infer_number_separators};
use curvebook_format::{CsvOptions, collapse_merged_header_rows, parse_delimited_records};
use curvebook_transform::{TargetArchetypeKind, pivot_tidy_long_to_datasheet};

use crate::UiApp;
use crate::grid_view::format_cell_display;
use crate::i18n::LocalePreset;

use super::super::{ImportOriginKind, ImportReshapeMode, ImportState};
use super::extract::{extract_datasheet_grid, extract_resultsheet_grid};
use super::paste::{effective_source_text, effective_text};

pub(super) struct ReshapePreviewGrid {
    pub(super) headers: Vec<String>,
    pub(super) row_labels: Vec<String>,
    pub(super) rows: Vec<Vec<Cell>>,
    pub(super) validation_error: Option<String>,
}

fn normalize_text_for_encoding(raw: &str, encoding: &str) -> String {
    let stripped = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    match encoding {
        "utf-16le" | "utf-16be" => stripped.chars().filter(|&c| c != '\0').collect(),
        _ => stripped.to_owned(),
    }
}

pub(super) fn compute_reshape_preview(app: &UiApp, state: &ImportState) -> ReshapePreviewGrid {
    let st = &app.grid.import_reshape;
    let delim = st.tidy_delimiter;
    let dec = st.decimal_separator;

    if matches!(state.origin_kind, ImportOriginKind::InternalDataSheet | ImportOriginKind::InternalResultSheet) {
        return compute_internal_sheet_preview(app, state);
    }

    let raw = effective_source_text(app, state);
    let clean = normalize_text_for_encoding(&raw, &state.encoding);
    if clean.trim().is_empty() {
        return ReshapePreviewGrid {
            headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(String::from("Enter or paste CSV/TSV data in Source tab.")),
        };
    }

    let header_rows = state.header_rows;
    let opts = CsvOptions {
        delimiter: delim,
        quote_char: '"',
        decimal_separator: dec,
        thousands_separator: None,
        header_rows,
        has_row_titles: state.has_row_titles,
        parse_asterisk_exclusions: state.filter.parse_asterisk_exclusions,
        missing_sentinels: Vec::new(),
    };
    let mut records = match parse_delimited_records(&clean, &opts) {
        Ok(r) => r,
        Err(err) => {
            return ReshapePreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err.to_string()) };
        }
    };
    if records.is_empty() {
        return ReshapePreviewGrid {
            headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(String::from("Parsed 0 non-empty rows.")),
        };
    }

    if state.origin_kind == ImportOriginKind::Reshape && st.mode == ImportReshapeMode::TidyLongPivot {
        return compute_tidy_pivot_preview(app, state, records);
    }

    let mut headers = if header_rows > 0 && !records.is_empty() {
        let n = header_rows.min(records.len());
        let raw_hdr: Vec<Vec<String>> = records.drain(..n).collect();
        if raw_hdr.len() > 1 { collapse_merged_header_rows(&raw_hdr) } else { raw_hdr.into_iter().next().unwrap_or_default() }
    } else {
        Vec::new()
    };
    let (_, detected_thousands) = infer_number_separators(records.iter().flatten().map(String::as_str), delim);
    let thousands_sep = crate::i18n::effective_thousands_separator(dec, detected_thousands);
    let mut row_labels = Vec::new();
    let mut grid: Vec<Vec<Cell>> = Vec::with_capacity(records.len());
    for row in records {
        let mut iter = row.into_iter();
        if state.has_row_titles {
            row_labels.push(iter.next().unwrap_or_default());
        }
        let cells: Vec<Cell> =
            iter.map(|tok| Cell::parse_import_token_with_thousands(&tok, dec, thousands_sep, state.filter.parse_asterisk_exclusions)).collect();
        grid.push(cells);
    }
    if state.has_row_titles && !headers.is_empty() {
        let _ = headers.remove(0);
    }

    match apply_filter_and_placement_to_grid(headers, row_labels, grid, state, &app.locale_preset) {
        Ok((headers, row_labels, rows)) => ReshapePreviewGrid { headers, row_labels, rows, validation_error: None },
        Err(err) => ReshapePreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
    }
}

const TIDY_LITERAL_STAR_PREFIX: &str = "\u{E000}cb_star_";
const TIDY_LITERAL_STAR_SUFFIX: &str = "\u{E000}";

fn sanitize_tidy_asterisk_tokens(rows: &mut [Vec<String>], value_col: usize, x_col: Option<usize>) -> Vec<String> {
    let mut originals = Vec::new();
    for row in rows {
        for col_idx in std::iter::once(value_col).chain(x_col) {
            if let Some(tok) = row.get_mut(col_idx) {
                let trimmed = tok.trim();
                if (trimmed.starts_with('*') || trimmed.ends_with('*')) && trimmed.len() > 1 {
                    let marker = format!("{TIDY_LITERAL_STAR_PREFIX}{}{TIDY_LITERAL_STAR_SUFFIX}", originals.len());
                    originals.push(trimmed.to_owned());
                    *tok = marker;
                }
            }
        }
    }
    originals
}

fn restore_tidy_asterisk_cells(grid: &mut [Vec<Cell>], originals: &[String]) {
    if originals.is_empty() {
        return;
    }
    for row in grid {
        for cell in row {
            if let CellValue::Text(s) = &cell.value
                && let Some(inner) = s.strip_prefix(TIDY_LITERAL_STAR_PREFIX).and_then(|rest| rest.strip_suffix(TIDY_LITERAL_STAR_SUFFIX))
                && let Ok(idx) = inner.parse::<usize>()
                && let Some(orig) = originals.get(idx)
            {
                cell.value = CellValue::Text(orig.clone());
            }
        }
    }
}

fn compute_tidy_pivot_preview(app: &UiApp, state: &ImportState, mut records: Vec<Vec<String>>) -> ReshapePreviewGrid {
    let st = &app.grid.import_reshape;
    let headers = if state.header_rows > 0 {
        if records.len() < 2 {
            return ReshapePreviewGrid {
                headers: records.first().cloned().unwrap_or_default(),
                row_labels: Vec::new(),
                rows: Vec::new(),
                validation_error: Some(String::from("Tidy CSV needs a header row and at least 1 data row.")),
            };
        }
        records.remove(0)
    } else {
        let col_count = records.iter().map(Vec::len).max().unwrap_or(0);
        if records.is_empty() || col_count == 0 {
            return ReshapePreviewGrid {
                headers: Vec::new(),
                row_labels: Vec::new(),
                rows: Vec::new(),
                validation_error: Some(String::from("Tidy CSV needs at least 1 data row.")),
            };
        }
        (0..col_count).map(default_column_label).collect()
    };
    let find_col = |name: &str| -> Option<usize> {
        let needle = name.trim().to_ascii_lowercase();
        headers.iter().position(|h| h.trim().to_ascii_lowercase() == needle)
    };
    let group_name = effective_text(app, "import_paste.input.group_col", &st.group_col);
    let value_name = effective_text(app, "import_paste.input.value_col", &st.value_col);
    let x_name = effective_text(app, "import_paste.input.x_col", st.x_col.as_deref().unwrap_or(""));
    let rep_name = effective_text(app, "import_paste.input.replicate_col", st.replicate_col.as_deref().unwrap_or(""));
    let excl_name = effective_text(app, "import_paste.input.excluded_col", st.excluded_col.as_deref().unwrap_or(""));

    let (Some(group_col), Some(value_col)) = (find_col(&group_name), find_col(&value_name)) else {
        return ReshapePreviewGrid {
            headers,
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(format!("Column `{group_name}` or `{value_name}` not found in headers.")),
        };
    };

    let mapping = curvebook_transform::TidyColumnMapping {
        x_col: (!x_name.trim().is_empty()).then(|| find_col(&x_name)).flatten(),
        group_col,
        replicate_col: (!rep_name.trim().is_empty()).then(|| find_col(&rep_name)).flatten(),
        value_col,
        excluded_col: (!excl_name.trim().is_empty()).then(|| find_col(&excl_name)).flatten(),
    };
    let target = match st.target_kind {
        TableKind::Column => TargetArchetypeKind::Column,
        TableKind::Xy => TargetArchetypeKind::Xy,
        TableKind::MultipleVariables => TargetArchetypeKind::MultipleVariables,
        _ => TargetArchetypeKind::Grouped,
    };
    let mut sliced_rows = slice_raw_records(records, &state.filter);
    let asterisk_originals = if state.filter.parse_asterisk_exclusions {
        Vec::new()
    } else {
        sanitize_tidy_asterisk_tokens(&mut sliced_rows, mapping.value_col, mapping.x_col)
    };
    match pivot_tidy_long_to_datasheet(
        if st.title.trim().is_empty() { "Tidy Import" } else { st.title.trim() },
        &headers,
        &sliced_rows,
        &mapping,
        target,
        st.decimal_separator,
    ) {
        Ok(ds) => match extract_datasheet_grid(&ds, None, None, &[]) {
            Ok((hdrs, r_labels, mut grid)) => {
                restore_tidy_asterisk_cells(&mut grid, &asterisk_originals);
                let mut post_state = state.clone();
                post_state.filter.row_window = None;
                post_state.filter.col_window = None;
                post_state.filter.decimate_every_k = None;
                post_state.filter.unstack_group_column = None;
                match apply_filter_and_placement_to_grid(hdrs, r_labels, grid, &post_state, &app.locale_preset) {
                    Ok((hdrs, r_labels, rows)) => ReshapePreviewGrid { headers: hdrs, row_labels: r_labels, rows, validation_error: None },
                    Err(err) => ReshapePreviewGrid { headers, row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
                }
            }
            Err(err) => ReshapePreviewGrid { headers, row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
        },
        Err(err) => ReshapePreviewGrid { headers, row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err.to_string()) },
    }
}

fn slice_raw_records(mut out: Vec<Vec<String>>, filter: &ImportFilterSpec) -> Vec<Vec<String>> {
    if let Some((r0, r1)) = filter.row_window {
        out = out.get(r0..=r1.min(out.len().saturating_sub(1))).map_or_else(Vec::new, <[Vec<String>]>::to_vec);
    }
    if let Some(k) = filter.decimate_every_k
        && k > 1
    {
        out = out.into_iter().step_by(k).collect();
    }
    out
}

fn compute_internal_sheet_preview(app: &UiApp, state: &ImportState) -> ReshapePreviewGrid {
    let Some(sid) = state.source_sheet_id.as_ref() else {
        return ReshapePreviewGrid {
            headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(String::from("Select an internal DataSheet or ResultSheet in Source tab.")),
        };
    };
    let doc = app.document();
    if let Some(ds) = doc.data_sheet(sid) {
        return match extract_datasheet_grid(ds, None, None, &[])
            .and_then(|(h, rl, g)| apply_filter_and_placement_to_grid(h, rl, g, state, &app.locale_preset))
        {
            Ok((headers, row_labels, rows)) => ReshapePreviewGrid { headers, row_labels, rows, validation_error: None },
            Err(err) => ReshapePreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
        };
    }
    if let Some(rs) = doc.result_sheet(sid) {
        let active_tab_idx =
            (app.canvas_dialogs.result_view.result_sheet_id.as_ref() == Some(sid)).then_some(app.canvas_dialogs.result_view.active_tab_index);
        return match extract_resultsheet_grid(rs, state.source_tab_id.as_deref(), active_tab_idx, None, None, &[])
            .and_then(|(h, rl, g)| apply_filter_and_placement_to_grid(h, rl, g, state, &app.locale_preset))
        {
            Ok((headers, row_labels, rows)) => ReshapePreviewGrid { headers, row_labels, rows, validation_error: None },
            Err(err) => ReshapePreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
        };
    }
    ReshapePreviewGrid {
        headers: Vec::new(),
        row_labels: Vec::new(),
        rows: Vec::new(),
        validation_error: Some(format!("Sheet `{}` not found.", sid.as_str())),
    }
}

pub(crate) type ExtractedGrid = (Vec<String>, Vec<String>, Vec<Vec<Cell>>);

fn apply_filter_and_placement_to_grid(
    mut headers: Vec<String>,
    mut row_labels: Vec<String>,
    mut grid: Vec<Vec<Cell>>,
    state: &ImportState,
    preset: &LocalePreset,
) -> Result<ExtractedGrid, String> {
    let filter = &state.filter;
    if let Some((r0, r1)) = filter.row_window {
        if r0 < grid.len() {
            let end = r1.min(grid.len() - 1);
            grid = grid.get(r0..=end).map_or_else(Vec::new, <[Vec<Cell>]>::to_vec);
            if r0 < row_labels.len() {
                let lbl_end = end.min(row_labels.len() - 1);
                row_labels = row_labels.get(r0..=lbl_end).map_or_else(Vec::new, <[String]>::to_vec);
            } else {
                row_labels.clear();
            }
        } else {
            grid.clear();
            row_labels.clear();
        }
    }
    if let Some((c0, c1)) = filter.col_window {
        for row in &mut grid {
            if c0 < row.len() {
                let end = c1.min(row.len() - 1);
                *row = row.get(c0..=end).map_or_else(Vec::new, <[Cell]>::to_vec);
            } else {
                row.clear();
            }
        }
        if c0 < headers.len() {
            let end = c1.min(headers.len() - 1);
            headers = headers.get(c0..=end).map_or_else(Vec::new, <[String]>::to_vec);
        } else {
            headers.clear();
        }
    }
    if let Some(k) = filter.decimate_every_k
        && k > 1
    {
        grid = grid.into_iter().step_by(k).collect();
        if !row_labels.is_empty() {
            row_labels = row_labels.into_iter().step_by(k).collect();
        }
    }
    if let Some(gcol) = filter.unstack_group_column
        && !grid.is_empty()
    {
        let (unstacked, new_headers) = unstack_preview_grid(&grid, gcol, preset)?;
        grid = unstacked;
        headers = new_headers;
        row_labels.clear();
    }
    if state.placement.skip_contiguous_blanks {
        let mut prev_blank = false;
        let mut kept = Vec::with_capacity(grid.len());
        let mut kept_labels = Vec::with_capacity(row_labels.len());
        for (idx, row) in grid.into_iter().enumerate() {
            let blank = row.iter().all(Cell::is_empty);
            if blank && prev_blank {
                continue;
            }
            prev_blank = blank;
            kept.push(row);
            if let Some(lbl) = row_labels.get(idx) {
                kept_labels.push(lbl.clone());
            }
        }
        grid = kept;
        row_labels = kept_labels;
    }

    let pat = state.filter_pattern.trim().to_ascii_lowercase();
    let effective_col_count = grid.iter().map(Vec::len).max().unwrap_or(0).max(headers.len());
    let pred = parse_simple_row_predicate(&state.exclude_predicate, &headers, effective_col_count)?;
    for row in &mut grid {
        let row_matches_pred = pred.as_ref().is_some_and(|p| p.matches_row(row));
        for cell in row.iter_mut() {
            if row_matches_pred && !cell.is_empty() {
                cell.excluded = true;
            }
            if !pat.is_empty() {
                let disp = format_cell_display(cell, preset).to_ascii_lowercase();
                if disp.contains(&pat) {
                    cell.excluded = true;
                }
            }
        }
    }

    if state.placement.transpose {
        grid = curvebook_doc::transpose_cell_grid(&grid);
        let old_headers = std::mem::take(&mut headers);
        let old_labels = std::mem::take(&mut row_labels);
        row_labels = old_headers;
        headers = old_labels;
    }

    if state.row_wrap_width > 0 {
        if state.row_wrap_width > curvebook_doc::MAX_DATA_SETS {
            return Err(format!("row wrap width {} exceeds maximum of {} columns", state.row_wrap_width, curvebook_doc::MAX_DATA_SETS));
        }
        let flat_len: usize = grid.iter().map(Vec::len).sum();
        if flat_len > curvebook_doc::MAX_SHEET_CELLS {
            return Err(format!("wrapped grid ({flat_len} cells) exceeds maximum of {} cells", curvebook_doc::MAX_SHEET_CELLS));
        }
        let flat: Vec<Cell> = grid.into_iter().flatten().collect();
        grid = flat.chunks(state.row_wrap_width).map(<[Cell]>::to_vec).collect();
        headers = (0..state.row_wrap_width).map(default_column_label).collect();
        row_labels.clear();
    }

    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0).max(headers.len());
    if headers.is_empty() && max_cols > 0 {
        headers = (0..max_cols).map(default_column_label).collect();
    }
    Ok((headers, row_labels, grid))
}

fn unstack_preview_grid(grid: &[Vec<Cell>], group_col: usize, preset: &LocalePreset) -> Result<(Vec<Vec<Cell>>, Vec<String>), String> {
    let mut order: Vec<String> = Vec::new();
    let mut buckets: std::collections::BTreeMap<String, Vec<Cell>> = std::collections::BTreeMap::new();
    for row in grid {
        let Some(g_cell) = row.get(group_col) else {
            continue;
        };
        let key = format_cell_display(g_cell, preset).trim().to_owned();
        if key.is_empty() {
            continue;
        }
        let val_cell = row.iter().enumerate().find(|&(i, _)| i != group_col).map_or_else(Cell::empty, |(_, c)| c.clone());
        if !buckets.contains_key(&key) {
            if order.len() >= curvebook_doc::MAX_DATA_SETS {
                return Err(format!("unstack produced more than {} distinct groups", curvebook_doc::MAX_DATA_SETS));
            }
            order.push(key.clone());
        }
        buckets.entry(key).or_default().push(val_cell);
    }
    let max_rows = buckets.values().map(Vec::len).max().unwrap_or(0);
    let cols = order.len();
    let total_cells = max_rows.checked_mul(cols).ok_or_else(|| String::from("unstack output dimensions overflow cell limit"))?;
    if total_cells > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!("unstack output ({max_rows}x{cols} = {total_cells} cells) exceeds maximum of {} cells", curvebook_doc::MAX_SHEET_CELLS));
    }
    let mut out = vec![vec![Cell::empty(); cols]; max_rows];
    for (c, k) in order.iter().enumerate() {
        if let Some(vals) = buckets.get(k) {
            for (r, cell) in vals.iter().enumerate() {
                if let Some(slot) = out.get_mut(r).and_then(|row| row.get_mut(c)) {
                    *slot = cell.clone();
                }
            }
        }
    }
    Ok((out, order))
}

struct SimpleRowPred {
    col_idx: Option<usize>,
    op: &'static str,
    threshold: f64,
}

impl SimpleRowPred {
    fn matches_row(&self, row: &[Cell]) -> bool {
        let vals: Vec<f64> = match self.col_idx {
            Some(c) => row.get(c).and_then(Cell::active_number).into_iter().collect(),
            None => row.iter().filter_map(Cell::active_number).collect(),
        };
        vals.into_iter().any(|v| match self.op {
            "<" => v < self.threshold,
            "<=" => v <= self.threshold,
            ">" => v > self.threshold,
            ">=" => v >= self.threshold,
            "==" => (v - self.threshold).abs() < 1e-12,
            "!=" => (v - self.threshold).abs() >= 1e-12,
            _ => false,
        })
    }
}

fn parse_excel_column_label(label: &str) -> Option<usize> {
    if label.is_empty() || !label.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut acc: usize = 0;
    for ch in label.bytes() {
        let digit = usize::from(ch.to_ascii_uppercase().checked_sub(b'A')?) + 1;
        acc = acc.checked_mul(26)?.checked_add(digit)?;
    }
    acc.checked_sub(1)
}

fn parse_simple_row_predicate(raw: &str, headers: &[String], col_count: usize) -> Result<Option<SimpleRowPred>, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let Some((op, lhs, rhs)) = ["<=", ">=", "==", "!=", "<", ">"].into_iter().find_map(|op| s.split_once(op).map(|(l, r)| (op, l, r))) else {
        return Err(format!("invalid exclude predicate `{s}`: expected `<column> <op> <number>` with op in <, <=, >, >=, ==, !="));
    };
    let threshold = rhs
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("invalid numeric threshold `{}` in exclude predicate `{s}`", rhs.trim()))?;
    let l = lhs.trim();
    if l.is_empty() || l == "*" || l.eq_ignore_ascii_case("any") {
        return Ok(Some(SimpleRowPred { col_idx: None, op, threshold }));
    }
    let unquoted =
        l.strip_prefix('[').and_then(|t| t.strip_suffix(']')).or_else(|| l.strip_prefix('"').and_then(|t| t.strip_suffix('"'))).map_or(l, str::trim);
    if let Some(pos) = headers.iter().position(|h| !h.trim().is_empty() && h.trim().eq_ignore_ascii_case(unquoted)) {
        return Ok(Some(SimpleRowPred { col_idx: Some(pos), op, threshold }));
    }
    if let Ok(idx) = unquoted.parse::<usize>() {
        if idx < col_count {
            return Ok(Some(SimpleRowPred { col_idx: Some(idx), op, threshold }));
        }
        return Err(format!("exclude predicate column index `{idx}` out of bounds (table has {col_count} columns)"));
    }
    if let Some(idx) = parse_excel_column_label(unquoted) {
        if idx < col_count {
            return Ok(Some(SimpleRowPred { col_idx: Some(idx), op, threshold }));
        }
        return Err(format!("exclude predicate column `{unquoted}` not found in headers or column range (0..{col_count})"));
    }
    Err(format!("unknown exclude predicate column `{l}`"))
}
