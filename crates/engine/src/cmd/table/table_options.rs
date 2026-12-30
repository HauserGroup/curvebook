//! Retroactive table-structure option setters (`R34.8` Slice 3):
//! - `table.setRowTitlesExpanded`
//! - `table.setColumnDesignHint`
//! - `table.setXyMode`
//! - `table.setGroupedStructure`

use curvebook_doc::{
    Cell, CellValue, ColumnDesignHint, DataSheet, DocError, LinkSource, ProjectDocument, SequenceProgression, SheetId, SubcolumnMode, TableArchetype,
    ThreeWayColumnGrouping, XColumnMode, validate_cell_grid, validate_title,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::Ctx;
use super::super::helpers::{bad_input, bad_input_ptr, ensure_sheet_not_frozen, parse_sheet_id, prune_out_of_bounds_point_overrides};
use super::super::project::recalculate_dirty_with_links_and_warnings;
use super::validate_project_cell_budget_after_change;
use crate::{CommandOutcome, EngineError, ErrorCode};

/// Deserialize an optional nullable field so omitted (`None`) is distinct from explicit JSON `null` (`Some(None)`).
fn de_present_opt<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

fn find_data_sheet_idx(doc: &ProjectDocument, sheet_id: &SheetId) -> Result<usize, EngineError> {
    doc.data_sheets
        .iter()
        .position(|ds| ds.id == *sheet_id)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))
}

fn ensure_no_frozen_downstream_link(doc: &ProjectDocument, target_sheet_id: &SheetId) -> Result<(), EngineError> {
    super::convert::ensure_no_frozen_downstream_link_matching(doc, target_sheet_id, |_, region| {
        matches!(
            &region.spec.source,
            LinkSource::InternalSheet { sheet_id, kind: curvebook_doc::InternalLinkKind::DataSheet, .. }
                if *sheet_id == *target_sheet_id
        )
    })
}

// ============================================================================
// 1. table.setRowTitlesExpanded
// ============================================================================

/// Parameters for `table.setRowTitlesExpanded`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetRowTitlesExpandedParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Whether the `Row Titles` stub column is visibly expanded (`true`) or collapsed (`false`).
    pub expanded: bool,
}

fn row_titles_expanded_slot<'a>(arch: &'a mut TableArchetype, sheet_id: &SheetId) -> Result<&'a mut bool, EngineError> {
    match arch {
        TableArchetype::Xy(t) => Ok(&mut t.row_titles_expanded),
        TableArchetype::Column(t) => Ok(&mut t.row_titles_expanded),
        TableArchetype::Survival(t) => Ok(&mut t.row_titles_expanded),
        TableArchetype::MultipleVariables(t) => Ok(&mut t.row_titles_expanded),
        TableArchetype::Nested(t) => Ok(&mut t.row_titles_expanded),
        TableArchetype::Grouped(_) | TableArchetype::Contingency(_) | TableArchetype::PartsOfWhole(_) => {
            let kind = arch.kind();
            Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("row titles on `{}` ({kind:?}) are always structural and cannot be collapsed in document state", sheet_id.as_str()),
            )
            .with_remediation("`table.setRowTitlesExpanded` applies to XY, Column, Survival, MultipleVariables, and Nested tables."))
        }
    }
}

