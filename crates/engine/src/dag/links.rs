//! Linked data-region refresh, conflict detection, and internal link source resolution.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    Cell, CellCoord, DataSheet, ErrorCode, ImportLinkSpec, InternalLinkKind, LinkSource, LinkedDataRegion, PlacementMode, ProjectDocument,
    ResultSheet, ResultStatus, SheetCellRange, SheetId, TableArchetype, VariableSource, XColumnMode, default_column_label,
};
use curvebook_format::{FormatError, MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, XlsxExtractedGrid};
use curvebook_transform::{ImportPipelineOptions, ImportSourcePayload, apply_import_link_pipeline};

use super::recalc::check_upstream_result_status;
use super::{ExternalLinkRefreshContext, LinkRefreshDelta, LinkRefreshWarning, LinkRefreshWarningKind, RecalcReport, check_recalc_cancelled};
use crate::cmd::table::import::provenance::{
    format_uncached_formulas_message, join_relative_link_candidate, short_sha256_hex, upsert_external_source_info_constants,
};
use crate::cmd::table::import::workbook_source::{extract_workbook_source, workbook_payload, workbook_warnings};
use crate::{EngineError, ExternalPathPolicy};

fn clear_cell_range(target: &mut DataSheet, range: SheetCellRange) {
    if target.frozen {
        return;
    }
    let row_count = target.archetype.row_count();
    let col_count = target.archetype.column_count();
    if row_count == 0 || col_count == 0 {
        return;
    }
    let min_row = range.start.row.min(range.end.row);
    if min_row >= row_count {
        return;
    }
    let max_row = range.start.row.max(range.end.row).min(row_count - 1);
    let ((min_col, start_sub), (raw_max_col, raw_end_sub)) = if range.start.col <= range.end.col {
        ((range.start.col, range.start.subcol), (range.end.col, range.end.subcol))
    } else {
        ((range.end.col, range.end.subcol), (range.start.col, range.start.subcol))
    };
    if min_col >= col_count {
        return;
    }
    let max_col = raw_max_col.min(col_count - 1);
    let end_sub_at_max = if raw_max_col > max_col { None } else { Some(raw_end_sub) };

    let mut edits = Vec::new();
    for r in min_row..=max_row {
        for c in min_col..=max_col {
            let s_start = if c == min_col { if min_col == raw_max_col { start_sub.min(raw_end_sub) } else { start_sub } } else { 0 };
            let s_end = if c == max_col { if min_col == raw_max_col { Some(start_sub.max(raw_end_sub)) } else { end_sub_at_max } } else { None };
            let mut s = s_start;
            while s_end.is_none_or(|end_s| s <= end_s) {
                let coord = CellCoord::new(r, c, s);
                if target.archetype.data_cell(coord).is_none() {
                    break;
                }
                edits.push((coord, Cell::empty()));
                let Some(next_s) = s.checked_add(1) else {
                    break;
                };
                s = next_s;
            }
        }
    }
    if !edits.is_empty() {
        let _ = target.set_cells_batch(edits);
    }
}

fn make_refresh_spec(spec: &ImportLinkSpec, existing_range_start: CellCoord) -> ImportLinkSpec {
    let mut refresh = spec.clone();
    refresh.placement.mode = PlacementMode::Overwrite;
    refresh.placement.anchor = existing_range_start;
    refresh
}

pub(crate) enum ResolvedInternalLinkSource<'a> {
    Data { sheet: &'a DataSheet, propagate_titles: bool },
    Result(&'a ResultSheet),
}

pub(crate) fn resolve_internal_link_source<'a>(
    doc: &'a ProjectDocument,
    sheet_id: &SheetId,
    kind: InternalLinkKind,
    tab_id: Option<&str>,
) -> Option<ResolvedInternalLinkSource<'a>> {
    match kind {
        InternalLinkKind::DataSheet => doc.data_sheet(sheet_id).map(|sheet| ResolvedInternalLinkSource::Data { sheet, propagate_titles: true }),
        InternalLinkKind::AnalyzableResultSheet => {
            if let Some(sheet) = doc.data_sheet(sheet_id) {
                return Some(ResolvedInternalLinkSource::Data { sheet, propagate_titles: true });
            }
            let src_rs = doc.result_sheet(sheet_id)?;
            if tab_id.is_none()
                && let Some(analyzable) = src_rs.analyzable_data.as_ref()
            {
                return Some(ResolvedInternalLinkSource::Data { sheet: analyzable, propagate_titles: false });
            }
            Some(ResolvedInternalLinkSource::Result(src_rs))
        }
        InternalLinkKind::TerminalResultSheet => {
            if let Some(sheet) = doc.data_sheet(sheet_id) {
                return Some(ResolvedInternalLinkSource::Data { sheet, propagate_titles: true });
            }
            doc.result_sheet(sheet_id).map(ResolvedInternalLinkSource::Result)
        }
    }
}

const UNAVAILABLE_PROVENANCE_PREFIX: &str = "[Unavailable] ";
const CONFLICT_PROVENANCE_PREFIX: &str = "[Conflict] ";
const STALE_PROVENANCE_PREFIX: &str = "[Stale] ";

fn strip_link_status_prefix(summary: &str) -> &str {
    summary.trim_prefix(UNAVAILABLE_PROVENANCE_PREFIX).trim_prefix(CONFLICT_PROVENANCE_PREFIX).trim_prefix(STALE_PROVENANCE_PREFIX)
}

fn with_link_status_prefix(summary: &str, prefix: &str) -> String {
    let base = strip_link_status_prefix(summary);
    format!("{prefix}{base}")
}

pub(super) fn data_sheet_has_stale_cached_links(ds: &DataSheet) -> bool {
    ds.linked_regions.iter().any(|r| {
        let p = r.provenance_summary.as_str();
        p.starts_with(CONFLICT_PROVENANCE_PREFIX)
            || p.starts_with(STALE_PROVENANCE_PREFIX)
            || (p.starts_with(UNAVAILABLE_PROVENANCE_PREFIX) && r.spec.source.is_external())
    })
}

