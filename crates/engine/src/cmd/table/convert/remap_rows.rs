//! Shared row-edit remapping for dependent analyses and graphs
//! (`CB-1640`, `CB-1642`).

use std::collections::{HashSet, VecDeque};

use curvebook_doc::{
    AnalysisKind, BaselineKind, ErrorCode, FactorialComparisonFamilyMode, LayoutItem, MAX_SHEET_CELLS, MultiplicityMethod, MultiplicitySpec,
    NormalizeAnchor, ProjectDocument, ResultSheet, SheetId, TableArchetype, TableKind, TransformAnalysisSpec,
};

use super::remap_analysis::POISON_COL_SENTINEL;
use crate::EngineError;
use crate::cmd::helpers::{remap_point_overrides_on_delete_rows, remap_point_overrides_on_permute_rows, shift_point_overrides_on_insert_rows};

/// Mapping of zero-based row indices across a structural row edit (`table.insertRows`,
/// `table.deleteRows`, `table.sortRows`, `table.reverseRows`, or `PlacementMode::InsertRows` paste/import).
#[derive(Debug, Clone)]
pub(crate) enum RowMap {
    Insert { start_row: usize, count: usize, old_rows: usize },
    Permute { inv_perm: Vec<usize> },
    Delete { deleted_rows_sorted: Vec<usize>, old_rows: usize },
}

impl RowMap {
    pub(crate) const fn old_row_count(&self) -> usize {
        match self {
            Self::Insert { old_rows, .. } | Self::Delete { old_rows, .. } => *old_rows,
            Self::Permute { inv_perm } => inv_perm.len(),
        }
    }

    pub(crate) const fn new_row_count(&self) -> usize {
        match self {
            Self::Insert { count, old_rows, .. } => old_rows.saturating_add(*count),
            Self::Permute { inv_perm } => inv_perm.len(),
            Self::Delete { deleted_rows_sorted, old_rows } => old_rows.saturating_sub(deleted_rows_sorted.len()),
        }
    }

    pub(crate) fn map_row(&self, old_row: usize) -> Option<usize> {
        match self {
            Self::Insert { start_row, count, .. } => {
                if old_row >= *start_row {
                    old_row.checked_add(*count)
                } else {
                    Some(old_row)
                }
            }
            Self::Permute { inv_perm } => inv_perm.get(old_row).copied(),
            Self::Delete { deleted_rows_sorted, .. } => match deleted_rows_sorted.binary_search(&old_row) {
                Ok(_) => None,
                Err(before) => Some(old_row.saturating_sub(before)),
            },
        }
    }

    /// Map an inclusive row window `[start_row..=end_row]` when it remains a contiguous block of
    /// identical length after the row edit; returns `None` if the edit splits or scatters the window.
    pub(crate) fn map_contiguous_range(&self, start_row: usize, end_row: usize) -> Option<(usize, usize)> {
        if start_row > end_row {
            return None;
        }
        match self {
            Self::Insert { start_row: at_row, count, .. } => {
                if *at_row <= start_row {
                    Some((start_row.checked_add(*count)?, end_row.checked_add(*count)?))
                } else if *at_row > end_row {
                    Some((start_row, end_row))
                } else {
                    None
                }
            }
            Self::Permute { inv_perm } => {
                let mut min_new = usize::MAX;
                let mut max_new = 0_usize;
                for r in start_row..=end_row {
                    let mapped = if r < inv_perm.len() { *inv_perm.get(r)? } else { r };
                    min_new = min_new.min(mapped);
                    max_new = max_new.max(mapped);
                }
                if max_new.saturating_sub(min_new) == end_row.saturating_sub(start_row) { Some((min_new, max_new)) } else { None }
            }
            Self::Delete { deleted_rows_sorted, .. } => {
                let before_start = deleted_rows_sorted.partition_point(|&r| r < start_row);
                if deleted_rows_sorted.get(before_start).is_some_and(|&r| r <= end_row) {
                    return None;
                }
                Some((start_row.saturating_sub(before_start), end_row.saturating_sub(before_start)))
            }
        }
    }
}

/// Resolve which factorial factor `mult` targets (matching `stats-anova` factor-0-first resolution).
pub(super) fn resolve_factorial_multiplicity_target_factor(
    mult: &MultiplicitySpec,
    control_factor: Option<usize>,
    radices: &[usize],
) -> Option<usize> {
    let indices: Vec<usize> = match &mult.method {
        MultiplicityMethod::Dunnett { control_column } => vec![*control_column],
        _ => {
            if let Some(ctrl) = mult.control_column {
                vec![ctrl]
            } else if let Some(pairs) = &mult.selected_pairs {
                if pairs.is_empty() {
                    return None;
                }
                pairs.iter().flat_map(|&(a, b)| [a, b]).collect()
            } else {
                return None;
            }
        }
    };
    if let Some(target_f) = control_factor {
        return (target_f < radices.len()).then_some(target_f);
    }
    radices.iter().enumerate().find_map(|(f_idx, &len)| (len >= 2 && indices.iter().all(|&i| i < len)).then_some(f_idx))
}

fn row_label_desc(row_titles: &[String], row: usize) -> String {
    let one_based = row.saturating_add(1);
    match row_titles.get(row).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(title) => format!("row `{title}` (row {one_based})"),
        None => format!("row {one_based}"),
    }
}

