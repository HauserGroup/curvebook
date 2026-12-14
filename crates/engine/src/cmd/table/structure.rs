//! Structural table commands: inserting rows/columns and sorting rows.

use std::cmp::Ordering;

use curvebook_doc::{
    AnalysisKind, Cell, CellCoord, CellValue, DataSetColumn, DataSheet, DocError, ExtractColumnRef, GraphKind, GraphSpec, InternalLinkKind,
    LevelOrderKind, LinkSource, MAX_PROJECT_CELLS, MAX_SHEET_CELLS, MultipleVariablesTable, ProjectDocument, SheetId, SubcolumnMode, TableArchetype,
    TableKind, TransformAnalysisSpec, VariableColumn, VariableRole, VariableSource, XColumnMode, default_column_label, validate_project_cells,
    validate_rows, validate_title,
};
use curvebook_transform::evaluate_data_sheet_calculated_variables_cancellable;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::cells::mutate_doc_data_sheet_and_recalc;
use super::convert;
use super::multivariate::parse_variable_role;
use super::schema::{linked_region_conflict_error, normalize_range_bounds};
use super::titles::{is_derived_extract_role, resolve_mv_role_title_index};
use crate::cmd::Ctx;
use crate::cmd::helpers::{
    bad_input, bad_input_ptr, column_subcolumn_count, ensure_sheet_not_frozen, parse_sheet_id, remap_point_overrides_on_permute_rows,
    require_data_sheet, require_unfrozen_data_sheet_mut, resolve_info_sheet_for_data_sheet, shift_point_overrides_on_insert_rows,
};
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

fn grow_archetype_rows(ds: &mut DataSheet, new_rows: usize) -> Result<(), DocError> {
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

fn per_row_slot_stride(arch: &TableArchetype) -> usize {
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

pub(crate) fn remap_after_insert_rows(doc: &mut ProjectDocument, source_sheet_id: &SheetId, start_row: usize, count: usize) {
    shift_outbound_live_links_on_insert_rows(doc, source_sheet_id, start_row, count);
    shift_point_overrides_on_insert_rows(doc, source_sheet_id, start_row, count);
}

fn remap_after_insert_columns(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    table_kind: TableKind,
    insert_idx: usize,
    existing_cols: usize,
) -> Result<(), EngineError> {
    if insert_idx >= existing_cols {
        return Ok(());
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
    shift_outbound_live_links_on_insert_column(doc, target_sheet_id, insert_idx);
    convert::remap_dependents_on_insert_column(doc, target_sheet_id, table_kind, insert_idx, existing_cols);
    Ok(())
}

fn validate_outbound_live_links_on_insert_column(doc: &ProjectDocument, source_sheet_id: &SheetId, insert_idx: usize) -> Result<(), EngineError> {
    for other in &doc.data_sheets {
        for region in &other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &region.spec.source
                && *sheet_id == *source_sheet_id
            {
                let min_col = range.start.col.min(range.end.col);
                let max_col = range.start.col.max(range.end.col);
                if min_col < insert_idx && insert_idx <= max_col {
                    return Err(bad_input(format!(
                        "cannot insert a column inside the middle of live linked source range `{}` on sheet `{}`",
                        region.id, other.id
                    ))
                    .with_remediation("Insert the column before or after the linked source range, or unlink the dependent range first."));
                }
                if other.frozen && min_col >= insert_idx {
                    return Err(EngineError::from(DocError::SheetFrozen { sheet_id: other.id.clone() }));
                }
            }
        }
    }
    Ok(())
}

fn shift_outbound_live_links_on_insert_column(doc: &mut ProjectDocument, source_sheet_id: &SheetId, insert_idx: usize) {
    for other in &mut doc.data_sheets {
        for region in &mut other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &mut region.spec.source
                && *sheet_id == *source_sheet_id
                && range.start.col.min(range.end.col) >= insert_idx
            {
                range.start.col = range.start.col.saturating_add(1);
                range.end.col = range.end.col.saturating_add(1);
            }
        }
    }
}

struct PendingMvInsertFormulaRewrites {
    calc_var_rewrites: Vec<(usize, String)>,
    result_filter_rewrites: Vec<(usize, String)>,
    result_derived_rewrites: Vec<(usize, usize, String)>,
}

fn apply_mv_insert_formula_rewrites(doc: &mut ProjectDocument, sheet_id: &SheetId, rewrites: PendingMvInsertFormulaRewrites) {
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
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, .. }) = &mut rs.analysis.kind
        {
            *filter_formula = Some(new_formula);
        }
    }
    for (rs_idx, dc_idx, new_formula) in rewrites.result_derived_rewrites {
        if let Some(rs) = doc.result_sheets.get_mut(rs_idx)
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

fn plan_mv_formula_rewrites_on_insert_column(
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
    let (id, (start_row, new_rows), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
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
        }

        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        grow_archetype_rows(ds, new_rows)?;
        if start_row < existing_rows {
            ds.shift_rows_down(start_row, count, existing_rows);
        }
        if start_row < existing_rows {
            remap_after_insert_rows(doc, id, start_row, count);
        }
        Ok((start_row, new_rows))
    })?;
    Ok(recalc.outcome(
        "table.insertRows",
        "inserted rows",
        json!({
            "sheet_id": id.as_str(),
            "at_row": start_row,
            "rows_inserted": count,
            "row_count": new_rows,
        }),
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

    let (id, (insert_idx, resolved_title, new_col_count), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let cur_slots = doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots());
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
            validate_outbound_live_links_on_insert_column(doc, id, insert_idx)?;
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

        if insert_idx < existing_cols {
            remap_after_insert_columns(doc, id, table_kind, insert_idx, existing_cols)?;
        } else {
            extend_matching_graph_series(doc, id, existing_cols, next_cols);
        }
        Ok((insert_idx, title, next_cols))
    })?;
    Ok(recalc.outcome(
        "table.insertColumn",
        "inserted column",
        json!({
            "sheet_id": id.as_str(),
            "at_col": insert_idx,
            "title": resolved_title,
            "column_count": new_col_count,
        }),
    ))
}