fn normalized_range_bounds(range: SheetCellRange) -> (usize, usize, (usize, usize), (usize, usize)) {
    let min_row = range.start.row.min(range.end.row);
    let max_row = range.start.row.max(range.end.row);
    let a = (range.start.col, range.start.subcol);
    let b = (range.end.col, range.end.subcol);
    (min_row, max_row, a.min(b), a.max(b))
}

fn subcolumn_count_for_col(arch: &TableArchetype, col: usize) -> usize {
    match arch {
        TableArchetype::Xy(t) => t.y_subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Column(t) => t.subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Grouped(t) => t.subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Nested(t) => t.groups.get(col).map_or(1, |g| g.biological_unit_count().max(1)),
        _ => 1,
    }
}

pub(crate) fn clear_linked_region_cells_for_relink(target: &mut DataSheet, region: &LinkedDataRegion) {
    clear_linked_region_cells(target, region);
}

pub(crate) fn find_link_expansion_conflict_for_relink(
    before: &DataSheet,
    reg_idx: usize,
    old_region: &LinkedDataRegion,
    new_range: SheetCellRange,
    new_owned_cells: Option<&[CellCoord]>,
    staged: &DataSheet,
) -> Option<String> {
    find_link_expansion_conflict(before, reg_idx, old_region, new_range, new_owned_cells, staged)
}

/// Sheet rows covered by `region` (empty when the link currently owns no cells).
fn owned_row_span(region: &LinkedDataRegion) -> std::ops::Range<usize> {
    let (a, b) = (region.target_range.start.row, region.target_range.end.row);
    if region.owned_cells.as_ref().is_some_and(Vec::is_empty) { 0..0 } else { a.min(b)..a.max(b).saturating_add(1) }
}

/// Clear the row titles and X, time or slice values that `region` supplies, so a shrunken source leaves none behind.
fn clear_linked_row_labels(target: &mut DataSheet, region: &LinkedDataRegion) {
    let rows = owned_row_span(region);
    let titled = matches!(region.spec.source, LinkSource::ExternalXlsx { has_row_titles: true, .. }) && !region.spec.placement.transpose;
    if titled {
        target.archetype.row_titles_mut().iter_mut().take(rows.end).skip(rows.start).for_each(String::clear);
    }
    if !region.spec.placement.import_layout {
        return;
    }
    match &mut target.archetype {
        TableArchetype::Xy(t) if !matches!(t.x_mode, XColumnMode::GeneratedSequence { .. }) => {
            t.x_cells.iter_mut().take(rows.end).skip(rows.start).flatten().for_each(|cell| *cell = Cell::empty());
        }
        TableArchetype::Survival(t) => t.times.iter_mut().take(rows.end).skip(rows.start).for_each(|cell| *cell = Cell::empty()),
        TableArchetype::PartsOfWhole(t) => t.slice_labels.iter_mut().take(rows.end).skip(rows.start).for_each(String::clear),
        _ => {}
    }
}

fn clear_linked_region_cells(target: &mut DataSheet, region: &LinkedDataRegion) {
    if target.frozen {
        return;
    }
    clear_linked_row_labels(target, region);
    if let Some(coords) = &region.owned_cells {
        let edits: Vec<(CellCoord, Cell)> =
            coords.iter().copied().filter(|&coord| target.archetype.data_cell(coord).is_some()).map(|coord| (coord, Cell::empty())).collect();
        if !edits.is_empty() {
            let _ = target.set_cells_batch(edits);
        }
    } else {
        clear_cell_range(target, region.target_range);
    }
}

fn owns_coord_indexed(region: &LinkedDataRegion, owned_set: Option<&HashSet<CellCoord>>, coord: CellCoord) -> bool {
    region.owns_coord_with_set(coord, owned_set)
}

fn check_expansion_coord(
    before: &DataSheet,
    old_region: &LinkedDataRegion,
    old_owned: Option<&HashSet<CellCoord>>,
    other_regions: &[(&LinkedDataRegion, Option<HashSet<CellCoord>>)],
    coord: CellCoord,
) -> Option<String> {
    if owns_coord_indexed(old_region, old_owned, coord) {
        return None;
    }
    for (other, other_owned) in other_regions {
        if owns_coord_indexed(other, other_owned.as_ref(), coord) {
            return Some(format!(
                "linked region `{}` expansion on `{}` blocked: overlaps linked region `{}` at row {}, col {}",
                old_region.id,
                before.id,
                other.id,
                coord.row + 1,
                coord.col + 1
            ));
        }
    }
    if let TableArchetype::MultipleVariables(before_mv) = &before.archetype
        && before_mv.variables.get(coord.col).is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. }))
    {
        return Some(format!(
            "linked region `{}` expansion on `{}` blocked: column {} is a calculated variable",
            old_region.id,
            before.id,
            coord.col + 1
        ));
    }
    if let Some(existing) = before.archetype.data_cell(coord)
        && (!existing.is_empty() || existing.excluded)
    {
        return Some(format!(
            "linked region `{}` expansion on `{}` blocked: cell at row {}, col {} is already populated",
            old_region.id,
            before.id,
            coord.row + 1,
            coord.col + 1
        ));
    }
    None
}

