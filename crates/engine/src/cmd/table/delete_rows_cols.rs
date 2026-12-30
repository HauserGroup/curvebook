//! Structural row and column deletion commands (`table.deleteRows`, `table.deleteColumns`).

use curvebook_doc::{
    AnalysisKind, DocError, InternalLinkKind, LinkSource, ProjectDocument, SheetId, TableArchetype, TransformAnalysisSpec, VariableRole,
    VariableSource, XColumnMode, default_column_label, validate_project_cells,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::cells::mutate_doc_data_sheet_and_recalc;
use super::convert::{self, RowMap, SourceRemapMeta};
use super::schema::{linked_region_conflict_error, normalize_range_bounds};
use super::structure::{ResultLinkColLayout, dataset_titles_for_result_link, per_row_slot_stride, result_link_dataset_col_layout};
use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input, bad_input_ptr, require_unfrozen_data_sheet_mut};
use crate::{CommandOutcome, EngineError};

/// Parameters for `table.deleteRows`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteRowsParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based starting row index for contiguous deletion (mutually exclusive with `rows`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Number of contiguous rows to delete (`>= 1`, default `1`; used with `start_row`).
    #[schemars(range(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// Zero-based row indices to delete (may be discontiguous; mutually exclusive with `start_row`/`count`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<usize>>,
}

/// Parameters for `table.deleteColumns`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteColumnsParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based single column index to delete (mutually exclusive with `cols`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Zero-based column indices to delete (may be discontiguous; mutually exclusive with `col`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<Vec<usize>>,
}

fn resolve_delete_rows_target(
    start_row: Option<usize>,
    count: Option<usize>,
    rows: Option<&[usize]>,
    existing_rows: usize,
) -> Result<Vec<usize>, EngineError> {
    if rows.is_some() && (start_row.is_some() || count.is_some()) {
        return Err(bad_input_ptr("/rows", "`rows` is mutually exclusive with `start_row` and `count`")
            .with_remediation("Provide either `start_row` (with optional `count`) OR `rows`, not both."));
    }
    if let Some(raw_rows) = rows {
        if raw_rows.is_empty() {
            return Err(bad_input_ptr("/rows", "`rows` must contain at least one row index"));
        }
        for &r in raw_rows {
            if r >= existing_rows {
                return Err(bad_input_ptr("/rows", format!("row index {r} out of range (row count {existing_rows})"))
                    .with_remediation("Supply zero-based row indices strictly less than `row_count`."));
            }
        }
        let mut sorted = raw_rows.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        return Ok(sorted);
    }
    let Some(sr) = start_row else {
        return Err(bad_input_ptr("/start_row", "provide either `start_row` (with optional `count`) or `rows`")
            .with_remediation("Specify `start_row` or a non-empty `rows` array."));
    };
    let n = count.unwrap_or(1);
    if n == 0 {
        return Err(bad_input_ptr("/count", "`count` must be >= 1"));
    }
    if sr >= existing_rows {
        return Err(bad_input_ptr("/start_row", format!("`start_row` ({sr}) out of range (row count {existing_rows})"))
            .with_remediation("Supply `start_row < row_count`."));
    }
    let end = sr.checked_add(n).ok_or_else(|| bad_input_ptr("/count", "row range overflow"))?;
    if end > existing_rows {
        return Err(bad_input_ptr("/count", format!("deleting {n} row(s) starting at {sr} exceeds row count ({existing_rows})"))
            .with_remediation("Reduce `count` so `start_row + count <= row_count`."));
    }
    Ok((sr..end).collect())
}

