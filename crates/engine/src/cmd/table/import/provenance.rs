//! Shared external-link provenance helpers: project-relative path resolution, basename-only
//! `InfoSheet` `Source File` / `Source Location` constants, payload digests, and row-title placement.

use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use curvebook_doc::{
    ConstantValue, InfoConstant, InfoSheet, LinkSource, MAX_TITLE_BYTES, ProjectDocument, XlsxLinkTarget, sha256_bytes, truncate_utf8_to_bytes,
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
///
/// When the project was opened from a moved folder (`prev_project_dir`), an existing `relative_path`
/// that resolves to an existing file beside `prev_project_dir` takes precedence over the stale
/// pre-move `source.path`, matching `resolve_authorized_external_path`.
pub(crate) fn refresh_external_link_relative_paths(doc: &mut ProjectDocument, prev_project_dir: Option<&Path>, project_dir: &Path) {
    for ds in &mut doc.data_sheets {
        for region in &mut ds.linked_regions {
            let stored = region.spec.source.external_path().map(str::to_owned);
            let prev_rel = region.spec.source.external_relative_path().map(str::to_owned);
            if let (Some(path), Some(rel_slot)) = (stored, region.spec.source.external_relative_path_mut()) {
                let effective_target = prev_project_dir
                    .and_then(|prev_dir| prev_rel.as_deref().and_then(|rel| join_relative_link_candidate(prev_dir, rel)))
                    .filter(|cand| cand.is_file())
                    .unwrap_or_else(|| PathBuf::from(&path));
                // `None` when the file is too far away: a leftover path would point at a different file.
                *rel_slot = compute_project_relative_link_path(project_dir, &effective_target);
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
/// Each link keeps its own pair (`Source File`, `Source File 2`, …). A pair that already describes
/// `source` (or `previous`, when relinking) is updated; anything else, such as a value the user
/// typed, is left alone and the next free pair is used.
///
/// Obeys `SheetOrigin`'s privacy rule: never writes host directory paths into the InfoSheet.
pub(crate) fn upsert_external_source_info_constants(
    info: &mut InfoSheet,
    source: &LinkSource,
    previous: Option<&LinkSource>,
    resolved_range: Option<&str>,
) {
    let Some((file, location_key)) = source_identity(source) else {
        return;
    };
    let location = match source {
        LinkSource::ExternalXlsx { target, .. } => format_xlsx_source_location(target, resolved_range),
        _ => location_key.clone(),
    };
    let previous = previous.and_then(source_identity);
    let text = |info: &InfoSheet, key: &str| {
        let constant = info.constants.iter().find(|c| c.name.trim().eq_ignore_ascii_case(key));
        constant.map(|c| c.value.display_text().trim().to_owned()).unwrap_or_default()
    };
    let slot_names = |n: usize| match n {
        1 => (String::from("Source File"), String::from("Source Location")),
        n => (format!("Source File {n}"), format!("Source Location {n}")),
    };
    let describes = |(want_file, want_location): &(String, String), n: usize| {
        let (file_key, location_key) = slot_names(n);
        let recorded = text(info, &location_key);
        let same_location = location_matches_identity(&recorded, want_location);
        text(info, &file_key) == *want_file && same_location
    };
    let is_free = |n: usize| {
        let (file_key, location_key) = slot_names(n);
        text(info, &file_key).is_empty() && text(info, &location_key).is_empty()
    };
    let last = info.constants.len().saturating_add(1);
    let identity = (file, location_key);
    let slot = (1..=last)
        .find(|&n| previous.as_ref().is_some_and(|prev| describes(prev, n)))
        .or_else(|| (1..=last).find(|&n| describes(&identity, n)))
        .or_else(|| (1..=last).find(|&n| is_free(n)))
        .unwrap_or(last);
    let (file_key, location_key) = slot_names(slot);
    upsert_text_constant(info, &file_key, &identity.0);
    upsert_text_constant(info, &location_key, &location);
}

/// Table and defined-name locations record the resolved range after the name.
fn has_range_suffix(location: &str) -> bool {
    location.starts_with("Table: ") || location.starts_with("Name: ")
}

fn normalize_location_sheet_quotes(s: &str) -> String {
    let clean = s.trim().replace('$', "");
    if let Some((sheet_part, range_part)) = clean.split_once('!') {
        let unquoted = sheet_part
            .strip_prefix('\'')
            .and_then(|inner| inner.strip_suffix('\''))
            .map_or_else(|| sheet_part.to_owned(), |inner| inner.replace("''", "'"));
        format!("{unquoted}!{range_part}")
    } else if let Some(inner) = clean.strip_prefix('\'').and_then(|rest| rest.strip_suffix('\'')) {
        inner.replace("''", "'")
    } else {
        clean
    }
}

fn location_matches_identity(recorded: &str, want_location: &str) -> bool {
    let rec_norm = normalize_location_sheet_quotes(recorded).to_lowercase();
    let want_norm = normalize_location_sheet_quotes(want_location).to_lowercase();
    rec_norm.strip_prefix(want_norm.as_str()).is_some_and(|rest| {
        rest.is_empty()
            || (has_range_suffix(want_location) && rest.starts_with(" ("))
            || (!has_range_suffix(want_location) && !want_norm.contains('!') && rest.starts_with('!'))
    })
}

fn defined_name_location_prefix(name: &str, scope_sheet: Option<&str>) -> String {
    match scope_sheet.map(str::trim).filter(|s| !s.is_empty()) {
        Some(scope) => format!("Name: {scope}!{name}"),
        None => format!("Name: {name}"),
    }
}

/// File name and stable location prefix that identify an external source on an info sheet.
fn source_identity(source: &LinkSource) -> Option<(String, String)> {
    let file = extract_source_label(Some(source.external_path()?), "external");
    let location = match source {
        LinkSource::ExternalXlsx { target: XlsxLinkTarget::DefinedName { name, scope_sheet }, .. } => {
            defined_name_location_prefix(name, scope_sheet.as_deref())
        }
        LinkSource::ExternalXlsx { target, .. } => target.display_label().replace('$', ""),
        _ => String::from("Delimited file"),
    };
    Some((file, location))
}

fn format_xlsx_source_location(target: &XlsxLinkTarget, resolved_range: Option<&str>) -> String {
    let clean_resolved = resolved_range.map(str::trim).filter(|s| !s.is_empty());
    match target {
        XlsxLinkTarget::Table { table_name, .. } => match clean_resolved {
            Some(r) => format!("Table: {table_name} ({r})"),
            None => format!("Table: {table_name}"),
        },
        XlsxLinkTarget::DefinedName { name, scope_sheet } => {
            let base = defined_name_location_prefix(name, scope_sheet.as_deref());
            match clean_resolved {
                Some(r) => format!("{base} ({r})"),
                None => base,
            }
        }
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

/// Format a clear, actionable fail-closed warning/error for uncached Excel formula cells.
#[must_use]
pub(crate) fn format_uncached_formulas_message(path: &str, count: usize, examples: &[String]) -> String {
    let file_label = extract_source_label(Some(path), "workbook.xlsx");
    let sample_suffix = if examples.is_empty() { String::new() } else { format!(" (e.g. {})", examples.join(", ")) };
    format!(
        "Open and save `{file_label}` in Excel so cached formula values are written ({count} uncached formula cell(s){sample_suffix}); existing cached cells were retained."
    )
}