fn row_key_cells(sheet: &DataSheet, row: usize) -> Vec<Cell> {
    match &sheet.archetype {
        TableArchetype::Xy(t) => t.x_cells.get(row).cloned().unwrap_or_default(),
        TableArchetype::Survival(t) => t.times.get(row).cloned().into_iter().collect(),
        TableArchetype::PartsOfWhole(t) => t.slice_labels.get(row).filter(|s| !s.is_empty()).map(Cell::text).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// First row outside `old_region` whose user-entered X, time or slice value a refresh would replace.
fn first_replaced_row_key(before: &DataSheet, old_region: &LinkedDataRegion, new_range: SheetCellRange, staged: &DataSheet) -> Option<usize> {
    if !old_region.spec.placement.import_layout {
        return None;
    }
    let old_rows = owned_row_span(old_region);
    (new_range.start.row..=new_range.end.row).filter(|row| !old_rows.contains(row)).find(|&row| {
        let current = row_key_cells(before, row);
        current.iter().any(|cell| !cell.is_empty()) && current != row_key_cells(staged, row)
    })
}

fn find_link_expansion_conflict(
    before: &DataSheet,
    reg_idx: usize,
    old_region: &LinkedDataRegion,
    new_range: SheetCellRange,
    new_owned_cells: Option<&[CellCoord]>,
    staged: &DataSheet,
) -> Option<String> {
    if let Some(row) = first_replaced_row_key(before, old_region, new_range, staged) {
        return Some(format!(
            "linked region `{}` expansion on `{}` blocked: row {} already holds an X, time or slice value",
            old_region.id,
            before.id,
            row + 1
        ));
    }
    let old_owned: Option<HashSet<CellCoord>> = old_region.owned_cells_set();
    let other_regions: Vec<(&LinkedDataRegion, Option<HashSet<CellCoord>>)> =
        before.linked_regions.iter().enumerate().filter(|(idx, _)| *idx != reg_idx).map(|(_, region)| (region, region.owned_cells_set())).collect();
    if let Some(coords) = new_owned_cells {
        for &coord in coords {
            if let Some(msg) = check_expansion_coord(before, old_region, old_owned.as_ref(), &other_regions, coord) {
                return Some(msg);
            }
        }
        return None;
    }
    let (min_row, max_row, (min_col, min_sub), (max_col, max_sub)) = normalized_range_bounds(new_range);
    for r in min_row..=max_row {
        for c in min_col..=max_col {
            let col_subs = subcolumn_count_for_col(&staged.archetype, c);
            let s_start = if c == min_col { min_sub } else { 0 };
            let s_end = if c == max_col { max_sub.min(col_subs.saturating_sub(1)) } else { col_subs.saturating_sub(1) };
            for s in s_start..=s_end {
                if let Some(msg) = check_expansion_coord(before, old_region, old_owned.as_ref(), &other_regions, CellCoord::new(r, c, s)) {
                    return Some(msg);
                }
            }
        }
    }
    None
}

fn resolve_mv_title_or_alias(titles: &[String], name: &str) -> Option<usize> {
    let needle = name.trim();
    if let Some(pos) = titles.iter().position(|t| t.trim() == needle) {
        return Some(pos);
    }
    if let Some(pos) = titles.iter().position(|t| t.trim().eq_ignore_ascii_case(needle)) {
        return Some(pos);
    }
    (0..titles.len()).find(|&i| default_column_label(i).eq_ignore_ascii_case(needle))
}

pub(crate) fn find_linked_mv_header_conflict(doc: &ProjectDocument, before: &DataSheet, after: &DataSheet) -> Option<String> {
    let (TableArchetype::MultipleVariables(before_mv), TableArchetype::MultipleVariables(after_mv)) = (&before.archetype, &after.archetype) else {
        return None;
    };
    let old_titles: Vec<String> = before_mv.variables.iter().map(|v| v.title.clone()).collect();
    let proposed_titles: Vec<String> = after_mv.variables.iter().map(|v| v.title.clone()).collect();
    if old_titles == proposed_titles {
        return None;
    }
    let downstream_formulas = crate::cmd::table::collect_downstream_mv_formulas(doc, &before.id);
    let downstream_role_names = crate::cmd::table::collect_downstream_mv_role_names(doc, &before.id);
    if let Err(err) = crate::cmd::table::validate_mv_title_edits_no_formula_collision(
        before_mv,
        &downstream_formulas,
        &downstream_role_names,
        &old_titles,
        &proposed_titles,
    ) {
        return Some(err.to_string());
    }
    let mut formulas: Vec<&str> = before_mv
        .variables
        .iter()
        .filter_map(|v| match &v.source {
            VariableSource::Calculated { formula } => Some(formula.as_str()),
            VariableSource::Entered => None,
        })
        .collect();
    formulas.extend(downstream_formulas.iter().map(String::as_str));
    for formula in formulas {
        if let Ok(expr) = curvebook_transform::formula::parse_formula(formula) {
            for dep in curvebook_transform::formula::extract_dependencies(&expr) {
                if let curvebook_transform::formula::DependencyTarget::ColumnName(raw_name) = dep
                    && let Some(orig_col) = resolve_mv_title_or_alias(&old_titles, &raw_name)
                {
                    let rebounds_to = resolve_mv_title_or_alias(&proposed_titles, &raw_name);
                    if rebounds_to != Some(orig_col) {
                        return Some(match rebounds_to {
                            Some(other_col) => format!(
                                "variable reference `{}` in a calculated formula would silently rebind from column {orig_col} to column {other_col}",
                                raw_name.trim()
                            ),
                            None => format!(
                                "variable reference `{}` in a calculated formula would no longer resolve to column {orig_col}",
                                raw_name.trim()
                            ),
                        });
                    }
                }
            }
        }
    }
    for role_name in &downstream_role_names {
        if let Some(orig_col) = crate::cmd::table::resolve_mv_role_title_index(&old_titles, role_name) {
            let rebounds_to = crate::cmd::table::resolve_mv_role_title_index(&proposed_titles, role_name);
            if rebounds_to != Some(orig_col) {
                return Some(match rebounds_to {
                    Some(other_col) => format!(
                        "variable reference `{}` in an Extract & Rearrange role binding would silently rebind from column {orig_col} to column {other_col}",
                        role_name.trim()
                    ),
                    None => format!(
                        "variable reference `{}` in an Extract & Rearrange role binding would no longer resolve to column {orig_col}",
                        role_name.trim()
                    ),
                });
            }
        }
    }
    None
}

enum ResolvedRefreshSource<'a> {
    InternalData { sheet: &'a DataSheet, propagate_titles: bool },
    InternalResult(&'a ResultSheet),
    Delimited { text: String, delimiter: char, decimal_separator: char, source_digest: String, resolved_path: PathBuf },
    Workbook { grid: Box<XlsxExtractedGrid>, source_digest: String, resolved_path: PathBuf },
}

enum RefreshSourceResolution<'a> {
    MissingOrStatic,
    UnavailableResult { detail: String },
    UnavailableExternal { path: String },
    UnauthorizedExternal { path: String },
    UncachedFormulas { path: String, count: usize, examples: Vec<String> },
    TargetNotFound { path: String, detail: String },
    Unreadable { path: String, detail: String },
    UpstreamStale { upstream_id: SheetId },
    Ready(ResolvedRefreshSource<'a>),
}

enum ExternalPathCheck {
    Unauthorized { display_path: String },
    Authorized { read_path: PathBuf, display_path: String },
}

fn resolve_authorized_external_path(
    ext: ExternalLinkRefreshContext<'_>,
    path: &str,
    relative_path: Option<&str>,
) -> Result<ExternalPathCheck, EngineError> {
    // Prefer a project-relative candidate when the enclosing folder moved and the relative file exists.
    let relative_candidate: Option<PathBuf> =
        ext.project_dir.and_then(|dir| relative_path.and_then(|rel| join_relative_link_candidate(dir, rel))).filter(|cand| cand.is_file());

    let candidate_str_owned: String;
    let effective_path = if let Some(rel_cand) = relative_candidate {
        candidate_str_owned = rel_cand.to_string_lossy().into_owned();
        candidate_str_owned.as_str()
    } else {
        if matches!(ext.policy, ExternalPathPolicy::Unconstrained) && !std::path::Path::new(path).is_absolute() {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!(
                    "external link `{path}` is a relative path with an unknown base directory; resolve or relink it to an explicit path before refreshing"
                ),
            )
            .with_remediation("Re-link the external file with an explicit path or open inside a `--workdir` session before refreshing."));
        }
        path
    };

    let resolved = ext.policy.resolve_target_path(effective_path, "linked file")?;
    let (authorized, display_path, read_path) = match std::fs::canonicalize(&resolved) {
        Ok(canon) => {
            let canon_str = canon.to_string_lossy();
            if let Some(guard) = ext.policy.guard_for_read(&canon_str)? {
                let _ = guard.resolve(&canon_str)?;
            }
            let is_auth = ext.authorized_paths.contains(&canon);
            let display = canon.to_string_lossy().into_owned();
            (is_auth, display, canon)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // Grants hold canonical paths, so match a deleted file by the canonical path it
            // had (canonical parent + leaf); otherwise a symlinked ancestor such as macOS
            // `/var` misreports a missing source as unauthorized.
            let canon_missing = curvebook_platform::fs::canonical_path_of_missing_leaf(&resolved);
            let is_auth =
                ext.authorized_paths.contains(&resolved) || canon_missing.as_ref().is_some_and(|canon| ext.authorized_paths.contains(canon));
            let display = resolved.to_string_lossy().into_owned();
            (is_auth, display, canon_missing.unwrap_or(resolved))
        }
        Err(_) => {
            let display = resolved.to_string_lossy().into_owned();
            (false, display, resolved)
        }
    };
    if !authorized {
        return Ok(ExternalPathCheck::Unauthorized { display_path });
    }
    Ok(ExternalPathCheck::Authorized { read_path, display_path })
}

fn resolve_refresh_source<'a>(
    working: &'a ProjectDocument,
    source: &LinkSource,
    stale_upstream: &HashSet<SheetId>,
    external_links: Option<ExternalLinkRefreshContext<'_>>,
) -> Result<RefreshSourceResolution<'a>, EngineError> {
    match source {
        LinkSource::Clipboard => Ok(RefreshSourceResolution::MissingOrStatic),
        LinkSource::InternalSheet { sheet_id, kind, tab_id, .. } => {
            if stale_upstream.contains(sheet_id) {
                return Ok(RefreshSourceResolution::UpstreamStale { upstream_id: sheet_id.clone() });
            }
            if working.data_sheet(sheet_id).is_none()
                && let Some(src_rs) = working.result_sheet(sheet_id)
                && let Err((code, detail)) = check_upstream_result_status(src_rs, sheet_id)
            {
                if src_rs.is_imported() || matches!(src_rs.status, ResultStatus::Imported | ResultStatus::ImportedStale) {
                    return Err(EngineError::with_code(code, detail));
                }
                return Ok(RefreshSourceResolution::UnavailableResult { detail });
            }
            Ok(match resolve_internal_link_source(working, sheet_id, *kind, tab_id.as_deref()) {
                Some(ResolvedInternalLinkSource::Data { sheet, propagate_titles }) => {
                    RefreshSourceResolution::Ready(ResolvedRefreshSource::InternalData { sheet, propagate_titles })
                }
                Some(ResolvedInternalLinkSource::Result(src_rs)) => RefreshSourceResolution::Ready(ResolvedRefreshSource::InternalResult(src_rs)),
                None => RefreshSourceResolution::MissingOrStatic,
            })
        }
        LinkSource::ExternalDelimitedFile { path, relative_path, delimiter, decimal_separator } => {
            let Some(ext) = external_links else {
                return Ok(RefreshSourceResolution::MissingOrStatic);
            };
            let (read_path, display_path) = match resolve_authorized_external_path(ext, path, relative_path.as_deref())? {
                ExternalPathCheck::Unauthorized { display_path } => {
                    return Ok(RefreshSourceResolution::UnauthorizedExternal { path: display_path });
                }
                ExternalPathCheck::Authorized { read_path, display_path } => (read_path, display_path),
            };
            let read_str = read_path.to_string_lossy();
            match ext.policy.read_binary_file_if_exists(&read_str, "linked file", MAX_CSV_FILE_BYTES) {
                Ok(Some(bytes)) => {
                    let source_digest = short_sha256_hex(&bytes);
                    let text = match curvebook_format::decode_delimited_text_bytes(&bytes, "linked file") {
                        Ok(text) => text,
                        Err(err) => return Ok(RefreshSourceResolution::Unreadable { path: display_path, detail: err.to_string() }),
                    };
                    Ok(RefreshSourceResolution::Ready(ResolvedRefreshSource::Delimited {
                        text,
                        delimiter: *delimiter,
                        decimal_separator: *decimal_separator,
                        source_digest,
                        resolved_path: read_path,
                    }))
                }
                Ok(None) => Ok(RefreshSourceResolution::UnavailableExternal { path: display_path }),
                Err(err) if err.code == ErrorCode::IoError => {
                    Ok(RefreshSourceResolution::Unreadable { path: display_path, detail: err.into_message() })
                }
                Err(err) => Err(err),
            }
        }
        LinkSource::ExternalXlsx { path, relative_path, .. } => {
            let Some(ext) = external_links else {
                return Ok(RefreshSourceResolution::MissingOrStatic);
            };
            let (read_path, display_path) = match resolve_authorized_external_path(ext, path, relative_path.as_deref())? {
                ExternalPathCheck::Unauthorized { display_path } => {
                    return Ok(RefreshSourceResolution::UnauthorizedExternal { path: display_path });
                }
                ExternalPathCheck::Authorized { read_path, display_path } => (read_path, display_path),
            };
            let read_str = read_path.to_string_lossy();
            let bytes = match ext.policy.read_binary_file_if_exists(&read_str, "linked workbook", MAX_ARCHIVE_FILE_BYTES) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => return Ok(RefreshSourceResolution::UnavailableExternal { path: display_path }),
                Err(err) if err.code == ErrorCode::IoError => {
                    return Ok(RefreshSourceResolution::Unreadable { path: display_path, detail: err.into_message() });
                }
                Err(err) => return Err(err),
            };
            let source_digest = short_sha256_hex(&bytes);
            let grid = match extract_workbook_source(&bytes, source) {
                Ok(g) => g,
                Err(FormatError::InvalidPipeline { reason }) => {
                    return Ok(RefreshSourceResolution::TargetNotFound { path: display_path, detail: reason });
                }
                Err(err) => return Ok(RefreshSourceResolution::Unreadable { path: display_path, detail: err.to_string() }),
            };
            if grid.uncached_formula_cells > 0 {
                return Ok(RefreshSourceResolution::UncachedFormulas {
                    path: display_path,
                    count: grid.uncached_formula_cells,
                    examples: grid.uncached_formula_examples,
                });
            }
            Ok(RefreshSourceResolution::Ready(ResolvedRefreshSource::Workbook { grid: Box::new(grid), source_digest, resolved_path: read_path }))
        }
    }
}