fn remap_multiplicity_indices(
    mult: &mut MultiplicitySpec,
    map_idx: impl Fn(usize) -> Option<usize>,
    is_delete: bool,
    row_titles: &[String],
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    if let MultiplicityMethod::Dunnett { control_column } = &mut mult.method {
        match map_idx(*control_column) {
            Some(mapped) => *control_column = mapped,
            None if is_delete => {
                let old = *control_column;
                *control_column = POISON_COL_SENTINEL;
                warnings.push(format!(
                    "Result sheet `{sheet_title}`: Dunnett control {} was deleted; update comparison settings to recalculate",
                    row_label_desc(row_titles, old)
                ));
            }
            None => {}
        }
    }
    if let Some(ctrl) = mult.control_column {
        match map_idx(ctrl) {
            Some(mapped) => mult.control_column = Some(mapped),
            None if is_delete => {
                mult.control_column = Some(POISON_COL_SENTINEL);
                warnings.push(format!(
                    "Result sheet `{sheet_title}`: control {} was deleted; update comparison settings to recalculate",
                    row_label_desc(row_titles, ctrl)
                ));
            }
            None => {}
        }
    }
    if let Some(pairs) = &mut mult.selected_pairs {
        if is_delete {
            let mut deleted = Vec::new();
            for (a, b) in pairs.iter_mut() {
                match map_idx(*a) {
                    Some(na) => *a = na,
                    None => {
                        deleted.push(row_label_desc(row_titles, *a));
                        *a = POISON_COL_SENTINEL;
                    }
                }
                match map_idx(*b) {
                    Some(nb) => *b = nb,
                    None => {
                        deleted.push(row_label_desc(row_titles, *b));
                        *b = POISON_COL_SENTINEL;
                    }
                }
            }
            if !deleted.is_empty() {
                warnings.push(format!("Result sheet `{sheet_title}`: deleted {} referenced by multiplicity selected_pairs", deleted.join(", ")));
            }
        } else {
            for (a, b) in pairs.iter_mut() {
                if let Some(na) = map_idx(*a) {
                    *a = na;
                }
                if let Some(nb) = map_idx(*b) {
                    *b = nb;
                }
            }
        }
    }
}

fn transform_preserves_row_indices(rs: &ResultSheet) -> bool {
    match &rs.analysis.kind {
        AnalysisKind::Transform(spec) => match spec {
            TransformAnalysisSpec::Math { pharmacology_preset, .. } => pharmacology_preset.is_none(),
            TransformAnalysisSpec::Normalize { .. } | TransformAnalysisSpec::RemoveBaseline { .. } => true,
            TransformAnalysisSpec::PruneRows { .. }
            | TransformAnalysisSpec::RandomSample { .. }
            | TransformAnalysisSpec::SelectAndTransform { .. }
            | TransformAnalysisSpec::Transpose { .. }
            | TransformAnalysisSpec::Simulate { .. } => false,
        },
        AnalysisKind::FractionOfTotal(_) | AnalysisKind::RowStatistics(_) | AnalysisKind::OutlierDetection(_) => true,
        _ => false,
    }
}

fn result_sheet_output_shape(rs: &ResultSheet, fallback_kind: TableKind, fallback_cols: usize) -> (TableKind, usize) {
    match &rs.analyzable_data {
        Some(ds) => (ds.kind(), ds.archetype.column_count()),
        None => (fallback_kind, fallback_cols),
    }
}

fn sheet_has_downstream_dependents_with_row_state(doc: &ProjectDocument, sheet_id: &SheetId) -> bool {
    doc.graph_sheets.iter().any(|gs| {
        !gs.spec.point_overrides.is_empty()
            && (gs.spec.primary_source_sheet_id == *sheet_id || gs.spec.series.iter().any(|s| s.source_sheet_id == *sheet_id))
    }) || doc.result_sheets.iter().any(|rs| !rs.is_imported() && !rs.frozen && rs.analysis.source_sheet_id.as_ref() == Some(sheet_id))
        || doc.layout_sheets.iter().any(|ls| {
            ls.spec.items.iter().any(|item| {
                matches!(item, LayoutItem::LiveTable { source_sheet_id, selected_rows: Some(rows), .. } if source_sheet_id == sheet_id && !rows.is_empty())
            })
        })
}

/// Remap `LayoutItem::LiveTable::selected_rows` bound directly to data sheet (or genuinely
/// tab-less analyzable result sheet with `tab_id: None`) `target_sheet_id` across structural row
/// edits (`F9`, `F35`, `F50`).
pub(crate) fn remap_layout_live_tables_for_row_edit(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    has_source_override: bool,
    row_map: &RowMap,
    warnings: &mut Vec<String>,
) {
    let is_data_sheet = doc.data_sheet(target_sheet_id).is_some();
    let targets_data_rows = is_data_sheet
        || doc
            .result_sheet(target_sheet_id)
            .is_some_and(|rs| rs.tabs.is_empty() && rs.scalars.is_empty() && (has_source_override || rs.analyzable_data.is_some()));
    if !targets_data_rows {
        return;
    }
    let is_delete = matches!(row_map, RowMap::Delete { .. });
    for ls in &mut doc.layout_sheets {
        let lid = ls.id.clone();
        for item in &mut ls.spec.items {
            let LayoutItem::LiveTable { id: item_id, source_sheet_id, tab_id, selected_rows: Some(rows), .. } = item else {
                continue;
            };
            if source_sheet_id != target_sheet_id || rows.is_empty() || (!is_data_sheet && tab_id.is_some()) {
                continue;
            }
            let before = rows.len();
            let mut mapped = Vec::with_capacity(before);
            for &r in rows.iter() {
                if let Some(nr) = row_map.map_row(r) {
                    mapped.push(nr);
                }
            }
            if is_delete && mapped.len() < before {
                warnings.push(format!(
                    "Layout `{lid}` live table `{item_id}` dropped {} row selection(s) referencing deleted row(s) of `{target_sheet_id}`",
                    before - mapped.len()
                ));
            }
            *rows = mapped;
        }
    }
}