pub(crate) fn exec_set_row_titles_expanded(ctx: &mut Ctx<'_>, p: SetRowTitlesExpandedParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let idx = find_data_sheet_idx(doc, &sheet_id)?;
    let ds = doc
        .data_sheets
        .get_mut(idx)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))?;
    ensure_sheet_not_frozen(ds)?;

    let slot = row_titles_expanded_slot(&mut ds.archetype, &sheet_id)?;
    let previous = *slot;
    if previous == p.expanded {
        return Ok(CommandOutcome::read_only(
            "table.setRowTitlesExpanded",
            format!("row titles expanded state of `{}` is already `{}`", sheet_id.as_str(), p.expanded),
            json!({
                "sheet_id": sheet_id.as_str(),
                "expanded": p.expanded,
                "changed": false,
                "recalculated_sheets": 0_usize,
                "refreshed_links": 0_usize,
            }),
        ));
    }

    *slot = p.expanded;
    ds.archetype.validate()?;

    let (recalc, link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, std::slice::from_ref(&sheet_id), None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;

    Ok(CommandOutcome::mutated(
        "table.setRowTitlesExpanded",
        format!("set row_titles_expanded on `{}` to `{}`", sheet_id.as_str(), p.expanded),
        json!({
            "sheet_id": sheet_id.as_str(),
            "previous_expanded": previous,
            "expanded": p.expanded,
            "changed": true,
            "recalculated_sheets": recalc.recalculated_sheets,
            "refreshed_links": recalc.refreshed_links,
            "failed_count": recalc.failed_result_sheets.len(),
            "failed_result_sheets": recalc.failed_json(),
        }),
    )
    .with_warnings(link_warnings))
}

// ============================================================================
// 2. table.setColumnDesignHint
// ============================================================================

/// Wire-level representation of [`ColumnDesignHint`] with JSON Schema support.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ColumnDesignHintInput {
    /// Unmatched replicates stacked down each group column.
    #[serde(alias = "unpaired", alias = "unpaired_replicates", alias = "unpairedreplicates")]
    UnpairedReplicates,
    /// Matched subject/block measured across columns at row `r`.
    #[serde(alias = "paired", alias = "repeated", alias = "paired_repeated_measures", alias = "pairedrepeatedmeasures")]
    PairedRepeatedMeasures,
    /// Pre-computed group mean and spread entered directly (requires pre-summarized `subcolumn_mode`).
    #[serde(alias = "precomputed", alias = "precomputed_error", alias = "precomputederror")]
    PrecomputedError,
}

impl From<ColumnDesignHintInput> for ColumnDesignHint {
    fn from(val: ColumnDesignHintInput) -> Self {
        match val {
            ColumnDesignHintInput::UnpairedReplicates => Self::UnpairedReplicates,
            ColumnDesignHintInput::PairedRepeatedMeasures => Self::PairedRepeatedMeasures,
            ColumnDesignHintInput::PrecomputedError => Self::PrecomputedError,
        }
    }
}

/// Parameters for `table.setColumnDesignHint`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetColumnDesignHintParams {
    /// Target Column data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Target experimental design hint (`UnpairedReplicates`, `PairedRepeatedMeasures`, or `PrecomputedError`).
    pub design_hint: ColumnDesignHintInput,
}