fn preserve_unwritten_legacy_cells_inner(
    target: &DataSheet,
    region: &LinkedDataRegion,
    pipe_report: &curvebook_transform::ImportPipelineReport,
    staged: &mut DataSheet,
) -> Option<String> {
    let written_set: Option<HashSet<CellCoord>> = pipe_report.owned_cells.as_ref().map(|coords| coords.iter().copied().collect());
    let (new_min_r, new_max_r, new_min_cs, new_max_cs) = normalized_range_bounds(pipe_report.target_range);
    let (min_row, max_row, (min_col, min_sub), (max_col, max_sub)) = normalized_range_bounds(region.target_range);
    let mut preserved = Vec::new();
    for r in min_row..=max_row {
        for c in min_col..=max_col {
            let col_subs = subcolumn_count_for_col(&target.archetype, c);
            let s_start = if c == min_col { min_sub } else { 0 };
            let s_end = if c == max_col { max_sub.min(col_subs.saturating_sub(1)) } else { col_subs.saturating_sub(1) };
            for s in s_start..=s_end {
                let coord = CellCoord::new(r, c, s);
                let is_written = if let Some(ref set) = written_set {
                    set.contains(&coord)
                } else if pipe_report.rows_placed > 0 && pipe_report.cols_placed > 0 {
                    let cs = (coord.col, coord.subcol);
                    coord.row >= new_min_r && coord.row <= new_max_r && cs >= new_min_cs && cs <= new_max_cs
                } else {
                    false
                };
                if !is_written
                    && let Some(orig_cell) = target.archetype.data_cell(coord)
                    && (!orig_cell.is_empty() || orig_cell.excluded)
                    && let Some(slot) = staged.archetype.data_cell_mut(coord)
                {
                    *slot = orig_cell.clone();
                    preserved.push(coord);
                }
            }
        }
    }
    preserved.first().map(|first| {
        format!(
            "migrated linked region `{}` on `{}` had no recorded footprint; preserved {} cell(s) outside the refreshed link (first at row {}, col {})",
            region.id,
            target.id,
            preserved.len(),
            first.row + 1,
            first.col + 1
        )
    })
}

