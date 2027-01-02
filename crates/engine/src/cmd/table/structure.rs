//! Structural table commands: inserting and duplicating rows and columns.

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    AnalysisKind, Cell, DataSetColumn, DataSheet, DocError, ExtractColumnRef, GraphKind, GraphSpec, InternalLinkKind, LinkSource, MAX_PROJECT_CELLS,
    MAX_SHEET_CELLS, MultipleVariablesTable, ProjectDocument, SheetId, TableArchetype, TableKind, TransformAnalysisSpec, VariableColumn,
    VariableRole, VariableSource, XColumnMode, default_column_label, validate_project_cells, validate_rows, validate_title,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::cells::mutate_doc_data_sheet_and_recalc;
use super::convert;
use super::multivariate::parse_variable_role;
use super::titles::{is_derived_extract_role, resolve_mv_role_title_index};
use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input, require_unfrozen_data_sheet_mut};
use crate::{CommandOutcome, EngineError, ErrorCode};

/// Parameters for `table.insertRows`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InsertRowsParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based row index at which blank rows are inserted (defaults to appending at the end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_row: Option<usize>,
    /// Number of blank rows to insert (`>= 1`, default `1`).
    #[schemars(range(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
}

/// Parameters for `table.duplicateColumn` (`CB-423`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DuplicateColumnParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based source column index to duplicate.
    pub col: usize,
    /// Optional header title for the duplicated column (defaults to `"<source> (Copy)"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}
/// Parameters for `table.insertColumn`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InsertColumnParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based column index at which to insert (defaults to appending at the end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_col: Option<usize>,
    /// Optional header title for the inserted column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional role when inserting into a MultipleVariables table (`continuous`, `categorical`, `label`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

