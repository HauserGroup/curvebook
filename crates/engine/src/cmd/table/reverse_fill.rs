//! Row-reversal (`table.reverseRows`) and numeric/row-title series fill (`table.fillSeries`) commands.

use curvebook_doc::{
    Cell, CellCoord, DocError, InternalLinkKind, LinkSource, MAX_SHEET_CELLS, ProjectDocument, TableArchetype, VariableSource, XColumnMode,
    validate_project_cells, validate_rows, validate_title,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::cells::mutate_doc_data_sheet_and_recalc;
use super::convert::{RowMap, remap_dependents_for_row_edit};
use super::schema::{linked_region_conflict_error, normalize_range_bounds};
use super::structure::{grow_archetype_rows, per_row_slot_stride};
use crate::cmd::Ctx;
use crate::cmd::helpers::{
    bad_input, bad_input_ptr, column_subcolumn_count, ensure_sheet_not_frozen, parse_sheet_id, require_data_sheet, require_unfrozen_data_sheet_mut,
};
use crate::{CommandOutcome, EngineError};

/// Parameters for `table.reverseRows`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReverseRowsParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional inclusive zero-based start row of the range to reverse (default `0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Optional inclusive zero-based end row of the range to reverse (default last row).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_row: Option<usize>,
}

/// Target column or row-title slot for `table.fillSeries`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FillSeriesTarget {
    /// Fill the independent `X` column (`XyTable`) or elapsed-time column (`SurvivalTable`).
    #[serde(alias = "XColumn", alias = "x", alias = "time")]
    XColumn {
        /// Optional zero-based X subcolumn index (default `0`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subcol: Option<usize>,
    },
    /// Fill a data-set, cohort, variable, or group column.
    #[serde(alias = "DataColumn", alias = "column", alias = "data")]
    DataColumn {
        /// Zero-based data column index.
        col: usize,
        /// Optional zero-based subcolumn index (default `0`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subcol: Option<usize>,
    },
    /// Fill row titles (or `PartsOfWhole` slice labels) using formatted series values plus optional `prefix`/`suffix`.
    #[serde(alias = "RowTitles", alias = "row_title")]
    RowTitles,
}

/// Progression law for `table.fillSeries`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum FillSeriesProgression {
    /// Additive progression `v_i = start_value + i * step`.
    #[default]
    #[serde(alias = "Arithmetic", alias = "linear")]
    Arithmetic,
    /// Multiplicative progression `v_i = start_value * step^i`.
    #[serde(alias = "Geometric", alias = "logarithmic", alias = "log")]
    Geometric,
}

/// Parameters for `table.fillSeries`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FillSeriesParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Destination slot (`x_column`, `data_column`, or `row_titles`).
    pub target: FillSeriesTarget,
    /// Zero-based starting row index (default `0`).
    #[serde(default)]
    pub start_row: usize,
    /// Number of sequential entries to write (`>= 1`).
    #[schemars(range(min = 1))]
    pub count: usize,
    /// Initial finite numeric value for step `0`.
    pub start_value: f64,
    /// Non-zero finite increment (arithmetic) or positive multiplier ratio (geometric).
    pub step: f64,
    /// Progression type: `arithmetic` (default) or `geometric`.
    #[serde(default)]
    pub progression: FillSeriesProgression,
    /// Optional text prefix prepended when `target` is `row_titles`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Optional text suffix appended when `target` is `row_titles`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
}

fn resolve_reverse_bounds(total_rows: usize, start_row: Option<usize>, end_row: Option<usize>) -> Result<Option<(usize, usize)>, EngineError> {
    if total_rows == 0 {
        if start_row.is_some() {
            return Err(bad_input_ptr("/start_row", "`start_row` out of bounds for empty table"));
        }
        if end_row.is_some() {
            return Err(bad_input_ptr("/end_row", "`end_row` out of bounds for empty table"));
        }
        return Ok(None);
    }
    let start = start_row.unwrap_or(0);
    let end = end_row.unwrap_or(total_rows - 1);
    if start >= total_rows {
        return Err(bad_input_ptr("/start_row", format!("`start_row` ({start}) out of range (row count {total_rows})")));
    }
    if end >= total_rows {
        return Err(bad_input_ptr("/end_row", format!("`end_row` ({end}) out of range (row count {total_rows})")));
    }
    if start > end {
        return Err(bad_input_ptr("/start_row", format!("`start_row` ({start}) must be <= `end_row` ({end})")));
    }
    Ok(Some((start, end)))
}