fn table_row_is_blank_for_baseline(arch: &TableArchetype, r: usize) -> bool {
    let ds_row_blank = |ds: &curvebook_doc::DataSetColumn| ds.cells.get(r).is_none_or(|row| row.iter().all(curvebook_doc::Cell::is_empty));
    match arch {
        TableArchetype::Xy(t) => {
            t.x_cells.get(r).is_none_or(|row| row.iter().all(curvebook_doc::Cell::is_empty)) && t.data_sets.iter().all(ds_row_blank)
        }
        TableArchetype::Column(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::Grouped(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::Contingency(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::MultipleVariables(t) => t.variables.iter().all(|v| v.cells.get(r).is_none_or(curvebook_doc::Cell::is_empty)),
        TableArchetype::Survival(t) => t.times.get(r).is_none_or(curvebook_doc::Cell::is_empty) && t.cohorts.iter().all(ds_row_blank),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::Nested(t) => t.groups.iter().all(|g| g.cells.get(r).is_none_or(|row| row.iter().all(curvebook_doc::Cell::is_empty))),
    }
}

fn boundary_baseline_window_broken(
    doc: &ProjectDocument,
    root_sheet_id: &SheetId,
    sheet_id: &SheetId,
    row_map: &RowMap,
    first_k: usize,
    last_k: usize,
) -> bool {
    if first_k == 0 && last_k == 0 {
        return false;
    }
    if let RowMap::Insert { start_row, count, .. } = *row_map {
        let Some(arch) = doc.resolve_source_data_sheet(root_sheet_id).map(|ds| &ds.archetype) else {
            return false;
        };
        let inserted_end = start_row.saturating_add(count).min(arch.row_count());
        if (start_row..inserted_end).all(|r| table_row_is_blank_for_baseline(arch, r)) {
            return false;
        }
        let after: Vec<usize> = (0..arch.row_count()).filter(|&r| !table_row_is_blank_for_baseline(arch, r)).collect();
        let before: Vec<usize> = after.iter().copied().filter(|&r| r < start_row || r >= inserted_end).collect();
        if before.is_empty() {
            return false;
        }
        let fk = first_k.min(before.len());
        let lk = last_k.min(before.len());
        let first_changed = fk > 0 && after.get(..fk) != before.get(..fk);
        let last_changed = lk > 0 && after.get(after.len().saturating_sub(lk)..) != before.get(before.len().saturating_sub(lk)..);
        return first_changed || last_changed;
    }
    let Some(arch) = doc.resolve_source_data_sheet(sheet_id).map(|ds| &ds.archetype) else {
        return false;
    };
    let old_rows = row_map.old_row_count().min(arch.row_count());
    let non_blank: Vec<usize> = (0..old_rows).filter(|&r| !table_row_is_blank_for_baseline(arch, r)).collect();
    let total = non_blank.len();
    if total == 0 {
        return false;
    }
    let fk = first_k.min(total);
    let lk = last_k.min(total);
    let (Some(first_win), Some(last_win)) = (non_blank.get(..fk), non_blank.get(total.saturating_sub(lk)..)) else {
        return false;
    };
    match row_map {
        RowMap::Insert { .. } => false,
        RowMap::Delete { .. } => first_win.iter().chain(last_win).any(|&r| row_map.map_row(r).is_none()),
        RowMap::Permute { .. } => {
            let mut new_non_blank: Vec<usize> = non_blank.iter().filter_map(|&r| row_map.map_row(r)).collect();
            new_non_blank.sort_unstable();
            if new_non_blank.len() != total {
                return true;
            }
            let (Some(new_first), Some(new_last)) = (new_non_blank.get(..fk), new_non_blank.get(total.saturating_sub(lk)..)) else {
                return true;
            };
            let mut mapped_first: Vec<usize> = first_win.iter().filter_map(|&r| row_map.map_row(r)).collect();
            mapped_first.sort_unstable();
            let mut mapped_last: Vec<usize> = last_win.iter().filter_map(|&r| row_map.map_row(r)).collect();
            mapped_last.sort_unstable();
            (fk > 0 && mapped_first.as_slice() != new_first) || (lk > 0 && mapped_last.as_slice() != new_last)
        }
    }
}

/// Verify that a row edit on `root_sheet_id` does not break any contiguous `RowRangeMean`,
/// boundary (`FirstAndLastLinear`, `OlsLinearWithX`) baseline window, or `Normalize`
/// `FirstRow`/`LastRow` anchor on directly or transitively dependent analyses (`CB-1640`, `F51`, `F63`).
pub(crate) fn validate_row_edit_preserves_analysis_windows(
    doc: &ProjectDocument,
    root_sheet_id: &SheetId,
    row_map: &RowMap,
) -> Result<(), EngineError> {
    let mut visited: HashSet<SheetId> = HashSet::new();
    let mut queue: VecDeque<SheetId> = VecDeque::new();
    queue.push_back(root_sheet_id.clone());
    visited.insert(root_sheet_id.clone());

    while let Some(curr_id) = queue.pop_front() {
        for rs in &doc.result_sheets {
            if rs.is_imported() || rs.analysis.source_sheet_id.as_ref() != Some(&curr_id) {
                continue;
            }
            if let AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_kind: Some(bk), .. }) = &rs.analysis.kind {
                match bk {
                    BaselineKind::RowRangeMean { start_row, end_row } if row_map.map_contiguous_range(*start_row, *end_row).is_none() => {
                        return Err(EngineError::with_code(
                            ErrorCode::Conflict,
                            format!(
                                "row edit on `{root_sheet_id}` would split baseline removal window rows {start_row}..={end_row} on result sheet `{}`",
                                rs.id
                            ),
                        )
                        .with_remediation("Update or remove the RowRangeMean baseline analysis before reordering or splitting its baseline rows."));
                    }
                    BaselineKind::FirstAndLastLinear { first_k, last_k }
                        if boundary_baseline_window_broken(doc, root_sheet_id, &curr_id, row_map, *first_k, *last_k) =>
                    {
                        return Err(EngineError::with_code(
                            ErrorCode::Conflict,
                            format!(
                                "row edit on `{root_sheet_id}` would change FirstAndLastLinear baseline boundary rows (first {first_k}, last {last_k}) on result sheet `{}`",
                                rs.id
                            ),
                        )
                        .with_remediation("Update or remove the FirstAndLastLinear baseline analysis before reordering or deleting its boundary rows."));
                    }
                    BaselineKind::OlsLinearWithX { first_k, last_k }
                        if boundary_baseline_window_broken(doc, root_sheet_id, &curr_id, row_map, *first_k, *last_k) =>
                    {
                        return Err(EngineError::with_code(
                            ErrorCode::Conflict,
                            format!(
                                "row edit on `{root_sheet_id}` would change OlsLinearWithX baseline boundary rows (first {first_k}, last {last_k}) on result sheet `{}`",
                                rs.id
                            ),
                        )
                        .with_remediation("Update or remove the OlsLinearWithX baseline analysis before reordering or deleting its boundary rows."));
                    }
                    _ => {}
                }
            }
            if let AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) = &rs.analysis.kind {
                let first_k = usize::from(matches!(zero_anchor, NormalizeAnchor::FirstRow) || matches!(hundred_anchor, NormalizeAnchor::FirstRow));
                let last_k = usize::from(matches!(zero_anchor, NormalizeAnchor::LastRow) || matches!(hundred_anchor, NormalizeAnchor::LastRow));
                if (first_k > 0 || last_k > 0) && boundary_baseline_window_broken(doc, root_sheet_id, &curr_id, row_map, first_k, last_k) {
                    return Err(EngineError::with_code(
                        ErrorCode::Conflict,
                        format!("row edit on `{root_sheet_id}` would change Normalize FirstRow/LastRow anchor row on result sheet `{}`", rs.id),
                    )
                    .with_remediation(
                        "Update or remove the FirstRow/LastRow Normalize analysis before reordering, inserting, or deleting its anchor rows.",
                    ));
                }
            }
            if !rs.frozen && transform_preserves_row_indices(rs) && visited.insert(rs.id.clone()) {
                queue.push_back(rs.id.clone());
            }
        }
    }
    Ok(())
}