pub(crate) fn exec_duplicate_column(ctx: &mut Ctx<'_>, p: DuplicateColumnParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let src_col = p.col;
    let requested_title = p.title.clone();
    if let Some(ref title) = requested_title {
        validate_title(title)?;
    }

    let (id, (new_col_idx, resolved_title, new_col_count), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let cur_slots = doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots());
        let other_cells = doc.total_allocated_cells()?.saturating_sub(cur_slots);
        let (existing_cols, next_cols, title) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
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

            let src_title = match &ds.archetype {
                TableArchetype::Xy(t) => t.data_sets.get(src_col).map(|c| c.title.as_str()),
                TableArchetype::Column(t) => t.data_sets.get(src_col).map(|c| c.title.as_str()),
                TableArchetype::Grouped(t) => t.data_sets.get(src_col).map(|c| c.title.as_str()),
                TableArchetype::Contingency(t) => t.data_sets.get(src_col).map(|c| c.title.as_str()),
                TableArchetype::PartsOfWhole(t) => t.data_sets.get(src_col).map(|c| c.title.as_str()),
                TableArchetype::Survival(t) => t.cohorts.get(src_col).map(|c| c.title.as_str()),
                TableArchetype::MultipleVariables(mv) => mv.variables.get(src_col).map(|c| c.title.as_str()),
                TableArchetype::Nested(t) => t.groups.get(src_col).map(|g| g.title.as_str()),
            }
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
            (existing_cols, next_cols, title)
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

        extend_matching_graph_series(doc, id, existing_cols, next_cols);
        Ok((existing_cols, title, next_cols))
    })?;
    Ok(recalc.outcome(
        "table.duplicateColumn",
        "duplicated column",
        json!({
            "sheet_id": id.as_str(),
            "source_col": src_col,
            "new_col": new_col_idx,
            "title": resolved_title,
            "column_count": new_col_count,
        }),
    ))
}