pub(crate) fn exec_set_column_design_hint(ctx: &mut Ctx<'_>, p: SetColumnDesignHintParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    let target_hint: ColumnDesignHint = p.design_hint.into();

    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let idx = find_data_sheet_idx(doc, &sheet_id)?;
    let ds = doc
        .data_sheets
        .get_mut(idx)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))?;
    ensure_sheet_not_frozen(ds)?;

    let TableArchetype::Column(col) = &mut ds.archetype else {
        return Err(bad_input_ptr(
            "/sheet_id",
            format!("table `{}` has archetype `{:?}`; `table.setColumnDesignHint` requires a Column table", sheet_id.as_str(), ds.kind()),
        )
        .with_remediation("Target a Column data sheet."));
    };

    if target_hint == ColumnDesignHint::PrecomputedError && !col.subcolumn_mode.is_pre_summarized() {
        return Err(bad_input_ptr(
            "/design_hint",
            format!(
                "cannot set design_hint to `PrecomputedError` on `{}` while subcolumn_mode is `{:?}` (not pre-summarized)",
                sheet_id.as_str(),
                col.subcolumn_mode
            ),
        )
        .with_remediation("Change the table's summary subcolumn layout via `table.setSubcolumnMode` or create a pre-summarized Column table."));
    }
    if col.subcolumn_mode.is_pre_summarized() && target_hint != ColumnDesignHint::PrecomputedError {
        return Err(bad_input_ptr(
            "/design_hint",
            format!(
                "cannot set design_hint to `{target_hint:?}` on pre-summarized Column table `{}` (subcolumn_mode `{:?}`)",
                sheet_id.as_str(),
                col.subcolumn_mode
            ),
        )
        .with_remediation(
            "Pre-summarized Column tables must remain `PrecomputedError`; adjust layout via `table.setSubcolumnMode` or create a raw Column table.",
        ));
    }

    let previous_hint = col.design_hint;
    if previous_hint == target_hint {
        return Ok(CommandOutcome::read_only(
            "table.setColumnDesignHint",
            format!("design_hint of `{}` is already `{target_hint:?}`", sheet_id.as_str()),
            json!({
                "sheet_id": sheet_id.as_str(),
                "design_hint": target_hint,
                "row_titles_expanded": col.row_titles_expanded,
                "changed": false,
                "recalculated_sheets": 0_usize,
                "refreshed_links": 0_usize,
            }),
        ));
    }

    col.design_hint = target_hint;
    if target_hint == ColumnDesignHint::PairedRepeatedMeasures {
        col.row_titles_expanded = true;
    }
    let expanded_now = col.row_titles_expanded;
    ds.archetype.validate()?;

    let (recalc, link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, std::slice::from_ref(&sheet_id), None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;

    Ok(CommandOutcome::mutated(
        "table.setColumnDesignHint",
        format!("changed Column design_hint on `{}` from `{previous_hint:?}` to `{target_hint:?}`", sheet_id.as_str()),
        json!({
            "sheet_id": sheet_id.as_str(),
            "previous_design_hint": previous_hint,
            "design_hint": target_hint,
            "row_titles_expanded": expanded_now,
            "changed": true,
            "recalculated_sheets": recalc.recalculated_sheets,
            "refreshed_links": recalc.refreshed_links,
            "failed_count": recalc.failed_result_sheets.len(),
            "failed_result_sheets": recalc.failed_json(),
        }),
    )
    .with_warnings(link_warnings))
}

// ============================================================================
// 3. table.setXyMode
// ============================================================================

/// Parameters for `table.setXyMode`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetXyModeParams {
    /// Target XY data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Target independent X-column mode (`"numbers"`, `"error_bars"`, `"generated_sequence"`, `"elapsed_time"`, `"calendar_date"`, or a structured `XColumnMode` object).
    pub x_mode: Value,
    /// When switching away from `GeneratedSequence`, materialize computed X coordinates into `x_cells` (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub materialize_sequence: Option<bool>,
}

fn parse_x_mode_input(val: &Value) -> Result<XColumnMode, EngineError> {
    if let Some(s) = val.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "numbers" | "numeric" => Ok(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }),
            "error_bars" | "errorbars" | "x_error" | "x_error_bars" => Ok(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd }),
            "generated_sequence" | "generatedsequence" | "sequence" | "generated" => {
                Ok(XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: SequenceProgression::Arithmetic })
            }
            "elapsed_time" | "elapsedtime" | "elapsed" | "time" | "date_or_elapsed_time" | "dateorelapsedtime" => {
                Ok(XColumnMode::DateOrElapsedTime { unit_label: String::from("min") })
            }
            "calendar_date" | "calendardate" | "date" => Ok(XColumnMode::DateOrElapsedTime { unit_label: String::from("Date") }),
            other => Err(bad_input_ptr(
                "/x_mode",
                format!(
                    "unsupported x_mode `{other}` (expected `numbers`, `error_bars`, `generated_sequence`, `elapsed_time`, `calendar_date`, or an `XColumnMode` object)"
                ),
            )),
        };
    }
    serde_json::from_value::<XColumnMode>(val.clone()).map_err(|err| bad_input_ptr("/x_mode", format!("invalid x_mode: {err}")))
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
fn validate_x_mode_for_rows(mode: &XColumnMode, row_count: usize) -> Result<(), EngineError> {
    mode.validate().map_err(|err| bad_input_ptr("/x_mode", format!("invalid x_mode: {err}")))?;
    if let XColumnMode::GeneratedSequence { start, step, progression } = mode {
        if !start.is_finite() {
            return Err(bad_input_ptr("/x_mode", "GeneratedSequence `start` must be finite"));
        }
        if !step.is_finite() || *step == 0.0 {
            return Err(bad_input_ptr("/x_mode", "GeneratedSequence `step` must be finite and non-zero"));
        }
        if *progression == SequenceProgression::Geometric {
            if *start == 0.0 {
                return Err(bad_input_ptr("/x_mode", "Geometric GeneratedSequence `start` must be non-zero"));
            }
            if *step <= 0.0 {
                return Err(bad_input_ptr("/x_mode", "Geometric GeneratedSequence `step` (ratio) must be strictly positive"));
            }
        }
        for r in 0..row_count {
            let val = match progression {
                SequenceProgression::Arithmetic => *start + (r as f64) * *step,
                SequenceProgression::Geometric => {
                    let Ok(exp) = i32::try_from(r) else {
                        return Err(bad_input_ptr("/x_mode", format!("Geometric GeneratedSequence row index {r} exceeds exponent range")));
                    };
                    *start * step.powi(exp)
                }
            };
            if !val.is_finite() {
                return Err(bad_input_ptr(
                    "/x_mode",
                    format!("GeneratedSequence produces a non-finite X value at row {r} (row_count = {row_count})"),
                ));
            }
        }
    }
    Ok(())
}