fn validate_inbound_links_on_delete_rows(ds: &curvebook_doc::DataSheet, deleted_rows_sorted: &[usize]) -> Result<(), EngineError> {
    for region in &ds.linked_regions {
        if region.is_empty_footprint() {
            continue;
        }
        let overlaps = match &region.owned_cells {
            Some(coords) => coords.iter().any(|c| deleted_rows_sorted.binary_search(&c.row).is_ok()),
            None => {
                let b = normalize_range_bounds(region.target_range);
                let idx = deleted_rows_sorted.partition_point(|&r| r < b.min_row);
                deleted_rows_sorted.get(idx).is_some_and(|&r| r <= b.max_row)
            }
        };
        if overlaps {
            return Err(linked_region_conflict_error(&ds.id, region, "delete rows overlapping", None));
        }
    }
    Ok(())
}

fn validate_outbound_live_links_on_delete_rows(
    doc: &ProjectDocument,
    source_sheet_id: &SheetId,
    deleted_rows_sorted: &[usize],
) -> Result<(), EngineError> {
    for other in &doc.data_sheets {
        for region in &other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &region.spec.source
                && *sheet_id == *source_sheet_id
            {
                let min_row = range.start.row.min(range.end.row);
                let max_row = range.start.row.max(range.end.row);
                let idx = deleted_rows_sorted.partition_point(|&r| r < min_row);
                if deleted_rows_sorted.get(idx).is_some_and(|&r| r <= max_row) {
                    return Err(bad_input(format!(
                        "cannot delete rows overlapping live linked source range `{}` on sheet `{}`",
                        region.id, other.id
                    ))
                    .with_remediation("Delete rows outside the linked source range, or unlink the dependent range first."));
                }
                if other.frozen && idx > 0 {
                    return Err(EngineError::from(DocError::SheetFrozen { sheet_id: other.id.clone() }));
                }
            }
        }
    }
    Ok(())
}

fn shift_outbound_live_links_on_delete_rows(doc: &mut ProjectDocument, source_sheet_id: &SheetId, row_map: &RowMap) {
    for other in &mut doc.data_sheets {
        for region in &mut other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &mut region.spec.source
                && *sheet_id == *source_sheet_id
            {
                if let Some(nr) = row_map.map_row(range.start.row) {
                    range.start.row = nr;
                }
                if let Some(nr) = row_map.map_row(range.end.row) {
                    range.end.row = nr;
                }
            }
        }
    }
}

pub(crate) fn exec_delete_rows(ctx: &mut Ctx<'_>, p: DeleteRowsParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let start_row_opt = p.start_row;
    let count_opt = p.count;
    let rows_opt = p.rows.clone();

    let (id, (deleted_desc, new_rows, materialized_x, warnings), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let cur_slots = doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots());
        let other_cells = doc.total_allocated_cells()?.saturating_sub(cur_slots);
        let (existing_rows, deleted_sorted) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let existing_rows = ds.archetype.row_count();
            let deleted_sorted = resolve_delete_rows_target(start_row_opt, count_opt, rows_opt.as_deref(), existing_rows)?;
            validate_inbound_links_on_delete_rows(ds, &deleted_sorted)?;
            let new_rows = existing_rows.saturating_sub(deleted_sorted.len());
            let shifts_surviving = deleted_sorted.first().is_some_and(|&first| first < new_rows);
            if shifts_surviving
                && let TableArchetype::Xy(xy) = &ds.archetype
                && matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. })
                && xy.x_cells.first().map_or(0, Vec::len) == 0
            {
                let next_slots = new_rows.saturating_mul(per_row_slot_stride(&ds.archetype).saturating_add(1));
                validate_project_cells(other_cells, next_slots)?;
            }
            (existing_rows, deleted_sorted)
        };
        validate_outbound_live_links_on_delete_rows(doc, id, &deleted_sorted)?;

        let mut warnings = Vec::new();
        let row_map = RowMap::Delete { deleted_rows_sorted: deleted_sorted.clone(), old_rows: existing_rows };
        convert::remap_dependents_for_row_edit(doc, id, &row_map, &mut warnings)?;
        let _ = super::sort_rows::pin_mv_entry_order_before_row_edit(doc, id, 1);

        let materialized_x = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let mat = ds.delete_rows(&deleted_sorted)?;
            ds.validate()?;
            mat
        };
        if materialized_x {
            warnings.push(format!("materialized generated X sequence into explicit Numbers column on `{id}` so surviving (X, Y) pairs stay aligned"));
        }
        shift_outbound_live_links_on_delete_rows(doc, id, &row_map);

        let new_rows = existing_rows.saturating_sub(deleted_sorted.len());
        let mut deleted_desc = deleted_sorted;
        deleted_desc.reverse();
        Ok((deleted_desc, new_rows, materialized_x, warnings))
    })?;

    Ok(recalc.outcome_with_warnings(
        "table.deleteRows",
        "deleted rows",
        json!({
            "sheet_id": id.as_str(),
            "rows_deleted": deleted_desc.len(),
            "deleted_rows": deleted_desc,
            "row_count": new_rows,
            "materialized_generated_x": materialized_x,
        }),
        warnings,
    ))
}