pub(super) fn grow_archetype_rows(ds: &mut DataSheet, new_rows: usize) -> Result<(), DocError> {
    let cur_rows = ds.archetype.row_count();
    if new_rows <= cur_rows {
        return Ok(());
    }
    match &mut ds.archetype {
        TableArchetype::Xy(t) => {
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            let x_subs = if matches!(t.x_mode, XColumnMode::GeneratedSequence { .. }) {
                t.x_cells.first().map_or(0, Vec::len)
            } else {
                t.x_mode.subcolumn_count()
            };
            t.x_cells.resize_with(new_rows, || vec![Cell::empty(); x_subs]);
            let y_subs = t.y_subcolumn_mode.subcolumn_count();
            for col in &mut t.data_sets {
                col.ensure_rows(new_rows, y_subs)?;
            }
        }
        TableArchetype::Column(t) => {
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            let subs = t.subcolumn_mode.subcolumn_count();
            for col in &mut t.data_sets {
                col.ensure_rows(new_rows, subs)?;
            }
        }
        TableArchetype::Grouped(t) => {
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            if let Some(spacing) = &mut t.row_numeric_spacing {
                spacing.resize_with(new_rows, || None);
            }
            let subs = t.subcolumn_mode.subcolumn_count();
            for col in &mut t.data_sets {
                col.ensure_rows(new_rows, subs)?;
            }
        }
        TableArchetype::Contingency(t) => {
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            for col in &mut t.data_sets {
                col.ensure_rows(new_rows, 1)?;
            }
        }
        TableArchetype::Survival(t) => {
            t.times.resize_with(new_rows, Cell::empty);
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            for cohort in &mut t.cohorts {
                cohort.ensure_rows(new_rows, 1)?;
            }
        }
        TableArchetype::PartsOfWhole(t) => {
            if !t.slice_labels.is_empty() {
                t.slice_labels.resize_with(new_rows, String::new);
            }
            for col in &mut t.data_sets {
                col.ensure_rows(new_rows, 1)?;
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            if !mv.row_titles.is_empty() {
                mv.row_titles.resize_with(new_rows, String::new);
            }
            for var in &mut mv.variables {
                var.cells.resize_with(new_rows, Cell::empty);
            }
        }
        TableArchetype::Nested(t) => {
            if !t.row_titles.is_empty() {
                t.row_titles.resize_with(new_rows, String::new);
            }
            for grp in &mut t.groups {
                let units = grp.biological_unit_count();
                grp.cells.resize_with(new_rows, || vec![Cell::empty(); units]);
            }
        }
    }
    Ok(())
}

pub(super) fn per_row_slot_stride(arch: &TableArchetype) -> usize {
    match arch {
        TableArchetype::Xy(t) => {
            let x_w = t.x_cells.first().map_or(0, Vec::len);
            x_w.saturating_add(t.data_sets.len().saturating_mul(t.y_subcolumn_mode.subcolumn_count()))
        }
        TableArchetype::Column(t) => t.data_sets.len().saturating_mul(t.subcolumn_mode.subcolumn_count()),
        TableArchetype::Grouped(t) => t.data_sets.len().saturating_mul(t.subcolumn_mode.subcolumn_count()),
        TableArchetype::Contingency(t) => t.data_sets.len(),
        TableArchetype::Survival(t) => t.cohorts.len().saturating_add(1),
        TableArchetype::PartsOfWhole(t) => t.data_sets.len(),
        TableArchetype::MultipleVariables(mv) => mv.variables.len(),
        TableArchetype::Nested(t) => t.groups.iter().map(curvebook_doc::NestedGroupColumn::biological_unit_count).sum(),
    }
}

pub(crate) fn validate_outbound_live_links_on_insert_rows(
    doc: &ProjectDocument,
    source_sheet_id: &SheetId,
    start_row: usize,
) -> Result<(), EngineError> {
    for other in &doc.data_sheets {
        for region in &other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &region.spec.source
                && *sheet_id == *source_sheet_id
            {
                let min_row = range.start.row.min(range.end.row);
                let max_row = range.start.row.max(range.end.row);
                if min_row < start_row && start_row <= max_row {
                    return Err(bad_input(format!(
                        "cannot insert rows inside the middle of live linked source range `{}` on sheet `{}`",
                        region.id, other.id
                    ))
                    .with_remediation("Insert rows before or after the linked source range, or unlink the dependent range first."));
                }
                if other.frozen && min_row >= start_row {
                    return Err(EngineError::from(DocError::SheetFrozen { sheet_id: other.id.clone() }));
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn shift_outbound_live_links_on_insert_rows(doc: &mut ProjectDocument, source_sheet_id: &SheetId, start_row: usize, count: usize) {
    for other in &mut doc.data_sheets {
        for region in &mut other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &mut region.spec.source
                && *sheet_id == *source_sheet_id
                && range.start.row.min(range.end.row) >= start_row
            {
                range.start.row = range.start.row.saturating_add(count);
                range.end.row = range.end.row.saturating_add(count);
            }
        }
    }
}

pub(crate) fn remap_after_insert_rows(
    doc: &mut ProjectDocument,
    source_sheet_id: &SheetId,
    start_row: usize,
    count: usize,
    old_rows: usize,
) -> Result<Vec<String>, EngineError> {
    let mut warnings = Vec::new();
    let row_map = convert::RowMap::Insert { start_row, count, old_rows };
    convert::remap_dependents_for_row_edit(doc, source_sheet_id, &row_map, &mut warnings)?;
    shift_outbound_live_links_on_insert_rows(doc, source_sheet_id, start_row, count);
    Ok(warnings)
}

fn remap_after_insert_columns(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    table_kind: TableKind,
    insert_idx: usize,
    existing_cols: usize,
    source_meta: &convert::SourceRemapMeta,
    pre_src_titles: Option<&[String]>,
) -> Result<Vec<String>, EngineError> {
    if insert_idx >= existing_cols {
        return Ok(Vec::new());
    }
    let ds = require_unfrozen_data_sheet_mut(doc, target_sheet_id)?;
    for note in &mut ds.exclusion_notes {
        if note.coord.col >= insert_idx {
            note.coord.col = note.coord.col.saturating_add(1);
        }
    }
    for origin in &mut ds.plate_well_origins {
        if origin.coord.col >= insert_idx {
            origin.coord.col = origin.coord.col.saturating_add(1);
        }
    }
    ds.update_format_metadata(|fmt| fmt.map_columns(|c| Some(if c >= insert_idx { c.saturating_add(1) } else { c })));
    ds.map_study_design_columns(|c| Some(if c >= insert_idx { c.saturating_add(1) } else { c }));
    for region in &mut ds.linked_regions {
        if region.target_range.start.col >= insert_idx {
            region.target_range.start.col = region.target_range.start.col.saturating_add(1);
        }
        if region.target_range.end.col >= insert_idx {
            region.target_range.end.col = region.target_range.end.col.saturating_add(1);
        }
        if region.spec.placement.anchor.col >= insert_idx {
            region.spec.placement.anchor.col = region.spec.placement.anchor.col.saturating_add(1);
        }
        if let Some(coords) = &mut region.owned_cells {
            for coord in coords {
                if coord.col >= insert_idx {
                    coord.col = coord.col.saturating_add(1);
                }
            }
        }
    }
    shift_outbound_live_links_on_insert_column(doc, target_sheet_id, insert_idx, pre_src_titles);
    for gs in &mut doc.graph_sheets {
        if gs.spec.series.is_empty()
            && let Some(caption) = &mut gs.spec.caption
        {
            caption.map_group_columns(target_sheet_id, |c| Some(if c >= insert_idx { c.saturating_add(1) } else { c }));
        }
    }
    Ok(convert::remap_dependents_on_insert_column(doc, target_sheet_id, table_kind, insert_idx, existing_cols, source_meta))
}

pub(super) fn dataset_titles_for_result_link(ds: &DataSheet) -> Option<Vec<String>> {
    match &ds.archetype {
        TableArchetype::Column(t) => Some(t.data_sets.iter().map(|d| d.title.trim().to_owned()).collect()),
        TableArchetype::Grouped(t) => Some(t.data_sets.iter().map(|d| d.title.trim().to_owned()).collect()),
        TableArchetype::Xy(t) => Some(t.data_sets.iter().map(|d| d.title.trim().to_owned()).collect()),
        TableArchetype::Contingency(t) => Some(t.data_sets.iter().map(|d| d.title.trim().to_owned()).collect()),
        _ => None,
    }
}

pub(super) enum ResultLinkColLayout {
    Direct { offset: usize },
    TerminalTabCols(Vec<Option<usize>>),
}

pub(super) fn result_link_dataset_col_layout(
    doc: &ProjectDocument,
    source_sheet_id: &SheetId,
    pre_src_titles: Option<&[String]>,
    target_result_id: &SheetId,
    kind: InternalLinkKind,
    tab_id: Option<&str>,
) -> Option<ResultLinkColLayout> {
    let rs = doc.result_sheet(target_result_id)?;
    if rs.frozen || rs.analysis.source_sheet_id.as_ref() != Some(source_sheet_id) {
        return None;
    }
    match kind {
        InternalLinkKind::DataSheet => None,
        InternalLinkKind::AnalyzableResultSheet => rs.analyzable_data.as_ref().map(|_| ResultLinkColLayout::Direct { offset: 0 }),
        InternalLinkKind::TerminalResultSheet => {
            let owned_fallback;
            let src_titles: &[String] = match pre_src_titles {
                Some(titles) => titles,
                None => {
                    owned_fallback = doc.data_sheet(source_sheet_id).and_then(dataset_titles_for_result_link)?;
                    &owned_fallback
                }
            };
            if src_titles.is_empty() || !rs.analysis.selected_data_sets.is_empty() {
                return None;
            }
            let tab = match tab_id {
                Some(tid) => rs.tabs.iter().find(|t| t.id == tid)?,
                None => rs.tabs.first()?,
            };
            // Fast path: every source dataset title appears contiguously at offset 0 or 1.
            for offset in [0_usize, 1] {
                if tab.column_headers.len() >= offset + src_titles.len()
                    && src_titles
                        .iter()
                        .enumerate()
                        .all(|(i, st)| !st.is_empty() && tab.column_headers.get(offset + i).is_some_and(|h| h.trim() == st.as_str()))
                {
                    return Some(ResultLinkColLayout::TerminalTabCols((0..src_titles.len()).map(|i| Some(offset + i)).collect()));
                }
            }
            // Subsequence path: empty source columns are omitted from terminal result tabs.
            let all_unique = src_titles.iter().all(|s| !s.is_empty())
                && src_titles.iter().enumerate().all(|(i, s)| src_titles.get(i + 1..).is_none_or(|rest| rest.iter().all(|o| o != s)));
            if !all_unique {
                return None;
            }
            for offset in [0_usize, 1] {
                let Some(tail) = tab.column_headers.get(offset..) else {
                    continue;
                };
                if tail.is_empty() || tail.len() > src_titles.len() {
                    continue;
                }
                let mut map = vec![None; src_titles.len()];
                let mut cursor = 0_usize;
                let mut matched_all = true;
                for (tab_rel, hdr) in tail.iter().enumerate() {
                    let h = hdr.trim();
                    if let Some(rel_src) = src_titles.get(cursor..).and_then(|rest| rest.iter().position(|s| s == h))
                        && let Some(slot) = map.get_mut(cursor.saturating_add(rel_src))
                    {
                        let src_col = cursor.saturating_add(rel_src);
                        *slot = Some(offset.saturating_add(tab_rel));
                        cursor = src_col.saturating_add(1);
                    } else {
                        matched_all = false;
                        break;
                    }
                }
                if matched_all {
                    return Some(ResultLinkColLayout::TerminalTabCols(map));
                }
            }
            None
        }
    }
}

pub(super) struct TerminalResultLinkSnapshot {
    target_ds_id: SheetId,
    region_id: String,
    source_rs_id: SheetId,
    tab_id: Option<String>,
    old_headers: Vec<String>,
}

pub(super) fn snapshot_terminal_result_links(doc: &ProjectDocument, source_ds_id: &SheetId) -> Vec<TerminalResultLinkSnapshot> {
    let Some(src_titles) = doc.data_sheet(source_ds_id).and_then(dataset_titles_for_result_link) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for other in &doc.data_sheets {
        if other.frozen {
            continue;
        }
        for region in &other.linked_regions {
            let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::TerminalResultSheet, tab_id, range } = &region.spec.source else {
                continue;
            };
            let Some(rs) = doc.result_sheet(sheet_id) else {
                continue;
            };
            if rs.frozen || rs.analysis.source_sheet_id.as_ref() != Some(source_ds_id) || !rs.analysis.selected_data_sets.is_empty() {
                continue;
            }
            let tab = match tab_id.as_deref() {
                Some(tid) => rs.tabs.iter().find(|t| t.id == tid),
                None => rs.tabs.first(),
            };
            let Some(tab) = tab else {
                continue;
            };
            let min_col = range.start.col.min(range.end.col);
            let max_col = range.start.col.max(range.end.col);
            let Some(slice) = tab.column_headers.get(min_col..=max_col) else {
                continue;
            };
            let old_headers: Vec<String> = slice.iter().map(|h| h.trim().to_owned()).collect();
            let valid = !old_headers.is_empty()
                && old_headers.iter().all(|h| {
                    !h.is_empty()
                        && src_titles.iter().any(|st| st == h)
                        && tab.column_headers.iter().filter(|cand| cand.trim() == h.as_str()).count() == 1
                });
            if valid {
                out.push(TerminalResultLinkSnapshot {
                    target_ds_id: other.id.clone(),
                    region_id: region.id.clone(),
                    source_rs_id: sheet_id.clone(),
                    tab_id: tab_id.clone(),
                    old_headers,
                });
            }
        }
    }
    out
}

pub(super) fn reconcile_terminal_result_links_after_recalc(
    doc: &mut ProjectDocument,
    snapshots: &[TerminalResultLinkSnapshot],
    cancelled: &AtomicBool,
    fingerprints: &mut crate::dag::RecalcFingerprintCache,
    report: &mut crate::dag::RecalcReport,
    refreshed_links: &mut usize,
) -> Result<(), EngineError> {
    if snapshots.is_empty() {
        return Ok(());
    }
    let mut updates: Vec<(usize, usize, usize, usize, SheetId)> = Vec::new();
    for snap in snapshots {
        let Some(ds_idx) = doc.data_sheets.iter().position(|d| d.id == snap.target_ds_id && !d.frozen) else {
            continue;
        };
        let Some(ds) = doc.data_sheets.get(ds_idx) else {
            continue;
        };
        let Some(reg_idx) = ds.linked_regions.iter().position(|r| r.id == snap.region_id) else {
            continue;
        };
        let Some(region) = ds.linked_regions.get(reg_idx) else {
            continue;
        };
        let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::TerminalResultSheet, range, .. } = &region.spec.source else {
            continue;
        };
        if *sheet_id != snap.source_rs_id {
            continue;
        }
        let Some(rs) = doc.result_sheet(&snap.source_rs_id) else {
            continue;
        };
        let tab = match snap.tab_id.as_deref() {
            Some(tid) => rs.tabs.iter().find(|t| t.id == tid),
            None => rs.tabs.first(),
        };
        let Some(tab) = tab else {
            continue;
        };
        let min_col = range.start.col.min(range.end.col);
        let max_col = range.start.col.max(range.end.col);
        let cur_matches = tab
            .column_headers
            .get(min_col..=max_col)
            .is_some_and(|sl| sl.len() == snap.old_headers.len() && sl.iter().zip(&snap.old_headers).all(|(a, b)| a.trim() == b.as_str()));
        if cur_matches {
            continue;
        }
        let span = snap.old_headers.len();
        let matches: Vec<usize> = tab
            .column_headers
            .windows(span)
            .enumerate()
            .filter_map(|(pos, win)| win.iter().zip(&snap.old_headers).all(|(a, b)| a.trim() == b.as_str()).then_some(pos))
            .collect();
        if let [new_min] = matches.as_slice() {
            let new_max = new_min.saturating_add(span.saturating_sub(1));
            let (ns, ne) = if range.start.col <= range.end.col { (*new_min, new_max) } else { (new_max, *new_min) };
            updates.push((ds_idx, reg_idx, ns, ne, snap.source_rs_id.clone()));
        }
    }
    if updates.is_empty() {
        return Ok(());
    }
    let mut dirty_results: Vec<SheetId> = Vec::new();
    for (ds_idx, reg_idx, ns, ne, rs_id) in updates {
        if let Some(other) = doc.data_sheets.get_mut(ds_idx)
            && let Some(region) = other.linked_regions.get_mut(reg_idx)
            && let LinkSource::InternalSheet { range, .. } = &mut region.spec.source
        {
            range.start.col = ns;
            range.end.col = ne;
            if !dirty_results.contains(&rs_id) {
                dirty_results.push(rs_id);
            }
        }
    }
    if !dirty_results.is_empty() {
        let (extra_report, extra_links) =
            crate::dag::recalculate_dirty_with_links_report_cached(doc, &dirty_results, None, Some(cancelled), true, fingerprints)?;
        *refreshed_links = refreshed_links.saturating_add(extra_links);
        for id in extra_report.updated_data_sheets {
            if !report.updated_data_sheets.contains(&id) {
                report.updated_data_sheets.push(id);
            }
        }
        for id in extra_report.updated_result_sheets {
            if !report.updated_result_sheets.contains(&id) {
                report.updated_result_sheets.push(id);
            }
        }
        for id in extra_report.failed_result_sheets {
            if !report.failed_result_sheets.contains(&id) {
                report.failed_result_sheets.push(id);
            }
        }
        report.link_warnings.extend(extra_report.link_warnings);
        report.link_deltas.extend(extra_report.link_deltas);
    }
    Ok(())
}

pub(super) fn count_dropped_transposed_subcol_headers(arch: &TableArchetype, start_col: usize, start_sub: usize, cols_placed: usize) -> usize {
    let sub_count = |c: usize| match arch {
        TableArchetype::Xy(t) => t.y_subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Column(t) => t.subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Grouped(t) => t.subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Nested(t) => t.groups.get(c).map_or(1, |g| g.biological_unit_count().max(1)),
        _ => 1,
    };
    let (mut col, mut sub, mut dropped) = (start_col, start_sub, 0_usize);
    for offset in 0..cols_placed {
        if offset > 0 {
            sub += 1;
            if sub >= sub_count(col) {
                col += 1;
                sub = 0;
            }
        }
        dropped += usize::from(sub != 0);
    }
    dropped
}

fn validate_outbound_live_links_on_insert_column(
    doc: &ProjectDocument,
    source_sheet_id: &SheetId,
    insert_idx: usize,
    pre_src_titles: Option<&[String]>,
) -> Result<(), EngineError> {
    for other in &doc.data_sheets {
        for region in &other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind, tab_id, range } = &region.spec.source {
                let effective_insert = if *kind == InternalLinkKind::DataSheet && *sheet_id == *source_sheet_id {
                    Some(insert_idx)
                } else {
                    match result_link_dataset_col_layout(doc, source_sheet_id, pre_src_titles, sheet_id, *kind, tab_id.as_deref()) {
                        Some(ResultLinkColLayout::Direct { offset }) => Some(insert_idx.saturating_add(offset)),
                        Some(ResultLinkColLayout::TerminalTabCols(map)) => {
                            map.get(insert_idx..).and_then(|tail| tail.iter().copied().flatten().next())
                        }
                        None => None,
                    }
                };
                let Some(eff_idx) = effective_insert else {
                    continue;
                };
                let min_col = range.start.col.min(range.end.col);
                let max_col = range.start.col.max(range.end.col);
                if min_col < eff_idx && eff_idx <= max_col {
                    return Err(bad_input(format!(
                        "cannot insert a column inside the middle of live linked source range `{}` on sheet `{}`",
                        region.id, other.id
                    ))
                    .with_remediation("Insert the column before or after the linked source range, or unlink the dependent range first."));
                }
                if other.frozen && min_col >= eff_idx {
                    return Err(EngineError::from(DocError::SheetFrozen { sheet_id: other.id.clone() }));
                }
            }
        }
    }
    Ok(())
}