pub(crate) fn preserve_unwritten_legacy_cells_for_relink(
    target: &DataSheet,
    region: &LinkedDataRegion,
    pipe_report: &curvebook_transform::ImportPipelineReport,
    staged: &mut DataSheet,
) -> Option<String> {
    preserve_unwritten_legacy_cells_inner(target, region, pipe_report, staged)
}

fn preserve_unwritten_legacy_cells(
    target: &DataSheet,
    region: &LinkedDataRegion,
    pipe_report: &curvebook_transform::ImportPipelineReport,
    staged: &mut DataSheet,
    report: &mut RecalcReport,
) {
    if let Some(message) = preserve_unwritten_legacy_cells_inner(target, region, pipe_report, staged) {
        report.link_warnings.push(LinkRefreshWarning {
            target_sheet_id: target.id.clone(),
            region_id: region.id.clone(),
            kind: LinkRefreshWarningKind::LegacyFootprintPreserved,
            message,
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefreshRegionOutcome {
    Refreshed,
    StaticUnchanged,
    UnavailableCleared,
    BlockedRetained,
}

struct RegionRefreshCtx<'a> {
    stale_upstream: &'a HashSet<SheetId>,
    report: &'a mut RecalcReport,
    external_links: Option<ExternalLinkRefreshContext<'a>>,
    info_snapshot: &'a mut Option<curvebook_doc::InfoSheet>,
    info_updates: &'a mut Vec<(LinkSource, Option<String>)>,
}

fn range_dims(region: &LinkedDataRegion) -> (usize, usize) {
    if region.is_empty_footprint() {
        return (0, 0);
    }
    let (min_r, max_r, (min_c, _), (max_c, _)) = normalized_range_bounds(region.target_range);
    (max_r.saturating_sub(min_r).saturating_add(1), max_c.saturating_sub(min_c).saturating_add(1))
}

fn refresh_single_region(
    working: &ProjectDocument,
    target: &mut DataSheet,
    reg_idx: usize,
    is_legacy_unverified: bool,
    ctx: &mut RegionRefreshCtx<'_>,
) -> Result<RefreshRegionOutcome, EngineError> {
    let Some(region) = target.linked_regions.get(reg_idx).cloned() else {
        return Ok(RefreshRegionOutcome::StaticUnchanged);
    };
    let resolved = match resolve_refresh_source(working, &region.spec.source, ctx.stale_upstream, ctx.external_links)? {
        RefreshSourceResolution::MissingOrStatic => return Ok(RefreshRegionOutcome::StaticUnchanged),
        RefreshSourceResolution::UnavailableResult { detail } => {
            clear_linked_region_cells(target, &region);
            target.prune_stale_exclusion_notes();
            target.prune_stale_cell_metadata();
            if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
                slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, UNAVAILABLE_PROVENANCE_PREFIX);
            }
            ctx.report.link_warnings.push(LinkRefreshWarning {
                target_sheet_id: target.id.clone(),
                region_id: region.id.clone(),
                kind: LinkRefreshWarningKind::UpstreamResultUnavailable,
                message: format!("linked region `{}` on sheet `{}` is unavailable: {detail}", region.id, target.id),
            });
            return Ok(RefreshRegionOutcome::UnavailableCleared);
        }
        RefreshSourceResolution::UnavailableExternal { path } => {
            if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
                slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, UNAVAILABLE_PROVENANCE_PREFIX);
            }
            ctx.report.link_warnings.push(LinkRefreshWarning {
                target_sheet_id: target.id.clone(),
                region_id: region.id.clone(),
                kind: LinkRefreshWarningKind::ExternalSourceUnavailable,
                message: format!(
                    "failed reading linked file `{path}` for linked region `{}` on `{}` (missing source; cached cells retained)",
                    region.id, target.id
                ),
            });
            return Ok(RefreshRegionOutcome::BlockedRetained);
        }
        RefreshSourceResolution::UnauthorizedExternal { path } => {
            ctx.report.link_warnings.push(LinkRefreshWarning {
                target_sheet_id: target.id.clone(),
                region_id: region.id.clone(),
                kind: LinkRefreshWarningKind::ExternalSourceUnauthorized,
                message: format!(
                    "external link `{path}` for linked region `{}` on `{}` is not authorized in this session; cached cells were retained. Approve this exact path explicitly to refresh it.",
                    region.id, target.id
                ),
            });
            return Ok(RefreshRegionOutcome::StaticUnchanged);
        }
        RefreshSourceResolution::UncachedFormulas { path, count, examples } => {
            if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
                slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, STALE_PROVENANCE_PREFIX);
            }
            ctx.report.link_warnings.push(LinkRefreshWarning {
                target_sheet_id: target.id.clone(),
                region_id: region.id.clone(),
                kind: LinkRefreshWarningKind::UncachedExcelFormulas,
                message: format_uncached_formulas_message(&path, count, &examples),
            });
            return Ok(RefreshRegionOutcome::BlockedRetained);
        }
        RefreshSourceResolution::TargetNotFound { path, detail } => {
            if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
                slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, UNAVAILABLE_PROVENANCE_PREFIX);
            }
            ctx.report.link_warnings.push(LinkRefreshWarning {
                target_sheet_id: target.id.clone(),
                region_id: region.id.clone(),
                kind: LinkRefreshWarningKind::TargetNotFound,
                message: format!(
                    "linked region `{}` on `{}` could not locate target in `{path}` ({detail}); cached cells were retained.",
                    region.id, target.id
                ),
            });
            return Ok(RefreshRegionOutcome::BlockedRetained);
        }
        RefreshSourceResolution::Unreadable { path, detail } => {
            if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
                slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, UNAVAILABLE_PROVENANCE_PREFIX);
            }
            ctx.report.link_warnings.push(LinkRefreshWarning {
                target_sheet_id: target.id.clone(),
                region_id: region.id.clone(),
                kind: LinkRefreshWarningKind::ExternalSourceUnreadable,
                message: format!(
                    "linked file `{path}` for linked region `{}` on `{}` could not be read ({detail}); cached cells were retained.",
                    region.id, target.id
                ),
            });
            return Ok(RefreshRegionOutcome::BlockedRetained);
        }
        RefreshSourceResolution::UpstreamStale { upstream_id } => {
            if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
                slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, STALE_PROVENANCE_PREFIX);
            }
            ctx.report.link_warnings.push(LinkRefreshWarning {
                target_sheet_id: target.id.clone(),
                region_id: region.id.clone(),
                kind: LinkRefreshWarningKind::UpstreamLinkStale,
                message: format!(
                    "linked region `{}` on `{}` retained earlier cached values because upstream sheet `{}` refresh was blocked or unavailable",
                    region.id, target.id, upstream_id
                ),
            });
            return Ok(RefreshRegionOutcome::BlockedRetained);
        }
        RefreshSourceResolution::Ready(resolved) => resolved,
    };

    let has_status_prefix = region.provenance_summary != strip_link_status_prefix(&region.provenance_summary);
    if !has_status_prefix && !is_legacy_unverified && region.spec.filter.exclude_row_predicate.is_none() {
        match &resolved {
            ResolvedRefreshSource::Delimited { source_digest, .. } if region.source_digest.as_deref() == Some(source_digest.as_str()) => {
                return Ok(RefreshRegionOutcome::StaticUnchanged);
            }
            ResolvedRefreshSource::Workbook { grid, source_digest, .. } if region.source_digest.as_deref() == Some(source_digest.as_str()) => {
                ctx.report.link_warnings.extend(workbook_warnings(grid).map(|message| LinkRefreshWarning {
                    target_sheet_id: target.id.clone(),
                    region_id: region.id.clone(),
                    kind: LinkRefreshWarningKind::SourceContent,
                    message,
                }));
                return Ok(RefreshRegionOutcome::StaticUnchanged);
            }
            _ => {}
        }
    }

    let clean_provenance = strip_link_status_prefix(&region.provenance_summary).to_owned();
    let refresh_spec = make_refresh_spec(&region.spec, region.target_range.start);
    if let ResolvedRefreshSource::InternalResult(src_rs) = &resolved
        && let LinkSource::InternalSheet { tab_id: Some(tid), .. } = &refresh_spec.source
        && !src_rs.tabs.iter().any(|t| t.id == *tid)
    {
        let available: Vec<&str> = src_rs.tabs.iter().map(|t| t.id.as_str()).collect();
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("linked region `{}` on table `{}` requires missing result tab `{tid}` from `{}`", region.id, target.id, src_rs.id),
        )
        .with_remediation("Keep the option producing this result tab enabled, or remove/unlink the dependent linked region or table first.")
        .with_details(serde_json::json!({
            "missing_tab_id": tid,
            "source_sheet_id": src_rs.id.as_str(),
            "dependent_sheet_id": target.id.as_str(),
            "region_id": region.id,
            "available_tabs": available,
        })));
    }
    let opts = ImportPipelineOptions {
        baseline: region.spec.filter.baseline,
        exclude_coords: Vec::new(),
        exclude_row_predicate: region.spec.filter.exclude_row_predicate.clone(),
        link_id: Some(region.id.clone()),
        provenance_summary: Some(clean_provenance),
        ..ImportPipelineOptions::default()
    };

    // Preview the new footprint on a staged copy so conflicts or errors never corrupt `target`.
    let mut staged = target.clone();
    clear_linked_region_cells(&mut staged, &region);

    let saved_regions = std::mem::take(&mut staged.linked_regions);
    let (rows_before, cols_before) = range_dims(&region);
    let mut refreshed_digest: Option<String> = None;
    let mut refreshed_range_label: Option<String> = None;
    let mut refreshed_path: Option<PathBuf> = None;
    let mut source_warnings: Vec<String> = Vec::new();
    let pipe_res = match &resolved {
        ResolvedRefreshSource::InternalData { sheet, propagate_titles } => {
            let payload =
                if *propagate_titles { ImportSourcePayload::InternalData(sheet) } else { ImportSourcePayload::InternalDataWithoutTitles(sheet) };
            apply_import_link_pipeline(&mut staged, &refresh_spec, payload, &opts, ctx.info_snapshot.as_mut())
        }
        ResolvedRefreshSource::InternalResult(src_rs) => {
            apply_import_link_pipeline(&mut staged, &refresh_spec, ImportSourcePayload::InternalResult(src_rs), &opts, ctx.info_snapshot.as_mut())
        }
        ResolvedRefreshSource::Delimited { text, delimiter, decimal_separator, source_digest, resolved_path } => {
            refreshed_digest = Some(source_digest.clone());
            refreshed_path = Some(resolved_path.clone());
            let payload = ImportSourcePayload::DelimitedText { text, delimiter: *delimiter, decimal_separator: *decimal_separator };
            apply_import_link_pipeline(&mut staged, &refresh_spec, payload, &opts, ctx.info_snapshot.as_mut())
        }
        ResolvedRefreshSource::Workbook { grid, source_digest, resolved_path } => {
            refreshed_digest = Some(source_digest.clone());
            refreshed_range_label = Some(grid.resolved_range.clone());
            refreshed_path = Some(resolved_path.clone());
            source_warnings.extend(workbook_warnings(grid));
            apply_import_link_pipeline(&mut staged, &refresh_spec, workbook_payload(grid), &opts, ctx.info_snapshot.as_mut())
        }
    };
    staged.linked_regions = saved_regions;

    let pipe_report = pipe_res.map_err(|err| {
        let mut engine_err = EngineError::from(err);
        engine_err.message = format!("linked region `{}` refresh on sheet `{}` failed: {}", region.id, target.id, engine_err.message);
        engine_err
    })?;
    source_warnings.extend(pipe_report.warnings.iter().cloned());
    if pipe_report.rows_placed > 0
        && pipe_report.cols_placed > 0
        && let Some(conflict_msg) =
            find_link_expansion_conflict(target, reg_idx, &region, pipe_report.target_range, pipe_report.owned_cells.as_deref(), &staged)
    {
        if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
            slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, CONFLICT_PROVENANCE_PREFIX);
        }
        ctx.report.link_warnings.push(LinkRefreshWarning {
            target_sheet_id: target.id.clone(),
            region_id: region.id.clone(),
            kind: LinkRefreshWarningKind::ExpansionConflict,
            message: conflict_msg,
        });
        return Ok(RefreshRegionOutcome::BlockedRetained);
    }

    if let ResolvedRefreshSource::InternalResult(src_rs) = resolved
        && region.id.starts_with("result-tab-")
        && let LinkSource::InternalSheet { tab_id, .. } = &refresh_spec.source
        && let Some(tab) = tab_id.as_ref().and_then(|tid| src_rs.tabs.iter().find(|t| &t.id == tid)).or_else(|| src_rs.tabs.first())
    {
        crate::cmd::helpers::apply_result_tab_metadata_to_region(
            &mut staged,
            tab,
            Some(region.target_range),
            pipe_report.target_range,
            pipe_report.rows_placed,
            pipe_report.cols_placed,
        );
    }

    if let Some(conflict_detail) = find_linked_mv_header_conflict(working, target, &staged) {
        if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
            slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, CONFLICT_PROVENANCE_PREFIX);
        }
        ctx.report.link_warnings.push(LinkRefreshWarning {
            target_sheet_id: target.id.clone(),
            region_id: region.id.clone(),
            kind: LinkRefreshWarningKind::ExpansionConflict,
            message: format!("linked region `{}` header update on `{}` blocked: {conflict_detail}", region.id, target.id),
        });
        return Ok(RefreshRegionOutcome::BlockedRetained);
    }

    if is_legacy_unverified && region.owned_cells.is_none() {
        preserve_unwritten_legacy_cells(target, &region, &pipe_report, &mut staged, ctx.report);
    }
    staged.prune_stale_exclusion_notes();
    staged.prune_stale_cell_metadata();
    let mut updated_source_for_info: Option<LinkSource> = None;
    if let Some(slot) = staged.linked_regions.get_mut(reg_idx) {
        slot.target_range = pipe_report.target_range;
        slot.provenance_summary = pipe_report.provenance_summary;
        slot.owned_cells = pipe_report.owned_cells;
        if let Some(digest) = refreshed_digest {
            slot.source_digest = Some(digest);
        }
        if let Some(ref resolved_p) = refreshed_path
            && let Some(path_slot) = slot.spec.source.external_path_mut()
        {
            let resolved_str = resolved_p.to_string_lossy();
            if *path_slot != resolved_str.as_ref() {
                *path_slot = resolved_str.into_owned();
            }
        }
        if slot.record_source_constants && slot.spec.source.is_external() {
            updated_source_for_info = Some(slot.spec.source.clone());
        }
    }
    if let Some(src) = updated_source_for_info {
        ctx.info_updates.push((src, refreshed_range_label.clone()));
    }
    if matches!(region.spec.source, LinkSource::ExternalXlsx { .. }) && rows_before > 0 && pipe_report.rows_placed == 0 {
        source_warnings.push(format!(
            "linked region `{}` on `{}` had {rows_before} row(s) and is now empty; check the source range and row filter",
            region.id, target.id
        ));
    }
    ctx.report.link_warnings.extend(source_warnings.into_iter().map(|message| LinkRefreshWarning {
        target_sheet_id: target.id.clone(),
        region_id: region.id.clone(),
        kind: LinkRefreshWarningKind::SourceContent,
        message,
    }));
    ctx.report.link_deltas.push(LinkRefreshDelta {
        target_sheet_id: target.id.clone(),
        region_id: region.id,
        rows_before,
        rows_after: pipe_report.rows_placed,
        cols_before,
        cols_after: pipe_report.cols_placed,
        resolved_range: refreshed_range_label,
    });
    *target = staged;
    Ok(RefreshRegionOutcome::Refreshed)
}