fn resolve_delete_cols_target(col: Option<usize>, cols: Option<&[usize]>, existing_cols: usize) -> Result<Vec<usize>, EngineError> {
    if col.is_some() && cols.is_some() {
        return Err(bad_input_ptr("/cols", "`cols` is mutually exclusive with `col`").with_remediation("Provide either `col` OR `cols`, not both."));
    }
    if let Some(raw_cols) = cols {
        if raw_cols.is_empty() {
            return Err(bad_input_ptr("/cols", "`cols` must contain at least one column index"));
        }
        for &c in raw_cols {
            if c >= existing_cols {
                return Err(bad_input_ptr("/cols", format!("column index {c} out of range (column count {existing_cols})"))
                    .with_remediation("Supply zero-based column indices strictly less than `column_count`."));
            }
        }
        let mut sorted = raw_cols.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        return Ok(sorted);
    }
    let Some(c) = col else {
        return Err(bad_input_ptr("/col", "provide either `col` or `cols`").with_remediation("Specify `col` or a non-empty `cols` array."));
    };
    if c >= existing_cols {
        return Err(bad_input_ptr("/col", format!("`col` ({c}) out of range (column count {existing_cols})"))
            .with_remediation("Supply `col < column_count`."));
    }
    Ok(vec![c])
}

fn validate_inbound_links_on_delete_cols(ds: &curvebook_doc::DataSheet, deleted_cols_sorted: &[usize]) -> Result<(), EngineError> {
    for region in &ds.linked_regions {
        if region.is_empty_footprint() {
            continue;
        }
        let overlaps = match &region.owned_cells {
            Some(coords) => coords.iter().any(|c| deleted_cols_sorted.binary_search(&c.col).is_ok()),
            None => {
                let b = normalize_range_bounds(region.target_range);
                let idx = deleted_cols_sorted.partition_point(|&c| c < b.min_cs.0);
                deleted_cols_sorted.get(idx).is_some_and(|&c| c <= b.max_cs.0)
            }
        };
        if overlaps {
            return Err(linked_region_conflict_error(&ds.id, region, "delete columns overlapping", None));
        }
    }
    Ok(())
}

fn effective_deleted_cols_for_link(
    doc: &ProjectDocument,
    source_sheet_id: &SheetId,
    deleted_cols_sorted: &[usize],
    pre_src_titles: Option<&[String]>,
    sheet_id: &SheetId,
    kind: InternalLinkKind,
    tab_id: Option<&str>,
) -> Option<Vec<usize>> {
    if kind == InternalLinkKind::DataSheet && *sheet_id == *source_sheet_id {
        return Some(deleted_cols_sorted.to_vec());
    }
    match result_link_dataset_col_layout(doc, source_sheet_id, pre_src_titles, sheet_id, kind, tab_id)? {
        ResultLinkColLayout::Direct { offset } => Some(deleted_cols_sorted.iter().map(|&c| c.saturating_add(offset)).collect()),
        ResultLinkColLayout::TerminalTabCols(map) => Some(deleted_cols_sorted.iter().filter_map(|&c| map.get(c).copied().flatten()).collect()),
    }
}