fn shift_outbound_live_links_on_insert_column(
    doc: &mut ProjectDocument,
    source_sheet_id: &SheetId,
    insert_idx: usize,
    pre_src_titles: Option<&[String]>,
) {
    let mut shifts: Vec<(usize, usize, usize)> = Vec::new();
    for (ds_i, other) in doc.data_sheets.iter().enumerate() {
        for (reg_i, region) in other.linked_regions.iter().enumerate() {
            if let LinkSource::InternalSheet { sheet_id, kind, tab_id, range } = &region.spec.source {
                // `DataSheet` and `AnalyzableResultSheet` immediately gain the empty inserted column;
                // `TerminalResultSheet` tabs omit empty columns until populated and are reconciled post-recalc.
                let effective_insert = if *kind == InternalLinkKind::DataSheet && *sheet_id == *source_sheet_id {
                    Some(insert_idx)
                } else {
                    match result_link_dataset_col_layout(doc, source_sheet_id, pre_src_titles, sheet_id, *kind, tab_id.as_deref()) {
                        Some(ResultLinkColLayout::Direct { offset }) => Some(insert_idx.saturating_add(offset)),
                        Some(ResultLinkColLayout::TerminalTabCols(_)) | None => None,
                    }
                };
                if let Some(eff_idx) = effective_insert
                    && range.start.col.min(range.end.col) >= eff_idx
                {
                    shifts.push((ds_i, reg_i, 1));
                }
            }
        }
    }
    for (ds_i, reg_i, delta) in shifts {
        if let Some(other) = doc.data_sheets.get_mut(ds_i)
            && let Some(region) = other.linked_regions.get_mut(reg_i)
            && let LinkSource::InternalSheet { range, .. } = &mut region.spec.source
        {
            range.start.col = range.start.col.saturating_add(delta);
            range.end.col = range.end.col.saturating_add(delta);
        }
    }
}