fn target_x_storage_width(target_mode: &XColumnMode, has_subcol0_exclusions: bool) -> usize {
    match target_mode {
        XColumnMode::GeneratedSequence { .. } => usize::from(has_subcol0_exclusions),
        XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => target_mode.subcolumn_count(),
    }
}

fn has_any_x_subcol0_exclusion(ds: &DataSheet) -> bool {
    match &ds.archetype {
        TableArchetype::Xy(xy) => xy.x_cells.iter().any(|row| row.first().is_some_and(|c| c.excluded)),
        _ => false,
    }
}

pub(crate) fn exec_set_xy_mode(ctx: &mut Ctx<'_>, p: SetXyModeParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    let target_mode = parse_x_mode_input(&p.x_mode)?;
    let materialize_sequence = p.materialize_sequence.unwrap_or(true);

    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let idx = find_data_sheet_idx(doc, &sheet_id)?;

    let (row_count, col_count, y_subs, current_mode, has_subcol0_excl) = {
        let ds = doc
            .data_sheets
            .get(idx)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))?;
        ensure_sheet_not_frozen(ds)?;
        let TableArchetype::Xy(xy) = &ds.archetype else {
            return Err(bad_input_ptr(
                "/sheet_id",
                format!("table `{}` has archetype `{:?}`; `table.setXyMode` requires an XY table", sheet_id.as_str(), ds.kind()),
            )
            .with_remediation("Target an XY data sheet."));
        };
        (xy.row_count(), xy.data_sets.len(), xy.y_subcolumn_mode.subcolumn_count(), xy.x_mode.clone(), has_any_x_subcol0_exclusion(ds))
    };

    validate_x_mode_for_rows(&target_mode, row_count)?;

    if current_mode == target_mode {
        return Ok(CommandOutcome::read_only(
            "table.setXyMode",
            format!("x_mode of `{}` is already `{target_mode:?}`", sheet_id.as_str()),
            json!({
                "sheet_id": sheet_id.as_str(),
                "x_mode": target_mode,
                "changed": false,
                "materialized_rows": 0_usize,
                "recalculated_sheets": 0_usize,
                "refreshed_links": 0_usize,
            }),
        ));
    }

    ensure_no_frozen_downstream_link(doc, &sheet_id)?;

    if current_mode.subcolumn_count() != target_mode.subcolumn_count()
        && let Some(ds) = doc.data_sheets.get(idx)
        && let Some(region) =
            ds.linked_regions.iter().find(|r| r.spec.placement.import_layout && !r.spec.placement.transpose && r.spec.placement.reshape.is_none())
    {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!(
                "cannot change X column width on `{}` from {} to {} subcolumn(s) while whole-table live linked region `{}` (`import_layout: true`) is active",
                sheet_id.as_str(),
                current_mode.subcolumn_count(),
                target_mode.subcolumn_count(),
                region.id
            ),
        )
        .with_remediation("Detach or unlink the live linked region first (`table.clearCells` with `unlink: true` or re-import with `link: false`) before changing X column width.")
        .with_details(json!({ "sheet_id": sheet_id.as_str(), "region_id": region.id })));
    }

    let new_x_width = target_x_storage_width(&target_mode, has_subcol0_excl);
    validate_cell_grid(row_count, col_count, y_subs, new_x_width)?;
    let projected_slots = row_count
        .checked_mul(col_count)
        .and_then(|v| v.checked_mul(y_subs))
        .and_then(|v| row_count.checked_mul(new_x_width).and_then(|x| v.checked_add(x)))
        .ok_or_else(|| EngineError::from(DocError::TooManyCells { count: usize::MAX, max: curvebook_doc::MAX_PROJECT_CELLS }))?;
    validate_project_cell_budget_after_change(doc, Some(&sheet_id), projected_slots)?;

    let mut warnings = Vec::new();
    let mut materialized_rows = 0_usize;
    let mut superseded_manual_x_cells = 0_usize;
    let mut dropped_x_error_cells = 0_usize;

    {
        let ds_mut = doc
            .data_sheets
            .get_mut(idx)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))?;
        let TableArchetype::Xy(xy) = &mut ds_mut.archetype else {
            return Err(bad_input_ptr("/sheet_id", "target sheet is not an XY table"));
        };

        let was_seq = matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. });
        let to_seq = matches!(target_mode, XColumnMode::GeneratedSequence { .. });

        if was_seq && !to_seq {
            let new_w = target_mode.subcolumn_count();
            let mut next_x = Vec::with_capacity(row_count);
            for r in 0..row_count {
                let mut row_cells = vec![Cell::empty(); new_w];
                if let Some(first) = row_cells.first_mut() {
                    if materialize_sequence {
                        let mat = xy.materialized_x_cell_at(r);
                        if !mat.is_empty() {
                            materialized_rows = materialized_rows.saturating_add(1);
                        }
                        *first = mat;
                    } else {
                        let excluded = xy.x_cells.get(r).and_then(|s| s.first()).is_some_and(|c| c.excluded);
                        *first = Cell { value: CellValue::Empty, excluded };
                    }
                }
                next_x.push(row_cells);
            }
            xy.x_cells = next_x.into();
            if !xy.x_subcolumn_titles.is_empty() {
                xy.x_subcolumn_titles.resize(new_w, String::new());
            }
        } else if !was_seq && to_seq {
            for row in &xy.x_cells {
                for cell in row {
                    if !cell.is_empty() {
                        superseded_manual_x_cells = superseded_manual_x_cells.saturating_add(1);
                    }
                }
            }
            if superseded_manual_x_cells > 0 {
                warnings.push(format!(
                    "Switching X column on `{}` to GeneratedSequence supersedes {superseded_manual_x_cells} non-empty manual X cell(s).",
                    sheet_id.as_str()
                ));
            }
            let next_x: Vec<Vec<Cell>> = if new_x_width == 0 {
                vec![Vec::new(); row_count]
            } else {
                (0..row_count)
                    .map(|r| {
                        let excluded = xy.x_cells.get(r).and_then(|s| s.first()).is_some_and(|c| c.excluded);
                        vec![Cell { value: CellValue::Empty, excluded }]
                    })
                    .collect()
            };
            xy.x_cells = next_x.into();
            if !xy.x_subcolumn_titles.is_empty() {
                let dropped_titles = xy.x_subcolumn_titles.iter().filter(|t| !t.trim().is_empty()).count();
                if dropped_titles > 0 {
                    warnings.push(format!("Cleared {dropped_titles} X subcolumn title(s) when switching to GeneratedSequence."));
                }
                xy.x_subcolumn_titles.clear();
            }
        } else if !was_seq && !to_seq {
            let new_w = target_mode.subcolumn_count();
            let mut dropped_x_exclusions = 0_usize;
            for row in xy.x_cells.iter_mut() {
                if row.len() > new_w {
                    for cell in row.iter().skip(new_w) {
                        if !cell.is_empty() {
                            dropped_x_error_cells = dropped_x_error_cells.saturating_add(1);
                        }
                        if cell.excluded {
                            dropped_x_exclusions = dropped_x_exclusions.saturating_add(1);
                        }
                    }
                }
                row.resize(new_w, Cell::empty());
            }
            if dropped_x_error_cells > 0 {
                warnings.push(format!("Changing X column mode on `{}` drops {dropped_x_error_cells} non-empty X error cell(s).", sheet_id.as_str()));
            }
            if dropped_x_exclusions > 0 {
                warnings.push(format!("Changing X column mode on `{}` drops {dropped_x_exclusions} X error cell exclusion(s).", sheet_id.as_str()));
            }
            if !xy.x_subcolumn_titles.is_empty() {
                if xy.x_subcolumn_titles.len() > new_w {
                    let truncated = xy.x_subcolumn_titles.iter().skip(new_w).filter(|t| !t.trim().is_empty()).count();
                    if truncated > 0 {
                        warnings.push(format!("Truncated {truncated} X subcolumn title(s) when shrinking X subcolumns to {new_w}."));
                    }
                }
                xy.x_subcolumn_titles.resize(new_w, String::new());
            }
        }

        xy.x_mode = target_mode.clone();
        ds_mut.prune_stale_exclusion_notes();
        ds_mut.prune_stale_cell_metadata();
        ds_mut.archetype.validate()?;
    }

    prune_out_of_bounds_point_overrides(doc);
    let (recalc, link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, std::slice::from_ref(&sheet_id), None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;
    warnings.extend(link_warnings);

    Ok(CommandOutcome::mutated(
        "table.setXyMode",
        format!("changed XY x_mode on `{}`", sheet_id.as_str()),
        json!({
            "sheet_id": sheet_id.as_str(),
            "previous_x_mode": current_mode,
            "x_mode": target_mode,
            "changed": true,
            "materialized_rows": materialized_rows,
            "superseded_manual_x_cells": superseded_manual_x_cells,
            "dropped_x_error_cells": dropped_x_error_cells,
            "recalculated_sheets": recalc.recalculated_sheets,
            "refreshed_links": recalc.refreshed_links,
            "failed_count": recalc.failed_result_sheets.len(),
            "failed_result_sheets": recalc.failed_json(),
        }),
    )
    .with_warnings(warnings))
}