/// Map one categorical `group_a`/`group_b` index of a Grouped comparison bracket (`cells: None`)
/// across a row edit (`F49`, `F52`, `F65`), matching the marginal-mean, simple-effect, and subsetted
/// cell indexing emitted by `stats-anova` (`factorial_families.rs` & `remap_graph.rs`).
fn map_grouped_bracket_group_for_row_edit(idx: usize, rs: Option<&ResultSheet>, curr_cols: usize, row_map: &RowMap) -> Option<usize> {
    let old_rows = row_map.old_row_count();
    let new_rows = row_map.new_row_count();
    let n_cols = rs.and_then(|r| (!r.analysis.selected_data_sets.is_empty()).then_some(r.analysis.selected_data_sets.len())).unwrap_or(curr_cols);
    let map_simple_row_within_col = |offset: usize, base_old: usize, base_new: usize| -> Option<usize> {
        let rel = offset.checked_sub(base_old)?;
        let slice = rel.checked_div(old_rows)?;
        let row = rel.checked_rem(old_rows)?;
        if slice >= n_cols {
            return None;
        }
        let nr = row_map.map_row(row)?;
        base_new.checked_add(slice.checked_mul(new_rows)?)?.checked_add(nr)
    };
    let map_simple_col_within_row = |offset: usize, base_old: usize, base_new: usize| -> Option<usize> {
        let rel = offset.checked_sub(base_old)?;
        let row = rel.checked_div(n_cols)?;
        let col = rel.checked_rem(n_cols)?;
        if row >= old_rows {
            return None;
        }
        let nr = row_map.map_row(row)?;
        base_new.checked_add(nr.checked_mul(n_cols)?)?.checked_add(col)
    };
    match rs.map(|r| &r.analysis.kind) {
        Some(AnalysisKind::FactorialAnova(fac)) if fac.multifactor_columns.is_empty() && fac.response_column.is_none() => {
            if !fac.three_way {
                if fac.comparison_family_mode == FactorialComparisonFamilyMode::Standard {
                    let target_f = resolve_factorial_multiplicity_target_factor(&fac.multiplicity, fac.control_factor, &[old_rows, n_cols])
                        .or(fac.all_pairs_factor);
                    match target_f {
                        Some(1) if idx < n_cols => Some(idx),
                        Some(1) => map_simple_col_within_row(idx, n_cols, n_cols),
                        Some(0) if idx < old_rows => row_map.map_row(idx),
                        Some(0) => map_simple_row_within_col(idx, old_rows, new_rows),
                        _ if idx < old_rows => row_map.map_row(idx),
                        _ if idx < old_rows.saturating_add(n_cols) => new_rows.checked_add(idx.saturating_sub(old_rows)),
                        _ => {
                            let base_a_old = old_rows.saturating_add(n_cols);
                            let base_a_new = new_rows.saturating_add(n_cols);
                            let base_b_old = base_a_old.saturating_add(n_cols.saturating_mul(old_rows));
                            let base_b_new = base_a_new.saturating_add(n_cols.saturating_mul(new_rows));
                            if idx < base_b_old {
                                map_simple_row_within_col(idx, base_a_old, base_a_new)
                            } else {
                                map_simple_col_within_row(idx, base_b_old, base_b_new)
                            }
                        }
                    }
                } else if let (Some(row), Some(col)) = (idx.checked_div(n_cols), idx.checked_rem(n_cols)) {
                    row_map.map_row(row).and_then(|nr| nr.checked_mul(n_cols)?.checked_add(col))
                } else {
                    Some(idx)
                }
            } else if fac.comparison_family_mode == FactorialComparisonFamilyMode::Standard {
                let target_f =
                    resolve_factorial_multiplicity_target_factor(&fac.multiplicity, fac.control_factor, &[2, 2, old_rows]).or(fac.all_pairs_factor);
                match target_f {
                    Some(0 | 1) => Some(idx),
                    Some(2) if idx < old_rows => row_map.map_row(idx),
                    Some(2) => None,
                    _ if idx < 4 => Some(idx),
                    _ if idx < 4_usize.saturating_add(old_rows) => row_map.map_row(idx - 4).and_then(|nr| nr.checked_add(4)),
                    _ => (old_rows == new_rows).then_some(idx),
                }
            } else if let (Some(col), Some(row)) = (idx.checked_div(old_rows), idx.checked_rem(old_rows)) {
                row_map.map_row(row).and_then(|nr| col.checked_mul(new_rows)?.checked_add(nr))
            } else {
                Some(idx)
            }
        }
        None if idx < old_rows => row_map.map_row(idx),
        _ => Some(idx),
    }
}

