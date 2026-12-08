//! Cell exclusion, exclusion audit reporting, and cell-clearing table commands.

use std::collections::BTreeMap;

use curvebook_doc::{
    Cell, CellCoord, CellExclusionNote, DataSheet, SheetCellRange, SheetId, TableArchetype, VariableSource, XColumnMode, validate_title,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::cells::{ensure_mv_columns_editable, mutate_data_sheet_and_recalc, validate_cell_range_bounds};
use super::schema::{
    CellRangeInput, CoordInput, FlatCoordInput, ensure_coord_outside_linked_regions, ensure_coord_outside_linked_regions_except,
    ensure_coords_outside_linked_regions, linked_region_conflict_error,
};
use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input, column_subcolumn_count, parse_sheet_id, require_data_sheet, x_subcolumn_count};
use crate::{CommandOutcome, EngineError, ErrorCode};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FlatRangeBounds {
    /// Explicit start/end cell range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<CellRangeInput>,
    /// Range start row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_start: Option<usize>,
    /// Range end row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_end: Option<usize>,
    /// Range start column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_start: Option<usize>,
    /// Range end column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_end: Option<usize>,
    /// Range start subcolumn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol_start: Option<usize>,
    /// Range end subcolumn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol_end: Option<usize>,
    /// Single cell row index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    /// Single cell column index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Single cell subcolumn index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
}