pub(super) struct PendingMvInsertFormulaRewrites {
    calc_var_rewrites: Vec<(usize, String)>,
    result_filter_rewrites: Vec<(usize, String)>,
    result_derived_rewrites: Vec<(usize, usize, String)>,
}

pub(super) fn apply_mv_insert_formula_rewrites(doc: &mut ProjectDocument, sheet_id: &SheetId, rewrites: PendingMvInsertFormulaRewrites) {
    if let Some(ds) = doc.data_sheet_mut(sheet_id)
        && let TableArchetype::MultipleVariables(mv) = &mut ds.archetype
    {
        for (dest_idx, new_formula) in rewrites.calc_var_rewrites {
            if let Some(var) = mv.variables.get_mut(dest_idx)
                && let VariableSource::Calculated { formula } = &mut var.source
            {
                *formula = new_formula;
            }
        }
    }
    for (rs_idx, new_formula) in rewrites.result_filter_rewrites {
        if let Some(rs) = doc.result_sheets.get_mut(rs_idx)
            && !rs.frozen
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, .. }) = &mut rs.analysis.kind
        {
            *filter_formula = Some(new_formula);
        }
    }
    for (rs_idx, dc_idx, new_formula) in rewrites.result_derived_rewrites {
        if let Some(rs) = doc.result_sheets.get_mut(rs_idx)
            && !rs.frozen
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { derived_columns, .. }) = &mut rs.analysis.kind
            && let Some(dc) = derived_columns.get_mut(dc_idx)
        {
            dc.formula = new_formula;
        }
    }
}

