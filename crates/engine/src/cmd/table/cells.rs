//! Data-table cell mutation, X-cell mutation, paste/transpose, and CSV export commands.

mod export_csv;
pub(crate) use export_csv::exec_export_csv;
pub use export_csv::{CsvExcludedMode, ExportCsvParams};

use curvebook_doc::{
    AnalysisKind, Cell, CellCoord, CellParseMode, CellValue, DataSheet, DocError, GraphAnnotation, ImportLinkSpec, ImportPlacementSpec, LayoutItem,
    LinkSource, MAX_PROJECT_CELLS, MAX_SHEET_CELLS, PlacementMode, ProjectDocument, SheetCellRange, SheetId, TableArchetype, TableKind,
    VariableSource, XColumnMode, validate_project_cells,
};
use curvebook_transform::{ImportPipelineOptions, ImportPipelineReport, ImportSourcePayload, apply_import_link_pipeline};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::schema::{
    CellPayloadFields, CellValueSchema, CoordInput, FlexibleCoordInput, ImportFilterSchema, ensure_coord_outside_linked_regions,
    ensure_coords_outside_linked_regions, ensure_insert_rows_does_not_split_linked_regions, ensure_range_outside_linked_regions,
    parse_cell_from_grid_value_with_mode, parse_cell_value_with_mode, parse_explicit_decimal_opt, parse_import_filter_val, parse_placement_mode,
    resolve_decimal_char, resolve_delimiter,
};
use super::structure::{remap_after_insert_rows, validate_outbound_live_links_on_insert_rows};
use crate::cmd::Ctx;
use crate::cmd::helpers::{
    bad_input, column_subcolumn_count, ensure_sheet_not_frozen, parse_sheet_id, prune_shortened_series_overrides, require_unfrozen_data_sheet_mut,
    snapshot_active_series_lengths, x_subcolumn_count,
};
use crate::cmd::project::RecalcSummary;
use crate::{CommandOutcome, EngineError, ErrorCode};

pub(super) fn validate_cell_range_bounds(ds: &DataSheet, range: SheetCellRange, target_x: bool) -> Result<(), EngineError> {
    let rows = ds.archetype.row_count();
    if range.end.row >= rows {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("range end row {} out of range (row count {rows})", range.end.row)));
    }
    if target_x {
        if !matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)) {
            return Err(EngineError::with_code(ErrorCode::BadInput, "target=`x` requires an XY or Survival sheet"));
        }
        if range.start.col != 0 || range.end.col != 0 {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("range column {}..={} must be 0 when target=`x`", range.start.col, range.end.col),
            )
            .with_remediation("Omit `col`/`col_start`/`col_end` or set them to 0 when targeting the X/time column."));
        }
        let x_subcols = x_subcolumn_count(&ds.archetype);
        if range.end.subcol >= x_subcols {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("range end X subcolumn {} out of range (width {x_subcols})", range.end.subcol),
            ));
        }
        return Ok(());
    }
    let cols = ds.archetype.column_count();
    if range.end.col >= cols {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("range end column {} out of range (column count {cols})", range.end.col)));
    }
    for col in range.start.col..=range.end.col {
        let subcols = column_subcolumn_count(&ds.archetype, col);
        if range.end.subcol >= subcols {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("range end subcolumn {} out of range on column {col} (width {subcols})", range.end.subcol),
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 1. table.setCell
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SetCellParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    #[serde(flatten)]
    pub coord: CoordInput,
    #[serde(flatten)]
    pub cell: CellPayloadFields,
}

pub(super) fn ensure_mv_edit_preserves_calculated(
    before: &DataSheet,
    after: &DataSheet,
    cols_placed: usize,
    target_range: curvebook_doc::SheetCellRange,
) -> Result<(), EngineError> {
    let TableArchetype::MultipleVariables(before_mv) = &before.archetype else {
        return Ok(());
    };
    if cols_placed > 0 {
        ensure_mv_columns_editable(before, target_range.start.col..=target_range.end.col)?;
    }
    if let TableArchetype::MultipleVariables(after_mv) = &after.archetype {
        let max_len = before_mv.variables.len().max(after_mv.variables.len());
        let touched = (0..max_len).filter(|&col| match (before_mv.variables.get(col), after_mv.variables.get(col)) {
            (Some(b), Some(a)) => matches!(b.source, VariableSource::Calculated { .. }) && (b.title != a.title || b.cells != a.cells),
            _ => false,
        });
        ensure_mv_columns_editable(before, touched)?;
    }
    Ok(())
}

pub(super) fn ensure_mv_columns_editable<I>(ds: &DataSheet, cols: I) -> Result<(), EngineError>
where
    I: IntoIterator<Item = usize>,
{
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return Ok(());
    };
    for col in cols {
        if let Some(var) = mv.variables.get(col)
            && let VariableSource::Calculated { formula } = &var.source
        {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("column {} (`{}`) is a formula-driven calculated variable and cannot be edited manually", col, var.title),
            )
            .with_details(json!({
                "sheet_id": ds.id.as_str(),
                "column": col,
                "title": var.title,
                "formula": formula,
            }))
            .with_remediation("Edit the formula via `table.setCalculatedVariable` or target an entered column."));
        }
    }
    Ok(())
}

pub(crate) struct FastSetCellPrep {
    pub(crate) sheet_id: SheetId,
    pub(crate) coord: CellCoord,
    pub(crate) cell: Cell,
    pub(crate) old_text_bytes: usize,
    pub(crate) new_text_bytes: usize,
    pub(crate) has_dependents: bool,
}

#[inline]
fn cell_text_bytes(cell: &Cell) -> usize {
    match &cell.value {
        CellValue::Text(s) => s.len(),
        CellValue::Empty | CellValue::Number(_) => 0,
    }
}