fn validate_outbound_live_links_on_delete_cols(
    doc: &ProjectDocument,
    source_sheet_id: &SheetId,
    deleted_cols_sorted: &[usize],
    pre_src_titles: Option<&[String]>,
) -> Result<(), EngineError> {
    for other in &doc.data_sheets {
        for region in &other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind, tab_id, range } = &region.spec.source {
                let Some(shifted_deleted) =
                    effective_deleted_cols_for_link(doc, source_sheet_id, deleted_cols_sorted, pre_src_titles, sheet_id, *kind, tab_id.as_deref())
                else {
                    continue;
                };
                let min_col = range.start.col.min(range.end.col);
                let max_col = range.start.col.max(range.end.col);
                let idx = shifted_deleted.partition_point(|&c| c < min_col);
                if shifted_deleted.get(idx).is_some_and(|&c| c <= max_col) {
                    return Err(bad_input(format!(
                        "cannot delete columns overlapping live linked source range `{}` on sheet `{}`",
                        region.id, other.id
                    ))
                    .with_remediation("Delete columns outside the linked source range, or unlink the dependent range first."));
                }
                if other.frozen && idx > 0 {
                    return Err(EngineError::from(DocError::SheetFrozen { sheet_id: other.id.clone() }));
                }
            }
        }
    }
    Ok(())
}

fn shift_outbound_live_links_on_delete_cols(
    doc: &mut ProjectDocument,
    source_sheet_id: &SheetId,
    deleted_cols_sorted: &[usize],
    pre_src_titles: Option<&[String]>,
) {
    let mut updates: Vec<(usize, usize, usize, usize)> = Vec::new();
    for (ds_i, other) in doc.data_sheets.iter().enumerate() {
        for (reg_i, region) in other.linked_regions.iter().enumerate() {
            if let LinkSource::InternalSheet { sheet_id, kind, tab_id, range } = &region.spec.source {
                let Some(shifted_deleted) =
                    effective_deleted_cols_for_link(doc, source_sheet_id, deleted_cols_sorted, pre_src_titles, sheet_id, *kind, tab_id.as_deref())
                else {
                    continue;
                };
                let map_col = |c: usize| -> usize {
                    match shifted_deleted.binary_search(&c) {
                        Ok(_) => c,
                        Err(before) => c.saturating_sub(before),
                    }
                };
                let ns = map_col(range.start.col);
                let ne = map_col(range.end.col);
                if ns != range.start.col || ne != range.end.col {
                    updates.push((ds_i, reg_i, ns, ne));
                }
            }
        }
    }
    for (ds_i, reg_i, ns, ne) in updates {
        if let Some(other) = doc.data_sheets.get_mut(ds_i)
            && let Some(region) = other.linked_regions.get_mut(reg_i)
            && let LinkSource::InternalSheet { range, .. } = &mut region.spec.source
        {
            range.start.col = ns;
            range.end.col = ne;
        }
    }
}