pub(super) fn validate_mv_insert_column_no_role_conflict(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    old_titles: &[String],
    insert_idx: usize,
    inserted_title: &str,
) -> Result<(), EngineError> {
    let clamped_idx = insert_idx.min(old_titles.len());
    let mut new_titles = Vec::with_capacity(old_titles.len().saturating_add(1));
    new_titles.extend_from_slice(old_titles.get(..clamped_idx).unwrap_or(&[]));
    new_titles.push(inserted_title.to_owned());
    new_titles.extend_from_slice(old_titles.get(clamped_idx..).unwrap_or(&[]));

    for rs in &doc.result_sheets {
        if rs.analysis.source_sheet_id.as_ref() == Some(sheet_id)
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { derived_columns, roles: Some(bindings), .. }) =
                &rs.analysis.kind
        {
            for (_, col_ref) in bindings.iter_refs() {
                if let ExtractColumnRef::Name(role_name) = col_ref
                    && !is_derived_extract_role(role_name, derived_columns, old_titles)
                    && let Some(orig_col) = resolve_mv_role_title_index(old_titles, role_name)
                {
                    let expected_new_col = if orig_col >= clamped_idx { orig_col.saturating_add(1) } else { orig_col };
                    let after_col = resolve_mv_role_title_index(&new_titles, role_name);
                    if after_col != Some(expected_new_col) {
                        let msg = match after_col {
                            Some(other_col) => format!(
                                "inserting variable `{}` at column {clamped_idx} would silently rebind Extract & Rearrange role `{}` from column {orig_col} to column {other_col}",
                                inserted_title.trim(),
                                role_name.trim(),
                            ),
                            None => format!(
                                "inserting variable `{}` at column {clamped_idx} would make Extract & Rearrange role `{}` ambiguous",
                                inserted_title.trim(),
                                role_name.trim(),
                            ),
                        };
                        return Err(EngineError::with_code(ErrorCode::Conflict, msg).with_remediation(
                            "Choose a variable title that does not shadow or collide with active Extract & Rearrange role bindings.",
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) fn plan_mv_formula_rewrites_on_insert_column(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    mv: &MultipleVariablesTable,
    insert_idx: usize,
    inserted_title: &str,
) -> Result<PendingMvInsertFormulaRewrites, EngineError> {
    let old_titles: Vec<String> = mv.variables.iter().map(|v| v.title.clone()).collect();
    validate_mv_insert_column_no_role_conflict(doc, sheet_id, &old_titles, insert_idx, inserted_title)?;
    let mut calc_var_rewrites = Vec::new();
    for (var_idx, var) in mv.variables.iter().enumerate() {
        if let VariableSource::Calculated { formula } = &var.source {
            let rewritten = curvebook_transform::formula::rewrite_formula_on_mv_insert_column(formula, &old_titles, insert_idx, inserted_title)
                .map_err(|msg| {
                    EngineError::with_code(ErrorCode::Conflict, msg)
                        .with_remediation("Choose a variable title that does not shadow existing calculated-column references.")
                })?;
            if let Some(new_formula) = rewritten {
                let dest_idx = if var_idx >= insert_idx { var_idx.saturating_add(1) } else { var_idx };
                calc_var_rewrites.push((dest_idx, new_formula));
            }
        }
    }
    let mut result_filter_rewrites = Vec::new();
    let mut result_derived_rewrites = Vec::new();
    for (rs_idx, rs) in doc.result_sheets.iter().enumerate() {
        if rs.frozen {
            continue;
        }
        if rs.analysis.source_sheet_id.as_ref() == Some(sheet_id)
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, .. }) = &rs.analysis.kind
        {
            if let Some(f) = filter_formula.as_deref() {
                let rewritten = curvebook_transform::formula::rewrite_formula_on_mv_insert_column(f, &old_titles, insert_idx, inserted_title)
                    .map_err(|msg| {
                        EngineError::with_code(ErrorCode::Conflict, msg)
                            .with_remediation("Choose a variable title that does not shadow Select & Transform formula references.")
                    })?;
                if let Some(new_formula) = rewritten {
                    result_filter_rewrites.push((rs_idx, new_formula));
                }
            }
            for (dc_idx, dc) in derived_columns.iter().enumerate() {
                let rewritten =
                    curvebook_transform::formula::rewrite_formula_on_mv_insert_column(&dc.formula, &old_titles, insert_idx, inserted_title).map_err(
                        |msg| {
                            EngineError::with_code(ErrorCode::Conflict, msg)
                                .with_remediation("Choose a variable title that does not shadow Select & Transform formula references.")
                        },
                    )?;
                if let Some(new_formula) = rewritten {
                    result_derived_rewrites.push((rs_idx, dc_idx, new_formula));
                }
            }
        }
    }
    Ok(PendingMvInsertFormulaRewrites { calc_var_rewrites, result_filter_rewrites, result_derived_rewrites })
}

pub(crate) fn exec_insert_rows(ctx: &mut Ctx<'_>, p: InsertRowsParams) -> Result<CommandOutcome, EngineError> {
    let count = p.count.unwrap_or(1);
    if count == 0 {
        return Err(bad_input("`count` must be >= 1").with_details(json!({ "pointer": "/count" })));
    }
    let raw_id = p.sheet_id.clone();
    let at_row_opt = p.at_row;
    let (id, (start_row, new_rows, remap_warnings), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let cur_slots = doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots());
        let other_cells = doc.total_allocated_cells()?.saturating_sub(cur_slots);
        let (existing_rows, start_row, new_rows) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let existing_rows = ds.archetype.row_count();
            let start_row = at_row_opt.unwrap_or(existing_rows);
            if start_row > existing_rows {
                return Err(bad_input(format!("`at_row` ({start_row}) exceeds table row count ({existing_rows})"))
                    .with_remediation("Supply `at_row <= row_count` or omit `at_row` to append rows at the end.")
                    .with_details(json!({ "pointer": "/at_row" })));
            }
            if start_row < existing_rows
                && ds.linked_regions.iter().any(|r| r.target_range.start.row < start_row && start_row <= r.target_range.end.row)
            {
                return Err(bad_input("cannot insert rows inside the middle of a live linked range")
                    .with_remediation("Insert rows before or after the linked range, or unlink the range first."));
            }
            let new_rows =
                existing_rows.checked_add(count).ok_or_else(|| bad_input("row count overflow").with_details(json!({ "pointer": "/count" })))?;
            validate_rows(new_rows)?;
            let added_slots = count.checked_mul(per_row_slot_stride(&ds.archetype)).unwrap_or(MAX_PROJECT_CELLS + 1);
            let next_sheet_slots = cur_slots.saturating_add(added_slots);
            if next_sheet_slots > MAX_SHEET_CELLS {
                return Err(DocError::TooManyCells { count: next_sheet_slots, max: MAX_SHEET_CELLS }.into());
            }
            validate_project_cells(other_cells, next_sheet_slots)?;
            (existing_rows, start_row, new_rows)
        };
        if start_row < existing_rows {
            validate_outbound_live_links_on_insert_rows(doc, id, start_row)?;
            let _ = super::sort_rows::pin_mv_entry_order_before_row_edit(doc, id, 1);
        }

        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        grow_archetype_rows(ds, new_rows)?;
        if start_row < existing_rows {
            ds.shift_rows_down(start_row, count, existing_rows);
        }
        let remap_warnings = if start_row < existing_rows { remap_after_insert_rows(doc, id, start_row, count, existing_rows)? } else { Vec::new() };
        Ok((start_row, new_rows, remap_warnings))
    })?;
    Ok(recalc.outcome_with_warnings(
        "table.insertRows",
        "inserted rows",
        json!({
            "sheet_id": id.as_str(),
            "at_row": start_row,
            "rows_inserted": count,
            "row_count": new_rows,
        }),
        remap_warnings,
    ))
}

pub(crate) fn exec_insert_column(ctx: &mut Ctx<'_>, p: InsertColumnParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let at_col_opt = p.at_col;
    let requested_title = p.title.clone();
    let requested_role = match p.role.as_deref() {
        Some(raw) => {
            let parsed = parse_variable_role(raw)?;
            if parsed == VariableRole::Calculated {
                return Err(bad_input("cannot assign role `Calculated` directly on `table.insertColumn`; use `table.setCalculatedVariable`")
                    .with_remediation("Choose `continuous`, `categorical`, or `label`, or use `table.setCalculatedVariable`.")
                    .with_details(json!({ "pointer": "/role" })));
            }
            Some(parsed)
        }
        None => None,
    };
    if let Some(ref title) = requested_title {
        validate_title(title)?;
    }

    let (id, (insert_idx, resolved_title, new_col_count, remap_warnings), recalc) =
        mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
            let cur_slots = doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots());
            let source_meta = doc.data_sheet(id).map_or_else(convert::SourceRemapMeta::default, convert::SourceRemapMeta::from_data_sheet);
            let pre_src_titles = doc.data_sheet(id).and_then(dataset_titles_for_result_link);
            let other_cells = doc.total_allocated_cells()?.saturating_sub(cur_slots);
            let (table_kind, existing_cols, insert_idx, next_cols, row_count, title) = {
                let ds = require_unfrozen_data_sheet_mut(doc, id)?;
                let table_kind = ds.kind();
                let existing_cols = ds.archetype.column_count();
                let insert_idx = at_col_opt.unwrap_or(existing_cols);
                if insert_idx > existing_cols {
                    return Err(bad_input(format!("`at_col` ({insert_idx}) exceeds column count ({existing_cols})"))
                        .with_remediation("Supply `at_col <= column_count` or omit `at_col` to append at the end.")
                        .with_details(json!({ "pointer": "/at_col" })));
                }
                if requested_role.is_some() && !matches!(ds.archetype, TableArchetype::MultipleVariables(_)) {
                    return Err(bad_input("`role` is only supported on MultipleVariables tables")
                        .with_remediation("Omit `role` or target a MultipleVariables data sheet.")
                        .with_details(json!({ "pointer": "/role" })));
                }
                if insert_idx < existing_cols
                    && ds.linked_regions.iter().any(|r| r.target_range.start.col < insert_idx && insert_idx <= r.target_range.end.col)
                {
                    return Err(bad_input("cannot insert a column inside the middle of a live linked range")
                        .with_remediation("Insert the column before or after the linked range, or unlink it first."));
                }
                let next_cols = existing_cols.saturating_add(1);
                curvebook_doc::validate_data_sets(next_cols)?;

                let row_count = ds.archetype.row_count();
                let added_slots = match &ds.archetype {
                    TableArchetype::Xy(t) => row_count.saturating_mul(t.y_subcolumn_mode.subcolumn_count()),
                    TableArchetype::Column(t) => row_count.saturating_mul(t.subcolumn_mode.subcolumn_count()),
                    TableArchetype::Grouped(t) => row_count.saturating_mul(t.subcolumn_mode.subcolumn_count()),
                    TableArchetype::Nested(t) => {
                        row_count.saturating_mul(t.groups.first().map_or(2, curvebook_doc::NestedGroupColumn::biological_unit_count))
                    }
                    TableArchetype::Contingency(_)
                    | TableArchetype::Survival(_)
                    | TableArchetype::PartsOfWhole(_)
                    | TableArchetype::MultipleVariables(_) => row_count,
                };
                let next_sheet_slots = cur_slots.saturating_add(added_slots);
                if next_sheet_slots > MAX_SHEET_CELLS {
                    return Err(DocError::TooManyCells { count: next_sheet_slots, max: MAX_SHEET_CELLS }.into());
                }
                validate_project_cells(other_cells, next_sheet_slots)?;

                let default_label = if matches!(ds.archetype, TableArchetype::MultipleVariables(_)) {
                    format!("Variable {}", default_column_label(existing_cols))
                } else {
                    default_column_label(existing_cols)
                };
                let title = requested_title.unwrap_or(default_label);
                validate_title(&title)?;
                (table_kind, existing_cols, insert_idx, next_cols, row_count, title)
            };
            if insert_idx < existing_cols {
                validate_outbound_live_links_on_insert_column(doc, id, insert_idx, pre_src_titles.as_deref())?;
            }
            let pending_mv_rewrites = if let Some(ds) = doc.data_sheet(id)
                && let TableArchetype::MultipleVariables(ref mv) = ds.archetype
            {
                Some(plan_mv_formula_rewrites_on_insert_column(doc, id, mv, insert_idx, &title)?)
            } else {
                None
            };

            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            match &mut ds.archetype {
                TableArchetype::Xy(t) => {
                    let col = DataSetColumn::new(title.clone(), row_count, t.y_subcolumn_mode.subcolumn_count())?;
                    t.data_sets.insert(insert_idx, col);
                }
                TableArchetype::Column(t) => {
                    let col = DataSetColumn::new(title.clone(), row_count, t.subcolumn_mode.subcolumn_count())?;
                    t.data_sets.insert(insert_idx, col);
                }
                TableArchetype::Grouped(t) => {
                    let col = DataSetColumn::new(title.clone(), row_count, t.subcolumn_mode.subcolumn_count())?;
                    t.data_sets.insert(insert_idx, col);
                }
                TableArchetype::Contingency(t) => {
                    let col = DataSetColumn::new(title.clone(), row_count, 1)?;
                    t.data_sets.insert(insert_idx, col);
                }
                TableArchetype::PartsOfWhole(t) => {
                    let col = DataSetColumn::new(title.clone(), row_count, 1)?;
                    t.data_sets.insert(insert_idx, col);
                }
                TableArchetype::Survival(t) => {
                    let col = DataSetColumn::new(title.clone(), row_count, 1)?;
                    t.cohorts.insert(insert_idx, col);
                }
                TableArchetype::MultipleVariables(mv) => {
                    let mut col = VariableColumn::new(title.clone(), row_count)?;
                    if let Some(role) = requested_role {
                        col.lock_role(role);
                    }
                    mv.variables.insert(insert_idx, col);
                }
                TableArchetype::Nested(t) => {
                    let units = t.groups.first().map_or(2, curvebook_doc::NestedGroupColumn::biological_unit_count);
                    let grp = curvebook_doc::NestedGroupColumn::new(title.clone(), units, row_count)?;
                    t.groups.insert(insert_idx, grp);
                }
            }

            if let Some(rewrites) = pending_mv_rewrites {
                apply_mv_insert_formula_rewrites(doc, id, rewrites);
            }

            let remap_warnings = if insert_idx < existing_cols {
                remap_after_insert_columns(doc, id, table_kind, insert_idx, existing_cols, &source_meta, pre_src_titles.as_deref())?
            } else {
                let warnings = convert::remap_dependents_on_insert_column(doc, id, table_kind, insert_idx, existing_cols, &source_meta);
                extend_matching_graph_series(doc, id, existing_cols, next_cols, None);
                warnings
            };
            Ok((insert_idx, title, next_cols, remap_warnings))
        })?;
    Ok(recalc.outcome_with_warnings(
        "table.insertColumn",
        "inserted column",
        json!({
            "sheet_id": id.as_str(),
            "at_col": insert_idx,
            "title": resolved_title,
            "column_count": new_col_count,
        }),
        remap_warnings,
    ))
}