fn region_has_non_clean_status(region: &LinkedDataRegion) -> bool {
    let p = region.provenance_summary.as_str();
    p.starts_with(CONFLICT_PROVENANCE_PREFIX) || p.starts_with(STALE_PROVENANCE_PREFIX) || p.starts_with(UNAVAILABLE_PROVENANCE_PREFIX)
}

pub(super) fn refresh_data_sheet_links(
    working: &mut ProjectDocument,
    ds_idx: usize,
    report: &mut RecalcReport,
    dirty_closure: Option<&HashSet<SheetId>>,
    stale_upstream: &HashSet<SheetId>,
    external_links: Option<ExternalLinkRefreshContext<'_>>,
    cancelled: Option<&AtomicBool>,
) -> Result<(usize, bool), EngineError> {
    let Some(ds) = working.data_sheets.get(ds_idx) else {
        return Ok((0, false));
    };
    let region_count = ds.linked_regions.len();
    if region_count == 0 {
        return Ok((0, false));
    }

    // Move target out temporarily so `working` can be read immutably without cloning the target
    // sheet (self-links are rejected by cycle checks). Always restore `target` before returning.
    let Some(mut target) = working.data_sheets.try_remove(ds_idx) else {
        return Ok((0, false));
    };
    let has_dependents = crate::cmd::table::convert::sheet_has_downstream_dependents(working, &target.id);
    let before_snapshot = has_dependents.then(|| target.clone());
    let legacy_ids: HashSet<String> =
        working.legacy_unverified_links.iter().filter(|l| l.sheet_id == target.id).map(|l| l.region_id.clone()).collect();
    let paired_info_id = target.info_sheet_id.clone();
    let mut info_snapshot = paired_info_id.as_ref().and_then(|iid| working.info_sheet(iid)).cloned();
    let mut info_updates: Vec<(LinkSource, Option<String>)> = Vec::new();
    let mut refreshed = 0usize;
    let mut blocked_retained = false;
    let mut resolved_legacy_ids = HashSet::new();

    let loop_res: Result<(), EngineError> = (|| {
        for reg_idx in 0..region_count {
            check_recalc_cancelled(cancelled)?;
            let Some(region_ref) = target.linked_regions.get(reg_idx) else {
                continue;
            };
            let is_legacy = legacy_ids.contains(&region_ref.id);
            let predicate_info_dirty = region_ref.spec.filter.exclude_row_predicate.is_some()
                && paired_info_id.as_ref().is_some_and(|iid| dirty_closure.is_some_and(|dirty| dirty.contains(iid)));
            if let Some(dirty) = dirty_closure
                && !is_legacy
                && !predicate_info_dirty
                && !region_has_non_clean_status(region_ref)
                && let LinkSource::InternalSheet { sheet_id: ref src_id, .. } = region_ref.spec.source
                && working.sheet_section(src_id).is_some()
                && !dirty.contains(src_id)
                && !stale_upstream.contains(src_id)
            {
                continue;
            }
            let region_id = region_ref.id.clone();
            let mut region_ctx =
                RegionRefreshCtx { stale_upstream, report, external_links, info_snapshot: &mut info_snapshot, info_updates: &mut info_updates };
            match refresh_single_region(working, &mut target, reg_idx, is_legacy, &mut region_ctx)? {
                RefreshRegionOutcome::Refreshed => {
                    refreshed = refreshed.saturating_add(1);
                    if is_legacy {
                        resolved_legacy_ids.insert(region_id);
                    }
                }
                RefreshRegionOutcome::BlockedRetained => {
                    blocked_retained = true;
                }
                RefreshRegionOutcome::StaticUnchanged | RefreshRegionOutcome::UnavailableCleared => {}
            }
        }
        Ok(())
    })();

    let retained_stale = blocked_retained || data_sheet_has_stale_cached_links(&target);
    let target_id = target.id.clone();
    let after_snapshot = (refreshed > 0 && before_snapshot.is_some()).then(|| target.clone());
    working.data_sheets.insert(ds_idx, target);
    loop_res?;
    if let (Some(before), Some(after)) = (before_snapshot.as_ref(), after_snapshot.as_ref()) {
        crate::cmd::table::convert::remap_dependents_on_table_title_change(working, &target_id, before, after);
    }
    if !info_updates.is_empty()
        && let Some(ref iid) = paired_info_id
        && let Some(info) = working.info_sheet_mut(iid)
    {
        for (src, range) in info_updates {
            upsert_external_source_info_constants(info, &src, None, range.as_deref());
        }
    }
    if !resolved_legacy_ids.is_empty() {
        working.legacy_unverified_links.retain(|l| !(l.sheet_id == target_id && resolved_legacy_ids.contains(&l.region_id)));
    }
    Ok((refreshed, retained_stale))
}