fn ensure_reverse_outside_linked_regions(
    doc: &ProjectDocument,
    ds: &curvebook_doc::DataSheet,
    r_start: usize,
    r_end: usize,
) -> Result<(), EngineError> {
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
            return Err(linked_region_conflict_error(&ds.id, region, "reverse rows overlapping", None));
        }
    }
    for other in &doc.data_sheets {
        for region in &other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &region.spec.source
                && *sheet_id == ds.id
            {
                let min_row = range.start.row.min(range.end.row);
                let max_row = range.start.row.max(range.end.row);
                if min_row <= r_end && r_start <= max_row {
                    return Err(bad_input(format!(
                        "cannot reverse rows overlapping live linked source range `{}` on sheet `{}`",
                        region.id, other.id
                    ))
                    .with_remediation("Reverse rows outside the linked source range, or unlink the dependent range first."));
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn exec_reverse_rows(ctx: &mut Ctx<'_>, p: ReverseRowsParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    let (perm, rows_reversed, changed) = {
        let ds = require_data_sheet(&ctx.session.doc, &sheet_id)?;
        ensure_sheet_not_frozen(ds)?;
        let total_rows = ds.archetype.row_count();
        let Some((r_start, r_end)) = resolve_reverse_bounds(total_rows, p.start_row, p.end_row)? else {
            return Ok(CommandOutcome::read_only(
                "table.reverseRows",
                "no rows to reverse",
                json!({
                    "sheet_id": sheet_id.as_str(),
                    "rows_reversed": 0_usize,
                    "changed": false,
                    "materialized_generated_x": false,
                    "recalculated_sheets": 0_usize,
                    "refreshed_links": 0_usize,
                }),
            ));
        };
        ensure_reverse_outside_linked_regions(&ctx.session.doc, ds, r_start, r_end)?;
        let rows_reversed = r_end.saturating_sub(r_start).saturating_add(1);
        let mut perm: Vec<usize> = (0..total_rows).collect();
        if let Some(slice) = perm.get_mut(r_start..=r_end) {
            slice.reverse();
        }
        let changed = perm.iter().enumerate().any(|(new_row, &old_row)| new_row != old_row);
        (perm, rows_reversed, changed)
    };

    if !changed {
        return Ok(CommandOutcome::read_only(
            "table.reverseRows",
            "row range has fewer than two rows; nothing to reverse",
            json!({
                "sheet_id": sheet_id.as_str(),
                "rows_reversed": rows_reversed,
                "changed": false,
                "materialized_generated_x": false,
                "recalculated_sheets": 0_usize,
                "refreshed_links": 0_usize,
            }),
        ));
    }

    // Reversing a slice is an involution, so `inv_perm == perm`.
    let inv_perm = perm.clone();
    let raw_id = p.sheet_id.clone();
    let mut materialized_generated_x = false;
    let mut pinned_entry_order_cols: Vec<String> = Vec::new();
    let mut remap_warnings: Vec<String> = Vec::new();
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
        let row_map = RowMap::Permute { inv_perm: inv_perm.clone() };
        remap_dependents_for_row_edit(doc, id, &row_map, &mut remap_warnings)?;
        pinned_entry_order_cols = super::sort_rows::pin_mv_entry_order_before_row_edit(doc, id, 2);
        {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            materialized_generated_x = matches!(&ds.archetype, TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }));
            ds.permute_rows(&perm)?;
            ds.validate()?;
        }
        Ok(())
    })?;

    let mut warnings = Vec::new();
    if materialized_generated_x {
        warnings.push(format!("materialized generated X sequence into explicit Numbers column on `{id}` so (X, Y) pairs stay aligned"));
    }
    if !pinned_entry_order_cols.is_empty() {
        warnings.push(format!(
            "pinned EntryOrder categorical level order to pre-reverse sequence on column(s) [{}] of `{id}`",
            pinned_entry_order_cols.join(", ")
        ));
    }
    warnings.extend(remap_warnings);
    Ok(recalc.outcome_with_warnings(
        "table.reverseRows",
        "reversed table rows",
        json!({
            "sheet_id": id.as_str(),
            "rows_reversed": rows_reversed,
            "changed": true,
            "materialized_generated_x": materialized_generated_x,
        }),
        warnings,
    ))
}