fn extend_matching_graph_series(doc: &mut ProjectDocument, id: &SheetId, existing_cols: usize, next_cols: usize) {
    let has_matching = doc.graph_sheets.iter().any(|g| {
        g.spec.primary_source_sheet_id == *id
            && matches!(g.spec.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped | GraphKind::Survival)
            && g.spec.series.len() == existing_cols
            && g.spec.series.iter().enumerate().all(|(i, s)| s.data_set_index == i)
    });
    if !has_matching {
        return;
    }
    let Some(default_spec) = doc.data_sheet(id).map(GraphSpec::default_for_data_sheet) else {
        return;
    };
    let Some(new_series) = default_spec.series.get(existing_cols..next_cols) else {
        return;
    };
    for g in &mut doc.graph_sheets {
        if g.spec.primary_source_sheet_id == *id
            && matches!(g.spec.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped | GraphKind::Survival)
            && g.spec.series.len() == existing_cols
            && g.spec.series.iter().enumerate().all(|(i, s)| s.data_set_index == i)
        {
            g.spec.series.extend(new_series.iter().cloned());
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SortRowsParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Sort key source: `column` (default), `x`, or `row_title`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Zero-based data column index when `by` is `column` (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Optional zero-based subcolumn index (omit on multi-replicate columns to sort by mean of finite cells; uses subcol 0 on pre-summarized modes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    /// Sort direction: `asc` (default) or `desc`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// Placement of empty or NaN sort keys: `last` (default) or `first`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_placement: Option<String>,
    /// Optional inclusive zero-based start row of the range to sort (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_start: Option<usize>,
    /// Optional inclusive zero-based end row of the range to sort (default last row).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_end: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortTarget {
    Column,
    X,
    RowTitle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmptyPlacement {
    Last,
    First,
}

#[derive(Debug, Clone)]
enum SortKey {
    Empty,
    Number(f64),
    Text(String),
}

fn parse_sort_target(raw: Option<&str>) -> Result<SortTarget, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("column") => Ok(SortTarget::Column),
        Some("x") => Ok(SortTarget::X),
        Some("row_title") => Ok(SortTarget::RowTitle),
        Some(other) => Err(bad_input_ptr("/by", format!("unsupported sort `by` target `{other}` (expected `column`, `x`, or `row_title`)"))
            .with_remediation("Use `column`, `x`, or `row_title`.")),
    }
}

fn parse_sort_direction(raw: Option<&str>) -> Result<SortDirection, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("asc" | "ascending") => Ok(SortDirection::Asc),
        Some("desc" | "descending") => Ok(SortDirection::Desc),
        Some(other) => Err(bad_input_ptr("/direction", format!("unsupported sort `direction` `{other}` (expected `asc` or `desc`)"))
            .with_remediation("Use `asc` or `desc`.")),
    }
}

fn parse_empty_placement(raw: Option<&str>) -> Result<EmptyPlacement, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("last") => Ok(EmptyPlacement::Last),
        Some("first") => Ok(EmptyPlacement::First),
        Some(other) => Err(bad_input_ptr("/empty_placement", format!("unsupported `empty_placement` `{other}` (expected `last` or `first`)"))
            .with_remediation("Use `last` or `first`.")),
    }
}

fn validate_sort_target(
    ds: &DataSheet,
    target: SortTarget,
    col: Option<usize>,
    subcol: Option<usize>,
) -> Result<(usize, Option<usize>), EngineError> {
    match target {
        SortTarget::RowTitle => Ok((0, None)),
        SortTarget::X => {
            if !matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)) {
                return Err(bad_input_ptr("/by", "sorting by `x` requires an XY or Survival data sheet")
                    .with_remediation("Use `by: \"column\"` or `by: \"row_title\"` on this table archetype."));
            }
            if col.is_some_and(|c| c != 0) {
                return Err(bad_input_ptr("/col", "`col` must be omitted or 0 when sorting by `x`"));
            }
            let width = match &ds.archetype {
                TableArchetype::Xy(xy) => match &xy.x_mode {
                    XColumnMode::GeneratedSequence { .. } => 1,
                    _ => xy.x_mode.subcolumn_count().max(1),
                },
                TableArchetype::Survival(_) => 1,
                _ => 0,
            };
            if let Some(sc) = subcol
                && sc >= width
            {
                return Err(bad_input_ptr("/subcol", format!("X/time subcolumn {sc} out of range (width {width})")));
            }
            Ok((0, subcol))
        }
        SortTarget::Column => {
            let col_idx = col.unwrap_or(0);
            let cols = ds.archetype.column_count();
            if col_idx >= cols {
                return Err(bad_input_ptr("/col", format!("column {col_idx} out of range (column count {cols})")));
            }
            let width = column_subcolumn_count(&ds.archetype, col_idx);
            if let Some(sc) = subcol
                && sc >= width
            {
                return Err(bad_input_ptr("/subcol", format!("subcolumn {sc} out of range on column {col_idx} (width {width})")));
            }
            Ok((col_idx, subcol))
        }
    }
}

