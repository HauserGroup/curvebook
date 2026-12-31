//! Shared source-row identity and `Row Title` carry-through helpers for interpolated unknown tabs (`R39.5`, `EW-A01`).

use std::collections::{HashMap, HashSet};

use curvebook_doc::{DataSheet, TableArchetype};

/// Source table row titles across archetypes that persist per-row identifiers.
pub(super) fn source_row_titles(sheet: &DataSheet) -> &[String] {
    match &sheet.archetype {
        TableArchetype::Xy(t) => &t.row_titles,
        TableArchetype::Column(t) => &t.row_titles,
        TableArchetype::Grouped(t) => &t.row_titles,
        TableArchetype::Contingency(t) => &t.row_titles,
        TableArchetype::Survival(t) => &t.row_titles,
        TableArchetype::MultipleVariables(t) => &t.row_titles,
        TableArchetype::Nested(t) => &t.row_titles,
        _ => &[],
    }
}

/// Non-empty trimmed row title at zero-based source `row`, if present.
pub(super) fn trimmed_row_title(titles: &[String], row: usize) -> Option<&str> {
    titles.get(row).map(String::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// Summarize whether any emitted unknown row carries a non-empty source row title, and collect
/// case-insensitive trimmed titles shared by two or more distinct source row indices so duplicate
/// sample labels are disambiguated rather than merged or overwritten.
pub(super) fn title_stats(titles: &[String], rows: impl Iterator<Item = usize>) -> (bool, HashSet<String>) {
    let mut seen_rows = HashSet::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut has_any = false;
    for row in rows {
        if !seen_rows.insert(row) {
            continue;
        }
        if let Some(t) = trimmed_row_title(titles, row) {
            has_any = true;
            *counts.entry(t.to_lowercase()).or_insert(0) += 1;
        }
    }
    let dups = counts.into_iter().filter_map(|(k, v)| (v > 1).then_some(k)).collect();
    (has_any, dups)
}

/// Formatted cell value for the leading `"Sample / Row Title"` column.
///
/// Unique non-empty titles pass through verbatim; duplicate titles append `[row N]` (1-based
/// source row) so two distinct rows with identical text stay distinguishable; empty rows in a
/// mixed table fall back deterministically to `row N`.
pub(super) fn title_cell_text(row: usize, titles: &[String], dup_titles: &HashSet<String>) -> String {
    match trimmed_row_title(titles, row) {
        Some(t) if dup_titles.contains(&t.to_lowercase()) => format!("{t} [row {}]", row.saturating_add(1)),
        Some(t) => t.to_owned(),
        None => format!("row {}", row.saturating_add(1)),
    }
}

/// Deterministic `row_label` carrying the source `Row Title` when present, disambiguating
/// duplicate titles across distinct source rows, and preserving the existing fallback format when
/// the source row title is empty.
pub(super) fn row_label(
    ds_label: &str,
    row: usize,
    replicate_subcolumn: Option<usize>,
    replicate_mean_count: Option<usize>,
    fallback_source: &str,
    titles: &[String],
    dup_titles: &HashSet<String>,
) -> String {
    let Some(title) = trimmed_row_title(titles, row) else {
        return format!("{ds_label} ({fallback_source})");
    };
    let disambig = if dup_titles.contains(&title.to_lowercase()) { format!(" [row {}]", row.saturating_add(1)) } else { String::new() };
    let rep_suffix = if let Some(subcol) = replicate_subcolumn {
        format!(", replicate {}", subcol.saturating_add(1))
    } else if let Some(count) = replicate_mean_count {
        format!(", mean of {count}")
    } else {
        String::new()
    };
    format!("{ds_label}: {title}{disambig}{rep_suffix}")
}
