//! Shared crate-internal cell, UTF-8 title, and `MultipleVariablesTable` helpers used across
//! `mv_pivot`, `archetype_convert`, `ops::reshape_select`, and `plate_and_tidy`.

use curvebook_doc::{
    Cell, CellValue, DataSetColumn, MAX_TITLE_BYTES, MultipleVariablesTable, XyTable, truncate_utf8_to_bytes, validate_title,
};
use curvebook_math::normalize_zero;

use crate::error::TransformError;

pub(crate) fn mv_row_count(mv: &MultipleVariablesTable) -> usize {
    mv.variables.iter().map(|v| v.cells.len()).max().unwrap_or(mv.row_titles.len()).max(mv.row_titles.len())
}

pub(crate) fn is_occupied(cell: &Cell) -> bool {
    !cell.is_empty() || cell.excluded
}

pub(crate) fn count_mv_row_occupied(mv: &MultipleVariablesTable, cols: impl IntoIterator<Item = usize>, row: usize) -> usize {
    cols.into_iter().filter(|&c| mv.variables.get(c).and_then(|v| v.cells.get(row)).is_some_and(is_occupied)).count()
}

pub(crate) fn mv_cell_level_token(cell: Option<&Cell>) -> Option<String> {
    let cell = cell?;
    if cell.excluded {
        return None;
    }
    match &cell.value {
        CellValue::Empty => None,
        CellValue::Text(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        CellValue::Number(v) if v.is_finite() => {
            let norm = normalize_zero(*v);
            Some(format!("{norm}"))
        }
        CellValue::Number(_) => None,
    }
}

pub(crate) fn bounded_prefixed_title(prefix: &str, body: &str, max_bytes: usize) -> String {
    let p = prefix.trim();
    if p.is_empty() {
        return truncate_utf8_to_bytes(body, max_bytes).to_owned();
    }
    let sep = ": ";
    if p.len().saturating_add(sep.len()).saturating_add(body.len()) <= max_bytes {
        return format!("{p}{sep}{body}");
    }
    let min_body_reserve = body.len().min(max_bytes / 2);
    let max_p = max_bytes.saturating_sub(sep.len()).saturating_sub(min_body_reserve);
    let p_cap = truncate_utf8_to_bytes(p, max_p);
    let rem_body = max_bytes.saturating_sub(p_cap.len()).saturating_sub(sep.len());
    let body_cap = truncate_utf8_to_bytes(body, rem_body);
    if p_cap.is_empty() {
        truncate_utf8_to_bytes(body, max_bytes).to_owned()
    } else {
        format!("{p_cap}{sep}{body_cap}")
    }
}

pub(crate) fn non_empty_or(text: &str, fallback: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() { fallback.to_owned() } else { truncate_utf8_to_bytes(trimmed, MAX_TITLE_BYTES).to_owned() }
}

pub(crate) fn validate_title_slice(titles: &[String]) -> Result<(), TransformError> {
    for t in titles {
        validate_title(t)?;
    }
    Ok(())
}

pub(crate) fn parse_numeric_row_spacing(levels: &[String]) -> Option<Vec<Option<f64>>> {
    if levels.is_empty() {
        return None;
    }
    let mut parsed = Vec::with_capacity(levels.len());
    for lbl in levels {
        let num = lbl.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
        parsed.push(Some(normalize_zero(num)));
    }
    Some(parsed)
}

pub(crate) fn set_dataset_cell(data_sets: &mut [DataSetColumn], col: usize, row: usize, subcol: usize, cell: Cell) {
    if let Some(slot) = data_sets.get_mut(col).and_then(|ds| ds.cells.get_mut(row)).and_then(|r| r.get_mut(subcol)) {
        *slot = cell;
    }
}

pub(crate) fn set_x_cell(xy: &mut XyTable, row: usize, subcol: usize, cell: Cell) {
    if let Some(slot) = xy.x_cells.get_mut(row).and_then(|r| r.get_mut(subcol)) {
        *slot = cell;
    }
}