fn resolve_sort_row_bounds(total_rows: usize, row_start: Option<usize>, row_end: Option<usize>) -> Result<Option<(usize, usize)>, EngineError> {
    if total_rows == 0 {
        if row_start.is_some() {
            return Err(bad_input_ptr("/row_start", "row_start out of bounds for empty table"));
        }
        if row_end.is_some() {
            return Err(bad_input_ptr("/row_end", "row_end out of bounds for empty table"));
        }
        return Ok(None);
    }
    let start = row_start.unwrap_or(0);
    let end = row_end.unwrap_or(total_rows - 1);
    if start >= total_rows {
        return Err(bad_input_ptr("/row_start", format!("row_start {start} out of range (row count {total_rows})")));
    }
    if end >= total_rows {
        return Err(bad_input_ptr("/row_end", format!("row_end {end} out of range (row count {total_rows})")));
    }
    if start > end {
        return Err(bad_input_ptr("/row_start", format!("row_start ({start}) must be <= row_end ({end})")));
    }
    Ok(Some((start, end)))
}

fn ensure_rows_outside_linked_regions(ds: &DataSheet, r_start: usize, r_end: usize) -> Result<(), EngineError> {
    for region in &ds.linked_regions {
        if region.is_empty_footprint() {
            continue;
        }
        let overlaps = match &region.owned_cells {
            Some(coords) => coords.iter().any(|c| c.row >= r_start && c.row <= r_end),
            None => {
                let bounds = normalize_range_bounds(region.target_range);
                bounds.min_row <= r_end && r_start <= bounds.max_row
            }
        };
        if overlaps {
            return Err(linked_region_conflict_error(&ds.id, region, "sort rows overlapping", None));
        }
    }
    Ok(())
}

fn normalize_sort_f64(v: f64) -> SortKey {
    if v.is_finite() { SortKey::Number(if v == 0.0 { 0.0 } else { v }) } else { SortKey::Empty }
}

fn sort_key_from_cell(cell: &Cell) -> SortKey {
    // Excluded cells retain their underlying value for sorting.
    match &cell.value {
        CellValue::Empty => SortKey::Empty,
        CellValue::Number(v) => normalize_sort_f64(*v),
        CellValue::Text(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { SortKey::Empty } else { SortKey::Text(trimmed.to_owned()) }
        }
    }
}

fn sort_key_from_replicates(cells: &[Cell]) -> SortKey {
    let nums: Vec<f64> = cells.iter().filter_map(|c| c.value.finite_f64()).collect();
    if !nums.is_empty() {
        return curvebook_math::sum::mean(&nums).ok().map_or(SortKey::Empty, normalize_sort_f64);
    }
    for cell in cells {
        if let CellValue::Text(s) = &cell.value {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return SortKey::Text(trimmed.to_owned());
            }
        }
    }
    SortKey::Empty
}

fn extract_row_title_key(arch: &TableArchetype, row: usize) -> SortKey {
    let raw = match arch {
        TableArchetype::Xy(t) => t.row_titles.get(row),
        TableArchetype::Column(t) => t.row_titles.get(row),
        TableArchetype::Grouped(t) => t.row_titles.get(row),
        TableArchetype::Contingency(t) => t.row_titles.get(row),
        TableArchetype::Survival(t) => t.row_titles.get(row),
        TableArchetype::PartsOfWhole(t) => t.slice_labels.get(row),
        TableArchetype::MultipleVariables(t) => t.row_titles.get(row),
        TableArchetype::Nested(t) => t.row_titles.get(row),
    };
    match raw.map(|s| s.trim()) {
        Some(s) if !s.is_empty() => SortKey::Text(s.to_owned()),
        _ => SortKey::Empty,
    }
}

