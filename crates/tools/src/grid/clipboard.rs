use curvebook_doc::{
    Cell, CellCoord, CellValue, DataSheet, SheetId, default_missing_sentinels, encode_quoted_excluded_text, escape_quoted_active_text,
};
use serde_json::json;

use crate::canvas::ToolCommandIntent;

use super::{GridCellCoord, GridToolError, GridToolState, MAX_CLIPBOARD_BYTES, MAX_CLIPBOARD_CELLS, normalized_flat_rect};

pub(super) fn build_exclude_box_intent(sheet_id: &SheetId, start: GridCellCoord, end: GridCellCoord, excluded: bool) -> ToolCommandIntent {
    ToolCommandIntent::new(
        "table.excludeCells",
        json!({
            "sheet_id": sheet_id.as_str(),
            "row": start.row,
            "col": start.col,
            "subcol": start.subcol,
            "range": {
                "start": { "row": start.row, "col": start.col, "subcol": start.subcol },
                "end": { "row": end.row, "col": end.col, "subcol": end.subcol },
            },
            "excluded": excluded,
        }),
    )
}

fn quote_tsv_field(raw: &str) -> String {
    let escaped = raw.replace('"', "\"\"");
    format!("\"{escaped}\"")
}

fn is_ambiguous_tsv_text(raw: &str, decimal_separator: char) -> bool {
    if raw.is_empty() || raw != raw.trim() || raw.starts_with('*') || raw.ends_with('*') {
        return true;
    }
    if default_missing_sentinels().iter().any(|sentinel| raw.eq_ignore_ascii_case(sentinel)) {
        return true;
    }
    let normalized = if decimal_separator == ',' {
        if raw.contains('.') {
            return false;
        }
        std::borrow::Cow::Owned(raw.replace(',', "."))
    } else {
        std::borrow::Cow::Borrowed(raw)
    };
    normalized.parse::<f64>().is_ok_and(f64::is_finite)
}

/// Format a single [`Cell`] into its TSV token string, normalizing `-0.0` and preserving
/// exclusions and ambiguous text tokens for lossless paste round-trips.
#[must_use]
pub fn format_cell_tsv_token(cell: &Cell, decimal_separator: char) -> String {
    match &cell.value {
        CellValue::Empty => {
            if cell.excluded {
                String::from("*")
            } else {
                String::new()
            }
        }
        CellValue::Number(_) => {
            let base = format_cell_display(cell, decimal_separator);
            if cell.excluded && !base.is_empty() { format!("{base}*") } else { base }
        }
        CellValue::Text(raw) => {
            if cell.excluded {
                quote_tsv_field(&encode_quoted_excluded_text(raw))
            } else if let Some(escaped) = escape_quoted_active_text(raw) {
                quote_tsv_field(&escaped)
            } else if raw.contains(['\t', '\n', '\r', '"']) || is_ambiguous_tsv_text(raw, decimal_separator) {
                quote_tsv_field(raw)
            } else {
                raw.clone()
            }
        }
    }
}

/// Format an arbitrary 2D cell grid into deterministic TSV clipboard text.
#[must_use]
pub fn format_grid_tsv(grid: &[Vec<Cell>], decimal_separator: char) -> String {
    let mut out = String::new();
    for (r_idx, row) in grid.iter().enumerate() {
        if r_idx > 0 {
            out.push('\n');
        }
        for (c_idx, cell) in row.iter().enumerate() {
            if c_idx > 0 {
                out.push('\t');
            }
            out.push_str(&format_cell_tsv_token(cell, decimal_separator));
        }
    }
    out
}

/// Format rectangular selection `[a, b]` on `sheet` into TSV clipboard text.
#[must_use]
pub fn format_selection_tsv(sheet: &DataSheet, a: GridCellCoord, b: GridCellCoord, decimal_separator: char) -> String {
    let Some((start_row, end_row, start_flat, end_flat)) = normalized_flat_rect(sheet, a, b) else {
        return String::new();
    };
    let coords: Vec<(usize, usize)> = (start_flat..=end_flat).filter_map(|fc| GridToolState::flat_col_to_coord(sheet, fc)).collect();
    let mut out = String::new();
    for (r_idx, row) in (start_row..=end_row).enumerate() {
        if r_idx > 0 {
            out.push('\n');
        }
        for (c_idx, &(col, subcol)) in coords.iter().enumerate() {
            if c_idx > 0 {
                out.push('\t');
            }
            if let Some(cell) = sheet.cell(CellCoord::new(row, col, subcol)) {
                out.push_str(&format_cell_tsv_token(cell, decimal_separator));
            }
        }
    }
    out
}

fn strip_clipboard_bom_and_trailing_newline(raw: &str) -> &str {
    let cleaned = raw.trim_prefix('\u{feff}');
    cleaned.strip_suffix("\r\n").or_else(|| cleaned.strip_suffix('\n')).or_else(|| cleaned.strip_suffix('\r')).unwrap_or(cleaned)
}

pub(super) fn validate_tsv_clipboard(raw: &str) -> Result<(), GridToolError> {
    if raw.len() > MAX_CLIPBOARD_BYTES {
        return Err(GridToolError::ClipboardBytesTooLarge { byte_len: raw.len(), max_bytes: MAX_CLIPBOARD_BYTES });
    }
    let trimmed_end = strip_clipboard_bom_and_trailing_newline(raw);
    if trimmed_end.is_empty() {
        return Err(GridToolError::EmptyClipboard);
    }
    let mut cell_count = 0usize;
    let mut at_field_start = true;
    let mut in_quotes = false;
    let mut chars = trimmed_end.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                } else {
                    in_quotes = false;
                }
            }
            continue;
        }
        match ch {
            '"' if at_field_start => {
                in_quotes = true;
                at_field_start = false;
            }
            '\t' | '\n' => {
                cell_count = cell_count.saturating_add(1);
                if cell_count > MAX_CLIPBOARD_CELLS {
                    return Err(GridToolError::ClipboardTooLarge { cell_count, max: MAX_CLIPBOARD_CELLS });
                }
                at_field_start = true;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                cell_count = cell_count.saturating_add(1);
                if cell_count > MAX_CLIPBOARD_CELLS {
                    return Err(GridToolError::ClipboardTooLarge { cell_count, max: MAX_CLIPBOARD_CELLS });
                }
                at_field_start = true;
            }
            _ => {
                at_field_start = false;
            }
        }
    }
    cell_count = cell_count.saturating_add(1);
    if cell_count > MAX_CLIPBOARD_CELLS {
        return Err(GridToolError::ClipboardTooLarge { cell_count, max: MAX_CLIPBOARD_CELLS });
    }
    Ok(())
}

pub(super) fn format_cell_display(cell: &Cell, decimal_separator: char) -> String {
    match &cell.value {
        CellValue::Empty => String::new(),
        CellValue::Number(v) if v.is_finite() => {
            let clean = if *v == 0.0 { 0.0 } else { *v };
            let s = format!("{clean}");
            if decimal_separator == ',' { s.replace('.', ",") } else { s }
        }
        CellValue::Number(_) => String::new(),
        CellValue::Text(s) => s.clone(),
    }
}
