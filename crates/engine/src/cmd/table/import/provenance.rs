//! Shared external-link provenance helpers: project-relative path resolution, basename-only
//! `InfoSheet` `Source File` / `Source Location` constants, payload digests, and row-title placement.

use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use curvebook_doc::{
    ConstantValue, DataSheet, InfoConstant, InfoSheet, LinkSource, MAX_TITLE_BYTES, ProjectDocument, TableArchetype, XlsxLinkTarget, sha256_bytes,
    truncate_utf8_to_bytes,
};

use crate::cmd::project::extract_source_label;

const MAX_RELATIVE_PARENT_HOPS: usize = 3;

/// Compute a portable slash-normalized path from `project_dir` to `target_path` when both share a
/// common ancestor within a few parent directories (never crossing distinct drive/root prefixes).
#[must_use]
pub(crate) fn compute_project_relative_link_path(project_dir: &Path, target_path: &Path) -> Option<String> {
    if !project_dir.is_absolute() || !target_path.is_absolute() {
        return None;
    }
    let base: Vec<Component<'_>> = project_dir.components().collect();
    let target: Vec<Component<'_>> = target_path.components().collect();
    if base.first() != target.first() {
        return None;
    }
    let common = base.iter().zip(target.iter()).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return None;
    }
    let up_hops = base.len().saturating_sub(common);
    if up_hops > MAX_RELATIVE_PARENT_HOPS {
        return None;
    }
    let mut segments: Vec<String> = Vec::with_capacity(up_hops + target.len().saturating_sub(common));
    for _ in 0..up_hops {
        segments.push(String::from(".."));
    }
    for comp in target.get(common..).unwrap_or_default() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_str()?;
                if s.is_empty() || s.contains('/') || s.contains('\\') || s.contains('\0') {
                    return None;
                }
                segments.push(s.to_owned());
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    if segments.is_empty() {
        return None;
    }
    Some(segments.join("/"))
}

/// Resolve a slash-normalized `relative_path` against `project_dir` without touching the OS.
#[must_use]
pub(crate) fn join_relative_link_candidate(project_dir: &Path, relative_path: &str) -> Option<PathBuf> {
    let trimmed = relative_path.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return None;
    }
    let mut acc = project_dir.to_path_buf();
    let mut up_hops = 0_usize;
    for seg in trimmed.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                up_hops = up_hops.saturating_add(1);
                if up_hops > MAX_RELATIVE_PARENT_HOPS || !acc.pop() {
                    return None;
                }
            }
            part => acc.push(part),
        }
    }
    Some(acc)
}

/// Recompute `relative_path` on all external linked regions in `doc` relative to `project_dir`
/// (called when saving a `.curvebook` project so moved folders stay portable).
pub(crate) fn refresh_external_link_relative_paths(doc: &mut ProjectDocument, project_dir: &Path) {
    for ds in &mut doc.data_sheets {
        for region in &mut ds.linked_regions {
            let stored = region.spec.source.external_path().map(str::to_owned);
            if let (Some(path), Some(rel_slot)) = (stored, region.spec.source.external_relative_path_mut()) {
                let target = Path::new(&path);
                if let Some(rel) = compute_project_relative_link_path(project_dir, target) {
                    *rel_slot = Some(rel);
                }
            }
        }
    }
}

/// Compute a 16-character lowercase SHA-256 hex digest prefix of `bytes` for auditability.
#[must_use]
pub(crate) fn short_sha256_hex(bytes: &[u8]) -> String {
    let digest = sha256_bytes(bytes);
    let mut out = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Upsert basename-only `Source File` and `Source Location` constants on a paired [`InfoSheet`].
///
/// Obeys `SheetOrigin`'s privacy rule: never writes host directory paths into the InfoSheet.
pub(crate) fn upsert_external_source_info_constants(info: &mut InfoSheet, source: &LinkSource, resolved_range: Option<&str>) {
    let Some(raw_path) = source.external_path() else {
        return;
    };
    let basename = extract_source_label(Some(raw_path), "external");
    let location = match source {
        LinkSource::ExternalXlsx { target, .. } => format_xlsx_source_location(target, resolved_range),
        LinkSource::ExternalDelimitedFile { .. } => String::from("Delimited file"),
        LinkSource::Clipboard | LinkSource::InternalSheet { .. } => return,
    };
    upsert_text_constant(info, "Source File", &basename);
    upsert_text_constant(info, "Source Location", &location);
}

fn format_xlsx_source_location(target: &XlsxLinkTarget, resolved_range: Option<&str>) -> String {
    let clean_resolved = resolved_range.map(str::trim).filter(|s| !s.is_empty());
    match target {
        XlsxLinkTarget::Table { table_name, .. } => match clean_resolved {
            Some(r) => format!("Table: {table_name} ({r})"),
            None => format!("Table: {table_name}"),
        },
        XlsxLinkTarget::DefinedName { name, .. } => match clean_resolved {
            Some(r) => format!("Name: {name} ({r})"),
            None => format!("Name: {name}"),
        },
        XlsxLinkTarget::WorksheetRange { .. } => clean_resolved.map_or_else(|| target.display_label(), str::to_owned),
    }
}

fn upsert_text_constant(info: &mut InfoSheet, key: &str, raw_value: &str) {
    let clamped = truncate_utf8_to_bytes(raw_value.trim(), MAX_TITLE_BYTES).to_owned();
    if let Some(existing) = info.constants.iter_mut().find(|c| c.name.trim().eq_ignore_ascii_case(key)) {
        existing.value = ConstantValue::Text(clamped);
        return;
    }
    info.constants.push(InfoConstant { name: key.to_owned(), value: ConstantValue::Text(clamped), units: None });
}

/// Apply extracted row titles onto `target` starting at `start_row`, clamping to table row count.
pub(crate) fn apply_row_titles_to_sheet(target: &mut DataSheet, start_row: usize, row_titles: &[String]) {
    if row_titles.is_empty() || target.frozen {
        return;
    }
    let slots: &mut Vec<String> = match &mut target.archetype {
        TableArchetype::Xy(t) => &mut t.row_titles,
        TableArchetype::Column(t) => &mut t.row_titles,
        TableArchetype::Grouped(t) => &mut t.row_titles,
        TableArchetype::Contingency(t) => &mut t.row_titles,
        TableArchetype::Survival(t) => &mut t.row_titles,
        TableArchetype::PartsOfWhole(t) => &mut t.slice_labels,
        TableArchetype::MultipleVariables(t) => &mut t.row_titles,
        TableArchetype::Nested(t) => &mut t.row_titles,
    };
    for (offset, label) in row_titles.iter().enumerate() {
        if let Some(slot) = slots.get_mut(start_row.saturating_add(offset)) {
            *slot = truncate_utf8_to_bytes(label.trim(), MAX_TITLE_BYTES).to_owned();
        }
    }
}

/// Format a clear, actionable fail-closed warning/error for uncached Excel formula cells.
#[must_use]
pub(crate) fn format_uncached_formulas_message(path: &str, count: usize, examples: &[String]) -> String {
    let file_label = extract_source_label(Some(path), "workbook.xlsx");
    let sample_suffix = if examples.is_empty() { String::new() } else { format!(" (e.g. {})", examples.join(", ")) };
    format!(
        "Open and save `{file_label}` in Excel so cached formula values are written ({count} uncached formula cell(s){sample_suffix}); existing cached cells were retained."
    )
}
