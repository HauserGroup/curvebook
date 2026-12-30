//! Header suffix normalization and cell-title helpers shared by import-layout propagation.
//!
//! Mirrors `curvebook_format_core::import_common::strip_known_subcolumn_suffix` because
//! `curvebook-transform` does not depend on `curvebook-format-core`.

use curvebook_doc::{Cell, CellValue};

pub(super) fn raw_header_token_to_cell(raw: &str) -> Cell {
    let trimmed = raw.trim();
    if trimmed.is_empty() { Cell::empty() } else { Cell::text(trimmed.to_owned()) }
}

pub(super) fn header_cell_title(cell: &Cell) -> Option<String> {
    if cell.excluded {
        return None;
    }
    match &cell.value {
        CellValue::Text(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        CellValue::Number(v) if v.is_finite() => {
            let norm = if *v == 0.0 { 0.0 } else { *v };
            Some(format!("{norm}"))
        }
        _ => None,
    }
}

/// Strip a trailing `:suffix` from a column header only when `suffix` matches a known
/// CurveBook / scientific subcolumn label (e.g. `Control:Y1` -> `Control`, `Dose:Mean` -> `Dose`),
/// preserving domain titles containing colons such as `Dilution 1:10` or `Ratio 1:100`.
pub(super) fn strip_known_subcolumn_suffix(raw: &str) -> &str {
    let Some((lhs, rhs)) = raw.rsplit_once(':') else {
        return raw;
    };
    if lhs.trim().is_empty() {
        return raw;
    }
    if is_known_subcolumn_suffix(rhs.trim()) { lhs } else { raw }
}

fn is_known_subcolumn_suffix(suffix: &str) -> bool {
    if suffix.is_empty() {
        return false;
    }
    let lower = suffix.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "y" | "x"
            | "mean"
            | "sd"
            | "sem"
            | "se"
            | "n"
            | "%cv"
            | "cv"
            | "-error"
            | "+error"
            | "lower"
            | "upper"
            | "lower limit"
            | "upper limit"
            | "lowerlimit"
            | "upperlimit"
            | "median"
            | "q1"
            | "q3"
            | "min"
            | "max"
            | "error"
            | "-sd"
            | "+sd"
            | "-sem"
            | "+sem"
    ) {
        return true;
    }
    for prefix in ["y", "x", "rep", "rep ", "r"] {
        if let Some(rest) = lower.strip_prefix(prefix)
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
        {
            return true;
        }
    }
    false
}