/// Move the table cells and row-factor group indices named by brackets and results on
/// `target_sheet_id` with their rows (`F8`, `F49`).
///
/// A frozen result keeps its numbers but still names cells/rows of the live table, so it moves too.
/// Matches each bracket by its `result_sheet_id`'s `source_sheet_id` (not only the graph's
/// `primary_source_sheet_id`, `F8`). When rows are deleted, brackets or compared cells referencing
/// a deleted row are dropped.
fn remap_compared_cells_for_row_edit(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    curr_cols: usize,
    row_map: &RowMap,
    warnings: &mut Vec<String>,
) {
    let is_delete = matches!(row_map, RowMap::Delete { .. });
    let owned_results: HashSet<SheetId> =
        doc.result_sheets.iter().filter(|rs| rs.analysis.source_sheet_id.as_ref() == Some(target_sheet_id)).map(|rs| rs.id.clone()).collect();
    let known_results: HashSet<SheetId> = doc.result_sheets.iter().map(|rs| rs.id.clone()).collect();
    let result_sheets = &doc.result_sheets;
    for gs in &mut doc.graph_sheets {
        let primary_matches = gs.spec.primary_source_sheet_id == *target_sheet_id;
        let bracket_belongs = |res_id: &SheetId| owned_results.contains(res_id) || (primary_matches && !known_results.contains(res_id));
        if is_delete {
            let before = gs.spec.comparisons.len();
            gs.spec.comparisons.retain_mut(|b| {
                if !bracket_belongs(&b.result_sheet_id) {
                    return true;
                }
                if let Some(cells) = b.cells.as_mut() {
                    for cell in cells.iter_mut() {
                        let Some(row) = row_map.map_row(cell.row) else { return false };
                        cell.row = row;
                    }
                    return true;
                }
                let rs = result_sheets.iter().find(|r| r.id == b.result_sheet_id);
                let (Some(ga), Some(gb)) = (
                    map_grouped_bracket_group_for_row_edit(b.group_a, rs, curr_cols, row_map),
                    map_grouped_bracket_group_for_row_edit(b.group_b, rs, curr_cols, row_map),
                ) else {
                    return false;
                };
                b.group_a = ga;
                b.group_b = gb;
                true
            });
            if gs.spec.comparisons.len() < before {
                warnings.push(format!(
                    "Graph `{}` dropped {} comparison bracket(s) referencing deleted row(s)",
                    gs.id,
                    before - gs.spec.comparisons.len()
                ));
            }
        } else {
            for b in &mut gs.spec.comparisons {
                if !bracket_belongs(&b.result_sheet_id) {
                    continue;
                }
                if let Some(cells) = b.cells.as_mut() {
                    for cell in cells.iter_mut() {
                        if let Some(row) = row_map.map_row(cell.row) {
                            cell.row = row;
                        }
                    }
                } else {
                    let rs = result_sheets.iter().find(|r| r.id == b.result_sheet_id);
                    if let Some(ga) = map_grouped_bracket_group_for_row_edit(b.group_a, rs, curr_cols, row_map) {
                        b.group_a = ga;
                    }
                    if let Some(gb) = map_grouped_bracket_group_for_row_edit(b.group_b, rs, curr_cols, row_map) {
                        b.group_b = gb;
                    }
                }
            }
        }
    }
    for rs in doc.result_sheets.iter_mut().filter(|rs| rs.analysis.source_sheet_id.as_ref() == Some(target_sheet_id)) {
        if is_delete {
            rs.comparison_cells.retain_mut(|c| {
                let Some(row) = row_map.map_row(c.cell.row) else { return false };
                c.cell.row = row;
                true
            });
        } else {
            rs.comparison_cells.iter_mut().for_each(|c| {
                if let Some(row) = row_map.map_row(c.cell.row) {
                    c.cell.row = row;
                }
            });
        }
        if rs.frozen && rs.comparison_cells.is_empty() && !rs.pairwise_comparisons.is_empty() {
            let mut pairs = std::mem::take(&mut rs.pairwise_comparisons);
            for pair in &mut pairs {
                pair.group_a = map_grouped_bracket_group_for_row_edit(pair.group_a, Some(rs), curr_cols, row_map).unwrap_or(POISON_COL_SENTINEL);
                pair.group_b = map_grouped_bracket_group_for_row_edit(pair.group_b, Some(rs), curr_cols, row_map).unwrap_or(POISON_COL_SENTINEL);
            }
            rs.pairwise_comparisons = pairs;
        }
    }
}

/// Preselected cell pairs of the factorial results built on `root_sheet_id` or on copies that keep
/// its shape, before an edit.
pub(crate) struct PreselectedCells {
    shape: (usize, usize),
    pairs: Vec<(SheetId, Vec<(usize, usize)>)>,
}

impl PreselectedCells {
    pub(crate) fn capture(doc: &ProjectDocument, root_sheet_id: &SheetId) -> Option<Self> {
        let archetype = &doc.data_sheet(root_sheet_id).filter(|ds| ds.kind() == TableKind::Grouped)?.archetype;
        let shape = (archetype.row_count(), archetype.column_count());
        let pairs: Vec<_> = doc
            .result_sheets
            .iter()
            .filter(|rs| !rs.is_imported() && follows_shape_of(doc, rs, root_sheet_id))
            .filter_map(|rs| match &rs.analysis.kind {
                AnalysisKind::FactorialAnova(spec) if !spec.preselected_pairs.is_empty() => Some((rs.id.clone(), spec.preselected_pairs.clone())),
                _ => None,
            })
            .collect();
        (!pairs.is_empty()).then_some(Self { shape, pairs })
    }