// ============================================================================
// 4. table.setGroupedStructure
// ============================================================================

/// Wire-level representation of [`ThreeWayColumnGrouping`] with JSON Schema support.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThreeWayColumnGroupingInput {
    /// Display name of the outer two-level column factor *B* (columns `{0, 1}` vs `{2, 3}`).
    #[schemars(length(min = 1))]
    pub factor_1_name: String,
    /// Labels `[B_0, B_1]` of the two levels of `factor_1_name`.
    pub factor_1_levels: [String; 2],
    /// Display name of the inner two-level column factor *C* (columns `{0, 2}` vs `{1, 3}`).
    #[schemars(length(min = 1))]
    pub factor_2_name: String,
    /// Labels `[C_0, C_1]` of the two levels of `factor_2_name`.
    pub factor_2_levels: [String; 2],
}

impl From<ThreeWayColumnGroupingInput> for ThreeWayColumnGrouping {
    fn from(v: ThreeWayColumnGroupingInput) -> Self {
        Self {
            factor_1_name: v.factor_1_name,
            factor_1_levels: v.factor_1_levels,
            factor_2_name: v.factor_2_name,
            factor_2_levels: v.factor_2_levels,
        }
    }
}

/// Parameters for `table.setGroupedStructure`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetGroupedStructureParams {
    /// Target Grouped data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional `2 × 2` three-way column-factor grouping (`null` clears existing grouping; omit to leave unchanged).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub three_way_grouping: Option<Option<ThreeWayColumnGroupingInput>>,
    /// Optional proportional numeric X coordinates for each row factor level (`len() == row_count`; `null` clears to even spacing; omit to leave unchanged).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub row_numeric_spacing: Option<Option<Vec<Option<f64>>>>,
}