/// Compute `count` strictly finite numeric series values for [`FillSeriesProgression`].
///
/// Rejects `count == 0`, non-finite inputs, `step == 0.0`, invalid geometric inputs
/// (`start_value == 0.0` or `step <= 0.0`), and any finite-`f64` overflow along the sequence.
pub fn compute_fill_series_values(start_value: f64, step: f64, count: usize, progression: FillSeriesProgression) -> Result<Vec<f64>, EngineError> {
    if count == 0 {
        return Err(bad_input_ptr("/count", "`count` must be >= 1"));
    }
    validate_rows(count)?;
    if !start_value.is_finite() {
        return Err(bad_input_ptr("/start_value", "`start_value` must be a finite number"));
    }
    if !step.is_finite() {
        return Err(bad_input_ptr("/step", "`step` must be a finite number"));
    }
    if step == 0.0 {
        return Err(bad_input_ptr("/step", "`step` must be non-zero"));
    }
    if progression == FillSeriesProgression::Geometric {
        if start_value == 0.0 {
            return Err(bad_input_ptr("/start_value", "geometric progression requires a non-zero `start_value`")
                .with_remediation("Supply a non-zero `start_value`, or switch `progression` to `arithmetic`."));
        }
        if step <= 0.0 {
            return Err(bad_input_ptr("/step", "geometric progression requires `step > 0`")
                .with_remediation("Supply a strictly positive multiplicative ratio `step > 0`, or switch `progression` to `arithmetic`."));
        }
    }
    let mut values = Vec::with_capacity(count);
    for i in 0..count {
        let raw = match progression {
            FillSeriesProgression::Arithmetic => {
                #[allow(clippy::cast_precision_loss)]
                let idx_f = i as f64;
                start_value + idx_f * step
            }
            FillSeriesProgression::Geometric => {
                let exp = i32::try_from(i).map_err(|_| bad_input_ptr("/count", "series length exceeds exponent range"))?;
                let factor = step.powi(exp);
                if !factor.is_finite() {
                    return Err(bad_input_ptr("/step", format!("geometric series overflowed finite range at step {i}"))
                        .with_remediation("Reduce `count`, `start_value`, or `step` so all values remain finite."));
                }
                start_value * factor
            }
        };
        if !raw.is_finite() {
            return Err(bad_input_ptr("/step", format!("series value overflowed finite range at step {i}"))
                .with_remediation("Reduce `count`, `start_value`, or `step` so all values remain finite."));
        }
        values.push(if raw == 0.0 { 0.0 } else { raw });
    }
    Ok(values)
}

fn ensure_fill_data_col_outside_linked_regions(
    ds: &curvebook_doc::DataSheet,
    start_row: usize,
    end_row_excl: usize,
    col: usize,
    subcol: usize,
) -> Result<(), EngineError> {
    if end_row_excl == 0 || start_row >= end_row_excl {
        return Ok(());
    }
    let end_row = end_row_excl - 1;
    for region in &ds.linked_regions {
        if region.is_empty_footprint() {
            continue;
        }
        let overlaps = match &region.owned_cells {
            Some(coords) => coords.iter().any(|c| c.col == col && c.subcol == subcol && c.row >= start_row && c.row <= end_row),
            None => {
                let b = normalize_range_bounds(region.target_range);
                let cs = (col, subcol);
                b.min_row <= end_row && start_row <= b.max_row && b.min_cs <= cs && cs <= b.max_cs
            }
        };
        if overlaps {
            return Err(linked_region_conflict_error(&ds.id, region, "fill series overlapping", None));
        }
    }
    Ok(())
}