/// Parse and pre-validate `table.setCell` when it can execute safely as an O(1) in-place delta
/// without whole-document cloning or checkpoint re-deserialization.
///
/// Supports both standalone tables (zero recalc) and tables with dependent result sheets
/// (in-place cell delta followed by dirty-closure recalc seeded with `sheet_id`).
///
/// Returns `Ok(None)` whenever the mutation must use the full general path (row auto-expansion,
/// linked regions, calculated variables, graph brackets on table cells, active graph point overrides on this sheet, or
/// non-finite values whose structured error format expects full validation).
pub(crate) fn prepare_fast_set_cell_typed(doc: &ProjectDocument, p: &SetCellParams) -> Result<Option<FastSetCellPrep>, EngineError> {
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    // A recalculation can renumber the groups of brackets and quoted values, which the cell delta does not record.
    let has_cell_brackets = doc.graph_sheets.iter().any(|gs| gs.spec.comparisons.iter().any(|b| b.cells.is_some()));
    if has_cell_brackets || crate::group_refs::has_quoted_levels(doc) || crate::cmd::helpers::doc_has_point_overrides_for_sheet(doc, &sheet_id) {
        return Ok(None);
    }
    let coord = p.coord.resolve()?;
    let ds = doc.data_sheet(&sheet_id).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{sheet_id}` not found")))?;
    let parse_mode = ds.column_parse_mode(coord.col);
    let cell = p.cell.clone().into_cell_with_mode(parse_mode)?;
    if matches!(cell.value, CellValue::Number(v) if !v.is_finite()) {
        return Ok(None);
    }
    ensure_sheet_not_frozen(ds)?;
    ensure_mv_columns_editable(ds, std::iter::once(coord.col))?;
    ensure_coord_outside_linked_regions(ds, coord, "edit")?;

    // Only use O(1) delta when slot already exists, table has no links/formulas, and no other
    // data sheet has linked regions that recalc could mutate.
    let Some(existing_cell) = ds.archetype.data_cell(coord) else {
        return Ok(None);
    };
    if !ds.linked_regions.is_empty()
        || crate::dag::data_sheet_has_calculated_variables(ds)
        || doc.data_sheets.iter().any(|other| !other.linked_regions.is_empty())
    {
        return Ok(None);
    }
    let has_dependents = doc
        .result_sheets
        .iter()
        .any(|res| matches!(res.status, curvebook_doc::ResultStatus::Dirty) || doc.upstream_dependencies(&res.id).contains(&sheet_id));
    // Recalculation can prune `point_overrides` or remap `EmbeddedResultTable`/`LiveTable`
    // row/column selections on downstream graphs/layouts (`CB-1645`, `F36`), and
    // `SingleCellDelta` does not snapshot/restore `graph_sheets` or `layout_sheets`.
    let has_selected_embedded_or_live_tables = doc.graph_sheets.iter().any(|gs| {
        gs.spec.annotations.iter().any(|ann| {
            matches!(
                ann,
                GraphAnnotation::EmbeddedResultTable { selected_rows, selected_cols, .. }
                    if selected_rows.is_some() || selected_cols.is_some()
            )
        })
    }) || doc.layout_sheets.iter().any(|ls| {
        ls.spec.items.iter().any(|item| {
            matches!(
                item,
                LayoutItem::LiveTable { selected_rows, selected_cols, .. }
                    if selected_rows.is_some() || selected_cols.is_some()
            )
        })
    });
    if has_dependents && (has_selected_embedded_or_live_tables || doc.graph_sheets.iter().any(|gs| !gs.spec.point_overrides.is_empty())) {
        return Ok(None);
    }
    // Pivot `SelectAndTransform` recalculations can mutate `doc.graph_sheets` via
    // `remap_pivot_dataset_order`, which `SingleCellDelta` does not snapshot/restore.
    if has_dependents
        && doc.result_sheets.iter().any(|res| {
            matches!(
                &res.analysis.kind,
                curvebook_doc::AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::SelectAndTransform {
                    roles: Some(roles),
                    ..
                }) if !roles.is_empty()
            )
        })
    {
        return Ok(None);
    }
    let old_text_bytes = cell_text_bytes(existing_cell);
    let new_text_bytes = cell_text_bytes(&cell);
    Ok(Some(FastSetCellPrep { sheet_id, coord, cell, old_text_bytes, new_text_bytes, has_dependents }))
}

pub(crate) fn fast_set_cell_outcome(id: &SheetId, coord: CellCoord) -> CommandOutcome {
    CommandOutcome::mutated(
        "table.setCell",
        "updated cell",
        json!({
            "sheet_id": id.as_str(),
            "row": coord.row,
            "col": coord.col,
            "subcol": coord.subcol,
            "recalculated_sheets": 0_usize,
            "refreshed_links": 0_usize,
            "failed_count": 0_usize,
            "failed_result_sheets": [],
        }),
    )
}

pub(crate) fn fast_set_cell_outcome_with_recalc(
    doc: &ProjectDocument,
    id: &SheetId,
    coord: CellCoord,
    report: crate::dag::RecalcReport,
    refreshed_links: usize,
) -> CommandOutcome {
    let link_warnings = report.warning_messages();
    let failed_result_sheets = crate::dag::collect_failed_result_sheets_for_ids(doc, &report.failed_result_sheets);
    let recalc = RecalcSummary { recalculated_sheets: report.total_updated(), refreshed_links, failed_result_sheets };
    TableRecalcOutcome::from_recalc(recalc, link_warnings).outcome(
        "table.setCell",
        "updated cell",
        json!({
            "sheet_id": id.as_str(),
            "row": coord.row,
            "col": coord.col,
            "subcol": coord.subcol,
        }),
    )
}

pub(super) struct TableRecalcOutcome {
    pub(super) recalculated_sheets: usize,
    refreshed_links: usize,
    failed_result_sheets: Vec<crate::dag::FailedResultSheet>,
    pub(super) link_warnings: Vec<String>,
}

impl TableRecalcOutcome {
    fn from_recalc(recalc: RecalcSummary, link_warnings: Vec<String>) -> Self {
        Self {
            recalculated_sheets: recalc.recalculated_sheets,
            refreshed_links: recalc.refreshed_links,
            failed_result_sheets: recalc.failed_result_sheets,
            link_warnings,
        }
    }

    pub(super) fn outcome(self, command_id: impl Into<String>, message: &str, payload: Value) -> CommandOutcome {
        self.outcome_with_warnings(command_id, message, payload, Vec::new())
    }

    pub(super) fn outcome_with_warnings(
        self,
        command_id: impl Into<String>,
        message: &str,
        mut payload: Value,
        mut extra_warnings: Vec<String>,
    ) -> CommandOutcome {
        let failed_count = self.failed_result_sheets.len();
        let failed_json: Vec<Value> = self.failed_result_sheets.iter().map(crate::dag::FailedResultSheet::to_json).collect();
        let full_msg = if let Some(first) = self.failed_result_sheets.first() {
            let ids: Vec<&str> = self.failed_result_sheets.iter().map(|f| f.sheet_id.as_str()).collect();
            extra_warnings.push(format!("dependent result sheet(s) failed ({}): {}: {}", ids.join(", "), first.code, first.message));
            format!("{message} with {failed_count} failed result sheet(s): {}", ids.join(", "))
        } else {
            message.to_owned()
        };
        extra_warnings.extend(self.link_warnings);
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(String::from("recalculated_sheets"), json!(self.recalculated_sheets));
            obj.insert(String::from("refreshed_links"), json!(self.refreshed_links));
            obj.insert(String::from("failed_count"), json!(failed_count));
            obj.insert(String::from("failed_result_sheets"), json!(failed_json));
        }
        CommandOutcome::mutated(command_id, full_msg, payload).with_warnings(extra_warnings)
    }
}

pub(super) fn mutate_doc_data_sheet_and_recalc<T>(
    ctx: &mut Ctx<'_>,
    raw_id: &str,
    prune_overrides: bool,
    f: impl FnOnce(&mut ProjectDocument, &SheetId) -> Result<T, EngineError>,
) -> Result<(SheetId, T, TableRecalcOutcome), EngineError> {
    mutate_doc_data_sheet_and_recalc_inner(ctx, raw_id, prune_overrides, false, f)
}

pub(super) fn mutate_doc_data_sheet_and_recalc_with_evaluated_formulas<T>(
    ctx: &mut Ctx<'_>,
    raw_id: &str,
    prune_overrides: bool,
    f: impl FnOnce(&mut ProjectDocument, &SheetId) -> Result<T, EngineError>,
) -> Result<(SheetId, T, TableRecalcOutcome), EngineError> {
    mutate_doc_data_sheet_and_recalc_inner(ctx, raw_id, prune_overrides, true, f)
}

fn mutate_doc_data_sheet_and_recalc_inner<T>(
    ctx: &mut Ctx<'_>,
    raw_id: &str,
    prune_overrides: bool,
    formulas_already_evaluated: bool,
    f: impl FnOnce(&mut ProjectDocument, &SheetId) -> Result<T, EngineError>,
) -> Result<(SheetId, T, TableRecalcOutcome), EngineError> {
    let id = parse_sheet_id(raw_id)?;
    let (doc, fingerprints) = (&mut ctx.session.doc, &mut ctx.session.recalc_fingerprints);
    let before_active = prune_overrides.then(|| snapshot_active_series_lengths(doc, &id));
    let _ = require_unfrozen_data_sheet_mut(doc, &id)?;
    let preselected = super::convert::PreselectedCells::capture(doc, &id);
    let term_links = super::structure::snapshot_terminal_result_links(doc, &id);
    let out = f(doc, &id)?;
    super::convert::PreselectedCells::follow_size_change(preselected, doc, &id);
    let (mut report, mut refreshed_links) = if formulas_already_evaluated {
        crate::dag::recalculate_dirty_with_links_report_evaluated_seed_cached(
            doc,
            std::slice::from_ref(&id),
            &id,
            None,
            Some(ctx.cancelled),
            true,
            fingerprints,
        )?
    } else {
        crate::dag::recalculate_dirty_with_links_report_cached(doc, std::slice::from_ref(&id), None, Some(ctx.cancelled), true, fingerprints)?
    };
    super::structure::reconcile_terminal_result_links_after_recalc(doc, &term_links, ctx.cancelled, fingerprints, &mut report, &mut refreshed_links)?;
    let link_warnings = report.warning_messages();
    let failed = crate::dag::collect_failed_result_sheets_for_ids(doc, &report.failed_result_sheets);
    let recalc = RecalcSummary { recalculated_sheets: report.total_updated(), refreshed_links, failed_result_sheets: failed };
    if let Some(before) = before_active.as_ref() {
        prune_shortened_series_overrides(doc, &id, before);
    }
    Ok((id, out, TableRecalcOutcome::from_recalc(recalc, link_warnings)))
}

pub(super) fn mutate_data_sheet_and_recalc<T>(
    ctx: &mut Ctx<'_>,
    raw_id: &str,
    prune_overrides: bool,
    f: impl FnOnce(&mut DataSheet) -> Result<T, EngineError>,
) -> Result<(SheetId, T, TableRecalcOutcome), EngineError> {
    mutate_doc_data_sheet_and_recalc(ctx, raw_id, prune_overrides, |doc, id| {
        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        f(ds)
    })
}

pub(crate) fn exec_set_cell(ctx: &mut Ctx<'_>, p: SetCellParams) -> Result<CommandOutcome, EngineError> {
    let coord = p.coord.resolve()?;
    let cell_fields = p.cell;
    let (id, (), recalc) = mutate_data_sheet_and_recalc(ctx, &p.sheet_id, true, |ds| {
        let cell = cell_fields.into_cell_with_mode(ds.column_parse_mode(coord.col))?;
        ensure_mv_columns_editable(ds, std::iter::once(coord.col))?;
        ensure_coord_outside_linked_regions(ds, coord, "edit")?;
        ds.set_cell(coord, cell)?;
        Ok(())
    })?;
    Ok(recalc.outcome(
        "table.setCell",
        "updated cell",
        json!({
            "sheet_id": id.as_str(),
            "row": coord.row,
            "col": coord.col,
            "subcol": coord.subcol,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 2. table.setCells
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CellEditItem {
    #[serde(flatten)]
    pub coord: CoordInput,
    #[serde(flatten)]
    pub cell: CellPayloadFields,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetCellsParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// List of explicit cell edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits: Option<Vec<CellEditItem>>,
    /// 2D array of cell values or objects.
    #[schemars(with = "Option<Vec<Vec<CellValueSchema>>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Vec<Value>>>,
    /// Starting row for `rows` grid (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Starting column for `rows` grid (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_col: Option<usize>,
    /// Subcolumn index for `rows` grid (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_subcol: Option<usize>,
}

fn collect_set_cells_edits(ds: &DataSheet, p: SetCellsParams) -> Result<Vec<(CellCoord, Cell)>, EngineError> {
    if let Some(items) = p.edits {
        if p.rows.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/rows", "`edits` cannot be combined with `rows`"));
        }
        if p.start_row.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/start_row", "`start_row` applies only with `rows`, not `edits`"));
        }
        if p.start_col.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/start_col", "`start_col` applies only with `rows`, not `edits`"));
        }
        if p.start_subcol.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/start_subcol", "`start_subcol` applies only with `rows`, not `edits`"));
        }
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let coord = item.coord.resolve()?;
            let cell = item.cell.into_cell_with_mode(ds.column_parse_mode(coord.col))?;
            out.push((coord, cell));
        }
        return Ok(out);
    }
    if let Some(rows_arr) = p.rows {
        let start_row = p.start_row.unwrap_or(0);
        let start_col = p.start_col.unwrap_or(0);
        let start_subcol = p.start_subcol.unwrap_or(0);
        let mut out = Vec::new();
        for (r_off, row_cells) in rows_arr.iter().enumerate() {
            let row = start_row.checked_add(r_off).ok_or_else(|| bad_input("row index overflow"))?;
            for (c_off, cell_val) in row_cells.iter().enumerate() {
                let col = start_col.checked_add(c_off).ok_or_else(|| bad_input("column index overflow"))?;
                let mode = ds.column_parse_mode(col);
                out.push((CellCoord::new(row, col, start_subcol), parse_cell_from_grid_value_with_mode(cell_val, mode)?));
            }
        }
        return Ok(out);
    }
    Err(bad_input("table.setCells requires `edits` or `rows`").with_remediation("Supply either an `edits` array or a 2D `rows` array."))
}

pub(crate) fn exec_set_cells(ctx: &mut Ctx<'_>, p: SetCellsParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let (id, edited_count, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, true, |ds| {
        let edits = collect_set_cells_edits(ds, p)?;
        ensure_mv_columns_editable(ds, edits.iter().map(|(c, _)| c.col))?;
        ensure_coords_outside_linked_regions(ds, edits.iter().map(|(c, _)| *c), "edit")?;
        Ok(ds.set_cells_batch(edits)?)
    })?;
    Ok(recalc.outcome(
        "table.setCells",
        "updated cells",
        json!({
            "sheet_id": id.as_str(),
            "edited_count": edited_count,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 3. table.setXCells
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct XCellEditItem {
    /// Zero-based row index.
    pub row: usize,
    /// Zero-based X subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    #[serde(flatten)]
    pub cell: CellPayloadFields,
}

/// Compact range of X/time cells to clear without materializing a dense null payload (`CB-423`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct XClearRangeParams {
    /// First row index (inclusive).
    pub row_start: usize,
    /// Last row index (inclusive).
    pub row_end: usize,
    /// First X subcolumn index (inclusive, default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol_start: Option<usize>,
    /// Last X subcolumn index (inclusive, defaults to `subcol_start`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol_end: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SetXCellsParams {
    /// Target XY or Survival sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// List of X/time cell edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits: Option<Vec<XCellEditItem>>,
    /// Sequential X/time values starting at `start_row`.
    #[schemars(with = "Option<Vec<CellValueSchema>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<Value>>,
    /// Compact rectangular range of X/time cells to clear without dense `values` arrays (`CB-423`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_range: Option<XClearRangeParams>,
    /// Starting row for `values` batch (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Single row index when editing one X cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    /// X subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    #[serde(flatten)]
    pub cell: CellPayloadFields,
}

fn collect_set_x_updates(p: SetXCellsParams) -> Result<Vec<(usize, usize, Cell)>, EngineError> {
    let has_cell_value = !p.cell.value.is_null();
    let has_cell_opts = p.cell.decimal_separator.is_some() || p.cell.parse_asterisk_exclusion.is_some() || p.cell.excluded.is_some();
    if let Some(items) = p.edits {
        if p.start_row.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/start_row", "`start_row` applies only with `values`, not `edits`"));
        }
        if p.subcol.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/subcol", "top-level `subcol` cannot be combined with `edits`"));
        }
        if has_cell_value || has_cell_opts {
            return Err(bad_input("top-level cell payload fields cannot be combined with `edits`"));
        }
        let mut updates = Vec::with_capacity(items.len());
        for item in items {
            updates.push((item.row, item.subcol.unwrap_or(0), item.cell.into_cell()?));
        }
        return Ok(updates);
    }
    if let Some(vals) = p.values {
        if has_cell_value {
            return Err(crate::cmd::helpers::bad_input_ptr("/value", "single-cell `value` cannot be combined with `values`"));
        }
        let dec = parse_explicit_decimal_opt(p.cell.decimal_separator.as_deref())?.unwrap_or('.');
        let parse_asterisk = p.cell.parse_asterisk_exclusion.unwrap_or(true);
        let start_row = p.start_row.unwrap_or(0);
        let subcol = p.subcol.unwrap_or(0);
        let mut updates = Vec::with_capacity(vals.len());
        for (idx, val) in vals.iter().enumerate() {
            let row = start_row.checked_add(idx).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "row index overflow"))?;
            let mut cell = parse_cell_value_with_mode(val, dec, parse_asterisk, CellParseMode::Numeric)?;
            if let Some(ex) = p.cell.excluded {
                cell.excluded = ex;
            }
            updates.push((row, subcol, cell));
        }
        return Ok(updates);
    }
    if p.start_row.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/start_row", "`start_row` applies only with `values`, not single `row`"));
    }
    let row = p.row.ok_or_else(|| {
        EngineError::with_code(ErrorCode::BadInput, "table.setXCells requires `edits`, `values`, or `row`")
            .with_remediation("Provide `values`, `edits`, or a single `{ row, value }`.")
    })?;
    Ok(vec![(row, p.subcol.unwrap_or(0), p.cell.into_cell()?)])
}

pub(crate) fn exec_set_x_cells(ctx: &mut Ctx<'_>, p: SetXCellsParams) -> Result<CommandOutcome, EngineError> {
    let mode_count =
        usize::from(p.clear_range.is_some()) + usize::from(p.edits.is_some()) + usize::from(p.values.is_some()) + usize::from(p.row.is_some());
    if mode_count > 1 {
        return Err(bad_input("`table.setXCells` accepts only one of `clear_range`, `edits`, `values`, or `row`"));
    }
    let raw_id = p.sheet_id.clone();
    if let Some(cr) = p.clear_range {
        let has_cell_value = !p.cell.value.is_null();
        let has_cell_opts = p.cell.decimal_separator.is_some() || p.cell.parse_asterisk_exclusion.is_some() || p.cell.excluded.is_some();
        if p.start_row.is_some() || p.subcol.is_some() || has_cell_value || has_cell_opts {
            return Err(crate::cmd::helpers::bad_input_ptr(
                "/clear_range",
                "`clear_range` cannot be combined with `start_row`, `subcol`, or cell payload fields",
            ));
        }
        let s0 = cr.subcol_start.unwrap_or(0);
        let s1 = cr.subcol_end.unwrap_or(s0);
        if cr.row_start > cr.row_end {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("`clear_range.row_start` ({}) must be <= `row_end` ({})", cr.row_start, cr.row_end),
            ));
        }
        if s0 > s1 {
            return Err(EngineError::with_code(ErrorCode::BadInput, format!("`clear_range.subcol_start` ({s0}) must be <= `subcol_end` ({s1})")));
        }
        let (id, edited_count, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, true, |ds| {
            if let TableArchetype::Xy(xy) = &ds.archetype
                && matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. })
            {
                return Err(EngineError::from(DocError::InvalidCellValue {
                    archetype: TableKind::Xy,
                    row: cr.row_start,
                    col: 0,
                    reason: "generated X sequence cannot be edited directly; switch X mode to explicit values first",
                }));
            }
            let row_count = ds.archetype.row_count();
            if row_count == 0 || cr.row_start >= row_count {
                // Validate archetype & subcolumn bounds via a no-op bounds check on the first cell if needed.
                if !matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)) {
                    ds.set_x_or_time_cell(0, s0, Cell::empty())?;
                }
                return Ok(0);
            }
            let r_end = cr.row_end.min(row_count - 1);
            // Validate upper subcolumn bound upfront even if all cells in range are already empty.
            if ds.x_or_time_cell(cr.row_start, s1).is_none() {
                ds.set_x_or_time_cell(cr.row_start, s1, Cell::empty())?;
            }
            let mut cleared = 0usize;
            for r in cr.row_start..=r_end {
                for s in s0..=s1 {
                    if ds.x_or_time_cell(r, s).is_some_and(|c| !c.is_empty() || c.excluded) {
                        ds.set_x_or_time_cell(r, s, Cell::empty())?;
                        cleared += 1;
                    }
                }
            }
            Ok(cleared)
        })?;
        return Ok(recalc.outcome(
            "table.setXCells",
            "cleared X/time cell range",
            json!({
                "sheet_id": id.as_str(),
                "edited_count": edited_count,
            }),
        ));
    }
    let updates = collect_set_x_updates(p)?;
    let (id, edited_count, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, true, |ds| {
        if let TableArchetype::Xy(xy) = &ds.archetype
            && matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. })
        {
            let row = updates.first().map_or(0, |(r, _, _)| *r);
            return Err(EngineError::from(DocError::InvalidCellValue {
                archetype: TableKind::Xy,
                row,
                col: 0,
                reason: "generated X sequence cannot be edited directly; switch X mode to explicit values first",
            }));
        }
        for (row, subcol, cell) in &updates {
            ds.set_x_or_time_cell(*row, *subcol, cell.clone())?;
        }
        Ok(updates.len())
    })?;
    Ok(recalc.outcome(
        "table.setXCells",
        "updated X/time cells",
        json!({
            "sheet_id": id.as_str(),
            "edited_count": edited_count,
        }),
    ))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PlacementFields {
    /// Target anchor coordinate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<FlexibleCoordInput>,
    /// Anchor row index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Anchor column index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_col: Option<usize>,
    /// Anchor subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_subcol: Option<usize>,
    /// Placement mode: overwrite, insert_rows, append_rows, append_columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Propagate source titles to target headers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub propagate_title_header: Option<bool>,
    /// Skip empty runs when placing cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_contiguous_blanks: Option<bool>,
    /// Transpose rows and columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transpose: Option<bool>,
}

impl PlacementFields {
    pub(super) const fn has_any(&self) -> bool {
        self.anchor.is_some()
            || self.start_row.is_some()
            || self.start_col.is_some()
            || self.start_subcol.is_some()
            || self.mode.is_some()
            || self.propagate_title_header.is_some()
            || self.skip_contiguous_blanks.is_some()
            || self.transpose.is_some()
    }

    pub(super) fn resolve_anchor(&self) -> CellCoord {
        if let Some(a) = &self.anchor {
            return a.resolve();
        }
        CellCoord::new(self.start_row.unwrap_or(0), self.start_col.unwrap_or(0), self.start_subcol.unwrap_or(0))
    }

    pub(super) fn validate_anchor(&self) -> Result<CellCoord, EngineError> {
        if self.anchor.is_some() && (self.start_row.is_some() || self.start_col.is_some() || self.start_subcol.is_some()) {
            return Err(crate::cmd::helpers::bad_input_ptr(
                "/anchor",
                "`anchor` cannot be combined with `start_row`, `start_col`, or `start_subcol`",
            ));
        }
        Ok(self.resolve_anchor())
    }

    pub(super) fn to_placement_spec(&self, default_propagate: bool) -> Result<ImportPlacementSpec, EngineError> {
        let anchor = self.validate_anchor()?;
        let mode = parse_placement_mode(self.mode.as_deref().unwrap_or("overwrite"))?;
        if mode == PlacementMode::AppendRows && (self.start_row.is_some() || self.anchor.as_ref().is_some_and(|a| a.row.is_some())) {
            return Err(crate::cmd::helpers::bad_input_ptr("/mode", "`mode: \"append_rows\"` cannot be combined with `start_row` or `anchor.row`"));
        }
        if mode == PlacementMode::AppendColumns && (self.start_col.is_some() || self.anchor.as_ref().is_some_and(|a| a.col.is_some())) {
            return Err(crate::cmd::helpers::bad_input_ptr(
                "/mode",
                "`mode: \"append_columns\"` cannot be combined with `start_col` or `anchor.col`",
            ));
        }
        let transpose = self.transpose.unwrap_or(false);
        Ok(ImportPlacementSpec {
            mode,
            anchor,
            propagate_title_header: self.propagate_title_header.unwrap_or(default_propagate),
            skip_contiguous_blanks: self.skip_contiguous_blanks.unwrap_or(false),
            transpose,
            ..ImportPlacementSpec::default()
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PasteParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Delimited clipboard text (TSV/CSV).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// 2D array of pasted cell values.
    #[schemars(with = "Option<Vec<Vec<CellValueSchema>>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Vec<Value>>>,
    /// Column delimiter (`auto`, `,`, `\\t`/`tab`, `;`, or single character).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Decimal separator (`.`, `,`, `dot`, `comma`, `period`, or `auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
    /// Optional one-off thousands grouping separator (`auto`, `none`, `,`/`comma`, `.`/`period`, or ` `/`space`); must differ from `decimal_separator`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thousands_separator: Option<String>,
    /// Infer European comma decimal separator when ambiguous.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_decimal: Option<bool>,
    /// Optional import filter specification.
    #[schemars(with = "Option<ImportFilterSchema>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Value>,
    #[serde(flatten)]
    pub placement: PlacementFields,
}

fn parse_2d_rows_as_grid_for_target(
    ds: &DataSheet,
    spec: &ImportLinkSpec,
    rows_arr: &[Vec<Value>],
    decimal_separator: char,
    thousands_separator: Option<char>,
    parse_asterisk_exclusions: bool,
) -> Result<Vec<Vec<Cell>>, EngineError> {
    let resolve_direct_mv_cols = matches!(ds.archetype, TableArchetype::MultipleVariables(_))
        && spec.placement.mode != PlacementMode::AppendColumns
        && spec.placement.reshape.is_none()
        && spec.filter.unstack_group_column.is_none()
        && spec.filter.row_match.as_ref().is_none_or(|rm| !rm.drop_column);
    let col_win_start = spec.filter.col_window.map_or(0, |(c0, _)| c0);
    let row_win_start = spec.filter.row_window.map_or(0, |(r0, _)| r0);
    let mut grid = Vec::with_capacity(rows_arr.len());
    for (r_idx, row_cells) in rows_arr.iter().enumerate() {
        let mut row = Vec::with_capacity(row_cells.len());
        for (c_idx, cell_val) in row_cells.iter().enumerate() {
            let mode = if resolve_direct_mv_cols {
                let dst_col_opt = if spec.placement.transpose {
                    r_idx.checked_sub(row_win_start).map(|off| spec.placement.anchor.col.saturating_add(off))
                } else {
                    c_idx.checked_sub(col_win_start).map(|off| spec.placement.anchor.col.saturating_add(off))
                };
                dst_col_opt.map_or(CellParseMode::Numeric, |col| ds.column_parse_mode(col))
            } else {
                CellParseMode::Numeric
            };
            row.push(super::schema::parse_cell_value_with_mode_and_thousands(
                cell_val,
                decimal_separator,
                thousands_separator,
                parse_asterisk_exclusions,
                mode,
            )?);
        }
        grid.push(row);
    }
    Ok(grid)
}

fn apply_paste_payload(
    ds: &mut DataSheet,
    spec: &ImportLinkSpec,
    payload: ImportSourcePayload<'_>,
    opts: &ImportPipelineOptions,
    other_project_cells: usize,
) -> Result<ImportPipelineReport, EngineError> {
    let has_calc_mv = matches!(
        &ds.archetype,
        TableArchetype::MultipleVariables(mv) if mv.variables.iter().any(|v| matches!(v.source, VariableSource::Calculated { .. }))
    );
    let needs_budget_stage = other_project_cells > MAX_PROJECT_CELLS.saturating_sub(MAX_SHEET_CELLS);
    if !has_calc_mv && ds.linked_regions.is_empty() && !needs_budget_stage {
        let report = apply_import_link_pipeline(ds, spec, payload, opts, None)?;
        ds.prune_stale_exclusion_notes();
        ds.prune_stale_cell_metadata();
        return Ok(report);
    }
    let mut staged = ds.clone();
    let report = apply_import_link_pipeline(&mut staged, spec, payload, opts, None)?;
    staged.prune_stale_exclusion_notes();
    staged.prune_stale_cell_metadata();
    validate_project_cells(other_project_cells, staged.archetype.allocated_cell_slots())?;
    if has_calc_mv {
        ensure_mv_edit_preserves_calculated(ds, &staged, report.cols_placed, report.target_range)?;
    }
    if report.rows_placed > 0 && report.cols_placed > 0 {
        ensure_range_outside_linked_regions(ds, report.target_range, "paste")?;
    }
    if matches!(spec.placement.mode, curvebook_doc::PlacementMode::InsertRows) && report.rows_placed > 0 {
        ensure_insert_rows_does_not_split_linked_regions(ds, spec.placement.anchor.row)?;
    }
    *ds = staged;
    Ok(report)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PasteTransposePlacementFields {
    /// Target anchor coordinate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<FlexibleCoordInput>,
    /// Anchor row index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Anchor column index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_col: Option<usize>,
    /// Anchor subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_subcol: Option<usize>,
    /// Placement mode: overwrite, insert_rows, append_rows, append_columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Propagate source titles to target headers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub propagate_title_header: Option<bool>,
    /// Skip empty runs when placing cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_contiguous_blanks: Option<bool>,
}

impl PasteTransposePlacementFields {
    fn into_transposed_placement(self) -> PlacementFields {
        PlacementFields {
            anchor: self.anchor,
            start_row: self.start_row,
            start_col: self.start_col,
            start_subcol: self.start_subcol,
            mode: self.mode,
            propagate_title_header: self.propagate_title_header,
            skip_contiguous_blanks: self.skip_contiguous_blanks,
            transpose: Some(true),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PasteTransposeParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Delimited clipboard text (TSV/CSV).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// 2D array of pasted cell values.
    #[schemars(with = "Option<Vec<Vec<CellValueSchema>>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Vec<Value>>>,
    /// Column delimiter (`auto`, `,`, `\\t`/`tab`, `;`, or single character).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Decimal separator (`.`, `,`, `dot`, `comma`, `period`, or `auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
    /// Optional one-off thousands grouping separator (`auto`, `none`, `,`/`comma`, `.`/`period`, or ` `/`space`); must differ from `decimal_separator`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thousands_separator: Option<String>,
    /// Infer European comma decimal separator when ambiguous.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_decimal: Option<bool>,
    /// Optional import filter specification.
    #[schemars(with = "Option<ImportFilterSchema>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Value>,
    #[serde(flatten)]
    pub placement: PasteTransposePlacementFields,
}

fn run_paste_common(ctx: &mut Ctx<'_>, command_id: &'static str, p: PasteParams, force_transposed: bool) -> Result<CommandOutcome, EngineError> {
    if p.text.is_some() && p.rows.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/rows", format!("{command_id} accepts either `text` or `rows`, not both")));
    }
    if p.rows.is_some() {
        if p.delimiter.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/delimiter", "`delimiter` applies only to delimited `text`, not 2D `rows`"));
        }
        if p.normalize_decimal.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr(
                "/normalize_decimal",
                "`normalize_decimal` applies only to delimited `text`, not 2D `rows`",
            ));
        }
    }
    let filter = parse_import_filter_val(p.filter.as_ref())?;
    let mut placement = p.placement.to_placement_spec(false)?;
    if force_transposed {
        placement.transpose = true;
    }
    let spec = ImportLinkSpec { source: LinkSource::Clipboard, filter, placement };
    let raw_id = p.sheet_id.clone();

    let (id, (report, remap_warnings), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, true, |doc, id| {
        let existing_rows_before = doc.data_sheet(id).map_or(0, |d| d.archetype.row_count());
        let other_project_cells = doc.total_allocated_cells()?.saturating_sub(doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots()));
        let outbound_insert_check = if spec.placement.mode == PlacementMode::InsertRows && spec.placement.anchor.row < existing_rows_before {
            validate_outbound_live_links_on_insert_rows(doc, id, spec.placement.anchor.row)
        } else {
            Ok(())
        };
        let (table_kind, source_meta, old_mv_snapshot) = doc.data_sheet(id).map_or_else(
            || (TableKind::Column, super::convert::SourceRemapMeta::default(), None),
            |d| {
                let mv_snap = match &d.archetype {
                    TableArchetype::MultipleVariables(mv)
                        if spec.placement.propagate_title_header || spec.placement.mode == PlacementMode::AppendColumns =>
                    {
                        Some((mv.clone(), mv.variables.iter().map(|v| v.title.clone()).collect::<Vec<_>>()))
                    }
                    _ => None,
                };
                (d.kind(), super::convert::SourceRemapMeta::from_data_sheet(d), mv_snap)
            },
        );
        let pre_insert_entry_orders = (spec.placement.mode == PlacementMode::InsertRows && spec.placement.anchor.row < existing_rows_before)
            .then(|| super::sort_rows::capture_mv_entry_order_snapshot(doc, id, 1));
        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        let prev_ds_for_rollback = outbound_insert_check.is_err().then(|| ds.clone());
        let old_cols = ds.archetype.column_count();
        let existing_links = ds.linked_regions.len();
        let opts = ImportPipelineOptions::default();

        let report = if let Some(text) = p.text.as_deref() {
            let delimiter = resolve_delimiter(p.delimiter.as_deref(), p.decimal_separator.as_deref(), text)?;
            let decimal_separator = resolve_decimal_char(p.decimal_separator.as_deref(), p.normalize_decimal.unwrap_or(false), text, delimiter)?;
            let thousands_override = super::schema::parse_thousands_separator_opt(p.thousands_separator.as_deref(), decimal_separator)?;
            let opts = ImportPipelineOptions { thousands_separator_override: thousands_override, ..ImportPipelineOptions::default() };
            let payload = ImportSourcePayload::DelimitedText { text, delimiter, decimal_separator };
            apply_paste_payload(ds, &spec, payload, &opts, other_project_cells)?
        } else if let Some(rows_arr) = p.rows.as_ref() {
            let dec = parse_explicit_decimal_opt(p.decimal_separator.as_deref())?.unwrap_or('.');
            let thousands_override = super::schema::parse_thousands_separator_opt(p.thousands_separator.as_deref(), dec)?;
            let eff_thousands = thousands_override.unwrap_or_else(|| (dec == ',').then_some('.'));
            let grid = parse_2d_rows_as_grid_for_target(ds, &spec, rows_arr, dec, eff_thousands, spec.filter.parse_asterisk_exclusions)?;
            let payload = ImportSourcePayload::TypedGrid(&grid);
            apply_paste_payload(ds, &spec, payload, &opts, other_project_cells)?
        } else {
            return Err(
                bad_input(format!("{command_id} requires `text` or `rows`")).with_remediation("Supply delimited `text` or a 2D `rows` array.")
            );
        };

        if let Err(err) = outbound_insert_check
            && report.rows_placed > 0
        {
            if let Some(prev) = prev_ds_for_rollback {
                *ds = prev;
            }
            return Err(err);
        }

        ds.linked_regions.truncate(existing_links);
        let new_cols = ds.archetype.column_count();
        let appended_rows = ds.archetype.row_count().saturating_sub(existing_rows_before);
        let dropped_subcol_headers = if spec.placement.transpose && spec.placement.propagate_title_header && report.cols_placed > 0 {
            super::structure::count_dropped_transposed_subcol_headers(
                &ds.archetype,
                report.target_range.start.col,
                report.target_range.start.subcol,
                report.cols_placed,
            )
        } else {
            0
        };
        let new_mv_titles = match &ds.archetype {
            TableArchetype::MultipleVariables(mv) => Some(mv.variables.iter().map(|v| v.title.clone()).collect::<Vec<_>>()),
            _ => None,
        };
        if let (Some((old_mv, old_titles)), Some(new_titles)) = (old_mv_snapshot, new_mv_titles)
            && old_titles != new_titles
        {
            let downstream_formulas = super::titles::collect_downstream_mv_formulas(doc, id);
            let downstream_roles = super::titles::collect_downstream_mv_role_names(doc, id);
            super::titles::validate_mv_title_edits_no_formula_collision(&old_mv, &downstream_formulas, &downstream_roles, &old_titles, &new_titles)?;
            if spec.placement.propagate_title_header {
                super::titles::propagate_mv_variable_renames(doc, id, &old_titles);
            }
        }
        let mut remap_warnings =
            if spec.placement.mode == PlacementMode::InsertRows && spec.placement.anchor.row < existing_rows_before && report.rows_placed > 0 {
                if let Some(snap) = pre_insert_entry_orders {
                    let _ = super::sort_rows::apply_mv_entry_order_snapshot(doc, id, snap);
                }
                remap_after_insert_rows(doc, id, spec.placement.anchor.row, report.rows_placed, existing_rows_before)?
            } else if spec.placement.mode == PlacementMode::AppendRows && appended_rows > 0 {
                remap_after_insert_rows(doc, id, existing_rows_before, appended_rows, existing_rows_before)?
            } else {
                Vec::new()
            };
        if new_cols > old_cols {
            // Preserve pre-existing `audit_7` contract on `Overwrite` odd-column expansion of
            // unselected paired `MultipleRowTTests` (fails with `BadInput` rather than silently
            // shifting `mid`), while locking all other column-expanding pastes (`F41`).
            let preserve_odd_paired_ids: Vec<SheetId> = if spec.placement.mode == PlacementMode::Overwrite && new_cols % 2 == 1 {
                doc.result_sheets
                    .iter()
                    .filter(|rs| {
                        !rs.frozen
                            && rs.analysis.selected_data_sets.is_empty()
                            && matches!(&rs.analysis.kind, AnalysisKind::MultipleRowTTests(s) if s.paired)
                    })
                    .map(|rs| rs.id.clone())
                    .collect()
            } else {
                Vec::new()
            };
            remap_warnings.extend(super::convert::remap_dependents_on_append_columns(doc, id, table_kind, old_cols, new_cols, &source_meta));
            for rs_id in preserve_odd_paired_ids {
                if let Some(rs) = doc.result_sheet_mut(&rs_id) {
                    rs.analysis.selected_data_sets.clear();
                }
            }
            if spec.placement.mode == PlacementMode::AppendColumns {
                super::structure::extend_matching_graph_series(doc, id, old_cols, new_cols, None);
            }
        }
        if dropped_subcol_headers > 0 {
            remap_warnings.push(format!(
                "transposed paste with `propagate_title_header: true` ignored {dropped_subcol_headers} header cell(s) landing on non-zero replicate subcolumn(s) of `{id}`"
            ));
        }
        Ok((report, remap_warnings))
    })?;
    let payload = if force_transposed {
        json!({
            "sheet_id": id.as_str(),
            "rows_placed": report.rows_placed,
            "cols_placed": report.cols_placed,
            "target_range": &report.target_range,
            "transposed": true,
        })
    } else {
        json!({
            "sheet_id": id.as_str(),
            "rows_placed": report.rows_placed,
            "cols_placed": report.cols_placed,
            "target_range": &report.target_range,
        })
    };
    let message = if force_transposed { "pasted transposed table data" } else { "pasted table data" };
    let mut warnings = report.warnings;
    warnings.extend(remap_warnings);
    Ok(recalc.outcome_with_warnings(command_id, message, payload, warnings))
}

pub(crate) fn exec_paste(ctx: &mut Ctx<'_>, p: PasteParams) -> Result<CommandOutcome, EngineError> {
    run_paste_common(ctx, "table.paste", p, false)
}

pub(crate) fn exec_paste_transpose(ctx: &mut Ctx<'_>, p: PasteTransposeParams) -> Result<CommandOutcome, EngineError> {
    let paste_params = PasteParams {
        sheet_id: p.sheet_id,
        text: p.text,
        rows: p.rows,
        delimiter: p.delimiter,
        decimal_separator: p.decimal_separator,
        thousands_separator: p.thousands_separator,
        normalize_decimal: p.normalize_decimal,
        filter: p.filter,
        placement: p.placement.into_transposed_placement(),
    };
    run_paste_common(ctx, "table.pasteTranspose", paste_params, true)
}