fn extract_x_sort_key(arch: &TableArchetype, subcol: Option<usize>, row: usize) -> SortKey {
    match arch {
        TableArchetype::Xy(xy) => match &xy.x_mode {
            XColumnMode::GeneratedSequence { .. } => xy.raw_x_value_at(row).map_or(SortKey::Empty, normalize_sort_f64),
            XColumnMode::DateOrElapsedTime { .. } => xy.x_cells.get(row).and_then(|r| r.first()).map_or(SortKey::Empty, sort_key_from_cell),
            XColumnMode::Numbers { subcolumn_mode } => {
                if let Some(sc) = subcol {
                    xy.x_cells.get(row).and_then(|r| r.get(sc)).map_or(SortKey::Empty, sort_key_from_cell)
                } else if matches!(subcolumn_mode, SubcolumnMode::RawReplicates(_)) {
                    xy.x_cells.get(row).map_or(SortKey::Empty, |r| sort_key_from_replicates(r))
                } else {
                    xy.x_cells.get(row).and_then(|r| r.first()).map_or(SortKey::Empty, sort_key_from_cell)
                }
            }
        },
        TableArchetype::Survival(sv) => sv.times.get(row).map_or(SortKey::Empty, sort_key_from_cell),
        _ => SortKey::Empty,
    }
}

fn extract_column_sort_key(arch: &TableArchetype, col: usize, subcol: Option<usize>, row: usize) -> SortKey {
    if let Some(sc) = subcol {
        return arch.data_cell(CellCoord::new(row, col, sc)).map_or(SortKey::Empty, sort_key_from_cell);
    }
    match arch {
        TableArchetype::Xy(t) if matches!(t.y_subcolumn_mode, SubcolumnMode::RawReplicates(_)) => {
            t.data_sets.get(col).and_then(|ds| ds.cells.get(row)).map_or(SortKey::Empty, |r| sort_key_from_replicates(r))
        }
        TableArchetype::Grouped(t) if matches!(t.subcolumn_mode, SubcolumnMode::RawReplicates(_)) => {
            t.data_sets.get(col).and_then(|ds| ds.cells.get(row)).map_or(SortKey::Empty, |r| sort_key_from_replicates(r))
        }
        TableArchetype::Nested(t) => t.groups.get(col).and_then(|g| g.cells.get(row)).map_or(SortKey::Empty, |r| sort_key_from_replicates(r)),
        _ => arch.data_cell(CellCoord::new(row, col, 0)).map_or(SortKey::Empty, sort_key_from_cell),
    }
}

fn take_ascii_digits(s: &str) -> (&str, &str) {
    let end = s.bytes().take_while(u8::is_ascii_digit).count();
    s.split_at_checked(end).unwrap_or((s, ""))
}