fn collect_mv_formula_deleted_col_warnings(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    mv: &curvebook_doc::MultipleVariablesTable,
    deleted_cols_sorted: &[usize],
    warnings: &mut Vec<String>,
) -> Vec<usize> {
    let formula_deps_on_deleted = |formula: &str| -> Vec<usize> {
        let Ok(expr) = curvebook_transform::parse_formula(formula) else {
            return Vec::new();
        };
        let mut hit = Vec::new();
        for dep in curvebook_transform::extract_dependencies(&expr) {
            match dep {
                curvebook_transform::DependencyTarget::ColumnIndex(idx) => {
                    if deleted_cols_sorted.binary_search(&idx).is_ok() && !hit.contains(&idx) {
                        hit.push(idx);
                    }
                }
                curvebook_transform::DependencyTarget::ColumnName(name) => {
                    let needle = name.trim();
                    for &del_idx in deleted_cols_sorted {
                        let matches_title = mv.variables.get(del_idx).is_some_and(|v| v.title.trim().eq_ignore_ascii_case(needle));
                        let matches_letter = default_column_label(del_idx).eq_ignore_ascii_case(needle);
                        if (matches_title || matches_letter) && !hit.contains(&del_idx) {
                            hit.push(del_idx);
                        }
                    }
                }
                curvebook_transform::DependencyTarget::InfoConstant(_) => {}
            }
        }
        hit
    };

    let mut broken_calc_vars = Vec::new();
    for (var_idx, var) in mv.variables.iter().enumerate() {
        if deleted_cols_sorted.binary_search(&var_idx).is_ok() {
            continue;
        }
        if let VariableSource::Calculated { formula } = &var.source {
            let hits = formula_deps_on_deleted(formula);
            if !hits.is_empty() {
                broken_calc_vars.push(var_idx);
            }
            for del_idx in hits {
                let del_title = mv.variables.get(del_idx).map_or_else(|| default_column_label(del_idx), |v| v.title.clone());
                warnings.push(format!(
                    "Calculated variable `{}` on `{sheet_id}` referenced deleted column `{del_title}` (index {del_idx}) and was unlinked to static values",
                    var.title
                ));
            }
        }
    }

    for rs in &doc.result_sheets {
        if rs.analysis.source_sheet_id.as_ref() != Some(sheet_id) {
            continue;
        }
        if let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, .. }) = &rs.analysis.kind {
            if let Some(f) = filter_formula.as_deref()
                && !formula_deps_on_deleted(f).is_empty()
            {
                warnings.push(format!("Result sheet `{}` filter formula references a deleted column on `{sheet_id}`", rs.analysis.effective_title()));
            }
            for dc in derived_columns {
                if !formula_deps_on_deleted(&dc.formula).is_empty() {
                    warnings.push(format!(
                        "Result sheet `{}` derived column `{}` formula references a deleted column on `{sheet_id}`",
                        rs.analysis.effective_title(),
                        dc.title
                    ));
                }
            }
        }
    }
    broken_calc_vars
}

pub(crate) fn exec_delete_columns(ctx: &mut Ctx<'_>, p: DeleteColumnsParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let col_opt = p.col;
    let cols_opt = p.cols.clone();

    let (id, (deleted_desc, remaining_cols, warnings), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let mut warnings = Vec::new();
        let (table_kind, existing_cols, deleted_sorted, source_meta, pre_src_titles) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let table_kind = ds.kind();
            let existing_cols = ds.archetype.column_count();
            let source_meta = SourceRemapMeta::from_data_sheet(ds);
            let pre_src_titles = dataset_titles_for_result_link(ds);
            let deleted_sorted = resolve_delete_cols_target(col_opt, cols_opt.as_deref(), existing_cols)?;
            if matches!(ds.archetype, TableArchetype::PartsOfWhole(_)) && (existing_cols <= 1 || deleted_sorted.len() >= existing_cols) {
                return Err(bad_input("cannot delete the sole column of a PartsOfWhole table")
                    .with_remediation("A Parts-of-Whole table must retain at least 1 data column."));
            }
            if deleted_sorted.len() >= existing_cols {
                return Err(bad_input("cannot delete all columns; a data table must retain at least 1 column")
                    .with_remediation("Keep at least one column in the table, or delete the sheet with `sheet.delete`."));
            }
            validate_inbound_links_on_delete_cols(ds, &deleted_sorted)?;
            (table_kind, existing_cols, deleted_sorted, source_meta, pre_src_titles)
        };
        validate_outbound_live_links_on_delete_cols(doc, id, &deleted_sorted, pre_src_titles.as_deref())?;
        let broken_calc_vars = if let Some(ds) = doc.data_sheet(id)
            && let TableArchetype::MultipleVariables(ref mv) = ds.archetype
        {
            collect_mv_formula_deleted_col_warnings(doc, id, mv, &deleted_sorted, &mut warnings)
        } else {
            Vec::new()
        };

        let cleared_three_way = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            if !broken_calc_vars.is_empty()
                && let TableArchetype::MultipleVariables(ref mut mv) = ds.archetype
            {
                for var_idx in broken_calc_vars {
                    if let Some(var) = mv.variables.get_mut(var_idx) {
                        var.source = VariableSource::Entered;
                        if var.role == VariableRole::Calculated {
                            var.role = VariableRole::Continuous;
                        }
                    }
                }
            }
            let cleared = ds.delete_columns(&deleted_sorted)?;
            ds.validate()?;
            cleared
        };
        if cleared_three_way {
            warnings.push(format!("cleared three-way column grouping on `{id}` because column count is no longer 4"));
        }
        shift_outbound_live_links_on_delete_cols(doc, id, &deleted_sorted, pre_src_titles.as_deref());
        warnings.extend(convert::remap_dependents_on_delete_column(doc, id, table_kind, &deleted_sorted, existing_cols, &source_meta));

        let remaining_cols = existing_cols.saturating_sub(deleted_sorted.len());
        let mut deleted_desc = deleted_sorted;
        deleted_desc.reverse();
        Ok((deleted_desc, remaining_cols, warnings))
    })?;

    Ok(recalc.outcome_with_warnings(
        "table.deleteColumns",
        "deleted columns",
        json!({
            "sheet_id": id.as_str(),
            "cols_deleted": deleted_desc.len(),
            "deleted_cols": deleted_desc,
            "column_count": remaining_cols,
        }),
        warnings,
    ))
}