fn validate_three_way_grouping_input(g: &ThreeWayColumnGrouping, data_set_count: usize) -> Result<(), EngineError> {
    let expected_cols = g.factor_1_levels.len().saturating_mul(g.factor_2_levels.len());
    if data_set_count != expected_cols {
        return Err(bad_input_ptr(
            "/three_way_grouping",
            format!(
                "three_way_grouping requires {expected_cols} data-set columns ({} × {}), but table has {data_set_count}",
                g.factor_1_levels.len(),
                g.factor_2_levels.len()
            ),
        )
        .with_remediation("Insert or remove columns so the Grouped table has exactly 4 data-set columns (2 × 2)."));
    }
    let check_name = |val: &str, label: &str| -> Result<(), EngineError> {
        if val.trim().is_empty() {
            return Err(bad_input_ptr("/three_way_grouping", format!("{label} must be non-empty")));
        }
        validate_title(val).map_err(|err| bad_input_ptr("/three_way_grouping", format!("invalid {label}: {err}")))
    };
    check_name(&g.factor_1_name, "factor_1_name")?;
    check_name(&g.factor_2_name, "factor_2_name")?;
    for (i, lvl) in g.factor_1_levels.iter().enumerate() {
        check_name(lvl, &format!("factor_1_levels[{i}]"))?;
    }
    for (i, lvl) in g.factor_2_levels.iter().enumerate() {
        check_name(lvl, &format!("factor_2_levels[{i}]"))?;
    }
    Ok(())
}