pub(crate) fn exec_fill_series(ctx: &mut Ctx<'_>, p: FillSeriesParams) -> Result<CommandOutcome, EngineError> {
    let prefix = p.prefix.as_deref().unwrap_or("");
    let suffix = p.suffix.as_deref().unwrap_or("");
    if !matches!(p.target, FillSeriesTarget::RowTitles) {
        if !prefix.is_empty() {
            return Err(bad_input_ptr("/prefix", "`prefix` is only supported when `target` is `row_titles`")
                .with_remediation("Omit `prefix` when filling numeric X or data columns, or target `row_titles`."));
        }
        if !suffix.is_empty() {
            return Err(bad_input_ptr("/suffix", "`suffix` is only supported when `target` is `row_titles`")
                .with_remediation("Omit `suffix` when filling numeric X or data columns, or target `row_titles`."));
        }
    }

    let values = compute_fill_series_values(p.start_value, p.step, p.count, p.progression)?;
    let end_row = p.start_row.checked_add(p.count).ok_or_else(|| bad_input_ptr("/count", "target row range overflow"))?;
    validate_rows(end_row)?;

    let row_title_strings: Vec<String> = if matches!(p.target, FillSeriesTarget::RowTitles) {
        let mut out = Vec::with_capacity(values.len());
        for &v in &values {
            let formatted = format!("{prefix}{v}{suffix}");
            validate_title(&formatted)?;
            out.push(formatted);
        }
        out
    } else {
        Vec::new()
    };

    let raw_id = p.sheet_id.clone();
    let target = p.target.clone();
    let start_row = p.start_row;
    let first_value = values.first().copied().unwrap_or(p.start_value);
    let last_value = values.last().copied().unwrap_or(p.start_value);

    let (id, new_row_count, recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let cur_slots = doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots());
        let other_cells = doc.total_allocated_cells()?.saturating_sub(cur_slots);
        let ds = require_unfrozen_data_sheet_mut(doc, id)?;

        match &target {
            FillSeriesTarget::XColumn { subcol } => {
                let sc = subcol.unwrap_or(0);
                match &ds.archetype {
                    TableArchetype::Xy(xy) => {
                        if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
                            return Err(bad_input_ptr("/target", "cannot fill into a read-only generated X sequence column").with_remediation(
                                "Switch the X column mode to Numbers (`table.setXMode` or Table Design) before filling explicit X values.",
                            ));
                        }
                        let width = xy.x_mode.subcolumn_count().max(1);
                        if sc >= width {
                            return Err(bad_input_ptr("/target/subcol", format!("X subcolumn {sc} out of range (width {width})")));
                        }
                    }
                    TableArchetype::Survival(_) => {
                        if sc > 0 {
                            return Err(bad_input_ptr("/target/subcol", format!("Survival time column has only subcolumn 0 (got {sc})")));
                        }
                    }
                    _ => {
                        return Err(bad_input_ptr("/target", "X/Time column target requires an XY or Survival data table")
                            .with_remediation("Choose `data_column` or `row_titles` for this table archetype."));
                    }
                }
            }
            FillSeriesTarget::DataColumn { col, subcol } => {
                let col_count = ds.archetype.column_count();
                if *col >= col_count {
                    return Err(bad_input_ptr("/target/col", format!("column {col} out of range (column count {col_count})")));
                }
                let sc = subcol.unwrap_or(0);
                let width = column_subcolumn_count(&ds.archetype, *col);
                if sc >= width {
                    return Err(bad_input_ptr("/target/subcol", format!("subcolumn {sc} out of range on column {col} (width {width})")));
                }
                if let TableArchetype::MultipleVariables(mv) = &ds.archetype
                    && let Some(var) = mv.variables.get(*col)
                    && matches!(var.source, VariableSource::Calculated { .. })
                {
                    return Err(bad_input_ptr("/target/col", format!("column `{}` is a read-only calculated variable", var.title))
                        .with_remediation("Unlink the calculated variable (`table.unlinkCalculatedVariable`) or target an entered column instead."));
                }
                ensure_fill_data_col_outside_linked_regions(ds, start_row, end_row, *col, sc)?;
            }
            FillSeriesTarget::RowTitles => {}
        }

        let existing_rows = ds.archetype.row_count();
        if end_row > existing_rows {
            let added_rows = end_row.saturating_sub(existing_rows);
            let added_slots = added_rows.checked_mul(per_row_slot_stride(&ds.archetype)).unwrap_or(MAX_SHEET_CELLS + 1);
            let next_sheet_slots = cur_slots.saturating_add(added_slots);
            if next_sheet_slots > MAX_SHEET_CELLS {
                return Err(DocError::TooManyCells { count: next_sheet_slots, max: MAX_SHEET_CELLS }.into());
            }
            validate_project_cells(other_cells, next_sheet_slots)?;
            grow_archetype_rows(ds, end_row)?;
        }

        let mut row_renames: Vec<(String, String)> = Vec::new();
        match &target {
            FillSeriesTarget::XColumn { subcol } => {
                let sc = subcol.unwrap_or(0);
                for (offset, &v) in values.iter().enumerate() {
                    let row = start_row + offset;
                    if let Some(cell) = ds.archetype.x_or_time_cell_mut(row, sc) {
                        *cell = Cell::number(v);
                    }
                }
            }
            FillSeriesTarget::DataColumn { col, subcol } => {
                let sc = subcol.unwrap_or(0);
                for (offset, &v) in values.iter().enumerate() {
                    let row = start_row + offset;
                    if let Some(cell) = ds.archetype.data_cell_mut(CellCoord::new(row, *col, sc)) {
                        *cell = Cell::number(v);
                    }
                }
                if !ds.plate_well_origins.is_empty() {
                    ds.plate_well_origins
                        .retain(|o| !(o.coord.col == *col && o.coord.subcol == sc && o.coord.row >= start_row && o.coord.row < end_row));
                }
                if let TableArchetype::MultipleVariables(mv) = &mut ds.archetype
                    && let Some(var) = mv.variables.get_mut(*col)
                {
                    var.refresh_inferred_role();
                }
            }
            FillSeriesTarget::RowTitles => {
                let total_rows = ds.archetype.row_count();
                let titles = ds.archetype.row_titles_mut();
                if titles.len() < total_rows {
                    titles.resize_with(total_rows, String::new);
                }
                for (offset, label) in row_title_strings.iter().enumerate() {
                    let row = start_row + offset;
                    if let Some(slot) = titles.get_mut(row) {
                        row_renames.push((slot.clone(), label.clone()));
                        *slot = label.clone();
                    }
                }
            }
        }

        ds.prune_stale_exclusion_notes();
        ds.prune_stale_cell_metadata();
        ds.validate()?;
        let row_count_after = ds.archetype.row_count();
        if !row_renames.is_empty() {
            super::titles::propagate_volcano_pinned_label_renames(doc, id, &row_renames);
        }
        Ok(row_count_after)
    })?;

    Ok(recalc.outcome(
        "table.fillSeries",
        "filled series",
        json!({
            "sheet_id": id.as_str(),
            "start_row": start_row,
            "count": values.len(),
            "row_count": new_row_count,
            "first_value": first_value,
            "last_value": last_value,
        }),
    ))
}