#[cfg(test)]
mod f12_f17_tests {
    use curvebook_doc::{CellCoord, CellValue, SheetId};
    use serde_json::json;

    use crate::{ErrorCode, Session};

    #[test]
    fn f12_insert_and_delete_column_shift_terminal_result_live_links_using_pre_mutation_titles() {
        let mut s = Session::new();
        s.execute("table.importCsv", json!({ "sheet_id": "d1", "archetype": "column", "csv": "A,B,C\n10,20,30\n12,22,32\n14,24,34\n" })).unwrap();
        s.execute("stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "descriptive_stats" })).unwrap();
        let tab = &s.document().result_sheet(&SheetId::new("r1")).unwrap().tabs[0];
        let c_col = tab.column_headers.iter().position(|h| h.trim() == "C").expect("C header in descriptive stats");

        s.execute("sheet.createData", json!({ "sheet_id": "d2", "kind": "column", "cols": 1, "rows": 20 })).unwrap();
        s.execute(
            "table.pasteLink",
            json!({
                "source_sheet_id": "r1",
                "target_sheet_id": "d2",
                "source_range": { "start": { "row": 0, "col": c_col }, "end": { "row": 5, "col": c_col } },
                "start_row": 0,
                "start_col": 0
            }),
        )
        .unwrap();
        let before_vals: Vec<CellValue> =
            (0..=5).map(|r| s.document().data_sheet(&SheetId::new("d2")).unwrap().cell(CellCoord::new(r, 0, 0)).unwrap().value.clone()).collect();

        // Inserting an empty column at index 0 leaves r1 headers unchanged until X is populated; d2 must stay on C.
        s.execute("table.insertColumn", json!({ "sheet_id": "d1", "at_col": 0, "title": "X" })).unwrap();
        let read_d2 = |sess: &Session| -> Vec<CellValue> {
            (0..=5).map(|r| sess.document().data_sheet(&SheetId::new("d2")).unwrap().cell(CellCoord::new(r, 0, 0)).unwrap().value.clone()).collect()
        };
        assert_eq!(read_d2(&s), before_vals, "d2 live link to C must survive insertColumn at 0");

        // Populating X shifts C right by 1 in r1; d2's linked source range must shift 2 -> 3 automatically.
        s.execute(
            "table.setCells",
            json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 2, "col": 0, "value": 3.0 }] }),
        )
        .unwrap();
        assert_eq!(read_d2(&s), before_vals, "d2 live link to C must follow C when inserted col X is populated");

        // Deleting column 2 ("B") shifts C left by 1 in r1; d2 must still track C.
        s.execute("table.deleteColumns", json!({ "sheet_id": "d1", "col": 2 })).unwrap();
        assert_eq!(read_d2(&s), before_vals, "d2 live link to C must survive deleteColumns of B");

        // Deleting column 0 ("X") must match pre-mutation headers at offset 0 (not offset 1) and shift C left by 1.
        s.execute("table.deleteColumns", json!({ "sheet_id": "d1", "col": 0 })).unwrap();
        assert_eq!(read_d2(&s), before_vals, "d2 live link to C must survive deleteColumns of col 0");
    }

    #[test]
    fn f17_paste_transpose_propagates_mv_renames_remaps_append_and_warns_dropped_subcol_headers() {
        // 1. MV pasteTranspose with propagate_title_header rewrites calc var and rejects colliding rename.
        let mut s = Session::new();
        s.execute(
            "sheet.createData",
            json!({
                "sheet_id": "mv",
                "kind": "multiple_variables",
                "rows": 2,
                "variables": [{ "title": "Dose", "role": "continuous" }, { "title": "Resp", "role": "continuous" }]
            }),
        )
        .unwrap();
        s.execute("table.setCalculatedVariable", json!({ "sheet_id": "mv", "title": "Double", "formula": "=[Dose]*2" })).unwrap();
        s.execute(
            "table.pasteTranspose",
            json!({ "sheet_id": "mv", "rows": [["Conc", 1.0, 2.0], ["Resp", 3.0, 4.0]], "propagate_title_header": true }),
        )
        .unwrap();
        let curvebook_doc::TableArchetype::MultipleVariables(mv) = &s.document().data_sheet(&SheetId::new("mv")).unwrap().archetype else {
            panic!("expected MV");
        };
        assert_eq!(mv.variables[0].title, "Conc");
        assert!(matches!(&mv.variables[2].source, curvebook_doc::VariableSource::Calculated { formula } if formula.contains("Conc")));
        assert_eq!(mv.variables[2].cells[1].value, CellValue::Number(4.0));

        // Colliding header paste fails with Conflict.
        let err = s
            .execute(
                "table.pasteTranspose",
                json!({ "sheet_id": "mv", "rows": [["Resp", 1.0, 2.0], ["Resp", 3.0, 4.0]], "propagate_title_header": true }),
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);

        // 2. AppendColumns remaps unselected MultipleRowTTests so half-column split stays on original cols.
        let mut sc = Session::new();
        sc.execute("table.importCsv", json!({ "sheet_id": "c4", "archetype": "column", "csv": "A,B,C,D\n1,2,10,11\n2,3,11,12\n3,4,12,13\n" }))
            .unwrap();
        sc.execute("stats.run", json!({ "sheet_id": "mr", "source_sheet_id": "c4", "kind": "multiple_row_t_tests" })).unwrap();
        sc.execute("table.paste", json!({ "sheet_id": "c4", "mode": "append_columns", "rows": [[50.0], [51.0], [52.0]] })).unwrap();
        assert_eq!(sc.document().result_sheet(&SheetId::new("mr")).unwrap().analysis.selected_data_sets, vec![0, 1, 2, 3]);

        // 3. pasteTranspose with propagate_title_header onto RawReplicates(3) warns about dropped subcol headers.
        let mut sr = Session::new();
        sr.execute("sheet.createData", json!({ "sheet_id": "g3", "kind": "grouped", "cols": 1, "rows": 2, "replicates": 3 })).unwrap();
        let out = sr
            .execute(
                "table.pasteTranspose",
                json!({ "sheet_id": "g3", "rows": [["H0", 1.0, 2.0], ["H1", 3.0, 4.0], ["H2", 5.0, 6.0]], "propagate_title_header": true }),
            )
            .unwrap();
        assert!(
            out.warnings.iter().any(|w| w.contains("header cell") && w.contains("subcolumn")),
            "expected subcol header warning, got {:?}",
            out.warnings
        );
    }
}