    /// Renumber the pairs for a table that grew or shrank at its end. Pairs already moved by the edit are
    /// left alone. A cell that is gone gets a number that no table has, so the analysis fails instead of
    /// comparing another cell.
    pub(crate) fn follow_size_change(before_edit: Option<Self>, doc: &mut ProjectDocument, root_sheet_id: &SheetId) {
        Self::follow_size_change_impl(before_edit, doc, root_sheet_id, false);
    }

    /// Renumber pairs after `table.importCsv`; when `replaced` is true, two-way `preselected_pairs`
    /// were already remapped by unique column title (`F25`), so only `three_way` row-width changes
    /// are adjusted here.
    pub(crate) fn follow_size_change_after_import(before_edit: Option<Self>, doc: &mut ProjectDocument, root_sheet_id: &SheetId, replaced: bool) {
        Self::follow_size_change_impl(before_edit, doc, root_sheet_id, replaced);
    }

    fn follow_size_change_impl(before_edit: Option<Self>, doc: &mut ProjectDocument, root_sheet_id: &SheetId, only_three_way: bool) {
        let Some(Self { shape, pairs }) = before_edit else {
            return;
        };
        let Some(new_shape) = doc.data_sheet(root_sheet_id).map(|ds| (ds.archetype.row_count(), ds.archetype.column_count())) else {
            return;
        };
        for (id, before) in pairs {
            let Some(AnalysisKind::FactorialAnova(spec)) = doc.result_sheets.iter_mut().find(|rs| rs.id == id).map(|rs| &mut rs.analysis.kind) else {
                continue;
            };
            if only_three_way && !spec.three_way {
                continue;
            }
            let (old_width, new_width) = if spec.three_way { (shape.0, new_shape.0) } else { (shape.1, new_shape.1) };
            if spec.preselected_pairs != before || new_width == old_width {
                continue;
            }
            for cell in spec.preselected_pairs.iter_mut().flat_map(|(a, b)| [a, b]) {
                if let (Some(outer), Some(inner)) = (cell.checked_div(old_width), cell.checked_rem(old_width)) {
                    let moved = outer.checked_mul(new_width).and_then(|base| base.checked_add(inner));
                    *cell = moved.filter(|_| inner < new_width).unwrap_or(MAX_SHEET_CELLS);
                }
            }
        }
    }
}

/// `rs` reads `root_sheet_id` directly or through transformed copies with the same rows.
fn follows_shape_of(doc: &ProjectDocument, rs: &ResultSheet, root_sheet_id: &SheetId) -> bool {
    let mut visited: HashSet<&SheetId> = HashSet::new();
    let mut source = rs.analysis.source_sheet_id.as_ref();
    while let Some(id) = source {
        if id == root_sheet_id {
            return true;
        }
        if !visited.insert(id) {
            return false;
        }
        source = doc
            .result_sheet(id)
            .filter(|parent| !parent.frozen && transform_preserves_row_indices(parent))
            .and_then(|parent| parent.analysis.source_sheet_id.as_ref());
    }
    false
}

fn remap_eliminated_outlier_rows(rs: &mut ResultSheet, sheet_id: &SheetId, row_map: &RowMap) {
    if matches!(row_map, RowMap::Delete { .. }) {
        rs.eliminated_outliers.retain_mut(|outlier| {
            if outlier.sheet_id != *sheet_id {
                return true;
            }
            let Some(new_row) = row_map.map_row(outlier.row) else { return false };
            outlier.row = new_row;
            true
        });
    } else {
        for outlier in rs.eliminated_outliers.iter_mut().filter(|o| o.sheet_id == *sheet_id) {
            if let Some(new_row) = row_map.map_row(outlier.row) {
                outlier.row = new_row;
            }
        }
    }
}

fn remap_grouped_preselected_pairs_for_row_edit(
    preselected_pairs: &mut [(usize, usize)],
    map_flat: impl Fn(usize) -> Option<usize>,
    is_delete: bool,
    rs_title: &str,
    warnings: &mut Vec<String>,
) {
    if is_delete {
        let mut invalidated = 0_usize;
        for (a, b) in preselected_pairs {
            match map_flat(*a) {
                Some(na) => *a = na,
                None => {
                    *a = MAX_SHEET_CELLS;
                    invalidated = invalidated.saturating_add(1);
                }
            }
            match map_flat(*b) {
                Some(nb) => *b = nb,
                None => {
                    *b = MAX_SHEET_CELLS;
                    invalidated = invalidated.saturating_add(1);
                }
            }
        }
        if invalidated > 0 {
            warnings.push(format!(
                "Result sheet `{rs_title}`: {invalidated} preselected cell reference(s) pointed to deleted row(s); update preselected pairs to recalculate"
            ));
        }
    } else {
        for (a, b) in preselected_pairs {
            if let Some(na) = map_flat(*a) {
                *a = na;
            }
            if let Some(nb) = map_flat(*b) {
                *b = nb;
            }
        }
    }
}

