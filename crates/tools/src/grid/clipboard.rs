use curvebook_doc::{Cell, CellCoord, CellParseMode, CellValue, DataSheet, SheetId};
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

/// Format a single [`Cell`] into its TSV token string, normalizing `-0.0` and marking exclusions with `*`.
#[must_use]
pub fn format_cell_tsv_token(cell: &Cell, decimal_separator: char) -> String {
    let base = format_cell_display(cell, decimal_separator);
    let with_excl = if cell.excluded && !base.is_empty() { format!("{base}*") } else { base };
    if with_excl.contains(['\t', '\n', '\r', '"']) {
        let escaped = with_excl.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        with_excl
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
    let cleaned = raw.strip_prefix('\u{feff}').unwrap_or(raw);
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

/// Parse TSV clipboard text (supporting RFC-4180 quotes, CRLF/CR/LF, regional decimals,
/// thousands grouping, ragged rows, and `*` exclusions).
pub fn parse_tsv_clipboard(raw: &str, decimal_separator: char, parse_asterisk_exclusions: bool) -> Result<Vec<Vec<Cell>>, GridToolError> {
    parse_tsv_clipboard_with_modes(raw, decimal_separator, parse_asterisk_exclusions, |_| CellParseMode::Numeric)
}

/// Parse TSV clipboard text honoring per-column [`CellParseMode`] (`R36.8`).
///
/// Columns mapped to [`CellParseMode::LiteralText`] preserve non-empty strings verbatim as
/// [`CellValue::Text`] without numeric, missing-sentinel, date, or `*` exclusion coercion.
pub fn parse_tsv_clipboard_with_modes(
    raw: &str,
    decimal_separator: char,
    parse_asterisk_exclusions: bool,
    column_mode: impl Fn(usize) -> CellParseMode,
) -> Result<Vec<Vec<Cell>>, GridToolError> {
    if raw.len() > MAX_CLIPBOARD_BYTES {
        return Err(GridToolError::ClipboardBytesTooLarge { byte_len: raw.len(), max_bytes: MAX_CLIPBOARD_BYTES });
    }
    let trimmed_end = strip_clipboard_bom_and_trailing_newline(raw);
    if trimmed_end.is_empty() {
        return Ok(Vec::new());
    }

    let raw_rows = split_tsv_records(trimmed_end, MAX_CLIPBOARD_CELLS)?;
    let (inferred_dec, inferred_thousands) =
        curvebook_doc::infer_number_separators(raw_rows.iter().take(32).flat_map(|row| row.iter().map(String::as_str)), '\t');
    let thousands = if decimal_separator == ',' {
        Some('.')
    } else if inferred_dec == decimal_separator {
        inferred_thousands
    } else {
        None
    };
    let rows = raw_rows
        .into_iter()
        .map(|raw_row| {
            raw_row
                .into_iter()
                .enumerate()
                .map(|(col_offset, tok)| {
                    Cell::parse_import_token_with_mode(&tok, decimal_separator, thousands, parse_asterisk_exclusions, column_mode(col_offset))
                })
                .collect()
        })
        .collect();
    Ok(rows)
}

/// Parse TSV clipboard text targeted at `sheet` starting at data column `start_col`, honoring
/// each destination column's [`CellParseMode`] (`R36.8`).
pub fn parse_tsv_clipboard_for_sheet(
    sheet: &DataSheet,
    start_col: usize,
    raw: &str,
    decimal_separator: char,
    parse_asterisk_exclusions: bool,
) -> Result<Vec<Vec<Cell>>, GridToolError> {
    parse_tsv_clipboard_with_modes(raw, decimal_separator, parse_asterisk_exclusions, |col_offset| {
        sheet.column_parse_mode(start_col.saturating_add(col_offset))
    })
}

fn push_bounded_cell(current_row: &mut Vec<String>, field: &mut String, cell_count: &mut usize, max_cells: usize) -> Result<(), GridToolError> {
    let next_count = cell_count.saturating_add(1);
    if next_count > max_cells {
        return Err(GridToolError::ClipboardTooLarge { cell_count: next_count, max: max_cells });
    }
    *cell_count = next_count;
    current_row.push(std::mem::take(field));
    Ok(())
}

fn split_tsv_records(input: &str, max_cells: usize) -> Result<Vec<Vec<String>>, GridToolError> {
    let mut rows = Vec::new();
    let mut current_row = Vec::new();
    let mut field = String::new();
    let mut cell_count = 0usize;
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }

        match ch {
            '"' if field.is_empty() => in_quotes = true,
            '\t' => {
                push_bounded_cell(&mut current_row, &mut field, &mut cell_count, max_cells)?;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                push_bounded_cell(&mut current_row, &mut field, &mut cell_count, max_cells)?;
                rows.push(std::mem::take(&mut current_row));
            }
            '\n' => {
                push_bounded_cell(&mut current_row, &mut field, &mut cell_count, max_cells)?;
                rows.push(std::mem::take(&mut current_row));
            }
            other => field.push(other),
        }
    }

    push_bounded_cell(&mut current_row, &mut field, &mut cell_count, max_cells)?;
    rows.push(current_row);
    Ok(rows)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tsv_clipboard_comma_decimal_recognizes_dot_thousands_without_decimal_token() {
        let rows = parse_tsv_clipboard("1.234\t5.678\n12.345.678\t9.000", ',', true).expect("parse comma-decimal thousands TSV");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0].value, CellValue::Number(1234.0));
        assert_eq!(rows[0][1].value, CellValue::Number(5678.0));
        assert_eq!(rows[1][0].value, CellValue::Number(12_345_678.0));
        assert_eq!(rows[1][1].value, CellValue::Number(9000.0));

        // Non-3-digit dot group stays literal text under comma-decimal locale.
        let non_group = parse_tsv_clipboard("1.23\t4,56", ',', true).expect("parse mixed comma-decimal TSV");
        assert_eq!(non_group[0][0].value, CellValue::Text(String::from("1.23")));
        assert_eq!(non_group[0][1].value, CellValue::Number(4.56));

        // Dot-decimal locale still parses dot as decimal separator.
        let dot_rows = parse_tsv_clipboard("1.234\t5.678", '.', true).expect("parse dot-decimal TSV");
        assert_eq!(dot_rows[0][0].value, CellValue::Number(1.234));
        assert_eq!(dot_rows[0][1].value, CellValue::Number(5.678));
    }
}