fn natural_case_insensitive_cmp_str(mut a: &str, mut b: &str) -> Ordering {
    loop {
        let mut ia = a.chars();
        let mut ib = b.chars();
        match (ia.next(), ib.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let (na, rest_a) = take_ascii_digits(a);
                let (nb, rest_b) = take_ascii_digits(b);
                a = rest_a;
                b = rest_b;
                let sa = na.trim_start_matches('0');
                let sb = nb.trim_start_matches('0');
                let ord = sa.len().cmp(&sb.len()).then_with(|| sa.cmp(sb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(ca), Some(cb)) => {
                a = ia.as_str();
                b = ib.as_str();
                let ord = ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// Restrict calculated variables on `probe` to only `target_col` and its transitive formula
/// dependencies so sort-order validation avoids evaluating unrelated calculated columns.
fn restrict_probe_calculated_columns(probe: &mut DataSheet, target_col: usize) {
    let TableArchetype::MultipleVariables(mv) = &mut probe.archetype else {
        return;
    };
    let mut needed = std::collections::HashSet::new();
    let mut stack = vec![target_col];
    while let Some(c) = stack.pop() {
        if !needed.insert(c) {
            continue;
        }
        let Some(var) = mv.variables.get(c) else {
            continue;
        };
        let VariableSource::Calculated { ref formula } = var.source else {
            continue;
        };
        let Ok(expr) = curvebook_transform::parse_formula(formula) else {
            // Fall back to keeping all calculated columns if parsing fails so the evaluator
            // surfaces the canonical error.
            return;
        };
        for dep in curvebook_transform::extract_dependencies(&expr) {
            match dep {
                curvebook_transform::DependencyTarget::ColumnIndex(idx) => {
                    if idx < mv.variables.len() {
                        stack.push(idx);
                    }
                }
                curvebook_transform::DependencyTarget::ColumnName(name) => {
                    for (idx, candidate) in mv.variables.iter().enumerate() {
                        if candidate.title.eq_ignore_ascii_case(&name)
                            || curvebook_doc::default_column_label(idx).eq_ignore_ascii_case(&name)
                        {
                            stack.push(idx);
                        }
                    }
                }
                curvebook_transform::DependencyTarget::InfoConstant(_) => {}
            }
        }
    }
    for (idx, var) in mv.variables.iter_mut().enumerate() {
        if !needed.contains(&idx) && matches!(var.source, VariableSource::Calculated { .. }) {
            var.source = VariableSource::Entered;
        }
    }
}

fn compare_sort_keys(a: &SortKey, b: &SortKey, direction: SortDirection, empty: EmptyPlacement) -> Ordering {
    match (a, b) {
        (SortKey::Empty, SortKey::Empty) => Ordering::Equal,
        (SortKey::Empty, _) => match empty {
            EmptyPlacement::Last => Ordering::Greater,
            EmptyPlacement::First => Ordering::Less,
        },
        (_, SortKey::Empty) => match empty {
            EmptyPlacement::Last => Ordering::Less,
            EmptyPlacement::First => Ordering::Greater,
        },
        _ => {
            let asc = match (a, b) {
                (SortKey::Number(x), SortKey::Number(y)) => x.total_cmp(y),
                (SortKey::Number(_), SortKey::Text(_)) => Ordering::Less,
                (SortKey::Text(_), SortKey::Number(_)) => Ordering::Greater,
                (SortKey::Text(x), SortKey::Text(y)) => natural_case_insensitive_cmp_str(x, y),
                _ => Ordering::Equal,
            };
            match direction {
                SortDirection::Asc => asc,
                SortDirection::Desc => asc.reverse(),
            }
        }
    }
}

fn compute_sort_permutation(
    arch: &TableArchetype,
    target: SortTarget,
    col: usize,
    subcol: Option<usize>,
    direction: SortDirection,
    empty: EmptyPlacement,
    range: (usize, usize),
) -> (Vec<usize>, bool) {
    let total_rows = arch.row_count();
    let (r_start, r_end) = range;
    let keys: Vec<SortKey> = (r_start..=r_end)
        .map(|row| match target {
            SortTarget::RowTitle => extract_row_title_key(arch, row),
            SortTarget::X => extract_x_sort_key(arch, subcol, row),
            SortTarget::Column => extract_column_sort_key(arch, col, subcol, row),
        })
        .collect();
    let mut slice_perm: Vec<usize> = (r_start..=r_end).collect();
    slice_perm.sort_by(|&a, &b| {
        let ka = keys.get(a.saturating_sub(r_start)).unwrap_or(&SortKey::Empty);
        let kb = keys.get(b.saturating_sub(r_start)).unwrap_or(&SortKey::Empty);
        compare_sort_keys(ka, kb, direction, empty)
    });
    let mut perm: Vec<usize> = (0..total_rows).collect();
    for (offset, &old_row) in slice_perm.iter().enumerate() {
        if let Some(slot) = perm.get_mut(r_start.saturating_add(offset)) {
            *slot = old_row;
        }
    }
    let changed = perm.iter().enumerate().any(|(new_row, &old_row)| new_row != old_row);
    (perm, changed)
}

pub(crate) fn exec_sort_rows(ctx: &mut Ctx<'_>, p: SortRowsParams) -> Result<CommandOutcome, EngineError> {
    let target = parse_sort_target(p.by.as_deref())?;
    let direction = parse_sort_direction(p.direction.as_deref())?;
    let empty_placement = parse_empty_placement(p.empty_placement.as_deref())?;
    let sheet_id = parse_sheet_id(&p.sheet_id)?;

    let (perm, rows_sorted, changed) = {
        let ds = require_data_sheet(&ctx.session.doc, &sheet_id)?;
        ensure_sheet_not_frozen(ds)?;
        let (col, subcol) = validate_sort_target(ds, target, p.col, p.subcol)?;
        let Some((r_start, r_end)) = resolve_sort_row_bounds(ds.archetype.row_count(), p.row_start, p.row_end)? else {
            return Ok(CommandOutcome::read_only(
                "table.sortRows",
                "no rows to sort",
                json!({
                    "sheet_id": sheet_id.as_str(),
                    "rows_sorted": 0_usize,
                    "changed": false,
                    "direction": direction.as_str(),
                    "recalculated_sheets": 0_usize,
                    "refreshed_links": 0_usize,
                }),
            ));
        };
        ensure_rows_outside_linked_regions(ds, r_start, r_end)?;
        let rows_sorted = r_end - r_start + 1;
        let (perm, changed) = compute_sort_permutation(&ds.archetype, target, col, subcol, direction, empty_placement, (r_start, r_end));
        if changed
            && target == SortTarget::Column
            && let TableArchetype::MultipleVariables(mv) = &ds.archetype
            && let Some(var) = mv.variables.get(col)
            && matches!(var.source, VariableSource::Calculated { .. })
        {
            let info_snapshot = resolve_info_sheet_for_data_sheet(&ctx.session.doc, ds).cloned();
            let mut probe = ds.clone();
            restrict_probe_calculated_columns(&mut probe, col);
            probe.permute_rows(&perm)?;
            evaluate_data_sheet_calculated_variables_cancellable(&mut probe, info_snapshot.as_ref(), Some(ctx.cancelled))?;
            let (_, post_changed) = compute_sort_permutation(&probe.archetype, target, col, subcol, direction, empty_placement, (r_start, r_end));
            if post_changed {
                return Err(bad_input(format!(
                    "cannot sort `{sheet_id}` by calculated column `{}` because row-dependent recalculation invalidates the requested sort order",
                    var.title
                ))
                .with_remediation("Freeze or copy values before sorting, or sort by an independent raw column instead."));
            }
        }
        (perm, rows_sorted, changed)
    };

    if !changed {
        return Ok(CommandOutcome::read_only(
            "table.sortRows",
            "rows already in sorted order",
            json!({
                "sheet_id": sheet_id.as_str(),
                "rows_sorted": rows_sorted,
                "changed": false,
                "direction": direction.as_str(),
                "recalculated_sheets": 0_usize,
                "refreshed_links": 0_usize,
            }),
        ));
    }

    let mut inv_perm = vec![0usize; perm.len()];
    for (new_row, &old_row) in perm.iter().enumerate() {
        if let Some(slot) = inv_perm.get_mut(old_row) {
            *slot = new_row;
        }
    }

    let raw_id = p.sheet_id.clone();
    let mut materialized_generated_x = false;
    let mut pinned_entry_order_cols: Vec<String> = Vec::new();
    let (id, (), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let extra_x_cells = doc.data_sheet(id).map_or(0, |ds| match &ds.archetype {
            TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) && xy.x_cells.first().map_or(0, Vec::len) == 0 => {
                xy.row_count()
            }
            _ => 0,
        });
        if extra_x_cells > 0 {
            let total_cells = doc.total_allocated_cells()?;
            validate_project_cells(total_cells, extra_x_cells)?;
        }
        {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            materialized_generated_x = matches!(&ds.archetype, TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }));
            if let TableArchetype::MultipleVariables(mv) = &mut ds.archetype {
                for var in &mut mv.variables {
                    if var.role == VariableRole::Categorical && var.level_order.order == LevelOrderKind::EntryOrder {
                        let pre_levels: Vec<String> = var.ordered_levels_with(&var.level_order).into_iter().map(|s| s.level).collect();
                        if pre_levels.len() > 1 {
                            var.level_order.order = LevelOrderKind::Explicit(pre_levels);
                            pinned_entry_order_cols.push(var.title.clone());
                        }
                    }
                }
            }
            ds.permute_rows(&perm)?;
        }
        remap_point_overrides_on_permute_rows(doc, id, &inv_perm);
        Ok(())
    })?;

    let mut warnings = Vec::new();
    if materialized_generated_x {
        warnings.push(format!("materialized generated X sequence into explicit Numbers column on `{id}` so row order stays preserved"));
    }
    if !pinned_entry_order_cols.is_empty() {
        warnings.push(format!(
            "pinned EntryOrder categorical level order to pre-sort sequence on column(s) [{}] of `{id}`",
            pinned_entry_order_cols.join(", ")
        ));
    }
    Ok(recalc.outcome_with_warnings(
        "table.sortRows",
        "sorted table rows",
        json!({
            "sheet_id": id.as_str(),
            "rows_sorted": rows_sorted,
            "changed": true,
            "direction": direction.as_str(),
            "materialized_generated_x": materialized_generated_x,
        }),
        warnings,
    ))
}