fn remap_factorial_anova_for_row_edit(
    spec: &mut curvebook_doc::FactorialAnovaSpec,
    curr_cols: usize,
    row_map: &RowMap,
    row_titles: &[String],
    rs_title: &str,
    warnings: &mut Vec<String>,
) {
    let is_mv = !spec.multifactor_columns.is_empty() || spec.response_column.is_some();
    if is_mv {
        return;
    }
    let old_rows = row_map.old_row_count();
    let new_rows = row_map.new_row_count();
    let is_delete = matches!(row_map, RowMap::Delete { .. });
    if !spec.three_way {
        let radices = [old_rows, curr_cols];
        let target_f = resolve_factorial_multiplicity_target_factor(&spec.multiplicity, spec.control_factor, &radices);
        if target_f == Some(0) {
            remap_multiplicity_indices(&mut spec.multiplicity, |r| row_map.map_row(r), is_delete, row_titles, rs_title, warnings);
        } else if target_f == Some(1) && spec.control_factor.is_none() && old_rows < 2 && new_rows >= 2 {
            spec.control_factor = Some(1);
        }
        if !spec.preselected_pairs.is_empty() && curr_cols > 0 {
            remap_grouped_preselected_pairs_for_row_edit(
                &mut spec.preselected_pairs,
                |flat| row_map.map_row(flat / curr_cols).and_then(|nr| nr.checked_mul(curr_cols)?.checked_add(flat % curr_cols)),
                is_delete,
                rs_title,
                warnings,
            );
        }
    } else {
        let radices = [2, 2, old_rows];
        let target_f = resolve_factorial_multiplicity_target_factor(&spec.multiplicity, spec.control_factor, &radices);
        if target_f == Some(2) {
            remap_multiplicity_indices(&mut spec.multiplicity, |r| row_map.map_row(r), is_delete, row_titles, rs_title, warnings);
        }
        if !spec.preselected_pairs.is_empty() && old_rows > 0 {
            remap_grouped_preselected_pairs_for_row_edit(
                &mut spec.preselected_pairs,
                |flat| row_map.map_row(flat % old_rows).and_then(|nr| (flat / old_rows).checked_mul(new_rows)?.checked_add(nr)),
                is_delete,
                rs_title,
                warnings,
            );
        }
    }
}

/// Remap row-indexed analysis settings (`RemoveBaseline::RowRangeMean`, Grouped `FactorialAnova`
/// row multiplicity & `preselected_pairs`, `Contingency::nnt_treatment_row`, `eliminated_outliers`),
/// layout `LiveTable` row selections, and graph point overrides / Grouped comparison brackets
/// across direct and row-preserving downstream transform chains (`CB-1640`, `CB-1642`, `F6`, `F8`, `F9`).
pub(crate) fn remap_dependents_for_row_edit(
    doc: &mut ProjectDocument,
    root_sheet_id: &SheetId,
    row_map: &RowMap,
    warnings: &mut Vec<String>,
) -> Result<(), EngineError> {
    remap_dependents_for_row_edit_with_source(doc, root_sheet_id, None, row_map, warnings)
}

/// Variant of [`remap_dependents_for_row_edit`] accepting explicit `(kind, col_count, row_titles)`
/// metadata for `root_sheet_id` when its `analyzable_data` is temporarily detached during pivot
/// recalculation (`F33`).
pub(crate) fn remap_dependents_for_row_edit_with_source(
    doc: &mut ProjectDocument,
    root_sheet_id: &SheetId,
    root_meta: Option<(TableKind, usize, Vec<String>)>,
    row_map: &RowMap,
    warnings: &mut Vec<String>,
) -> Result<(), EngineError> {
    validate_row_edit_preserves_analysis_windows(doc, root_sheet_id, row_map)?;
    let has_root_override = root_meta.is_some();
    let Some((root_kind, root_cols, root_row_titles)) = root_meta.or_else(|| {
        doc.resolve_source_data_sheet(root_sheet_id).map(|ds| (ds.kind(), ds.archetype.column_count(), ds.archetype.row_titles().to_vec()))
    }) else {
        return Ok(());
    };

    let new_rows = row_map.new_row_count();
    let is_delete = matches!(row_map, RowMap::Delete { .. });
    let mut visited: HashSet<SheetId> = HashSet::from([root_sheet_id.clone()]);
    let mut queue: VecDeque<(SheetId, TableKind, usize)> = VecDeque::from([(root_sheet_id.clone(), root_kind, root_cols)]);

    while let Some((curr_id, curr_kind, curr_cols)) = queue.pop_front() {
        let is_root = curr_id == *root_sheet_id;
        let curr_row_titles: Vec<String> = if is_root {
            root_row_titles.clone()
        } else {
            doc.resolve_source_data_sheet(&curr_id).map(|ds| ds.archetype.row_titles().to_vec()).unwrap_or_default()
        };
        match row_map {
            RowMap::Insert { start_row, count, .. } => shift_point_overrides_on_insert_rows(doc, &curr_id, *start_row, *count),
            RowMap::Permute { inv_perm } => remap_point_overrides_on_permute_rows(doc, &curr_id, inv_perm),
            RowMap::Delete { deleted_rows_sorted, .. } => remap_point_overrides_on_delete_rows(doc, &curr_id, deleted_rows_sorted),
        }
        remap_layout_live_tables_for_row_edit(doc, &curr_id, is_root && has_root_override, row_map, warnings);
        if curr_kind == TableKind::Grouped {
            remap_compared_cells_for_row_edit(doc, &curr_id, curr_cols, row_map, warnings);
        }

        let mut next_transforms: Vec<(SheetId, TableKind, usize)> = Vec::new();
        let mut transposed_children: Vec<(SheetId, TableKind, super::SourceRemapMeta)> = Vec::new();
        let mut non_preserving_children: Vec<SheetId> = Vec::new();
        for rs in &mut doc.result_sheets {
            if rs.is_imported() {
                continue;
            }
            remap_eliminated_outlier_rows(rs, &curr_id, row_map);
            if rs.analysis.source_sheet_id.as_ref() != Some(&curr_id) {
                continue;
            }
            let rs_title = rs.analysis.effective_title().to_owned();

            match &mut rs.analysis.kind {
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_kind, .. }) => {
                    if let Some(BaselineKind::RowRangeMean { start_row, end_row }) = baseline_kind.as_mut()
                        && let Some((ns, ne)) = row_map.map_contiguous_range(*start_row, *end_row)
                    {
                        *start_row = ns;
                        *end_row = ne;
                    }
                }
                AnalysisKind::FactorialAnova(spec) => {
                    if curr_kind == TableKind::Grouped {
                        let n_cols = if rs.analysis.selected_data_sets.is_empty() { curr_cols } else { rs.analysis.selected_data_sets.len() };
                        remap_factorial_anova_for_row_edit(spec, n_cols, row_map, &curr_row_titles, &rs_title, warnings);
                    }
                }
                AnalysisKind::Contingency(spec) => {
                    let nnt_active = spec.nnt_treatment_row.is_some() || spec.nnt_outcome_column.is_some() || spec.nnt_outcome_is_adverse.is_some();
                    if nnt_active {
                        let r = spec.nnt_treatment_row.unwrap_or(0);
                        match row_map.map_row(r) {
                            Some(nr) => {
                                if spec.nnt_treatment_row.is_some() || nr != 0 {
                                    spec.nnt_treatment_row = Some(nr);
                                }
                            }
                            None if is_delete => {
                                spec.nnt_treatment_row = Some(POISON_COL_SENTINEL);
                                warnings.push(format!(
                                    "Result sheet `{rs_title}`: NNT treatment {} was deleted; update NNT settings to recalculate",
                                    row_label_desc(&curr_row_titles, r)
                                ));
                            }
                            None => {}
                        }
                    }
                }
                AnalysisKind::Transform(_)
                | AnalysisKind::DescriptiveStats(_)
                | AnalysisKind::TwoGroupComparison(_)
                | AnalysisKind::OneWayAnova(_)
                | AnalysisKind::Ancova(_)
                | AnalysisKind::MultipleRowTTests(_)
                | AnalysisKind::NestedComparison(_)
                | AnalysisKind::BlandAltman(_)
                | AnalysisKind::PassingBablok(_)
                | AnalysisKind::PValueStack(_)
                | AnalysisKind::Survival(_)
                | AnalysisKind::GeneralizedLinearModel(_)
                | AnalysisKind::Multivariate(_)
                | AnalysisKind::Manova(_)
                | AnalysisKind::CompetingRisks(_)
                | AnalysisKind::CochranMantelHaenszel(_)
                | AnalysisKind::NonlinearRegression(_)
                | AnalysisKind::OutlierDetection(_)
                | AnalysisKind::RocCurve(_)
                | AnalysisKind::LinearRegression(_)
                | AnalysisKind::FitSplineLowess(_)
                | AnalysisKind::PowerAnalysis(_)
                | AnalysisKind::SimpleLogisticRegression(_)
                | AnalysisKind::LeveneTest(_)
                | AnalysisKind::AreaUnderCurve(_)
                | AnalysisKind::ImportedSnapshot(_)
                | AnalysisKind::RowStatistics(_)
                | AnalysisKind::FractionOfTotal(_)
                | AnalysisKind::CurveCalculus(_)
                | AnalysisKind::MonteCarloSimulation(_)
                | AnalysisKind::FrequencyDistribution(_) => {}
            }

            // The table of a frozen result keeps its rows, so nothing built on it moves (see `convert/mod.rs`).
            if rs.frozen {
                continue;
            }
            classify_row_edit_child(rs, curr_kind, curr_cols, &mut next_transforms, &mut transposed_children, &mut non_preserving_children);
        }

        remap_transposed_children_for_row_edit(doc, &transposed_children, row_map, new_rows, warnings);

        for (child_id, child_kind, child_cols) in next_transforms {
            if visited.insert(child_id.clone()) {
                queue.push_back((child_id, child_kind, child_cols));
            }
        }
        for child_id in non_preserving_children {
            if sheet_has_downstream_dependents_with_row_state(doc, &child_id) {
                warnings.push(format!(
                    "row-indexed settings or point formatting downstream of `{child_id}` could not be automatically remapped after editing `{root_sheet_id}`"
                ));
            }
        }
    }
    Ok(())
}