impl FlatRangeBounds {
    fn resolve_range(&self) -> Result<Option<SheetCellRange>, EngineError> {
        if let Some(r) = &self.range {
            return r.resolve().map(Some);
        }
        if self.row_start.is_none() && self.row_end.is_none() && self.col_start.is_none() && self.col_end.is_none() {
            return Ok(None);
        }
        let r0 = self.row_start.or(self.row).unwrap_or(0);
        let r1 = self.row_end.unwrap_or(r0);
        let c0 = self.col_start.or(self.col).unwrap_or(0);
        let c1 = self.col_end.unwrap_or(c0);
        let s0 = self.subcol_start.or(self.subcol).unwrap_or(0);
        let s1 = self.subcol_end.unwrap_or(s0);
        Ok(Some(SheetCellRange::new(CellCoord::new(r0.min(r1), c0.min(c1), s0.min(s1)), CellCoord::new(r0.max(r1), c0.max(c1), s0.max(s1)))))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ExcludeCellCoordItem {
    #[serde(flatten)]
    pub coord: CoordInput,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ExcludeCellsParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Whether to exclude (true) or include (false); default true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excluded: Option<bool>,
    /// Set to `x` to target X/time column cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(flatten)]
    pub bounds: FlatRangeBounds,
    /// List of cell coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<Vec<ExcludeCellCoordItem>>,
    /// Single coordinate object `{ row, col, subcol? }`.
    #[schemars(with = "Option<FlatCoordInput>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coord: Option<Box<CoordInput>>,
}

pub(crate) fn exec_exclude_cells(ctx: &mut Ctx<'_>, p: ExcludeCellsParams) -> Result<CommandOutcome, EngineError> {
    let excluded = p.excluded.unwrap_or(true);
    let target_x = p.target.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("x"));
    let range_opt = p.bounds.resolve_range()?;
    let raw_id = p.sheet_id.clone();

    let (id, updated, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        let mut updated = 0usize;
        let action = if excluded { "exclude" } else { "unexclude" };
        if let Some(range) = range_opt {
            validate_cell_range_bounds(ds, range, target_x)?;
            if target_x {
                for r in range.start.row..=range.end.row {
                    for s in range.start.subcol..=range.end.subcol {
                        ds.set_x_or_time_excluded(r, s, excluded)?;
                        updated = updated.saturating_add(1);
                    }
                }
            } else {
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        for s in range.start.subcol..=range.end.subcol {
                            ensure_coord_outside_linked_regions(ds, CellCoord::new(r, c, s), action)?;
                        }
                    }
                }
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        for s in range.start.subcol..=range.end.subcol {
                            ds.set_excluded(CellCoord::new(r, c, s), excluded)?;
                            updated = updated.saturating_add(1);
                        }
                    }
                }
            }
        } else if let Some(coords) = p.cells {
            if target_x {
                let mut x_coords = Vec::with_capacity(coords.len());
                for item in coords {
                    let row = item.coord.row.ok_or_else(|| bad_input("missing required X cell `row`"))?;
                    x_coords.push((row, item.coord.subcol.unwrap_or(0)));
                }
                for (row, subcol) in x_coords {
                    ds.set_x_or_time_excluded(row, subcol, excluded)?;
                    updated = updated.saturating_add(1);
                }
            } else {
                let resolved: Vec<CellCoord> = coords.iter().map(|item| item.coord.resolve()).collect::<Result<_, _>>()?;
                ensure_coords_outside_linked_regions(ds, resolved.iter().copied(), action)?;
                for coord in resolved {
                    ds.set_excluded(coord, excluded)?;
                    updated = updated.saturating_add(1);
                }
            }
        } else if target_x {
            let row = p.bounds.row.ok_or_else(|| bad_input("missing required X cell `row`"))?;
            ds.set_x_or_time_excluded(row, p.bounds.subcol.unwrap_or(0), excluded)?;
            updated = 1;
        } else {
            let coord = CoordInput { coord: p.coord, row: p.bounds.row, col: p.bounds.col, subcol: p.bounds.subcol }.resolve()?;
            ensure_coord_outside_linked_regions(ds, coord, action)?;
            ds.set_excluded(coord, excluded)?;
            updated = 1;
        }
        Ok(updated)
    })?;
    Ok(recalc.outcome(
        "table.excludeCells",
        "updated exclusion mask",
        json!({
            "sheet_id": id.as_str(),
            "excluded": excluded,
            "updated_count": updated,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 9. table.excludeCellsWithReason
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TupleOrObjCoord {
    Tuple(#[schemars(length(min = 2, max = 3))] Vec<usize>),
    Obj(CoordInput),
}

impl TupleOrObjCoord {
    fn resolve(&self) -> Result<CellCoord, EngineError> {
        match self {
            Self::Tuple(arr) => match arr.as_slice() {
                [row, col] => Ok(CellCoord::new(*row, *col, 0)),
                [row, col, subcol] => Ok(CellCoord::new(*row, *col, *subcol)),
                _ => Err(EngineError::with_code(ErrorCode::BadInput, "coordinate tuple must be `[row, col]` or `[row, col, subcol]`")),
            },
            Self::Obj(obj) => obj.resolve(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ExcludeCellsWithReasonParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Short non-empty audit reason tag.
    #[schemars(length(min = 1))]
    pub reason_tag: String,
    /// Optional explanatory audit note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Optional explicit UTC timestamp string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp_utc: Option<String>,
    /// List of coordinates to exclude.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coords: Option<Vec<TupleOrObjCoord>>,
    /// Explicit cell range to exclude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<CellRangeInput>,
    #[serde(flatten)]
    pub coord: CoordInput,
}

fn current_utc_timestamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |dur| dur.as_secs());
    format!("unix:{secs}")
}

fn expand_exclusion_range(range: SheetCellRange, arch: &TableArchetype) -> Result<Vec<CellCoord>, EngineError> {
    let max_row = arch.row_count();
    let max_col = arch.column_count();
    if range.end.row >= max_row || range.end.col >= max_col {
        return Err(EngineError::with_code(ErrorCode::BadInput, "exclusion range exceeds table bounds"));
    }
    let mut coords = Vec::new();
    for row in range.start.row..=range.end.row {
        for col in range.start.col..=range.end.col {
            let max_sub = column_subcolumn_count(arch, col);
            if range.end.subcol >= max_sub {
                return Err(EngineError::with_code(ErrorCode::BadInput, "exclusion range subcolumn exceeds table bounds"));
            }
            for subcol in range.start.subcol..=range.end.subcol {
                coords.push(CellCoord::new(row, col, subcol));
            }
        }
    }
    Ok(coords)
}

fn resolve_exclusion_targets(p: &ExcludeCellsWithReasonParams, arch: &TableArchetype) -> Result<Vec<CellCoord>, EngineError> {
    if let Some(arr) = &p.coords {
        if arr.is_empty() {
            return Err(EngineError::with_code(ErrorCode::BadInput, "table.excludeCellsWithReason `coords` cannot be empty"));
        }
        return arr.iter().map(TupleOrObjCoord::resolve).collect();
    }
    if let Some(r) = &p.range {
        return expand_exclusion_range(r.resolve()?, arch);
    }
    if p.coord.row.is_some() || p.coord.coord.is_some() {
        return Ok(vec![p.coord.resolve()?]);
    }
    Err(EngineError::with_code(ErrorCode::BadInput, "table.excludeCellsWithReason requires `coords`, `range`, or `row`/`col`")
        .with_remediation("Provide target cell coordinates via `coords`, `range`, or `row`/`col`."))
}

pub(crate) fn exec_exclude_cells_with_reason(ctx: &mut Ctx<'_>, p: ExcludeCellsWithReasonParams) -> Result<CommandOutcome, EngineError> {
    let _ = parse_sheet_id(&p.sheet_id)?;
    if p.reason_tag.trim().is_empty() {
        return Err(bad_input("table.excludeCellsWithReason `reason_tag` cannot be empty")
            .with_remediation("Supply a non-empty `reason_tag` (e.g. `outlier` or `pipetting_error`)."));
    }
    let timestamp_utc = match &p.timestamp_utc {
        Some(ts) if ts.trim().is_empty() => {
            return Err(bad_input("`timestamp_utc` cannot be empty"));
        }
        Some(ts) => ts.clone(),
        None => current_utc_timestamp(),
    };
    let note = p.note.clone().unwrap_or_default();
    validate_title(&p.reason_tag)?;
    validate_title(&note)?;
    validate_title(&timestamp_utc)?;
    let raw_id = p.sheet_id.clone();

    let (sheet_id, count, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        let coords = resolve_exclusion_targets(&p, &ds.archetype)?;
        for coord in &coords {
            if ds.archetype.data_cell(*coord).is_none() {
                return Err(bad_input(format!("cell ({}, {}, {}) is out of bounds for `{}`", coord.row, coord.col, coord.subcol, ds.id.as_str())));
            }
        }
        ensure_coords_outside_linked_regions(ds, coords.iter().copied(), "exclude")?;
        let mut notes_by_coord: BTreeMap<CellCoord, CellExclusionNote> =
            std::mem::take(&mut ds.exclusion_notes).into_iter().map(|entry| (entry.coord, entry)).collect();
        for &coord in &coords {
            ds.set_excluded(coord, true)?;
            notes_by_coord.insert(
                coord,
                CellExclusionNote { coord, reason_tag: p.reason_tag.clone(), note: note.clone(), timestamp_utc: timestamp_utc.clone() },
            );
        }
        ds.exclusion_notes = notes_by_coord.into_values().collect();
        Ok(coords.len())
    })?;
    let msg = format!("excluded {count} cell(s) with reason `{}`", p.reason_tag);
    Ok(recalc.outcome(
        "table.excludeCellsWithReason",
        &msg,
        json!({
            "sheet_id": sheet_id.as_str(),
            "count": count,
            "reason_tag": p.reason_tag,
            "note": note,
            "timestamp_utc": timestamp_utc,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 10. table.exclusionAuditReport
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExclusionAuditReportParams {
    /// Optional sheet ID to filter report.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
}

fn collect_sheet_exclusions(ds: &DataSheet, entries: &mut Vec<Value>, annotated_count: &mut usize) {
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            for (row, sub_cells) in xy.x_cells.iter().enumerate() {
                for (subcol, cell) in sub_cells.iter().enumerate() {
                    if cell.excluded {
                        entries.push(json!({
                            "sheet_id": ds.id.as_str(),
                            "sheet_title": ds.title,
                            "target": "x",
                            "row": row,
                            "col": Value::Null,
                            "subcol": subcol,
                            "coord": { "row": row, "subcol": subcol, "target": "x" },
                            "has_reason": false,
                            "reason_tag": Value::Null,
                            "note": Value::Null,
                            "timestamp_utc": Value::Null,
                        }));
                    }
                }
            }
        }
        TableArchetype::Survival(surv) => {
            for (row, cell) in surv.times.iter().enumerate() {
                if cell.excluded {
                    entries.push(json!({
                        "sheet_id": ds.id.as_str(),
                        "sheet_title": ds.title,
                        "target": "x",
                        "row": row,
                        "col": Value::Null,
                        "subcol": 0,
                        "coord": { "row": row, "subcol": 0, "target": "x" },
                        "has_reason": false,
                        "reason_tag": Value::Null,
                        "note": Value::Null,
                        "timestamp_utc": Value::Null,
                    }));
                }
            }
        }
        _ => {}
    }

    let rows = ds.archetype.row_count();
    let cols = ds.archetype.column_count();
    for row in 0..rows {
        for col in 0..cols {
            let subcols = column_subcolumn_count(&ds.archetype, col);
            for subcol in 0..subcols {
                let coord = CellCoord::new(row, col, subcol);
                if !ds.archetype.data_cell(coord).is_some_and(|cell| cell.excluded) {
                    continue;
                }
                let note_opt = ds.exclusion_note(coord);
                if note_opt.is_some() {
                    *annotated_count += 1;
                }
                entries.push(json!({
                    "sheet_id": ds.id.as_str(),
                    "sheet_title": ds.title,
                    "row": row,
                    "col": col,
                    "subcol": subcol,
                    "coord": { "row": row, "col": col, "subcol": subcol },
                    "has_reason": note_opt.is_some(),
                    "reason_tag": note_opt.map(|n| n.reason_tag.as_str()),
                    "note": note_opt.map(|n| n.note.as_str()),
                    "timestamp_utc": note_opt.map(|n| n.timestamp_utc.as_str()),
                }));
            }
        }
    }
}

pub(crate) fn exec_exclusion_audit_report(ctx: &mut Ctx<'_>, p: ExclusionAuditReportParams) -> Result<CommandOutcome, EngineError> {
    let target_id = p.sheet_id.as_deref().map(parse_sheet_id).transpose()?;
    let doc = ctx.session.document();
    let mut entries = Vec::new();
    let mut annotated_count = 0usize;

    if let Some(ref sid) = target_id {
        let ds = require_data_sheet(doc, sid)?;
        collect_sheet_exclusions(ds, &mut entries, &mut annotated_count);
    } else {
        for ds in &doc.data_sheets {
            collect_sheet_exclusions(ds, &mut entries, &mut annotated_count);
        }
    }

    let total_excluded = entries.len();
    Ok(CommandOutcome::read_only(
        "table.exclusionAuditReport",
        format!("audited {total_excluded} excluded cell(s)"),
        json!({
            "sheet_id": target_id.as_ref().map(SheetId::as_str),
            "total_excluded": total_excluded,
            "annotated_count": annotated_count,
            "unannotated_count": total_excluded - annotated_count,
            "exclusions": entries,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 11. table.clearCells
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ClearCellsParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Clear all data cells across the sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<bool>,
    /// When `all` is true, also clear X/time cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_x: Option<bool>,
    /// Detach live linked regions on this sheet (all regions unless `region_id` is supplied).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlink: Option<bool>,
    /// When `unlink` is true, detach only the linked region matching this identifier.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_id: Option<String>,
    #[serde(flatten)]
    pub bounds: FlatRangeBounds,
    /// List of cell coordinates to clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<Vec<CoordInput>>,
    /// Single cell coordinate `{ row, col, subcol? }`.
    #[schemars(with = "Option<FlatCoordInput>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coord: Option<Box<CoordInput>>,
}

fn clear_all_cells_in_sheet(ds: &mut DataSheet, clear_x: bool) -> Result<usize, EngineError> {
    let rows = ds.archetype.row_count();
    let cols = ds.archetype.column_count();
    let mut cleared = 0usize;
    for r in 0..rows {
        if clear_x && matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)) {
            if let TableArchetype::Xy(xy) = &mut ds.archetype
                && matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. })
            {
                if let Some(slot) = xy.x_cells.get_mut(r).and_then(|v| v.first_mut())
                    && slot.excluded
                {
                    slot.excluded = false;
                    cleared = cleared.saturating_add(1);
                }
            } else {
                let x_subcols = x_subcolumn_count(&ds.archetype);
                for s in 0..x_subcols {
                    ds.set_x_or_time_cell(r, s, Cell::empty())?;
                    cleared = cleared.saturating_add(1);
                }
            }
        }
        for c in 0..cols {
            let is_calc_mv = matches!(
                &ds.archetype,
                TableArchetype::MultipleVariables(mv)
                    if mv.variables.get(c).is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. }))
            );
            if is_calc_mv {
                continue;
            }
            let subcols = column_subcolumn_count(&ds.archetype, c);
            for s in 0..subcols {
                ds.set_cell(CellCoord::new(r, c, s), Cell::empty())?;
                cleared = cleared.saturating_add(1);
            }
        }
    }
    Ok(cleared)
}

pub(crate) fn exec_clear_cells(ctx: &mut Ctx<'_>, p: ClearCellsParams) -> Result<CommandOutcome, EngineError> {
    let range_opt = p.bounds.resolve_range()?;
    let raw_id = p.sheet_id.clone();

    let (id, cleared, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, true, |ds| {
        let unlink = p.unlink.unwrap_or(false);
        let target_region_id = p.region_id.as_deref();
        if unlink
            && let Some(rid) = target_region_id
            && !ds.linked_regions.iter().any(|r| r.id == rid)
        {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("linked region `{rid}` not found on `{}`", ds.id)));
        }
        let check_remaining_links = !unlink || target_region_id.is_some();
        let skip_region_id = if unlink { target_region_id } else { None };
        let mut cleared = 0usize;
        if p.all.unwrap_or(false) {
            if check_remaining_links && let Some(region) = ds.linked_regions.iter().find(|r| skip_region_id != Some(r.id.as_str())) {
                return Err(linked_region_conflict_error(&ds.id, region, "clear", None));
            }
            cleared = clear_all_cells_in_sheet(ds, p.clear_x.unwrap_or(false))?;
        } else if let Some(range) = range_opt {
            validate_cell_range_bounds(ds, range, false)?;
            ensure_mv_columns_editable(ds, range.start.col..=range.end.col)?;
            if check_remaining_links {
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        for s in range.start.subcol..=range.end.subcol {
                            ensure_coord_outside_linked_regions_except(ds, CellCoord::new(r, c, s), "clear", skip_region_id)?;
                        }
                    }
                }
            }
            for r in range.start.row..=range.end.row {
                for c in range.start.col..=range.end.col {
                    for s in range.start.subcol..=range.end.subcol {
                        ds.set_cell(CellCoord::new(r, c, s), Cell::empty())?;
                        cleared = cleared.saturating_add(1);
                    }
                }
            }
        } else if let Some(coords) = p.cells {
            let resolved: Vec<CellCoord> = coords.iter().map(CoordInput::resolve).collect::<Result<_, _>>()?;
            ensure_mv_columns_editable(ds, resolved.iter().map(|c| c.col))?;
            if check_remaining_links {
                for coord in resolved.iter().copied() {
                    ensure_coord_outside_linked_regions_except(ds, coord, "clear", skip_region_id)?;
                }
            }
            for coord in resolved {
                ds.set_cell(coord, Cell::empty())?;
                cleared = cleared.saturating_add(1);
            }
        } else {
            let coord = CoordInput { coord: p.coord, row: p.bounds.row, col: p.bounds.col, subcol: p.bounds.subcol }.resolve()?;
            ensure_mv_columns_editable(ds, std::iter::once(coord.col))?;
            if check_remaining_links {
                ensure_coord_outside_linked_regions_except(ds, coord, "clear", skip_region_id)?;
            }
            ds.set_cell(coord, Cell::empty())?;
            cleared = 1;
        }

        if unlink {
            match target_region_id {
                Some(rid) => ds.linked_regions.retain(|r| r.id != rid),
                None => ds.linked_regions.clear(),
            }
        }
        Ok(cleared)
    })?;
    Ok(recalc.outcome(
        "table.clearCells",
        "cleared cells",
        json!({
            "sheet_id": id.as_str(),
            "cleared_count": cleared,
        }),
    ))
}