pub(crate) fn exec_duplicate_column(ctx: &mut Ctx<'_>, p: DuplicateColumnParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let src_col = p.col;
    let requested_title = p.title.clone();
    if let Some(ref title) = requested_title {
        validate_title(title)?;
    }

    let (id, (new_col_idx, resolved_title, new_col_count, remap_warnings), recalc) =
        mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
            let cur_slots = doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots());
            let other_cells = doc.total_allocated_cells()?.saturating_sub(cur_slots);
            let (existing_cols, next_cols, title, table_kind, source_meta) = {
                let ds = require_unfrozen_data_sheet_mut(doc, id)?;
                let table_kind = ds.archetype.kind();
                let source_meta = convert::SourceRemapMeta::from_data_sheet(ds);
                let existing_cols = ds.archetype.column_count();
                if src_col >= existing_cols {
                    return Err(bad_input(format!("`col` ({src_col}) exceeds column count ({existing_cols})"))
                        .with_remediation("Supply a valid zero-based source column index (`col < column_count`).")
                        .with_details(json!({ "pointer": "/col" })));
                }
                let next_cols = existing_cols.saturating_add(1);
                curvebook_doc::validate_data_sets(next_cols)?;

                let row_count = ds.archetype.row_count();
                let added_slots = match &ds.archetype {
                    TableArchetype::Xy(t) => row_count.saturating_mul(t.y_subcolumn_mode.subcolumn_count()),
                    TableArchetype::Column(t) => row_count.saturating_mul(t.subcolumn_mode.subcolumn_count()),
                    TableArchetype::Grouped(t) => row_count.saturating_mul(t.subcolumn_mode.subcolumn_count()),
                    TableArchetype::Nested(t) => {
                        row_count.saturating_mul(t.groups.get(src_col).map_or(2, curvebook_doc::NestedGroupColumn::biological_unit_count))
                    }
                    TableArchetype::Contingency(_)
                    | TableArchetype::Survival(_)
                    | TableArchetype::PartsOfWhole(_)
                    | TableArchetype::MultipleVariables(_) => row_count,
                };
                let next_sheet_slots = cur_slots.saturating_add(added_slots);
                if next_sheet_slots > MAX_SHEET_CELLS {
                    return Err(DocError::TooManyCells { count: next_sheet_slots, max: MAX_SHEET_CELLS }.into());
                }
                validate_project_cells(other_cells, next_sheet_slots)?;

                let src_title = ds
                    .archetype
                    .column_title(src_col)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| default_column_label(src_col), str::to_owned);

                let title = if let Some(req) = requested_title {
                    req
                } else {
                    let suffix = " (Copy)";
                    let max_base = curvebook_doc::MAX_TITLE_BYTES.saturating_sub(suffix.len());
                    let base = curvebook_doc::truncate_utf8_to_bytes(&src_title, max_base);
                    format!("{base}{suffix}")
                };
                validate_title(&title)?;
                (existing_cols, next_cols, title, table_kind, source_meta)
            };

            let pending_mv_rewrites = if let Some(ds) = doc.data_sheet(id)
                && let TableArchetype::MultipleVariables(ref mv) = ds.archetype
            {
                Some(plan_mv_formula_rewrites_on_insert_column(doc, id, mv, existing_cols, &title)?)
            } else {
                None
            };

            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let missing_col_err = || bad_input(format!("`col` ({src_col}) exceeds column count"));
            match &mut ds.archetype {
                TableArchetype::Xy(t) => {
                    let mut cloned = t.data_sets.get(src_col).cloned().ok_or_else(missing_col_err)?;
                    cloned.title = title.clone();
                    t.data_sets.push(cloned);
                }
                TableArchetype::Column(t) => {
                    let mut cloned = t.data_sets.get(src_col).cloned().ok_or_else(missing_col_err)?;
                    cloned.title = title.clone();
                    t.data_sets.push(cloned);
                }
                TableArchetype::Grouped(t) => {
                    let mut cloned = t.data_sets.get(src_col).cloned().ok_or_else(missing_col_err)?;
                    cloned.title = title.clone();
                    t.data_sets.push(cloned);
                }
                TableArchetype::Contingency(t) => {
                    let mut cloned = t.data_sets.get(src_col).cloned().ok_or_else(missing_col_err)?;
                    cloned.title = title.clone();
                    t.data_sets.push(cloned);
                }
                TableArchetype::PartsOfWhole(t) => {
                    let mut cloned = t.data_sets.get(src_col).cloned().ok_or_else(missing_col_err)?;
                    cloned.title = title.clone();
                    t.data_sets.push(cloned);
                }
                TableArchetype::Survival(t) => {
                    let mut cloned = t.cohorts.get(src_col).cloned().ok_or_else(missing_col_err)?;
                    cloned.title = title.clone();
                    t.cohorts.push(cloned);
                }
                TableArchetype::MultipleVariables(mv) => {
                    let mut cloned = mv.variables.get(src_col).cloned().ok_or_else(missing_col_err)?;
                    cloned.title = title.clone();
                    mv.variables.push(cloned);
                }
                TableArchetype::Nested(t) => {
                    let mut cloned = t.groups.get(src_col).cloned().ok_or_else(missing_col_err)?;
                    cloned.title = title.clone();
                    t.groups.push(cloned);
                }
            }

            if let Some(rewrites) = pending_mv_rewrites {
                apply_mv_insert_formula_rewrites(doc, id, rewrites);
            }

            let remap_warnings = convert::remap_dependents_on_insert_column(doc, id, table_kind, existing_cols, existing_cols, &source_meta);
            extend_matching_graph_series(doc, id, existing_cols, next_cols, Some(src_col));
            Ok((existing_cols, title, next_cols, remap_warnings))
        })?;
    Ok(recalc.outcome_with_warnings(
        "table.duplicateColumn",
        "duplicated column",
        json!({
            "sheet_id": id.as_str(),
            "source_col": src_col,
            "new_col": new_col_idx,
            "title": resolved_title,
            "column_count": new_col_count,
        }),
        remap_warnings,
    ))
}