fn classify_row_edit_child(
    rs: &ResultSheet,
    curr_kind: TableKind,
    curr_cols: usize,
    next_transforms: &mut Vec<(SheetId, TableKind, usize)>,
    transposed_children: &mut Vec<(SheetId, TableKind, super::SourceRemapMeta)>,
    non_preserving_children: &mut Vec<SheetId>,
) {
    if transform_preserves_row_indices(rs) {
        let (out_kind, out_cols) = result_sheet_output_shape(rs, curr_kind, curr_cols);
        next_transforms.push((rs.id.clone(), out_kind, out_cols));
    } else if matches!(&rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::Transpose { .. }))
        && let Some(ref az) = rs.analyzable_data
    {
        transposed_children.push((rs.id.clone(), az.kind(), super::SourceRemapMeta::from_data_sheet(az)));
    } else if rs.analyzable_data.is_some() {
        non_preserving_children.push(rs.id.clone());
    }
}

fn remap_transposed_children_for_row_edit(
    doc: &mut ProjectDocument,
    transposed_children: &[(SheetId, TableKind, super::SourceRemapMeta)],
    row_map: &RowMap,
    new_rows: usize,
    warnings: &mut Vec<String>,
) {
    let is_delete = matches!(row_map, RowMap::Delete { .. });
    for (child_id, child_kind, child_meta) in transposed_children {
        let cols = match row_map {
            RowMap::Insert { start_row, count, old_rows } => {
                (0..*old_rows).map(|r| super::ColMapTarget::Exact(if r >= *start_row { r.saturating_add(*count) } else { r })).collect()
            }
            RowMap::Permute { inv_perm } => inv_perm.iter().map(|&new_r| super::ColMapTarget::Exact(new_r)).collect(),
            RowMap::Delete { deleted_rows_sorted, old_rows } => (0..*old_rows)
                .map(|r| match deleted_rows_sorted.binary_search(&r) {
                    Ok(_) => super::ColMapTarget::Unmappable,
                    Err(before) => super::ColMapTarget::Exact(r.saturating_sub(before)),
                })
                .collect(),
        };
        let col_plan = super::ConversionColPlan {
            cols,
            x_injected_at_col0: false,
            preserves_cell_shape: true,
            transposes_row_subcol: false,
            drop_stale_annotations_on_unmappable: false,
            target_table_kind: *child_kind,
            converted_col_count: new_rows,
        };
        if is_delete {
            warnings.extend(super::remap_result_and_graph_dependents_for_delete(doc, child_id, &col_plan, child_meta, None));
        } else {
            warnings.extend(super::remap_result_and_graph_dependents(doc, child_id, &col_plan, child_meta, None));
        }
    }
}