fn validate_row_numeric_spacing_input(spacing: &[Option<f64>], row_count: usize) -> Result<(), EngineError> {
    if spacing.len() != row_count {
        return Err(bad_input_ptr(
            "/row_numeric_spacing",
            format!("row_numeric_spacing length ({}) must equal table row count ({row_count})", spacing.len()),
        )
        .with_remediation("Provide one optional finite coordinate (or null) per row in the Grouped table."));
    }
    for (idx, val) in spacing.iter().enumerate() {
        if let Some(x) = val
            && !x.is_finite()
        {
            return Err(bad_input_ptr("/row_numeric_spacing", format!("row_numeric_spacing[{idx}] must be finite")));
        }
    }
    Ok(())
}

pub(crate) fn exec_set_grouped_structure(ctx: &mut Ctx<'_>, p: SetGroupedStructureParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    if p.three_way_grouping.is_none() && p.row_numeric_spacing.is_none() {
        return Err(bad_input("provide `three_way_grouping` and/or `row_numeric_spacing`")
            .with_remediation("Specify `three_way_grouping` and/or `row_numeric_spacing` (use `null` to clear either field)."));
    }

    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let idx = find_data_sheet_idx(doc, &sheet_id)?;
    let ds = doc
        .data_sheets
        .get_mut(idx)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))?;
    ensure_sheet_not_frozen(ds)?;

    let TableArchetype::Grouped(grp) = &mut ds.archetype else {
        return Err(bad_input_ptr(
            "/sheet_id",
            format!("table `{}` has archetype `{:?}`; `table.setGroupedStructure` requires a Grouped table", sheet_id.as_str(), ds.kind()),
        )
        .with_remediation("Target a Grouped data sheet."));
    };

    let row_count = grp.row_count();
    let data_set_count = grp.data_sets.len();

    let next_three_way: Option<Option<ThreeWayColumnGrouping>> = match p.three_way_grouping {
        None => None,
        Some(None) => Some(None),
        Some(Some(input)) => {
            let converted: ThreeWayColumnGrouping = input.into();
            validate_three_way_grouping_input(&converted, data_set_count)?;
            Some(Some(converted))
        }
    };

    let next_spacing: Option<Option<Vec<Option<f64>>>> = match p.row_numeric_spacing {
        None => None,
        Some(None) => Some(None),
        Some(Some(vec)) => {
            validate_row_numeric_spacing_input(&vec, row_count)?;
            Some(Some(vec))
        }
    };

    let three_way_changed = next_three_way.as_ref().is_some_and(|next| *next != grp.three_way_grouping);
    let spacing_changed = next_spacing.as_ref().is_some_and(|next| *next != grp.row_numeric_spacing);

    if !three_way_changed && !spacing_changed {
        return Ok(CommandOutcome::read_only(
            "table.setGroupedStructure",
            format!("grouped structure of `{}` is unchanged", sheet_id.as_str()),
            json!({
                "sheet_id": sheet_id.as_str(),
                "three_way_grouping": grp.three_way_grouping,
                "row_numeric_spacing": grp.row_numeric_spacing,
                "changed": false,
                "recalculated_sheets": 0_usize,
                "refreshed_links": 0_usize,
            }),
        ));
    }

    if let Some(val) = next_three_way {
        grp.three_way_grouping = val;
    }
    if let Some(val) = next_spacing {
        grp.row_numeric_spacing = val;
    }

    grp.validate()?;
    grp.validate_finite()?;
    let final_three_way = grp.three_way_grouping.clone();
    let final_spacing = grp.row_numeric_spacing.clone();

    let (recalc, link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, std::slice::from_ref(&sheet_id), None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;

    Ok(CommandOutcome::mutated(
        "table.setGroupedStructure",
        format!("updated grouped structure on `{}`", sheet_id.as_str()),
        json!({
            "sheet_id": sheet_id.as_str(),
            "three_way_grouping": final_three_way,
            "row_numeric_spacing": final_spacing,
            "changed": true,
            "recalculated_sheets": recalc.recalculated_sheets,
            "refreshed_links": recalc.refreshed_links,
            "failed_count": recalc.failed_result_sheets.len(),
            "failed_result_sheets": recalc.failed_json(),
        }),
    )
    .with_warnings(link_warnings))
}