/// Give graphs that show every one of the first `existing_cols` data sets of table `id` a series for
/// each new data set, styled like the series of `template`, or like the last one.
pub(super) fn extend_matching_graph_series(doc: &mut ProjectDocument, id: &SheetId, existing_cols: usize, next_cols: usize, template: Option<usize>) {
    let default_series = doc.data_sheet(id).map(|ds| GraphSpec::default_for_data_sheet(ds).series).unwrap_or_default();
    for g in &mut doc.graph_sheets {
        let shows_all = g.spec.primary_source_sheet_id == *id
            && matches!(g.spec.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped | GraphKind::Survival)
            && g.spec.series.len() == existing_cols
            && g.spec.series.iter().enumerate().all(|(i, s)| s.source_sheet_id == *id && s.data_set_index == i);
        if !shows_all {
            continue;
        }
        let position = template.filter(|t| *t < existing_cols).or(existing_cols.checked_sub(1));
        let new_series: Vec<_> = match position.and_then(|p| g.spec.series.get(p).map(|s| (p, s))) {
            Some((p, sample)) => (existing_cols..next_cols).map(|col| sample.styled_like_for(p, g.spec.palette, col)).collect(),
            None => default_series.get(existing_cols..next_cols).map(<[_]>::to_vec).unwrap_or_default(),
        };
        g.spec.series.extend(new_series);
    }
}
