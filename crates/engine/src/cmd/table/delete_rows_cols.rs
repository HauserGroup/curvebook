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
use super::structure::{per_row_slot_stride, result_link_dataset_col_offset};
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

fn validate_outbound_live_links_on_delete_cols(
    doc: &ProjectDocument,
    source_sheet_id: &SheetId,
    deleted_cols_sorted: &[usize],
) -> Result<(), EngineError> {
    for other in &doc.data_sheets {
        for region in &other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind, tab_id, range } = &region.spec.source {
                let offset = if *kind == InternalLinkKind::DataSheet && *sheet_id == *source_sheet_id {
                    Some(0_usize)
                } else {
                    result_link_dataset_col_offset(doc, source_sheet_id, sheet_id, *kind, tab_id.as_deref())
                };
                let Some(off) = offset else {
                    continue;
                };
                let min_col = range.start.col.min(range.end.col);
                let max_col = range.start.col.max(range.end.col);
                let shifted_deleted: Vec<usize> = deleted_cols_sorted.iter().map(|&c| c.saturating_add(off)).collect();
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

fn shift_outbound_live_links_on_delete_cols(doc: &mut ProjectDocument, source_sheet_id: &SheetId, deleted_cols_sorted: &[usize]) {
    let mut updates: Vec<(usize, usize, usize, usize)> = Vec::new();
    for (ds_i, other) in doc.data_sheets.iter().enumerate() {
        for (reg_i, region) in other.linked_regions.iter().enumerate() {
            if let LinkSource::InternalSheet { sheet_id, kind, tab_id, range } = &region.spec.source {
                let offset = if *kind == InternalLinkKind::DataSheet && *sheet_id == *source_sheet_id {
                    Some(0_usize)
                } else {
                    result_link_dataset_col_offset(doc, source_sheet_id, sheet_id, *kind, tab_id.as_deref())
                };
                let Some(off) = offset else {
                    continue;
                };
                let shifted_deleted: Vec<usize> = deleted_cols_sorted.iter().map(|&c| c.saturating_add(off)).collect();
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
        let (table_kind, existing_cols, deleted_sorted, source_meta) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let table_kind = ds.kind();
            let existing_cols = ds.archetype.column_count();
            let source_meta = SourceRemapMeta::from_data_sheet(ds);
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
            (table_kind, existing_cols, deleted_sorted, source_meta)
        };
        validate_outbound_live_links_on_delete_cols(doc, id, &deleted_sorted)?;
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
        shift_outbound_live_links_on_delete_cols(doc, id, &deleted_sorted);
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