#[cfg(test)]
mod f16_xy_mode_tests {
    use curvebook_doc::{
        CellCoord, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, PlacementMode, SheetCellRange, SheetId,
    };
    use serde_json::json;

    use crate::{ErrorCode, Session};

    #[test]
    fn f16_set_xy_mode_blocks_x_width_shift_when_import_layout_link_active() {
        let mut s = Session::new();
        s.execute("sheet.createData", json!({ "sheet_id": "xy1", "kind": "xy", "cols": 2, "rows": 3 })).unwrap();
        let mut doc = s.document().clone();
        doc.data_sheet_mut(&SheetId::new("xy1")).unwrap().linked_regions.push(LinkedDataRegion::new(
            "xlsx-link",
            ImportLinkSpec {
                source: LinkSource::ExternalDelimitedFile {
                    path: String::from("data.csv"),
                    relative_path: None,
                    delimiter: ',',
                    decimal_separator: '.',
                },
                filter: ImportFilterSpec::default(),
                placement: ImportPlacementSpec {
                    mode: PlacementMode::Overwrite,
                    anchor: CellCoord::new(0, 0, 0),
                    import_layout: true,
                    ..ImportPlacementSpec::default()
                },
            },
            SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 1, 0)),
            String::from("xlsx"),
            None,
        ));
        let mut s = Session::from_document(doc);

        // Changing width 1 -> 2 (Single -> MeanSd) must fail with Conflict.
        let err = s.execute("table.setXyMode", json!({ "sheet_id": "xy1", "x_mode": "error_bars" })).unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);
        assert!(err.message.contains("xlsx-link"), "unexpected message: {}", err.message);

        // Same width 1 -> 1 (Single -> ElapsedTime) remains allowed.
        s.execute("table.setXyMode", json!({ "sheet_id": "xy1", "x_mode": "elapsed_time" })).unwrap();
    }
}