#[cfg(test)]
mod f19_f22_tests {
    use curvebook_doc::{CellCoord, PlateCellOrigin, SheetId, TableArchetype, VariableRole};
    use serde_json::json;

    use crate::Session;

    #[test]
    fn f19_f22_fill_series_propagates_volcano_labels_through_transforms_and_refreshes_mv_role() {
        // 1. RowTitles fillSeries propagates Volcano pinned labels through a Normalize -> MultipleRowTTests chain.
        let mut s = Session::new();
        s.execute(
            "table.importCsv",
            json!({ "sheet_id": "d1", "archetype": "column", "has_row_titles": true, "csv": ",A,B,C,D\nGene1,1,3,10,14\nGene2,4,2,25,20\nGene3,9,8,40,35\n" }),
        )
        .unwrap();
        s.execute("transform.run", json!({ "sheet_id": "norm1", "source_sheet_id": "d1", "kind": "normalize" })).unwrap();
        s.execute("stats.run", json!({ "sheet_id": "mr1", "source_sheet_id": "norm1", "kind": "multiple_row_t_tests" })).unwrap();
        s.execute("graph.create", json!({ "sheet_id": "gv", "data_sheet_id": "mr1", "kind": "volcano" })).unwrap();
        let mut doc = s.document().clone();
        doc.graph_sheet_mut(&SheetId::new("gv")).unwrap().spec.volcano.pinned_labels = vec![String::from("Gene1")];
        let mut s = Session::from_document(doc);

        s.execute(
            "table.fillSeries",
            json!({ "sheet_id": "d1", "target": { "kind": "row_titles" }, "start_row": 0, "count": 2, "start_value": 1.0, "step": 1.0, "prefix": "Hit_" }),
        )
        .unwrap();
        assert_eq!(s.document().graph_sheet(&SheetId::new("gv")).unwrap().spec.volcano.pinned_labels, vec![String::from("Hit_1")]);

        // 2. DataColumn fillSeries refreshes inferred MV variable role and prunes overwritten plate_well_origins.
        let mut smv = Session::new();
        smv.execute("sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 1, "rows": 2 })).unwrap();
        smv.execute(
            "table.setCells",
            json!({ "sheet_id": "mv", "edits": [{ "row": 0, "col": 0, "value": "A" }, { "row": 1, "col": 0, "value": "B" }] }),
        )
        .unwrap();
        let mut doc_mv = smv.document().clone();
        doc_mv
            .data_sheet_mut(&SheetId::new("mv"))
            .unwrap()
            .plate_well_origins
            .push(PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A1") });
        let mut smv = Session::from_document(doc_mv);
        let TableArchetype::MultipleVariables(before_mv) = &smv.document().data_sheet(&SheetId::new("mv")).unwrap().archetype else {
            panic!("expected MV");
        };
        assert_eq!(before_mv.variables[0].role, VariableRole::Categorical);

        smv.execute(
            "table.fillSeries",
            json!({ "sheet_id": "mv", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 2, "start_value": 10.0, "step": 5.0 }),
        )
        .unwrap();
        let ds_mv = smv.document().data_sheet(&SheetId::new("mv")).unwrap();
        let TableArchetype::MultipleVariables(after_mv) = &ds_mv.archetype else {
            panic!("expected MV");
        };
        assert_eq!(after_mv.variables[0].role, VariableRole::Continuous);
        assert!(ds_mv.plate_well_origins.is_empty());
    }

    #[test]
    fn f66_reverse_rows_pins_text_only_mv_column_entry_order() {
        use curvebook_doc::LevelOrderKind;

        let mut s = Session::new();
        s.execute(
            "sheet.createData",
            json!({
                "sheet_id": "mv-lbl",
                "kind": "multiple_variables",
                "rows": 3,
                "variables": [{ "title": "Outcome", "role": "label" }, { "title": "X", "role": "continuous" }]
            }),
        )
        .unwrap();
        s.execute(
            "table.setCells",
            json!({
                "sheet_id": "mv-lbl",
                "edits": [
                    { "row": 0, "col": 0, "value": "No" },
                    { "row": 1, "col": 0, "value": "Yes" },
                    { "row": 2, "col": 0, "value": "No" },
                    { "row": 0, "col": 1, "value": 1.0 },
                    { "row": 1, "col": 1, "value": 2.0 },
                    { "row": 2, "col": 1, "value": 3.0 }
                ]
            }),
        )
        .unwrap();
        s.execute("table.reverseRows", json!({ "sheet_id": "mv-lbl" })).unwrap();
        let TableArchetype::MultipleVariables(mv) = &s.document().data_sheet(&SheetId::new("mv-lbl")).unwrap().archetype else {
            panic!("expected MV");
        };
        assert_eq!(mv.variables[0].level_order.order, LevelOrderKind::Explicit(vec![String::from("No"), String::from("Yes")]));
    }
}
